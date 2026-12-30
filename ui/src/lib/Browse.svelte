<script lang="ts">
  import { onMount, tick } from 'svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import type { AddPlanned } from './MarketplaceAddForm.svelte';
  import MarketplacesPanel, { emptyForms, type PanelFocus } from './MarketplacesPanel.svelte';
  import MarketDetail from './MarketDetail.svelte';
  import MarketFilters from './MarketFilters.svelte';
  import MarketSources from './MarketSources.svelte';
  import MarketTable from './MarketTable.svelte';
  import { createMarketPlan } from './api';
  import { t } from './i18n.svelte';
  import {
    MARKET_SOURCE,
    filteredMarketplace,
    inMarketplace,
    loadMarket,
    market,
    marketFilter,
    matchesMarket,
    refresh,
    reloadMarket,
    sortMarket,
    sourcesOf,
    type InstalledFilter,
    type MarketSort,
  } from './market.svelte';
  import { marketSortFor, setMarketSort } from './prefs.svelte';
  import {
    HARNESS_NAME,
    MARKET_KINDS,
    type ApplyResult,
    type MarketHarness,
    type MarketItem,
    type MarketKind,
    type MarketPlanRequest,
    type Marketplace,
    type Plan,
  } from './types';

  let {
    kind,
    query,
    narrow,
    overlayOpen = $bindable(false),
    onclearquery,
    counts: kindCounts,
    onkind,
    onapplied,
    onbackups,
  }: {
    kind: MarketKind;
    query: string;
    narrow: boolean;
    /** 重ねた画面(詳細・marketplace の管理と確認)が開いている。開いた側は帯を操作できなくする */
    overlayOpen: boolean;
    onclearquery: () => void;
    /** 検索語に合う掲載の数(種類ごと)。「ほかの種類に一致」に使う */
    counts: Record<MarketKind, number>;
    onkind: (k: MarketKind) => void;
    /** marketplace を追加・削除した(自分のものの一覧を読み直す) */
    onapplied?: () => void;
    /** 「バックアップを開く」(省くと確認の画面にボタンを出さない) */
    onbackups?: () => void;
  } = $props();

  let origin = $state('all');
  let installed = $state<InstalledFilter>('all');
  let sort = $state<MarketSort>('name');
  let selectedId = $state<string | null>(null);
  let table: MarketTable | undefined = $state();
  /** 幅が狭いときの、重ねた詳細 */
  let detailOpen = $state(false);

  // ---- marketplace の管理(段 M)。Modal は 1 つずつ: パネルと確認の画面は入れ替える ----
  interface MarketConfirm {
    req: MarketPlanRequest;
    heading: string;
    make: () => Promise<Plan>;
    /** 計画を作ったときの、そのハーネスの行の名前(小文字)。もともとあった行は「追加を取り消す」の対象にしない */
    had: Set<string>;
    /** 適用せずに戻ったときの焦点 */
    back: PanelFocus;
    result?: ApplyResult;
  }
  let panelOpen = $state(false);
  let panelForms = $state(emptyForms());
  let panelFocus = $state.raw<PanelFocus>({ to: 'heading' });
  let panelSay = $state('');
  let reloadFailed = $state(false);
  let mconfirm = $state.raw<MarketConfirm | null>(null);
  const mktOpen = $derived(panelOpen || mconfirm !== null);
  /** パネルを開いた元(閉じたら焦点を戻す) */
  let panelOpener: HTMLElement | null = null;
  /** 適用の直後に始めた読み直し */
  let reloading: Promise<void> | null = null;
  let closing = false;

  $effect(() => {
    overlayOpen = detailOpen || mktOpen;
  });

  async function reread() {
    reloadFailed = !(await reloadMarket());
  }

  function openPanel(focus: PanelFocus) {
    // 開くと一覧が inert になり焦点が外れるので、その前に覚える
    panelOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    panelForms = emptyForms();
    panelFocus = focus;
    panelSay = '';
    reloadFailed = false;
    panelOpen = true;
  }

  const focusManage = () => document.getElementById('mkt-manage')?.focus();

  async function closePanel() {
    panelOpen = false;
    await tick();
    if (panelOpener?.isConnected) panelOpener.focus();
    else focusManage();
  }

  const namesOf = (harness: MarketHarness) =>
    new Set(
      (market.data.sources.find((s) => s.id === MARKET_SOURCE[harness])?.markets ?? []).map((m) => m.name.toLowerCase()),
    );

  /** 確認の画面の計画。最初は追加のフォームが作ったもの(か失敗)を使い、「確かめ直す」では作り直す */
  function maker(req: MarketPlanRequest, first?: AddPlanned): () => Promise<Plan> {
    let held = first;
    return () => {
      const f = held;
      held = undefined;
      if (!f) return createMarketPlan(req);
      return f.ok ? Promise.resolve(f.plan) : Promise.reject(f.error);
    };
  }

  function openConfirm(req: MarketPlanRequest, heading: string, back: PanelFocus, first?: AddPlanned) {
    panelOpen = false;
    mconfirm = { req, heading, back, make: maker(req, first), had: namesOf(req.harness) };
  }

  function planned(req: MarketPlanRequest, result: AddPlanned) {
    if (req.action !== 'add') return;
    const harness = HARNESS_NAME[req.harness];
    const view = result.ok ? result.plan.market : undefined;
    // 見出しに出すのは、サーバーが伏せた形の取得元だけ(打った入力は出さない。クエリのトークンや実際のホームが
    // 残るため)。計画を作れなかったときは、取得元を書かない
    const source = view?.source?.shown;
    const heading = view?.name
      ? t('cf.mkt.titleAdd', { harness, name: view.name })
      : source
        ? t('cf.mkt.titleAddSource', { harness, source })
        : t('cf.mkt.titleAddOnly', { harness });
    openConfirm(req, heading, { to: 'review', harness: req.harness }, result);
  }

  function remove(m: Marketplace) {
    const harness = m.harness as MarketHarness;
    openConfirm(
      { harness, action: 'remove', marketplaceId: m.id },
      t('cf.mkt.titleRemove', { harness: HARNESS_NAME[harness], name: m.name }),
      { to: 'remove', harness, id: m.id },
    );
  }

  /** Copilot への問い合わせも、確認の画面(コマンド・接続先・片付けることがある写し)を経て実行する */
  const ask = () => openConfirm({ harness: 'copilot', action: 'list' }, t('cf.mkt.titleList'), { to: 'ask' });

  function applied(c: MarketConfirm, r: ApplyResult) {
    c.result = r;
    // 追加できたら、フォームを閉じて入力を消す(続けて「追加を取り消す」へ進んでも残さない)
    if (c.req.action === 'add') panelForms[c.req.harness] = { open: false, source: '', gitRef: '' };
    reloading = reread();
    onapplied?.();
  }

  /** 適用の後の知らせと、焦点の置き場所 */
  function after(c: MarketConfirm, r: ApplyResult): { focus: PanelFocus; say: string } {
    const harness = c.req.harness;
    const out = r.outcome;
    const name = out?.name;
    const row: PanelFocus = { to: 'row', harness, id: out?.marketplaceId, name };
    if (c.req.action === 'list') return { focus: { to: 'ask' }, say: t('mkt.said.listed') };
    if (out?.kind === 'alreadyAdded') return { focus: row, say: name ? t('mkt.said.already', { name }) : '' };
    if (c.req.action === 'add') return { focus: row, say: name ? t('mkt.said.added', { name }) : t('mkt.said.addedNoName') };
    return { focus: { to: 'group', harness }, say: name ? t('mkt.said.removed', { name }) : '' };
  }

  /** 確認の画面を閉じて(「やめる」と、適用の後の「閉じる」)パネルへ戻る */
  async function closeConfirm() {
    const c = mconfirm;
    if (!c || closing) return;
    closing = true;
    const done = c.result;
    let next: { focus: PanelFocus; say: string };
    let placed: PanelFocus;
    try {
      // 適用した後は、読み直しが済んでから替える(焦点が行の間で跳ねないように)
      if (done) await reloading;
      if (mconfirm !== c) return;
      next = done ? after(c, done) : { focus: c.back, say: '' };
      panelFocus = { ...next.focus };
      placed = panelFocus;
      panelSay = '';
      mconfirm = null;
      panelOpen = true;
      await tick();
      panelSay = next.say;
    } finally {
      // 下の読み直しは待たない(待つ間に開いた次の確認の画面も閉じられるように)
      closing = false;
    }
    if (done) return;
    // 適用していなくても読み直す。読み直しで焦点の要素が消えたら、置き直す(その間に置き場所が替わっていなければ)
    await reread();
    await tick();
    if (panelOpen && panelFocus === placed && document.activeElement === document.body) panelFocus = { ...next.focus };
  }

  /** 結果の画面の「追加を取り消す」「もう一度追加する」: 逆の操作の確認へ */
  async function reverse(c: MarketConfirm, req: MarketPlanRequest, kind: 'undoAdd' | 'readd') {
    await reloading;
    if (mconfirm !== c) return;
    const name = c.result?.outcome?.name ?? '';
    const heading = t(kind === 'undoAdd' ? 'cf.mkt.titleRemove' : 'cf.mkt.titleAdd', {
      harness: HARNESS_NAME[req.harness],
      name,
    });
    mconfirm = { req, heading, back: { to: 'group', harness: req.harness }, make: maker(req), had: namesOf(req.harness) };
  }

  /** パネルと確認の画面をどちらも閉じる */
  function dropMarket() {
    panelOpen = false;
    mconfirm = null;
  }

  async function toBackups() {
    dropMarket();
    await tick();
    focusManage();
    onbackups?.();
  }

  function expired() {
    dropMarket();
    overlayOpen = false;
    market.load = 'auth';
  }

  /** 「掲載を見る」: パネルを閉じ、一覧をその marketplace に絞る */
  async function show(m: Marketplace) {
    panelOpen = false;
    origin = marketFilter(m);
    installed = 'all';
    onclearquery();
    selectedId = null;
    await tick();
    if (!focusFirst()) focusManage();
  }

  async function clearMarket() {
    origin = 'all';
    await tick();
    if (!focusFirst()) focusManage();
  }

  /** 絞っている marketplace の行(絞っていないか、消えていれば undefined) */
  const filterMarket = $derived(filteredMarketplace(origin));
  // 絞っていた marketplace が一覧から消えたら(削除した後など)、絞り込みを外す
  $effect(() => {
    if (origin.startsWith('m:') && market.load === 'ready' && !filterMarket) origin = 'all';
  });

  // 種類を変えたら、その種類に無い絞り込みと選択を戻し、並べ替えはその種類で保存したもの
  // (無いか、その種類に無い並べ替えなら名前順)にする
  let lastKind: MarketKind | '' = '';
  $effect.pre(() => {
    if (kind !== lastKind) {
      lastKind = kind;
      origin = 'all';
      selectedId = null;
      detailOpen = false;
      sort = marketSortFor(kind);
    }
  });
  // 選んだ並べ替えを、その種類の分として覚える(戻しただけなら保存済みと同じなので送らない)
  $effect(() => setMarketSort(kind, sort));

  const sources = $derived(sourcesOf(kind));
  /** 先頭のページで打ち切った掲載元(MCP Registry)。件数と該当なしに範囲の注意を出す */
  const limited = $derived(sources.find((s) => s.limited)?.limited);
  const kindItems = $derived(market.data.items.filter((i) => i.kind === kind));
  /** 掲載元が複数ならその単位、1 つならその中の掲載先(marketplace / リポジトリ)で絞る */
  const origins = $derived.by(() => {
    if (sources.length > 1)
      return sources
        .filter((s) => s.count > 0)
        .map((s) => ({ id: `s:${s.id}`, label: t(`msrc.${s.id}`), count: s.count }));
    const byCat = new Map<string, number>();
    for (const i of kindItems) byCat.set(i.catalog, (byCat.get(i.catalog) ?? 0) + 1);
    return [...byCat].map(([c, n]) => ({ id: `c:${c}`, label: c, count: n }));
  });
  const inOrigin = (i: MarketItem) => {
    if (origin === 'all') return true;
    if (origin.startsWith('m:')) return !!filterMarket && inMarketplace(i, filterMarket);
    return origin.startsWith('s:') ? `s:${i.source}` === origin : `c:${i.catalog}` === origin;
  };
  const base = $derived(kindItems.filter((i) => inOrigin(i) && matchesMarket(i, query.trim())));
  const counts = $derived({
    all: base.length,
    yes: base.filter((i) => i.installed === 'yes').length,
    no: base.filter((i) => i.installed !== 'yes').length,
  });
  const rows = $derived(
    sortMarket(
      base.filter((i) => installed === 'all' || (installed === 'yes' ? i.installed === 'yes' : i.installed !== 'yes')),
      sort,
    ),
  );
  const current = $derived(rows.find((i) => i.id === selectedId) ?? (narrow ? undefined : rows[0]));
  /** 掲載が 0 件の理由: 取得に失敗した / 登録が無い / 本当に無い */
  const emptyWhy = $derived(
    sources.some((s) => s.state === 'error') ? 'failed' : sources.every((s) => s.state === 'none') ? 'none' : 'empty',
  );
  const filtered = $derived(query.trim() !== '' || origin !== 'all' || installed !== 'all');
  const otherKinds = $derived(query.trim() === '' ? [] : MARKET_KINDS.filter((k) => k !== kind && kindCounts[k] > 0));
  const pending = $derived(market.load === 'loading' || market.load === 'idle');

  /** 検索欄で ↓ か Enter: 一覧の行へ */
  export function focusFirst(): boolean {
    const id = current?.id ?? rows[0]?.id;
    if (!id || !table) return false;
    table.focusRow(id);
    return true;
  }

  function clearFilters() {
    origin = 'all';
    installed = 'all';
    onclearquery();
  }

  function open(id: string) {
    selectedId = id;
    if (narrow) detailOpen = true;
  }

  async function closeOverlay() {
    detailOpen = false;
    await tick();
    if (selectedId) table?.focusRow(selectedId);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && detailOpen) {
      e.preventDefault();
      closeOverlay();
    }
  }

  // 幅が広がって重ねた詳細が消えたら、選んでいる行へ焦点を戻す
  $effect(() => {
    if (!narrow && detailOpen) {
      detailOpen = false;
      tick().then(() => selectedId && table?.focusRow(selectedId));
    }
  });

  onMount(() => {
    // 通信は探索を初めて開いたときだけ(起動時にはしない)
    if (market.load === 'idle') loadMarket();
  });
