<script lang="ts">
  import Mark from './Mark.svelte';
  import { fmtDate, fmtDateLong, t } from './i18n.svelte';
  import { describe, hasUpdate, isDisabled, isUnknownState, sourceLabel } from './labels';
  import { HARNESS_LETTER, HARNESS_NAME, HARNESS_ORDER, type Asset, type Harness, type HarnessId } from './types';

  let {
    rows,
    harnesses,
    label,
    selectedId,
    onselect,
    onopen,
  }: {
    rows: Asset[];
    harnesses: Harness[];
    /** 一覧の名前(表示中の種類) */
    label: string;
    selectedId: string | null;
    /** 行を選ぶ(矢印キーでの移動を含む) */
    onselect: (id: string) => void;
    /** Enter・クリックで開く(狭い幅では詳細を重ねる) */
    onopen: (id: string) => void;
  } = $props();

  const rowEls: Record<string, HTMLElement> = {};
  const detected = (id: HarnessId) => harnesses.find((h) => h.id === id)?.detected ?? false;
  const tabStop = $derived(rows.some((r) => r.id === selectedId) ? selectedId : (rows[0]?.id ?? null));

  function readerVia(a: Asset, h: HarnessId) {
    const r = a.readers.find((x) => x.harness === h);
    if (r) return r.via;
    return detected(h) ? 'none' : 'missing';
  }

  function readersText(a: Asset) {
    const parts = a.readers.map((r) => `${HARNESS_NAME[r.harness]}: ${t(`via.${r.via}`)}`);
    return parts.length ? parts.join('、') : t('via.none');
  }

  function move(e: KeyboardEvent, i: number) {
    let next = -1;
    if (e.key === 'ArrowDown') next = Math.min(rows.length - 1, i + 1);
    else if (e.key === 'ArrowUp') next = Math.max(0, i - 1);
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = rows.length - 1;
    else if (e.key === 'PageDown') next = Math.min(rows.length - 1, i + 10);
    else if (e.key === 'PageUp') next = Math.max(0, i - 10);
    else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onopen(rows[i].id);
      return;
    }
    if (next < 0) return;
    e.preventDefault();
    const id = rows[next].id;
    onselect(id);
    rowEls[id]?.focus();
  }

  export function focusRow(id: string) {
    rowEls[id]?.focus();
  }
</script>

