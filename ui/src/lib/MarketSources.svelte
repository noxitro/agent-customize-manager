<script lang="ts">
  import Icon from './Icon.svelte';
  import { fmtCount, fmtDateLong, fmtDateTime, t } from './i18n.svelte';
  import { tx } from './text';
  import type { MarketSource } from './types';

  let {
    sources,
    refreshing,
    refreshFailed,
    onrefresh,
  }: {
    sources: MarketSource[];
    refreshing: boolean;
    refreshFailed: boolean;
    onrefresh: () => void;
  } = $props();

  const problem = (s: MarketSource) => s.state === 'error' || s.state === 'partial' || s.state === 'stale';
</script>

<section class="sources" aria-labelledby="msrc-title">
  <div class="head">
    <h2 id="msrc-title">{t('msrc.title')}</h2>
    <p class="note">{t('msrc.refreshNote')}</p>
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
      </tr>
    </thead>
    <tbody>
      {#each sources as s (s.id)}
        <tr class:problem={problem(s)}>
          <th scope="row">
            <span class="sname">{t(`msrc.${s.id}`)}</span>
            {#if s.catalogs?.length}<span class="cats" translate="no">{s.catalogs.join(t('sep.list'))}</span>{/if}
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
        </tr>
        {#if s.messages?.length || s.limited}
          <tr class="msgs" class:problem={problem(s)}>
            <td colspan="4">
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
    font-weight: 800;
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
    border: 1.5px solid var(--rule);
    background: var(--label);
    padding: 3px 12px;
    font-weight: 700;
    align-self: center;
    white-space: nowrap;
  }
  .refresh:hover:not([aria-disabled='true']) {
    background: var(--ink);
    color: var(--label);
  }
  .refresh[aria-disabled='true'] {
    cursor: progress;
    border-style: dashed;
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
    font-weight: 700;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-1);
    border-top: var(--mid) solid var(--rule);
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
    font-weight: 800;
    color: var(--ink-2);
    padding-top: 3px;
    padding-bottom: 3px;
    border-bottom: 1px solid var(--rule);
  }
  tbody th {
    font-weight: 400;
  }
  .r {
    text-align: right;
  }
  .sname {
    font-weight: 800;
    margin-right: 8px;
  }
  .cats {
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 800;
    white-space: nowrap;
  }
  .st.err {
    color: var(--warn);
    border-bottom: 2px dashed currentColor;
  }
  .st.partial {
    color: var(--warn);
    border-bottom: 2px dotted currentColor;
  }
  .st.err :global(svg),
  .st.partial :global(svg) {
    display: inline;
    vertical-align: -1px;
    margin-right: 3px;
  }
  .st.stale {
    border-bottom: 2px dotted currentColor;
  }
  .st.none {
    font-weight: 400;
    color: var(--ink-2);
  }
  .when {
    white-space: nowrap;
    color: var(--ink-2);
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
    font-weight: 800;
  }
  .msgs :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  @media (max-width: 759px) {
    .when .origin {
      display: block;
      margin: 0;
    }
    .when {
      white-space: normal;
    }
  }
</style>
