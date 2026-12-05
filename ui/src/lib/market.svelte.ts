import { AuthError, fetchMarket, refreshMarket } from './api';
import type { MarketHarness, MarketItem, MarketKind, MarketResponse, MarketSource, MarketSourceId, Marketplace } from './types';

/**
 * 探索の画面の状態。画面を切り替えても残す(通信を繰り返さない)。
 * 通信するのは、探索を開いたとき・「更新」を押したとき・詳細で
 * 「SKILL.md を取得して表示」を押したときの 3 つだけ(起動しただけでは通信しない)。
 * marketplace の管理(段 M)は、適用した後にだけ一覧を読み直す(reloadMarket。24 時間を過ぎた掲載元だけは、
 * 探索を開いたときと同じくサーバーが確かめ直す)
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

/**
 * marketplace の適用の後の読み直し(GET /api/market)。骨組みを出さず、前の一覧を残したまま替える。
 * 読めなかったときは false(前の一覧のまま。期限切れは期限切れの画面にする)
 */
export async function reloadMarket(): Promise<boolean> {
  try {
    market.data = await fetchMarket();
    market.load = 'ready';
    return true;
  } catch (e) {
    if (e instanceof AuthError) market.load = 'auth';
    return false;
  }
}

/** ハーネスの marketplace を載せる掲載元 */
export const MARKET_SOURCE: Record<MarketHarness, MarketSourceId> = {
  claude: 'claude-plugins',
  copilot: 'copilot-plugins',
  codex: 'codex-plugins',
};

/**
 * 掲載がその marketplace のものか(「掲載を見る」の絞り込み)。サーバーが行の id を付けていればそれで、
 * 無ければ掲載元と marketplace の名前(大文字小文字を区別しない。行の id と同じ規則)で照らす
 */
export function inMarketplace(i: MarketItem, m: Marketplace): boolean {
  if (i.marketplaceId) return i.marketplaceId === m.id;
  const h = m.harness as MarketHarness;
  return Object.hasOwn(MARKET_SOURCE, h) && i.source === MARKET_SOURCE[h] && i.catalog.toLowerCase() === m.name.toLowerCase();
}

/**
 * 「掲載を見る」の絞り込みの値(`m:<掲載元の id>|<marketplace の名前>`)。行の id ではなく名前で持つので、
 * 一覧を読み直しても同じ marketplace を指す
 */
export const marketFilter = (m: Marketplace): string => `m:${MARKET_SOURCE[m.harness as MarketHarness]}|${m.name}`;

/** 絞り込みの値が指す、いまの一覧の marketplace の行(消えていれば undefined) */
export function filteredMarketplace(value: string): Marketplace | undefined {
  if (!value.startsWith('m:')) return undefined;
  const at = value.indexOf('|');
  const source = market.data.sources.find((s) => s.id === value.slice(2, at));
  return source?.markets?.find((x) => x.name === value.slice(at + 1));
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
