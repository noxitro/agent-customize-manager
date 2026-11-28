<script lang="ts">
  import { onMount, tick } from 'svelte';
  import MarketDetail from './MarketDetail.svelte';
  import MarketFilters from './MarketFilters.svelte';
  import MarketSources from './MarketSources.svelte';
  import MarketTable from './MarketTable.svelte';
  import { t } from './i18n.svelte';
  import {
    loadMarket,
    market,
    matchesMarket,
    refresh,
    sortMarket,
    sourcesOf,
    type InstalledFilter,
    type MarketSort,
  } from './market.svelte';
  import { marketSortFor, setMarketSort } from './prefs.svelte';
  import { MARKET_KINDS, type MarketItem, type MarketKind } from './types';

  let {
    kind,
    query,
    narrow,
    overlayOpen = $bindable(false),
    onclearquery,
    counts: kindCounts,
    onkind,
  }: {
    kind: MarketKind;
    query: string;
    narrow: boolean;
    overlayOpen: boolean;
    onclearquery: () => void;
    /** 検索語に合う掲載の数(種類ごと)。「ほかの種類に一致」に使う */
    counts: Record<MarketKind, number>;
    onkind: (k: MarketKind) => void;
  } = $props();

  let origin = $state('all');
  let installed = $state<InstalledFilter>('all');
  let sort = $state<MarketSort>('name');
  let selectedId = $state<string | null>(null);
  let table: MarketTable | undefined = $state();

  // 種類を変えたら、その種類に無い絞り込みと選択を戻し、並べ替えはその種類で保存したもの
  // (無いか、その種類に無い並べ替えなら名前順)にする
  let lastKind: MarketKind | '' = '';
  $effect.pre(() => {
    if (kind !== lastKind) {
      lastKind = kind;
      origin = 'all';
      selectedId = null;
      overlayOpen = false;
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
  const inOrigin = (i: MarketItem) =>
    origin === 'all' || (origin.startsWith('s:') ? `s:${i.source}` === origin : `c:${i.catalog}` === origin);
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
    if (narrow) overlayOpen = true;
  }

  async function closeOverlay() {
    overlayOpen = false;
    await tick();
    if (selectedId) table?.focusRow(selectedId);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && overlayOpen) {
      e.preventDefault();
      closeOverlay();
    }
  }

  // 幅が広がって重ねた詳細が消えたら、選んでいる行へ焦点を戻す
  $effect(() => {
    if (!narrow && overlayOpen) {
      overlayOpen = false;
      tick().then(() => selectedId && table?.focusRow(selectedId));
    }
  });

  onMount(() => {
    // 通信は探索を初めて開いたときだけ(起動時にはしない)
    if (market.load === 'idle') loadMarket();
  });
</script>

<svelte:window {onkeydown} />

<div class="work" class:solo={!narrow && !current && !pending} id="mwork" role="tabpanel" aria-labelledby="mtab-{kind}">
  <section class="list" inert={overlayOpen} aria-busy={market.load === 'loading' || market.refreshing}>
    {#if market.load === 'ready' || (market.load === 'loading' && market.data.sources.length)}
      <MarketSources {sources} refreshing={market.refreshing} refreshFailed={market.refreshFailed} onrefresh={refresh} />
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
  {:else if overlayOpen && current}
    <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="mdetail-title">
      <MarketDetail item={current} overlay onclose={closeOverlay} onauth={() => (market.load = 'auth')} />
    </div>
  {/if}
</div>

<style>
  .work {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--detail-w);
    gap: 16px;
    padding: 0 24px 16px;
  }
  .list {
    background: var(--label);
    padding: 0 20px 8px;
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
    padding-top: 12px;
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
    border-top: var(--mid) solid var(--rule);
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .legend-title {
    font-weight: 800;
    color: var(--ink);
  }
  .lg {
    display: inline-flex;
    align-items: baseline;
    gap: 6px;
  }
  .mk {
    font-weight: 800;
    color: var(--ink);
  }
  .mk.yes {
    border-bottom: 2px solid currentColor;
  }
  .mk.same {
    color: var(--ink-2);
    border-bottom: 2px dotted currentColor;
  }
  .later {
    margin-left: auto;
  }
  .skeleton {
    border-top: var(--bar) solid var(--rule);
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
    border-top: var(--bar) solid var(--rule);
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
    font-weight: 800;
  }
  .state-msg p {
    color: var(--ink-2);
  }
  .plain {
    margin-top: 8px;
    border: 1.5px solid var(--rule);
    background: var(--label);
    padding: 5px 14px;
    font-weight: 700;
  }
  .plain:hover {
    background: var(--ink);
    color: var(--label);
  }
  .sheet {
    position: fixed;
    inset: 0;
    z-index: 10;
    overflow: auto;
    overscroll-behavior: contain;
    background: var(--label);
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
      padding: 0 16px 8px;
    }
    .later {
      margin-left: 0;
    }
  }
</style>
