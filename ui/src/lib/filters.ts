import type { Asset, HarnessId, Scope } from './types';
import { describe, hasUpdate, isDisabled, isUnknownState, sourceLabel } from './labels';

export type ScopeFilter = 'all' | Scope;
export type StateFilter = 'all' | 'update' | 'disabled' | 'unknown';
export type SortKey = 'updated' | 'name' | 'state';
export type View = 'mine' | 'explore';
export type QuitState = 'idle' | 'running' | 'done' | 'failed';

export interface Filters {
  query: string;
  scope: ScopeFilter;
  /** 選んだハーネス。1 つも選んでいなければ絞り込まない */
  harnesses: HarnessId[];
  state: StateFilter;
}

export function matchesQuery(a: Asset, q: string): boolean {
  if (!q) return true;
  const hay = [a.name, a.description, describe(a), sourceLabel(a.source), a.source.label].join('\n').toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

/** 状態の絞り込みより前の段(件数の要約に使う) */
export function baseFilter(list: Asset[], f: Filters): Asset[] {
  return list.filter(
    (a) =>
      matchesQuery(a, f.query.trim()) &&
      (f.scope === 'all' || a.scope === f.scope) &&
      (f.harnesses.length === 0 || a.readers.some((r) => f.harnesses.includes(r.harness))),
  );
}

export function stateFilter(list: Asset[], s: StateFilter): Asset[] {
  if (s === 'update') return list.filter(hasUpdate);
  if (s === 'disabled') return list.filter(isDisabled);
  if (s === 'unknown') return list.filter(isUnknownState);
  return list;
}

/** 片付ける順: 更新あり → 無効 → 状態不明 → 更新元不明 → その他 */
function stateRank(a: Asset): number {
  if (hasUpdate(a)) return 0;
  if (isDisabled(a)) return 1;
  if (isUnknownState(a)) return 2;
  if (a.update === 'unknown') return 3;
  return 4;
}

const byName = (a: Asset, b: Asset) => a.name.localeCompare(b.name, 'en', { sensitivity: 'base' });

export function sortAssets(list: Asset[], key: SortKey): Asset[] {
  const out = [...list];
  if (key === 'name') return out.sort(byName);
  if (key === 'state') return out.sort((a, b) => stateRank(a) - stateRank(b) || byName(a, b));
  return out.sort((a, b) => {
    const ta = a.updatedAt ? Date.parse(a.updatedAt) : -Infinity;
    const tb = b.updatedAt ? Date.parse(b.updatedAt) : -Infinity;
    return tb - ta || byName(a, b);
  });
}
