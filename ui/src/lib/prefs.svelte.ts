// 画面の設定(言語・種類タブ・並べ替え・1 文字キーの近道を使うか)を acm.exe に保存し(~/.acm/prefs.json)、
// 次の起動でも使う。
// - 送るのは、最後に保存できた状態から変わったキーだけ(PATCH。サーバーはキーごとにマージする。
//   全部のキーを送ると、ほかのタブで変えたキーまで上書きしてしまう)。
// - 値が保存済みと同じなら送らない。起動しただけでは 1 件も送らない(prefs.json も作らせない)。
// - 変更は 300 ms まとめて送る。「終了」の前は送り切ってから止め(flushPrefs)、タブを閉じるとき
//   (pagehide)は残りをすぐに送る(PATCH は keepalive なので、閉じた後も届く)。
// - 再読み込み: 新しいページの GET / は、古いページの pagehide の PATCH より先に届くことがあり、
//   meta が変える前の値になる。そこで pagehide では、届いたか分からない差分(送っている最中のものと
//   残り)を sessionStorage にも書き(boot.ts の carry)、新しいページはそれを meta に重ねて最初から描き、
//   meta と違うキーだけをすぐに送り直す(同じ値を二度送っても害はない)。送り直している間は、それを
//   保存済みとみなして比べるので、見えている値を選び直したときに送り漏らさない。
// - 失敗は 401 を含めて黙って捨てる(期限切れの画面にはしない)。API が無い(古い acm.exe)と分かったら、以後は送らない。
// - 起動時の値は、acm.exe が index.html に入れた meta(boot.ts)から同期で取る。meta が無い
//   (Vite の開発サーバー)ときだけ、GET /api/prefs を 1 回だけ呼ぶ(loaded)。
// 保存しないもの: view(探索を開いたまま起動すると、起動しただけで通信する)、検索語と絞り込み
// (検出されなくなったハーネスで絞ったまま起動すると、行が理由も示されずに消える)。
import { fetchPrefs, patchPrefs } from './api';
import { boot, dropCarry, MARKET_SORTS, saveCarry } from './boot';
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
/** 1 文字キーの近道の既定(保存していなければ使う) */
const SHORTCUTS_DEFAULT = true;

/** 最後に保存できた状態(サーバーが返した全体) */
let saved: Prefs = boot.prefs;
/** 前のページから持ち越した変更のうち、meta(保存済み)と違うもの。読み込んだらすぐに送り直す */
const carried = changedFrom(saved, boot.carry);
/** 送っている最中の差分(返事が来るまでは、保存済みとみなして比べる) */
let sending: Prefs | null = null;
/** まだ送っていない差分 */
let pending: Prefs = {};
let timer: ReturnType<typeof setTimeout> | undefined;
let inflight: Promise<void> | null = null;
/** API が無い(404・405)と分かった */
let unavailable = false;
/** この画面で利用者が言語を選んだ(後から読んだ設定で上書きしない。持ち越した言語も利用者が選んだもの) */
let langChosen = carried.lang !== undefined;
/** この画面で利用者が近道のスイッチを押した(同じく、後から読んだ設定で上書きしない) */
let shortcutsChosen = carried.shortcuts !== undefined;

function merge(a: Prefs, b: Prefs): Prefs {
  const out: Prefs = { ...a, ...b };
  if (a.marketSort || b.marketSort) out.marketSort = { ...a.marketSort, ...b.marketSort };
  return out;
}

const isEmpty = (p: Prefs) => Object.keys(p).length === 0;

