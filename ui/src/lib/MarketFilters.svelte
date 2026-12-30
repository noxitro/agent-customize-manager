<script lang="ts">
  import Icon from './Icon.svelte';
  import { fmtCount, t } from './i18n.svelte';
  import type { InstalledFilter, MarketSort } from './market.svelte';
  import type { MarketKind } from './types';

  let {
    origin = $bindable(),
    installed = $bindable(),
    sort = $bindable(),
    origins,
    kind,
    counts,
    shown,
    total,
    narrow,
    limited,
    marketName,
    onclearmarket,
  }: {
    /** 選んだ掲載元(掲載元が 1 つの種類では、掲載先) */
    origin: string;
    installed: InstalledFilter;
    sort: MarketSort;
    origins: { id: string; label: string; count: number }[];
    kind: MarketKind;
    counts: { all: number; yes: number; no: number };
    shown: number;
    total: number;
    narrow: boolean;
    /** 掲載元が先頭のページで打ち切ったとき(MCP Registry)。件数の後ろに範囲を添える */
    limited?: { pages: number };
    /** marketplace の管理の「掲載を見る」で絞っているときの名前 */
    marketName?: string;
    onclearmarket?: () => void;
  } = $props();

  let open = $state(false);
  const installedOptions: InstalledFilter[] = ['all', 'yes', 'no'];
  const instLabel = (v: InstalledFilter) => (v === 'all' ? t('filter.all') : v === 'yes' ? t('mfilter.yes') : t('mfilter.no'));
  const active = $derived((origin !== 'all' ? 1 : 0) + (installed !== 'all' ? 1 : 0));
  /** 件数の後ろの範囲(英語は前に空白が付く)。点線の下線は空白の後ろからだけ引く */
  const tail = $derived.by(() => {
    const s = limited ? t('mlist.limitedTail', { pages: limited.pages }) : '';
    const body = s.trimStart();
    return { lead: s.slice(0, s.length - body.length), body };
  });
</script>

<div class="filters">
  {#if narrow}
    <button type="button" class="toggle" aria-expanded={open} aria-controls="mfilter-groups" onclick={() => (open = !open)}>
      <Icon name="filter" size={14} />{t('filter.toggle')}{#if active}<span class="badge num">{active}</span>{/if}
      <Icon name="chevron" size={14} />
    </button>
  {/if}

  <div class="groups" id="mfilter-groups" hidden={narrow && !open}>
    {#if origins.length > 1}
      <fieldset>
        <legend>{t('mfilter.source')}</legend>
        <label class="chip">
          <input type="radio" name="morigin" value="all" bind:group={origin} />
          <span>{t('filter.all')}</span>
        </label>
        {#each origins as o (o.id)}
          <label class="chip">
            <input type="radio" name="morigin" value={o.id} bind:group={origin} />
            <span translate="no">{o.label}<b class="num">{fmtCount(o.count)}</b></span>
          </label>
        {/each}
      </fieldset>
    {/if}

    <fieldset>
      <legend>{t('mfilter.installed')}</legend>
      {#each installedOptions as v (v)}
        <label class="chip">
          <input type="radio" name="minstalled" value={v} bind:group={installed} />
          <span>{instLabel(v)}<b class="num">{fmtCount(counts[v])}</b></span>
        </label>
      {/each}
    </fieldset>

    <label class="sort">
      <span>{t('sort.label')}</span>
      <span class="select">
        <select bind:value={sort}>
          <option value="name">{t('msort.name')}</option>
          {#if kind !== 'skill'}<option value="updated">{t('msort.updated')}</option>{/if}
          {#if kind === 'plugin'}<option value="installs">{t('msort.installs')}</option>{/if}
        </select>
        <Icon name="chevron" size={14} />
      </span>
    </label>
  </div>

  {#if marketName}
    <!-- 狭い幅で絞り込みを畳んでいても、外せるように外に置く -->
    <button
      type="button"
      class="applied"
      aria-label={t('mfilter.clearMarketplace', { name: marketName })}
      onclick={() => onclearmarket?.()}
    >
      <span>{t('mfilter.marketplace')}: <b translate="no">{marketName}</b></span><Icon name="close" size={12} />
    </button>
  {/if}

  <p class="sum num" aria-live="polite">
    {shown === total ? t('list.count', { shown: fmtCount(shown) }) : t('list.countOf', { total: fmtCount(total), shown: fmtCount(shown) })}{#if limited}{tail.lead}<span
        class="lim">{tail.body}</span
      >{/if}
  </p>
</div>

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 24px;
    padding: 8px 0 6px;
  }
  .groups:not([hidden]) {
    display: contents;
  }
  .groups[hidden] {
    display: none;
  }
  fieldset {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    border: 0;
    margin: 0;
    padding: 0;
  }
  legend {
    float: left;
    font-weight: 600;
    font-size: var(--fs-1);
    margin-right: 6px;
    padding: 0;
  }
  .chip {
    position: relative;
  }
  .chip input {
    position: absolute;
    opacity: 0;
    inset: 0;
    margin: 0;
    cursor: pointer;
  }
  .chip span {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
    padding: 2px 9px;
    border: 1px solid var(--line);
    font-size: var(--fs-1);
    font-weight: 600;
    white-space: nowrap;
    border-radius: 999px;
  }
  .chip b {
    font-weight: 400;
  }
  .chip:hover span {
    background: var(--hover);
  }
  .chip input:checked + span {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent-text);
  }
  .chip input:focus-visible + span {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .sort {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .select {
    position: relative;
    display: inline-flex;
    align-items: center;
  }
  .select select {
    appearance: none;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 4px 26px 4px 9px;
    font-size: var(--fs-1);
    font-weight: 600;
    cursor: pointer;
    border-radius: 6px;
  }
  .select select:hover {
    background: var(--hover);
  }
  .select :global(svg) {
    position: absolute;
    right: 6px;
    pointer-events: none;
  }
  .applied {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    border: 1px solid var(--accent);
    background: var(--accent-soft);
    color: var(--accent-text);
    padding: 2px 9px;
    font-size: var(--fs-1);
    font-weight: 600;
    text-align: left;
    overflow-wrap: anywhere;
    border-radius: 6px;
  }
  .applied span {
    min-width: 0;
  }
  .applied b {
    font-weight: 600;
  }
  .sum {
    margin-left: auto;
    color: var(--ink-2);
    font-size: var(--fs-1);
    white-space: nowrap;
  }
  /* 取得した範囲が全部ではないこと(不完全)を、点線の下線で示す */
  .lim {
    margin-left: 6px;
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .toggle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 4px 10px;
    font-weight: 600;
    border-radius: 6px;
  }
  .toggle[aria-expanded='true'] :global(svg:last-child) {
    transform: rotate(180deg);
  }
  .badge {
    background: var(--accent);
    color: var(--accent-ink);
    border-radius: 999px;
    padding: 0 6px;
    font-size: var(--fs-1);
  }
  @media (max-width: 1023px) {
    .groups:not([hidden]) {
      display: flex;
    }
    .groups {
      flex-basis: 100%;
      flex-direction: column;
      align-items: flex-start;
      gap: 10px;
      order: 3;
    }
    legend {
      width: 100%;
      margin-bottom: 4px;
    }
    .sum {
      white-space: normal;
    }
  }
</style>
