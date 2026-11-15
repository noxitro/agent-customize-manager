import type {
  ApplyResult,
  AssetContent,
  AssetsResponse,
  BackupsResponse,
  MarketDetail,
  MarketResponse,
  Plan,
  PlanRequest,
} from './types';

export class AuthError extends Error {}

/** 書き込みの API が返した失敗(code はサーバーの error、message は画面にそのまま出せる文) */
export class WriteError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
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
    throw new WriteError('network', '');
  }
  if (res.status === 401) throw new AuthError('unauthorized');
  const data = (await res.json().catch(() => ({}))) as { error?: string; message?: string };
  if (!res.ok) throw new WriteError(data.error ?? 'internal', data.message ?? '');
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
