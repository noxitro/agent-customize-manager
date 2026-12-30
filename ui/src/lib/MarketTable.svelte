<script lang="ts">
  import { tick } from 'svelte';
  import { fmtDate, fmtDateLong, t } from './i18n.svelte';
  import { displayName } from './market.svelte';
  import type { MarketItem, MarketKind } from './types';

  let {
    rows,
    kind,
    label,
    selectedId,
    onselect,
    onopen,
  }: {
    rows: MarketItem[];
    /** skill には版と更新日が無いので、その列を出さない */
    kind: MarketKind;
    label: string;
    selectedId: string | null;
    onselect: (id: string) => void;
    onopen: (id: string) => void;
  } = $props();

  /** 一度に描く行の数。超えたら「さらに表示」で足す(数千件でも重くしない) */
  const PAGE = 300;
  let limit = $state(PAGE);
  let lastRows: MarketItem[] = [];
  $effect.pre(() => {
    if (rows !== lastRows) {
      lastRows = rows;
      const at = rows.findIndex((r) => r.id === selectedId);
      limit = Math.max(PAGE, at + 1);
    }
  });
  const shown = $derived(rows.slice(0, limit));

  const rowEls: Record<string, HTMLElement> = $state({});
  const tabStop = $derived(shown.some((r) => r.id === selectedId) ? selectedId : (shown[0]?.id ?? null));

  async function move(e: KeyboardEvent, i: number) {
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
    if (next >= limit) limit = next + 1;
    const id = rows[next].id;
    onselect(id);
    // 足した行が描かれてから焦点を移す
    await tick();
    rowEls[id]?.focus();
  }

  export function focusRow(id: string) {
    rowEls[id]?.focus();
  }

</script>

