import type {
  ApplyResult,
  AssetContent,
  AssetsResponse,
  BackupsResponse,
  MarketDetail,
  MarketPlanRequest,
  MarketResponse,
  Plan,
  PlanRequest,
  Prefs,
  UpdateCancelResponse,
  UpdateCheckRequest,
  UpdateCheckResponse,
  UpdatePlanRequest,
} from './types';
import { readPrefs } from './boot';
import { readProblem, type Problem } from './problem';

export class AuthError extends Error {}

/** 書き込みの API が返した失敗(code はサーバーの error。本文の読み方は problem.ts) */
export class WriteError extends Error {
  constructor(
    public code: string,
    public problem: Problem,
  ) {
    super(code);
  }
}

async function req(path: string, init?: RequestInit): Promise<Response> {
  const res = await fetch(path, { credentials: 'same-origin', ...init });
  if (res.status === 401) throw new AuthError('unauthorized');
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res;
}

/**
 * 開発サーバーでは ?mode=empty / ?mode=error / ?mode=partial で空・失敗・一部失敗の表示を、
 * ?mode=updates などで更新の表示を確かめられる(ui/dev の合成データ)
 */
function withMode(path: string): string {
  const mode = import.meta.env.DEV ? new URLSearchParams(location.search).get('mode') : null;
  return mode ? `${path}${path.includes('?') ? '&' : '?'}mode=${encodeURIComponent(mode)}` : path;
}

export async function fetchAssets(): Promise<AssetsResponse> {
  const res = await req(withMode('/api/assets'));
  const body = (await res.json()) as Partial<AssetsResponse>;
  return { assets: body.assets ?? [], harnesses: body.harnesses ?? [], errors: body.errors ?? [], updates: body.updates };
}

/**
 * 書き込みの API(更新の確認と計画も同じ形)。失敗は WriteError(401 は AuthError)にする。
 * signal で途中でやめたときも WriteError('network') になるので、呼び出し側が signal.aborted で見分ける
 */
async function write<T>(path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const init: RequestInit = { method: 'POST', credentials: 'same-origin', signal };
  if (body !== undefined) {
    init.headers = { 'Content-Type': 'application/json' };
    init.body = JSON.stringify(body);
  }
  let res: Response;
  try {
    res = await fetch(withMode(path), init);
  } catch {
    throw new WriteError('network', { lines: [], left: [], paths: [], plugins: [] });
  }
  if (res.status === 401) throw new AuthError('unauthorized');
  const data: unknown = await res.json().catch(() => ({}));
  if (!res.ok) {
    const { code, problem } = readProblem(data);
    throw new WriteError(code, problem);
  }
  return data as T;
}

/** 計画を作る(差分と影響するハーネス)。まだ何も書かない */
export function createPlan(r: PlanRequest): Promise<Plan> {
  return write<Plan>('/api/plans', r);
}

/** 確認した計画を、その digest を付けて適用する */
export function applyPlan(p: Plan): Promise<ApplyResult> {
  return write<ApplyResult>(`/api/plans/${encodeURIComponent(p.id)}/apply`, { digest: p.digest });
}

/**
 * 更新を確認する(assetIds を省くと、確かめられるものすべて)。押したときだけ呼ぶ。
 * 結果の状態そのものは、この後に fetchAssets で読み直して描く
 */
export function checkUpdates(r: UpdateCheckRequest, signal?: AbortSignal): Promise<UpdateCheckResponse> {
  return write<UpdateCheckResponse>('/api/updates/check', r, signal);
}

/**
 * 走っている確認に、残りの読み取りをやめさせる(確かめた分は記録される)。
 * 届かなかった・この経路が無い(古い acm.exe)ときは false(呼び出し側が待つのをやめる)
 */
