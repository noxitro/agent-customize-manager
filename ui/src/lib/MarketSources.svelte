<script lang="ts">
  import Icon from './Icon.svelte';
  import { fmtCount, fmtDateLong, fmtDateTime, t } from './i18n.svelte';
  import { MARKET_SOURCE } from './market.svelte';
  import { tx } from './text';
  import { HARNESS_NAME, MARKET_HARNESSES, type MarketHarness, type MarketSource } from './types';

  let {
    sources,
    refreshing,
    refreshFailed,
    onrefresh,
    onmanage,
  }: {
    sources: MarketSource[];
    refreshing: boolean;
    refreshFailed: boolean;
    onrefresh: () => void;
    /** marketplace の管理を開く(ハーネスの行の「管理」からは、その群を指す) */
    onmanage: (harness?: MarketHarness) => void;
  } = $props();

  const problem = (s: MarketSource) => s.state === 'error' || s.state === 'partial' || s.state === 'stale';
  /** marketplace を持つ掲載元(plugin の 3 つ)のハーネス */
  const harnessOf = (s: MarketSource) => MARKET_HARNESSES.find((h) => MARKET_SOURCE[h] === s.id);
  const manageable = $derived(sources.some((s) => harnessOf(s)));
</script>

<!-- 掲載元の行の「管理」。幅が広いときは右の列、狭いときは名前の欄に置く(片方は display: none で読み上げにも出ない) -->
{#snippet manage(harness: MarketHarness, place: 'col' | 'name')}
  <button
    type="button"
    class="manage {place}"
    aria-label={t('mkt.manageAria', { harness: HARNESS_NAME[harness] })}
    onclick={() => onmanage(harness)}>{t('mkt.manageOne')}</button
  >
{/snippet}

<section class="sources" aria-labelledby="msrc-title">
  <div class="head">
    <h2 id="msrc-title">{t('msrc.title')}</h2>
    <p class="note">{t('msrc.refreshNote')}</p>
    {#if manageable}
      <button type="button" class="refresh" id="mkt-manage" onclick={() => onmanage()}>
        <Icon name="manage" size={14} />{t('mkt.manage')}
      </button>
    {/if}
    <button
      type="button"
      class="refresh"
      onclick={() => !refreshing && onrefresh()}
      aria-disabled={refreshing}
      aria-busy={refreshing}
    >
      <Icon name="refresh" size={14} />{refreshing ? t('msrc.refreshing') : t('msrc.refresh')}
    </button>
  </div>
  {#if refreshFailed}
    <p class="warn-line" role="alert"><Icon name="alert" size={14} />{t('msrc.refreshFailed')}</p>
  {/if}

  <table>
    <thead>
      <tr>
        <th scope="col">{t('msrc.title')}</th>
        <th scope="col" class="r">{t('msrc.count')}</th>
        <th scope="col">{t('msrc.state')}</th>
        <th scope="col" class="r">{t('msrc.fetched')}</th>
        {#if manageable}<th scope="col" class="r op"><span class="vh">{t('msrc.ops')}</span></th>{/if}
      </tr>
    </thead>
    <tbody>
      {#each sources as s (s.id)}
        {@const harness = harnessOf(s)}
        <tr class:problem={problem(s)}>
          <th scope="row">
            <span class="sname">{t(`msrc.${s.id}`)}</span>
            {#if s.catalogs?.length}<span class="cats" translate="no">{s.catalogs.join(t('sep.list'))}</span>{/if}
            {#if harness}{@render manage(harness, 'name')}{/if}
          </th>
          <td class="r num">{fmtCount(s.count)}</td>
          <td>
            <span
              class="st"
              class:err={s.state === 'error'}
              class:partial={s.state === 'partial'}
              class:stale={s.state === 'stale'}
              class:none={s.state === 'none'}
              >{#if s.state === 'error' || s.state === 'partial'}<Icon name="alert" size={12} />{/if}{t(`mstate.${s.state}`)}</span
            >
          </td>
          <td class="r num when">
            {#if s.origin}<span class="origin">{t(`morigin.${s.origin}`)}</span>{/if}
            {#if s.fetchedAt}<span title={fmtDateLong(s.fetchedAt)}>{t('msrc.asOf', { date: fmtDateTime(s.fetchedAt) })}</span>{/if}
          </td>
          {#if manageable}
            <td class="r op">
              {#if harness}{@render manage(harness, 'col')}{/if}
            </td>
          {/if}
        </tr>
        {#if s.messages?.length || s.limited}
          <tr class="msgs" class:problem={problem(s)}>
            <td colspan={manageable ? 5 : 4}>
              <ul>
                {#if s.limited}
                  <!-- 失敗ではないので錆色にはしない。検索の範囲を誤解しないよう、墨の太字で出す -->
                  <li class="lim">
                    <Icon name="info" size={13} /><span
                      ><b>{t('msrc.limitedHead', { pages: s.limited.pages, shown: fmtCount(s.limited.shown) })}</b>
                      {t('msrc.limitedBody')}</span
                    >
                  </li>
                {/if}
                {#each s.messages ?? [] as m, i (i)}
                  <li class:bad={problem(s)}>{#if problem(s)}<Icon name="alert" size={13} />{/if}<span>{tx(m)}</span></li>
                {/each}
              </ul>
            </td>
          </tr>
        {/if}
      {/each}
    </tbody>
  </table>
</section>

<style>
  .sources {
    padding-top: 12px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 14px;
    flex-wrap: wrap;
    padding-bottom: 6px;
  }
  h2 {
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .note {
    color: var(--ink-2);
    font-size: var(--fs-1);
    flex: 1;
    min-width: 16ch;
  }
  .refresh {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 3px 12px;
    font-weight: 600;
    align-self: center;
    white-space: nowrap;
    border-radius: 6px;
  }
  .refresh:hover:not([aria-disabled='true']) {
    background: var(--hover);
  }
  .refresh[aria-disabled='true'] {
    cursor: progress;
    color: var(--ink-2);
  }
  .warn-line {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--warn);
    background: var(--warn-bg);
    border: 1px solid currentColor;
    padding: 4px 10px;
    margin-bottom: 6px;
    font-weight: 600;
    border-radius: 6px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-1);
    border-top: 1px solid var(--line);
  }
  th,
  td {
    text-align: left;
    padding: 4px 8px 4px 0;
    border-bottom: 1px solid var(--hair);
    vertical-align: baseline;
  }
  thead th {
    white-space: nowrap;
    font-weight: 600;
    color: var(--ink-2);
    padding-top: 3px;
    padding-bottom: 3px;
    border-bottom: 1px solid var(--line);
  }
  tbody th {
    font-weight: 400;
  }
  .r {
    text-align: right;
  }
  .sname {
    font-weight: 600;
    margin-right: 8px;
  }
  .cats {
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 600;
    white-space: nowrap;
  }
  .st.err {
    color: var(--warn);
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.partial {
    color: var(--warn);
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.err :global(svg),
  .st.partial :global(svg) {
    display: inline;
    vertical-align: -1px;
    margin-right: 3px;
  }
  .st.stale {
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.none {
    font-weight: 400;
    color: var(--ink-2);
  }
  .when {
    white-space: nowrap;
    color: var(--ink-2);
  }
  .op {
    width: 1%;
    padding-right: 0;
    white-space: nowrap;
  }
  .manage {
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 0 8px;
    font-size: var(--fs-1);
    font-weight: 600;
    border-radius: 6px;
  }
  .manage:hover {
    background: var(--hover);
  }
  .manage.name {
    display: none;
  }
  .origin {
    margin-right: 8px;
  }
  tr.msgs td {
    padding-top: 0;
  }
  tr:has(+ tr.msgs) > * {
    border-bottom: 0;
  }
  .msgs li {
    display: flex;
    gap: 5px;
    align-items: flex-start;
    color: var(--ink-2);
    max-width: 90ch;
  }
  .msgs li.bad {
    color: var(--warn);
  }
  .msgs li.lim {
    color: var(--ink);
  }
  .lim b {
    font-weight: 600;
  }
  .msgs :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  @media (max-width: 759px) {
    /* 見出しの行にボタンを 2 つ並べ、説明は下の段に回す(一覧の高さを削らない) */
    .head {
      gap: 6px 8px;
    }
    .note {
      order: 1;
      flex-basis: 100%;
    }
    /* 右の列を足すと日時の欄が縦に伸びるので、「管理」は名前の欄に置く */
    .op {
      display: none;
    }
    .manage.name {
      display: inline-block;
      margin-left: 6px;
    }
    .when .origin {
      display: block;
      margin: 0;
    }
    .when {
      white-space: normal;
    }
  }
</style>