<div class="grid" role="grid" aria-label={label} aria-rowcount={rows.length + 1}>
  <div class="row head" role="row">
    <span role="columnheader" class="c-name">{t('col.name')}</span>
    <span role="columnheader" class="c-desc">{t('col.description')}</span>
    <span role="columnheader" class="c-src">{t('col.source')}</span>
    <span role="columnheader" class="c-read">
      <span class="vh">{t('col.readers')}</span>
      {#each HARNESS_ORDER as h (h)}
        <abbr title={detected(h) ? HARNESS_NAME[h] : t('harness.missing', { name: HARNESS_NAME[h] })} class:missing={!detected(h)}
          >{HARNESS_LETTER[h]}</abbr
        >
      {/each}
    </span>
    <span role="columnheader" class="c-scope">{t('col.scope')}</span>
    <span role="columnheader" class="c-date">{t('col.updated')}</span>
    <span role="columnheader" class="c-state">{t('col.state')}</span>
    <span role="columnheader" class="c-sw">{t('col.enabled')}</span>
  </div>
  {#each rows as a, i (a.id)}
    {@const off = isDisabled(a)}
    {@const unk = isUnknownState(a)}
    {@const upd = hasUpdate(a)}
    <div
      bind:this={rowEls[a.id]}
      class="row"
      class:sel={a.id === selectedId}
      class:off
      role="row"
      aria-selected={a.id === selectedId}
      aria-rowindex={i + 2}
      tabindex={a.id === tabStop ? 0 : -1}
      onclick={() => onopen(a.id)}
      onkeydown={(e) => move(e, i)}
      onfocus={() => a.id !== selectedId && onselect(a.id)}
    >
      <span role="gridcell" class="c-name" translate="no">{a.name}</span>
      <span role="gridcell" class="c-desc">{describe(a)}</span>
      <span role="gridcell" class="c-src">{sourceLabel(a.source)}</span>
      <span role="gridcell" class="c-read">
        <span class="vh">{readersText(a)}</span>
        {#each HARNESS_ORDER as h (h)}
          <Mark via={readerVia(a, h)} />
        {/each}
      </span>
      <span role="gridcell" class="c-scope">{t(`scope.${a.scope}`)}</span>
      <span role="gridcell" class="c-date num" title={fmtDateLong(a.updatedAt)}>{fmtDate(a.updatedAt)}</span>
      <span role="gridcell" class="c-state">
        {#if off}<span class="st dashed">{t('state.disabled')}</span>{/if}
        {#if unk}<span class="st dotted">{t('state.unknown')}</span>{/if}
        {#if upd}<span class="st flag">{t('state.update')}</span>{/if}
        {#if a.update === 'unknown' && !off}<span class="st quiet">{t('state.unknownSource')}</span>{/if}
        {#if !off && !unk && !upd && a.update !== 'unknown'}<span class="st quiet">{t('state.enabled')}</span>{/if}
      </span>
      <span class="c-meta num" aria-hidden="true">{t(`scope.${a.scope}`)} ・ {fmtDate(a.updatedAt)}</span>
      <span role="gridcell" class="c-sw">
        <span class="sw" class:on={a.enabled === true} class:unknown={unk} aria-hidden="true"></span>
        <span class="vh">{a.enabled === true ? t('state.enabled') : a.enabled === false ? t('state.disabled') : t('state.unknown')}、{t('detail.notYetShort')}</span>
      </span>
    </div>
  {/each}
</div>

<style>
  .grid {
    --cols: minmax(130px, 1fr) minmax(0, 1.7fr) minmax(0, 0.9fr) 92px 72px 44px 104px 32px;
    font-size: var(--fs-2);
  }
  .row {
    display: grid;
    grid-template-columns: var(--cols);
    column-gap: 10px;
    align-items: baseline;
    padding: var(--row-pad) 8px;
    border-bottom: 1px solid var(--hair);
    cursor: default;
  }
  .row:not(.head):hover {
    background: var(--hover);
  }
  .row:focus-visible {
    outline-offset: -2px;
  }
  .row.sel {
    background: var(--sel);
    box-shadow: inset 0 0 0 2px var(--sel-line);
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--label);
    border-top: var(--bar) solid var(--rule);
    border-bottom: var(--mid) solid var(--rule);
    padding-top: 6px;
    padding-bottom: 5px;
    font-size: var(--fs-1);
    font-weight: 800;
    align-items: end;
  }
  .row > span {
    min-width: 0;
  }
  .c-name {
    font-weight: 800;
    overflow-wrap: anywhere;
  }
  .off .c-name {
    color: var(--ink-2);
  }
  .c-desc {
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .c-src {
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .c-read {
    display: flex;
    gap: 8px;
    align-self: center;
  }
  .head .c-read {
    align-self: end;
  }
  abbr {
    width: 12px;
    text-align: center;
    text-decoration: none;
    cursor: help;
  }
  abbr.missing {
    color: var(--ink-3);
    text-decoration: line-through;
  }
  .c-date,
  .c-state,
  .c-sw {
    text-align: right;
    justify-self: end;
  }
  .c-state {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 2px 6px;
  }
  .st {
    font-weight: 800;
    white-space: nowrap;
  }
  .st.flag {
    background: var(--flag);
    color: var(--flag-ink);
    padding: 0 6px;
  }
  .st.dashed {
    border-bottom: 2px dashed currentColor;
  }
  .st.dotted {
    border-bottom: 2px dotted currentColor;
  }
  .st.quiet {
    font-weight: 400;
    color: var(--ink-2);
  }
  .c-sw {
    align-self: center;
  }
  .c-meta {
    display: none;
  }
  .sw {
    display: block;
    position: relative;
    width: 28px;
    height: 14px;
    border: 1.5px dashed var(--ink-3);
    border-radius: 7px;
  }
  .sw::after {
    content: '';
    position: absolute;
    top: 2px;
    left: 2px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    border: 1.5px solid var(--ink-3);
  }
  .sw.on::after {
    left: 15px;
    background: var(--ink-3);
  }
  .sw.unknown::after {
    left: 8.5px;
    border-style: dotted;
  }

  @media (max-width: 1279px) {
    .grid {
      --cols: minmax(130px, 1fr) minmax(0, 1.8fr) 92px 72px 44px 104px 32px;
    }
    .c-src {
      display: none;
    }
  }
  @media (max-width: 1023px) {
    .head {
      display: none !important;
    }
    .row {
      grid-template-columns: 1fr auto;
      grid-template-areas:
        'name state'
        'desc desc'
        'read meta';
      row-gap: 3px;
      padding: 10px 4px;
    }
    .c-name {
      grid-area: name;
      font-size: var(--fs-3);
    }
    .c-state {
      grid-area: state;
    }
    .c-desc {
      grid-area: desc;
      white-space: normal;
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
    }
    .c-read {
      grid-area: read;
    }
    .c-scope,
    .c-date,
    .c-sw {
      display: none;
    }
    .c-meta {
      display: block;
      grid-area: meta;
      justify-self: end;
      color: var(--ink-2);
      font-size: var(--fs-1);
    }
  }
</style>
