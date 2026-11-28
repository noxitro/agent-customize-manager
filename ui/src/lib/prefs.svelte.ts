// 画面の設定(言語・種類タブ・並べ替え)を acm.exe に保存し(~/.acm/prefs.json)、次の起動でも使う。
// - 送るのは、最後に保存できた状態から変わったキーだけ(PATCH。サーバーはキーごとにマージする。
//   全部のキーを送ると、ほかのタブで変えたキーまで上書きしてしまう)。
// - 値が保存済みと同じなら送らない。起動しただけでは 1 件も送らない(prefs.json も作らせない)。
// - 変更は 300 ms まとめて送る。「終了」の前は送り切ってから止め(flushPrefs)、タブを閉じるとき
//   (pagehide)は残りをすぐに送る(PATCH は keepalive なので、閉じた後も届く)。
// - 失敗は 401 を含めて黙って捨てる(期限切れの画面にはしない)。API が無い(古い acm.exe)と分かったら、以後は送らない。
// - 起動時の値は、acm.exe が index.html に入れた meta(boot.ts)から同期で取る。meta が無い
//   (Vite の開発サーバー)ときだけ、GET /api/prefs を 1 回だけ呼ぶ(loaded)。
// 保存しないもの: view(探索を開いたまま起動すると、起動しただけで通信する)、検索語と絞り込み
// (検出されなくなったハーネスで絞ったまま起動すると、行が理由も示されずに消える)。
import { fetchPrefs, patchPrefs } from './api';
import { boot, MARKET_SORTS } from './boot';
import type { SortKey } from './filters';
import { applyLang, i18n, type Lang } from './i18n.svelte';
import type { MarketSort } from './market.svelte';
import type { Kind, MarketKind, MarketSorts, Prefs } from './types';

/** 変更をまとめて送るまでの待ち(ms) */
const DELAY = 300;
/** 保存していないときの値(App.svelte の既定と同じ) */
const DEFAULTS = { kind: 'skill', sort: 'updated', marketKind: 'mcp' } as const satisfies {
  kind: Kind;
  sort: SortKey;
  marketKind: MarketKind;
};
type ListKey = keyof typeof DEFAULTS;
/** 探索の並べ替えの既定(どの種類にもある) */
const MARKET_SORT_DEFAULT = 'name';

/** 最後に保存できた状態(サーバーが返した全体) */
let saved: Prefs = boot.prefs;
/** 送っている最中の差分(返事が来るまでは、保存済みとみなして比べる) */
let sending: Prefs | null = null;
/** まだ送っていない差分 */
let pending: Prefs = {};
let timer: ReturnType<typeof setTimeout> | undefined;
let inflight: Promise<void> | null = null;
/** API が無い(404・405)と分かった */
let unavailable = false;
/** この画面で利用者が言語を選んだ(後から読んだ設定で上書きしない) */
let langChosen = false;

function merge(a: Prefs, b: Prefs): Prefs {
  const out: Prefs = { ...a, ...b };
  if (a.marketSort || b.marketSort) out.marketSort = { ...a.marketSort, ...b.marketSort };
  return out;
}

const isEmpty = (p: Prefs) => Object.keys(p).length === 0;

/** 比べる相手: 保存できた状態に、送っている最中の差分を重ねたもの */
const base = (): Prefs => (sending ? merge(saved, sending) : saved);

/** value が比べる相手(was)と同じなら差分から外し、違えば差分に入れる */
function put<K extends 'lang' | ListKey>(key: K, value: NonNullable<Prefs[K]>, was: Prefs[K]) {
  if (value === was) delete pending[key];
  else pending[key] = value;
  schedule();
}

function schedule() {
  if (timer !== undefined) clearTimeout(timer);
  timer = undefined;
  if (unavailable || isEmpty(pending)) return;
  timer = setTimeout(() => {
    timer = undefined;
    void flushPrefs();
  }, DELAY);
}

async function send(diff: Prefs) {
  try {
    const r = await patchPrefs(diff);
    if (r.ok) saved = r.prefs ?? merge(saved, diff);
    else if (r.missing) unavailable = true;
  } finally {
    sending = null;
    inflight = null;
  }
}

/** 残っている変更をすぐに送り、届くまで待つ(「終了」の前に呼ぶ) */
export async function flushPrefs(): Promise<void> {
  if (timer !== undefined) clearTimeout(timer);
  timer = undefined;
  // 送っている最中のものを先に終える(同じキーの新旧が入れ替わって届かないように)
  while (inflight) await inflight;
  if (unavailable || isEmpty(pending)) return;
  const diff = pending;
  pending = {};
  sending = diff;
  inflight = send(diff);
  await inflight;
}

/** 起動時の値など、いまの設定(まだ送っていない変更 → 保存した値 → 既定) */
export function current(): { kind: Kind; sort: SortKey; marketKind: MarketKind } {
  const p = merge(base(), pending);
  return { kind: p.kind ?? DEFAULTS.kind, sort: p.sort ?? DEFAULTS.sort, marketKind: p.marketKind ?? DEFAULTS.marketKind };
}

/** 自分のものの種類タブ・並べ替え、探索の種類タブを覚える */
export function setPref<K extends ListKey>(key: K, value: NonNullable<Prefs[K]>) {
  put(key, value, base()[key] ?? DEFAULTS[key]);
}

/** 利用者が言語を選んだ: 画面・document の lang・このブラウザの記録を替え、acm.exe にも保存する */
export function setLang(lang: Lang) {
  langChosen = true;
  applyLang(lang);
  put('lang', lang, base().lang);
}

const allowed = (kind: MarketKind, v: string | undefined): v is MarketSort =>
  v !== undefined && (MARKET_SORTS[kind] as readonly string[]).includes(v);

/** 探索のその種類の並べ替え: 保存した並べ替え → 合わなければ名前順 */
export function marketSortFor(kind: MarketKind): MarketSort {
  const v = pending.marketSort?.[kind] ?? base().marketSort?.[kind];
  return allowed(kind, v) ? v : MARKET_SORT_DEFAULT;
}

/** 探索の並べ替えを、その種類の分として覚える(種類に無い並べ替えは覚えない) */
export function setMarketSort(kind: MarketKind, sort: MarketSort) {
  if (!allowed(kind, sort)) return;
  const was = base().marketSort?.[kind] ?? MARKET_SORT_DEFAULT;
  const ms: Record<string, string> = { ...pending.marketSort };
  if (sort === was) delete ms[kind];
  else ms[kind] = sort;
  if (Object.keys(ms).length) pending.marketSort = ms as MarketSorts;
  else delete pending.marketSort;
  schedule();
}

async function loadOnce(): Promise<Prefs | null> {
  const r = await fetchPrefs();
  if (!r.ok) {
    if (r.missing) unavailable = true;
    return null;
  }
  if (!r.prefs) return null;
  saved = r.prefs;
  if (saved.lang && !langChosen && saved.lang !== i18n.lang) applyLang(saved.lang);
  return saved;
}

/**
 * 開発サーバーで後から読んだ設定(読めなければ null)。meta で受け取ったときは読みに行かず、すぐに null。
 * App.svelte は、利用者がまだ変えていない値だけをこれで置き換える
 */
export const loaded: Promise<Prefs | null> = boot.fromServer ? Promise.resolve(null) : loadOnce();

if (typeof window !== 'undefined') {
  // タブを閉じる・移る: 待たずに残りを送る(keepalive の PATCH。sendBeacon は POST しか送れない)
  window.addEventListener('pagehide', () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    if (unavailable || isEmpty(pending)) return;
    const diff = pending;
    pending = {};
    void patchPrefs(diff);
  });
}