</script>

<svelte:window {onkeydown} />

<div
  class="work"
  class:solo={!narrow && !current && !pending}
  id="mwork"
  role="tabpanel"
  aria-labelledby="mtab-{kind}"
  inert={mktOpen}
>
  <section class="list" inert={detailOpen} aria-busy={market.load === 'loading' || market.refreshing}>
    {#if market.load === 'ready' || (market.load === 'loading' && market.data.sources.length)}
      <MarketSources
        {sources}
        refreshing={market.refreshing}
        refreshFailed={market.refreshFailed}
        onrefresh={refresh}
        onmanage={(harness) => openPanel(harness ? { to: 'group', harness } : { to: 'heading' })}
      />
    {/if}

    {#if market.load === 'ready' && kindItems.length > 0}
      <MarketFilters
        bind:origin
        bind:installed
        bind:sort
        {origins}
        {kind}
        {counts}
        shown={rows.length}
        total={kindItems.length}
        {narrow}
        {limited}
        marketName={filterMarket?.name}
        onclearmarket={clearMarket}
      />
    {/if}

    <div class="scroll">
      {#if market.load === 'loading' || market.load === 'idle'}
        <div class="skeleton" role="status">
          <span class="vh">{t('mlist.loading')}</span>
          {#each Array(12) as _, i (i)}<div class="sk-row"><i></i><i></i><i></i></div>{/each}
        </div>
      {:else if market.load === 'error'}
        <div class="state-msg" role="alert">
          <h2>{t('mlist.errorTitle')}</h2>
          <p>{t('mlist.error')}</p>
          <p>{t('list.errorHint')}</p>
          <button type="button" class="plain" onclick={loadMarket}>{t('list.retry')}</button>
        </div>
      {:else if kindItems.length === 0}
        <div class="state-msg">
          <h2>{emptyWhy === 'failed' ? t('mlist.emptyFailed') : emptyWhy === 'none' ? t('mlist.emptyNone') : t('mlist.empty')}</h2>
          <p>{emptyWhy === 'failed' ? t('mlist.emptyFailedHint') : t('mlist.emptyHint')}</p>
        </div>
      {:else if rows.length === 0}
        <div class="state-msg">
          <h2>{t('list.noMatch')}</h2>
          {#if query.trim() && limited}<p>{t('mlist.limitedNoMatch', { pages: limited.pages })}</p>{/if}
          {#if otherKinds.length}
            <p>{t('list.noMatchOther')}</p>
            <div class="jump">
              {#each otherKinds as k (k)}
                <button type="button" class="plain" onclick={() => onkind(k)}>
                  {t('list.kindHits', { kind: t(`mkind.${k}`), n: kindCounts[k] })}
                </button>
              {/each}
            </div>
          {/if}
          {#if filtered}<button type="button" class="plain" onclick={clearFilters}>{t('list.clearFilters')}</button>{/if}
        </div>
      {:else}
        <MarketTable
          bind:this={table}
          {rows}
          {kind}
          label={t(`mkind.${kind}`)}
          selectedId={current?.id ?? null}
          onselect={(id) => (selectedId = id)}
          onopen={open}
        />
      {/if}
    </div>

    {#if market.load === 'ready' && rows.length > 0}
      <p class="legend">
        <span class="legend-title">{t('mlist.legend')}</span>
        <span class="lg"><span class="mk yes">{t('minst.yes')}</span>{t('mlist.legendYes')}</span>
        <span class="lg"><span class="mk same">{t('minst.sameName')}</span>{t('mlist.legendSame')}</span>
        <span class="lg later">{t('mlist.installLater')}</span>
      </p>
    {/if}
  </section>

  {#if !narrow && (current || pending)}
    <aside class="detail" aria-label={t('mdetail.title')}>
      {#if current}
        <MarketDetail item={current} onauth={() => (market.load = 'auth')} />
      {/if}
    </aside>
  {:else if detailOpen && current}
    <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="mdetail-title">
      <MarketDetail item={current} overlay onclose={closeOverlay} onauth={() => (market.load = 'auth')} />
    </div>
  {/if}
</div>

{#if mconfirm}
  {@const c = mconfirm}
  <!-- 逆の操作の確認に替わったら、作り直す(前の確認の状態を持ち越さない) -->
  {#key c}
    <ConfirmDialog
      heading={c.heading}
      action="market"
      marketAction={c.req.action}
      make={c.make}
      onclose={closeConfirm}
      onapplied={(r) => applied(c, r)}
      onmarket={(req, k) => reverse(c, req, k)}
      canUndoAdd={(name) => !!name && !c.had.has(name.toLowerCase())}
      onbackups={onbackups ? toBackups : undefined}
      onauth={expired}
    />
  {/key}
{:else if panelOpen}
  <MarketplacesPanel
    sources={market.data.sources}
    items={market.data.items}
    forms={panelForms}
    focus={panelFocus}
    say={panelSay}
    {reloadFailed}
    onclose={closePanel}
    onplanned={planned}
    onremove={remove}
    onask={ask}
    onshow={show}
    onauth={expired}
  />
{/if}

<style>
  .work {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--detail-w);
    gap: 16px;
    padding: 12px 20px 16px;
  }
  .list {
    background: var(--surface);
    border: 1px solid var(--hair);
    border-radius: 10px;
    box-shadow: var(--shadow);
    padding: 0 14px 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    scroll-padding-top: 40px;
  }
  .list > .scroll:first-child {
    margin-top: 12px;
  }
  .detail {
    min-height: 0;
    overflow: auto;
  }
  .detail :global(.label) {
    min-height: 100%;
  }
  /* 詳細に出すものが無いとき(0 件・失敗・該当なし)は、一覧を全幅にする */
  .work.solo {
    grid-template-columns: minmax(0, 1fr);
  }
  .jump {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    max-width: none;
  }
  .jump .plain {
    margin-top: 2px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    padding-top: 6px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .legend-title {
    font-weight: 600;
    color: var(--ink);
  }
  .lg {
    display: inline-flex;
    align-items: baseline;
    gap: 6px;
  }
  .mk {
    font-weight: 600;
    color: var(--ink);
  }
  .mk.yes {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .mk.same {
    color: var(--ink-2);
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .later {
    margin-left: auto;
  }
  .sk-row {
    display: grid;
    grid-template-columns: 1fr 2fr 1fr;
    gap: 16px;
    padding: 11px 8px;
    border-bottom: 1px solid var(--hair);
  }
  .sk-row i {
    height: 10px;
    background: var(--hair-2);
    animation: pulse 1.2s ease-in-out infinite alternate;
  }
  @keyframes pulse {
    to {
      opacity: 0.45;
    }
  }
  .state-msg {
    padding: 28px 8px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
  }
  .state-msg > * {
    max-width: 60ch;
  }
  .state-msg h2 {
    font-size: var(--fs-4);
    font-weight: 600;
  }
  .state-msg p {
    color: var(--ink-2);
  }
  .plain {
    margin-top: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 5px 14px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover {
    background: var(--hover);
  }
  .sheet {
    position: fixed;
    inset: 0;
    z-index: 10;
    overflow: auto;
    overscroll-behavior: contain;
    background: var(--surface);
  }

  @media (max-width: 1499px) {
    .work {
      --detail-w: 400px;
    }
  }
  @media (max-width: 1279px) {
    .work {
      --detail-w: 360px;
    }
  }
  @media (max-width: 1023px) {
    .work {
      grid-template-columns: minmax(0, 1fr);
      padding: 0;
    }
    .list {
      border: 0;
      border-radius: 0;
      padding: 0 16px 8px;
    }
    .later {
      margin-left: 0;
    }
  }
</style>
