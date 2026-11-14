import type { AssetContent, AssetsResponse } from './types';

export class AuthError extends Error {}

async function req(path: string, init?: RequestInit): Promise<Response> {
  const res = await fetch(path, { credentials: 'same-origin', ...init });
  if (res.status === 401) throw new AuthError('unauthorized');
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res;
}

export async function fetchAssets(): Promise<AssetsResponse> {
  // 開発サーバーでは ?mode=empty / ?mode=error で空と失敗の表示を確かめられる
  const mode = import.meta.env.DEV ? new URLSearchParams(location.search).get('mode') : null;
  const res = await req(mode ? `/api/assets?mode=${encodeURIComponent(mode)}` : '/api/assets');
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