export async function cancelUpdateCheck(): Promise<boolean> {
  let res: Response;
  try {
    res = await fetch(withMode('/api/updates/cancel'), { method: 'POST', credentials: 'same-origin' });
  } catch {
    return false;
  }
  if (res.status === 401) throw new AuthError('unauthorized');
  if (!res.ok) return false;
  const body = (await res.json().catch(() => null)) as Partial<UpdateCancelResponse> | null;
  return body?.ok !== false;
}

/** 1 つの資産を更新する計画を作る(新しい版を取得して差分を出すだけで、まだ書かない) */
export function createUpdatePlan(r: UpdatePlanRequest): Promise<Plan> {
  return write<Plan>('/api/update-plans', r);
}

/**
 * marketplace の追加・削除・Copilot への一覧の問い合わせの計画を作る(段 M)。サーバーはファイルを読むだけで、
 * 通信も CLI の起動もしない。CLI が動くのは、確認の画面で適用したときだけ(applyPlan)
 */
export function createMarketPlan(r: MarketPlanRequest): Promise<Plan> {
  return write<Plan>('/api/market/plans', r);
}

export async function fetchBackups(): Promise<BackupsResponse> {
  const res = await req(withMode('/api/backups'));
  const body = (await res.json()) as Partial<BackupsResponse>;
  return { backups: body.backups ?? [] };
}

/** バックアップの時点へ戻す計画を作る */
export function restorePlan(id: string): Promise<Plan> {
  return write<Plan>(`/api/backups/${encodeURIComponent(id)}/restore-plan`);
}

export async function shutdown(): Promise<void> {
  await req('/api/shutdown', { method: 'POST' });
}

/**
 * 設定の API の結果。どの失敗も投げない(401 も期限切れの画面にしない。設定が保存できなくても画面は使える)。
 * prefs: 保存されている設定の全体(読めなければ null)/ missing: API が無い(404・405。古い acm.exe)
 */
export type PrefsResult = { ok: true; prefs: Prefs | null } | { ok: false; missing: boolean };

async function prefsCall(init?: RequestInit): Promise<PrefsResult> {
  try {
    const res = await fetch('/api/prefs', { credentials: 'same-origin', cache: 'no-store', ...init });
    if (!res.ok) return { ok: false, missing: res.status === 404 || res.status === 405 };
    const body: unknown = await res.json().catch(() => null);
    return { ok: true, prefs: body !== null && typeof body === 'object' && !Array.isArray(body) ? readPrefs(body) : null };
  } catch {
    return { ok: false, missing: false };
  }
}

/** 保存した設定を読む(meta が無いとき、起動時に 1 回だけ) */
export function fetchPrefs(): Promise<PrefsResult> {
  return prefsCall();
}

/**
 * 変わったキーだけを送る(サーバーがキーごとにマージする)。keepalive なので、タブを閉じても送り切る
 * (sendBeacon は POST しか送れない)
 */
export function patchPrefs(diff: Prefs): Promise<PrefsResult> {
  return prefsCall({
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(diff),
    keepalive: true,
  });
}

export async function fetchContent(id: string): Promise<AssetContent> {
  const res = await req(`/api/assets/${encodeURIComponent(id)}/content`);
  return (await res.json()) as AssetContent;
}

function marketBody(body: Partial<MarketResponse>): MarketResponse {
  return { sources: body.sources ?? [], items: body.items ?? [] };
}

/** 掲載の一覧。24 時間以内の取得分はサーバーが通信せずに返す */
export async function fetchMarket(): Promise<MarketResponse> {
  const res = await req(withMode('/api/market'));
  return marketBody((await res.json()) as Partial<MarketResponse>);
}

/** 「更新」: 24 時間以内でも取り直す */
export async function refreshMarket(): Promise<MarketResponse> {
  const res = await req(withMode('/api/market/refresh'), { method: 'POST' });
  return marketBody((await res.json()) as Partial<MarketResponse>);
}

export async function fetchMarketDetail(id: string): Promise<MarketDetail> {
  const res = await req(withMode(`/api/market/items/${encodeURIComponent(id)}`));
  return (await res.json()) as MarketDetail;
}