/** p のうち、was(保存済み。無いキーは既定)と値が違うキーだけ。探索の並べ替えは種類ごとに比べる */
function changedFrom(was: Prefs, p: Prefs): Prefs {
  const out: Prefs = {};
  if (p.lang && p.lang !== was.lang) out.lang = p.lang;
  if (p.kind && p.kind !== (was.kind ?? DEFAULTS.kind)) out.kind = p.kind;
  if (p.sort && p.sort !== (was.sort ?? DEFAULTS.sort)) out.sort = p.sort;
  if (p.marketKind && p.marketKind !== (was.marketKind ?? DEFAULTS.marketKind)) out.marketKind = p.marketKind;
  const ms: Record<string, string> = {};
  for (const [k, v] of Object.entries(p.marketSort ?? {})) {
    if (v && v !== (was.marketSort?.[k as MarketKind] ?? MARKET_SORT_DEFAULT)) ms[k] = v;
  }
  if (Object.keys(ms).length) out.marketSort = ms as MarketSorts;
  if (p.shortcuts !== undefined && p.shortcuts !== (was.shortcuts ?? SHORTCUTS_DEFAULT)) out.shortcuts = p.shortcuts;
  return out;
}

/** 比べる相手: 保存できた状態に、送っている最中の差分を重ねたもの */
const base = (): Prefs => (sending ? merge(saved, sending) : saved);

/** value が比べる相手(was)と同じなら差分から外し、違えば差分に入れる */
function put<K extends 'lang' | 'shortcuts' | ListKey>(key: K, value: NonNullable<Prefs[K]>, was: Prefs[K]) {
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
  // 持ち越した変更を送り直している最中なら、届いてから読む(読んだ値が送る前の値にならないように)
  while (inflight) await inflight;
  const r = await fetchPrefs();
  if (!r.ok) {
    if (r.missing) unavailable = true;
    return null;
  }
  if (!r.prefs) return null;
  saved = r.prefs;
  if (saved.lang && !langChosen && saved.lang !== i18n.lang) applyLang(saved.lang);
  if (!shortcutsChosen) keyboard.shortcuts = saved.shortcuts ?? SHORTCUTS_DEFAULT;
  return saved;
}

// 前のページから持ち越した変更を、待たずに送り直す。送っている間は保存済みとみなす(base)ので、
// 最初の描画(current)もこの値になり、見えている値を選び直しても差分にならない
if (!isEmpty(carried)) {
  sending = carried;
  inflight = send(carried);
}

/**
 * 1 文字キーの近道(/・数字・R)を使うか。App の近道・タブの aria-keyshortcuts・検索欄の / の印が読む。
 * 止める手段があることで WCAG 2.1.4 に応える(「見方」のキー操作の段のスイッチ)
 */
export const keyboard = $state({ shortcuts: merge(base(), pending).shortcuts ?? SHORTCUTS_DEFAULT });

/** 「見方」のスイッチ: 1 文字キーの近道を使うかを替え、acm.exe にも保存する */
export function setShortcuts(on: boolean) {
  shortcutsChosen = true;
  keyboard.shortcuts = on;
  put('shortcuts', on, base().shortcuts ?? SHORTCUTS_DEFAULT);
}

/**
 * 開発サーバーで後から読んだ設定(読めなければ null)。meta で受け取ったときは読みに行かず、すぐに null。
 * App.svelte は、利用者がまだ変えていない値だけをこれで置き換える
 */
export const loaded: Promise<Prefs | null> = boot.fromServer ? Promise.resolve(null) : loadOnce();

if (typeof window !== 'undefined') {
  // タブを閉じる・移る・読み込み直す: 待たずに残りを送る(keepalive の PATCH。sendBeacon は POST しか送れない)
  window.addEventListener('pagehide', () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    if (unavailable) return;
    // 再読み込みでは、次のページの GET / がこの PATCH(と送っている最中の PATCH)より先に届き、
    // meta が古い値になることがある。届いたか分からない差分を次のページへ渡す
    const unsure = sending ? merge(sending, pending) : pending;
    if (!isEmpty(unsure)) saveCarry(unsure);
    if (isEmpty(pending)) return;
    const diff = pending;
    pending = {};
    // このページが bfcache で残るときのために、送った値を保存済みとみなす
    saved = merge(saved, diff);
    void patchPrefs(diff);
  });
  // bfcache から戻った: 同じページが続くので、次のページへ渡した変更は取り下げる
  window.addEventListener('pageshow', (e) => {
    if (e.persisted) dropCarry();
  });
}
