import type {
  ApplyResult,
  AssetContent,
  AssetsResponse,
  BackupsResponse,
  MarketDetail,
  MarketResponse,
  Plan,
  PlanRequest,
  Prefs,
} from './types';
import { readPrefs } from './boot';
import { isTextLike, type TextLike } from './text';

export class AuthError extends Error {}

/**
 * 失敗の中身(サーバーのエラーの本文)。
 * lines: 何が起きたか(1 文ずつ。先頭を太字にする)/ state: acm がどうしたか /
 * left: 元に戻していないパス(~ 形式)/ backup: 書き換える前の写しがどこにあるかの文 /
 * backupDir: その場所(~ 形式)/ cliOutput: CLI の出力(訳さない)
 */
export interface Problem {
  lines: TextLike[];
  state?: TextLike;
  left: string[];
  backup?: TextLike;
  backupDir?: string;
  cliOutput?: string;
}

/** 書き込みの API が返した失敗(code はサーバーの error) */
export class WriteError extends Error {
  constructor(
    public code: string,
    public problem: Problem,
  ) {
    super(code);
  }
}

const str = (v: unknown): string | undefined => (typeof v === 'string' && v !== '' ? v : undefined);
const textOf = (v: unknown): TextLike => (isTextLike(v) ? v : undefined);

/**
 * エラーの本文を読む。行ごとの文(lines)を使い、無いときだけ全文(message)を 1 行にする
 * (lines を返さない古い acm.exe のため)。
 */
function readError(data: Record<string, unknown>): WriteError {
  const message = textOf(data.message);
  const lines = Array.isArray(data.lines) ? data.lines.filter(isTextLike).filter((l) => l != null && l !== '') : [];
  const problem: Problem = {
    lines: lines.length ? lines : message ? [message] : [],
    state: textOf(data.state),
    left: Array.isArray(data.left) ? data.left.filter((p): p is string => typeof p === 'string') : [],
    backup: textOf(data.backup),
    backupDir: str(data.backupDir),
    cliOutput: str(data.cliOutput),
  };
  return new WriteError(str(data.error) ?? 'internal', problem);
}

async function req(path: string, init?: RequestInit): Promise<Response> {
  const res = await fetch(path, { credentials: 'same-origin', ...init });
  if (res.status === 401) throw new AuthError('unauthorized');
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res;
}

/** 開発サーバーでは ?mode=empty / ?mode=error / ?mode=partial で空・失敗・一部失敗の表示を確かめられる */
function withMode(path: string): string {
  const mode = import.meta.env.DEV ? new URLSearchParams(location.search).get('mode') : null;
  return mode ? `${path}${path.includes('?') ? '&' : '?'}mode=${encodeURIComponent(mode)}` : path;
}

export async function fetchAssets(): Promise<AssetsResponse> {
  const res = await req(withMode('/api/assets'));
  const body = (await res.json()) as Partial<AssetsResponse>;
  return { assets: body.assets ?? [], harnesses: body.harnesses ?? [], errors: body.errors ?? [] };
}

/** 書き込みの API。失敗は WriteError(401 は AuthError)にする */
async function write<T>(path: string, body?: unknown): Promise<T> {
  const init: RequestInit = { method: 'POST', credentials: 'same-origin' };
  if (body !== undefined) {
    init.headers = { 'Content-Type': 'application/json' };
    init.body = JSON.stringify(body);
  }
  let res: Response;
  try {
    res = await fetch(withMode(path), init);
  } catch {
    throw new WriteError('network', { lines: [], left: [] });
  }
  if (res.status === 401) throw new AuthError('unauthorized');
  const data: unknown = await res.json().catch(() => ({}));
  if (!res.ok) throw readError(data !== null && typeof data === 'object' && !Array.isArray(data) ? (data as Record<string, unknown>) : {});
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
