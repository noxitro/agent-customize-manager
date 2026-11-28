// 最初の描画の前に、acm.exe が index.html に入れた設定(<html data-acm-lang> と
// <meta name="acm-prefs">)を同期で読む。i18n.svelte.ts がモジュールを読む時点で言語を決めるので、
// mount の前に正しい言語になり、ちらつかない。runes は使わない(vite.config.ts の開発用の API も
// 同じ規則で値を確かめる)。
import type { SortKey } from './filters';
import type { Kind, MarketKind, MarketSorts, Prefs } from './types';

const LANGS = ['ja', 'en'] as const;
const LIST_KINDS: readonly Kind[] = ['skill', 'mcp', 'agent', 'command', 'plugin'];
const LIST_SORTS: readonly SortKey[] = ['updated', 'state', 'name'];
const MARKET_KIND_IDS: readonly MarketKind[] = ['mcp', 'plugin', 'skill'];
/** 探索の種類ごとに選べる並べ替え(MarketFilters の選択肢と同じ) */
export const MARKET_SORTS = {
  mcp: ['name', 'updated'],
  plugin: ['name', 'updated', 'installs'],
  skill: ['name'],
} as const satisfies Record<MarketKind, readonly string[]>;
/** 設定のキー(これ以外は受けない) */
export const PREF_KEYS = ['lang', 'kind', 'sort', 'marketKind', 'marketSort'] as const;

function pick<T extends string>(v: unknown, allowed: readonly T[]): T | undefined {
  return typeof v === 'string' && (allowed as readonly string[]).includes(v) ? (v as T) : undefined;
}

const isObject = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === 'object' && !Array.isArray(v);

/** 受け取った値から、決まった型の設定だけを取り出す(知らないキーと不正な値は捨てる) */
export function readPrefs(v: unknown): Prefs {
  const out: Prefs = {};
  if (!isObject(v)) return out;
  const lang = pick(v.lang, LANGS);
  if (lang) out.lang = lang;
  const kind = pick(v.kind, LIST_KINDS);
  if (kind) out.kind = kind;
  const sort = pick(v.sort, LIST_SORTS);
  if (sort) out.sort = sort;
  const marketKind = pick(v.marketKind, MARKET_KIND_IDS);
  if (marketKind) out.marketKind = marketKind;
  if (isObject(v.marketSort)) {
    const ms: MarketSorts = {};
    const mcp = pick(v.marketSort.mcp, MARKET_SORTS.mcp);
    if (mcp) ms.mcp = mcp;
    const plugin = pick(v.marketSort.plugin, MARKET_SORTS.plugin);
    if (plugin) ms.plugin = plugin;
    const skill = pick(v.marketSort.skill, MARKET_SORTS.skill);
    if (skill) ms.skill = skill;
    if (Object.keys(ms).length) out.marketSort = ms;
  }
  return out;
}

/** 起動時の設定と、それを acm.exe が渡したか(meta があったか) */
export interface Boot {
  prefs: Prefs;
  /** false なら Vite の開発サーバーか古い acm.exe(GET /api/prefs で 1 回だけ取りに行く) */
  fromServer: boolean;
}

function readBoot(): Boot {
  if (typeof document === 'undefined') return { prefs: {}, fromServer: false };
  const meta = document.querySelector<HTMLMetaElement>('meta[name="acm-prefs"]');
  let prefs: Prefs = {};
  if (meta) {
    try {
      prefs = readPrefs(JSON.parse(meta.content));
    } catch {
      /* 壊れていれば既定で動く */
    }
  }
  const lang = pick(document.documentElement.dataset.acmLang, LANGS);
  if (lang && !prefs.lang) prefs.lang = lang;
  return { prefs, fromServer: meta !== null };
}

export const boot: Boot = readBoot();