<div class="grid" class:skill={kind === 'skill'} role="grid" aria-label={label} aria-rowcount={rows.length + 1}>
  <div class="row head" role="row">
    <span role="columnheader" class="c-name">{t('mcol.name')}</span>
    <span role="columnheader" class="c-desc">{t('mcol.description')}</span>
    <span role="columnheader" class="c-cat">{t('mcol.catalog')}</span>
    {#if kind !== 'skill'}
      <span role="columnheader" class="c-ver">{t('mcol.version')}</span>
      <span role="columnheader" class="c-date">{t('mcol.updated')}</span>
    {/if}
    <span role="columnheader" class="c-inst">{t('mcol.installed')}</span>
  </div>
  {#each shown as m, i (m.id)}
    <div
      bind:this={rowEls[m.id]}
      class="row"
      class:sel={m.id === selectedId}
      role="row"
      aria-selected={m.id === selectedId}
      aria-rowindex={i + 2}
      tabindex={m.id === tabStop ? 0 : -1}
      onclick={() => onopen(m.id)}
      onkeydown={(e) => move(e, i)}
      onfocus={() => m.id !== selectedId && onselect(m.id)}
    >
      <!-- 名前は広い幅で 1 行、狭い幅で 2 行で省く(全文は title と詳細の見出し)。「非推奨」の札は省かず、訳せるように名前の外に置く -->
      <span role="gridcell" class="c-name" title={m.name}
        ><span class="nm" translate="no">{displayName(m)}</span>{#if m.deprecated}<span class="dep">{t('mitem.deprecated')}</span>{/if}</span
      >
      <span role="gridcell" class="c-desc" class:empty={!m.description}>{m.description || t('mlist.noDesc')}</span>
      <span role="gridcell" class="c-cat" translate="no" title={m.catalog}>{m.catalog}</span>
      {#if kind !== 'skill'}
        <span role="gridcell" class="c-ver num" translate="no">{m.version ?? '—'}</span>
        <span role="gridcell" class="c-date num" title={fmtDateLong(m.updatedAt)}>{fmtDate(m.updatedAt)}</span>
      {/if}
      <span role="gridcell" class="c-inst">
        {#if m.installed === 'yes'}<span class="st yes">{t('minst.yes')}</span>
        {:else if m.installed === 'sameName'}<span class="st same">{t('minst.sameName')}</span>
        {:else}<span class="vh">{t('minst.no')}</span>{/if}
      </span>
      <span class="c-meta num" aria-hidden="true" translate="no">{m.catalog}{m.version ? `${t('sep.dot')}${m.version}` : ''}</span>
    </div>
  {/each}
</div>
{#if rows.length > limit}
  <div class="more">
    <button type="button" class="plain" onclick={() => (limit += PAGE)}>
      {t('mlist.more', { n: Math.min(PAGE, rows.length - limit) })}
    </button>
  </div>
{/if}

<style>
  .grid {
    --cols: minmax(150px, 1.1fr) minmax(0, 2fr) minmax(0, 0.9fr) 84px 44px 96px;
    font-size: var(--fs-2);
  }
  .grid.skill {
    --cols: minmax(150px, 1fr) minmax(0, 2.2fr) minmax(0, 1fr) 96px;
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
  .row:not(.head) {
    /* 画面外の行は描画を省く(数百行でも軽く) */
    content-visibility: auto;
    contain-intrinsic-size: auto 31px;
  }
  .row:not(.head):hover {
    background: var(--hover);
  }
  .row:focus-visible {
    outline-offset: -2px;
  }
  /* 選んだ行では、選択の枠の内側に焦点の輪を出す(重ねると見分けられない) */
  .row.sel:focus-visible {
    outline-offset: -5px;
  }
  .row.sel {
    background: var(--accent-soft);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
    padding-top: 4px;
    padding-bottom: 4px;
    font-size: var(--fs-1);
    font-weight: 600;
    align-items: end;
  }
  .row > span {
    min-width: 0;
  }
  .c-name {
    font-weight: 600;
    display: flex;
    align-items: baseline;
    min-width: 0;
  }
  .nm {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dep {
    flex: none;
    font-weight: 600;
    font-size: var(--fs-1);
    margin-left: 6px;
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
    /* 名前と並べると札は箱になるので、下線の 2px で行が高くならないようにする(行の高さを 1 種類にそろえる) */
    margin-bottom: -2px;
    color: var(--ink-2);
  }
  .c-desc,
  .c-cat {
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* 選んだ行の淡緑の上でも 4.5:1 を保つため、淡墨ではなく薄墨にする */
  .c-desc.empty {
    color: var(--ink-2);
  }
  .c-ver {
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .c-date,
  .c-inst {
    text-align: right;
    justify-self: end;
  }
  .st {
    font-weight: 600;
    white-space: nowrap;
  }
  .st.yes {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.same {
    font-weight: 600;
    color: var(--ink-2);
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .c-meta {
    display: none;
  }
  .more {
    padding: 10px 8px;
  }
  .plain {
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 5px 14px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover {
    background: var(--hover);
  }

  @media (max-width: 1279px) {
    .grid {
      --cols: minmax(150px, 1.1fr) minmax(0, 2fr) 84px 44px 96px;
    }
    .c-cat {
      display: none;
    }
    .grid.skill {
      --cols: minmax(150px, 1fr) minmax(0, 2.2fr) minmax(0, 1fr) 96px;
    }
    .grid.skill .c-cat {
      display: block;
    }
  }
  @media (max-width: 1023px) {
    .head {
      display: none !important;
    }
    .row {
      grid-template-columns: 1fr auto;
      grid-template-areas:
        'name inst'
        'desc desc'
        'meta date';
      row-gap: 3px;
      padding: 10px 4px;
    }
    .c-name {
      grid-area: name;
      font-size: var(--fs-3);
    }
    .nm {
      white-space: normal;
      overflow-wrap: anywhere;
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
    }
    .c-inst {
      grid-area: inst;
    }
    .c-desc {
      grid-area: desc;
      white-space: normal;
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
    }
    /* 掲載先は 3 段目の左(c-meta)に出すので、列のほうは出さない */
    .c-ver,
    .grid .c-cat,
    .grid.skill .c-cat {
      display: none;
    }
    .c-date {
      grid-area: date;
      font-size: var(--fs-1);
      color: var(--ink-2);
    }
    .c-meta {
      display: block;
      grid-area: meta;
      color: var(--ink-2);
      font-size: var(--fs-1);
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
  }
</style>
