import { AuthError, fetchMarket, refreshMarket } from './api';
import type { MarketItem, MarketKind, MarketResponse, MarketSource } from './types';

/**
 * 探索の画面の状態。画面を切り替えても残す(通信を繰り返さない)。
 * 通信するのは、探索を開いたとき・「更新」を押したとき・詳細で
 * 「SKILL.md を取得して表示」を押したときの 3 つだけ(起動しただけでは通信しない)。
 */
export type MarketLoad = 'idle' | 'loading' | 'ready' | 'error' | 'auth';

export const market = $state<{
  load: MarketLoad;
  refreshing: boolean;
  /** 更新に失敗したとき(前の一覧は残す) */
  refreshFailed: boolean;
  data: MarketResponse;
}>({
  load: 'idle',
  refreshing: false,
  refreshFailed: false,
  data: { sources: [], items: [] },
});

export async function loadMarket() {
  if (market.load === 'loading') return;
  market.load = 'loading';
  try {
    market.data = await fetchMarket();
    market.load = 'ready';
  } catch (e) {
    market.load = e instanceof AuthError ? 'auth' : 'error';
  }
}

export async function refresh() {
  if (market.refreshing) return;
  market.refreshing = true;
  market.refreshFailed = false;
  try {
    market.data = await refreshMarket();
    market.load = 'ready';
  } catch (e) {
    if (e instanceof AuthError) market.load = 'auth';
    else market.refreshFailed = true;
  } finally {
    market.refreshing = false;
  }
}

/** 詳細で取得した説明を一覧にも反映する */
export function setDescription(id: string, description: string) {
  const item = market.data.items.find((i) => i.id === id);
  if (item && !item.description && description) item.description = description;
}

export function sourcesOf(kind: MarketKind): MarketSource[] {
  return market.data.sources.filter((s) => s.kind === kind);
}

/**
 * 一覧と見出しに出す名前。表示名(title)があればそれ、MCP Registry の
 * 「名前空間/名前」は名前の部分だけ(識別子の全体は詳細に出す)。
 */
export function displayName(i: MarketItem): string {
  if (i.title) return i.title;
  if (i.kind === 'mcp') return i.name.slice(i.name.lastIndexOf('/') + 1) || i.name;
  return i.name;
}

export type InstalledFilter = 'all' | 'yes' | 'no';
export type MarketSort = 'name' | 'updated' | 'installs';

export function matchesMarket(i: MarketItem, q: string): boolean {
  if (!q) return true;
  const hay = [i.name, i.title ?? '', i.description, i.catalog, i.author ?? '', i.category ?? ''].join('\n').toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

const byName = (a: MarketItem, b: MarketItem) =>
  displayName(a).localeCompare(displayName(b), 'en', { sensitivity: 'base' }) || a.name.localeCompare(b.name);

export function sortMarket(list: MarketItem[], key: MarketSort): MarketItem[] {
  const out = [...list];
  if (key === 'installs') return out.sort((a, b) => (b.installs ?? -1) - (a.installs ?? -1) || byName(a, b));
  if (key === 'updated')
    return out.sort((a, b) => {
      const ta = a.updatedAt ? Date.parse(a.updatedAt) : -Infinity;
      const tb = b.updatedAt ? Date.parse(b.updatedAt) : -Infinity;
      return tb - ta || byName(a, b);
    });
  return out.sort(byName);
}
