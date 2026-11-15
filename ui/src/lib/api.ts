import type { AssetContent, AssetsResponse, MarketDetail, MarketResponse } from './types';

export class AuthError extends Error {}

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
  return { assets: body.assets ?? [], harnesses: body.harnesses ?? [] };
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
