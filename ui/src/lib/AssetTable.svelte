<script lang="ts">
  import Mark from './Mark.svelte';
  import Switch from './Switch.svelte';
  import { fmtDate, fmtDateLong, t } from './i18n.svelte';
  import {
    describe,
    hasUpdate,
    isDisabled,
    isPartlyOff,
    isUnknownState,
    parentOf,
    sourceLabel,
    switchableReaders,
    switchState,
    updateTitle,
  } from './labels';
  import { tx } from './text';
  import { HARNESS_LETTER, HARNESS_NAME, HARNESS_ORDER, type Asset, type Harness, type HarnessId, type Reader } from './types';

  let {
    rows,
    harnesses,
    label,
    selectedId,
    onselect,
    onopen,
    ontoggle,
    busy = false,
    byId = new Map(),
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
    /** 一覧のスイッチ: 読んでいるハーネスをまとめて切り替える確認を開く */
    ontoggle: (a: Asset, enabled: boolean) => void;
    /** 確認の画面が開いている */
    busy?: boolean;
    /** すべての資産(プラグインに含まれるものの行に、親のプラグインの更新の状態を写すため) */
    byId?: ReadonlyMap<string, Asset>;
  } = $props();

  const rowEls: Record<string, HTMLElement> = $state({});
  const detected = (id: HarnessId) => harnesses.find((h) => h.id === id)?.detected ?? false;
  const tabStop = $derived(rows.some((r) => r.id === selectedId) ? selectedId : (rows[0]?.id ?? null));

  function readerVia(a: Asset, h: HarnessId) {
    const r = a.readers.find((x) => x.harness === h);
    if (r) return r.via;
    return detected(h) ? 'none' : 'missing';
  }

  /** 記号の下の線: 読んでいるハーネスはその状態(null は分からない)。読まない・未検出は線なし */
  function readerState(a: Asset, h: HarnessId): 'on' | 'off' | 'unknown' {
    const r = a.readers.find((x) => x.harness === h);
    if (!r) return 'on';
    return r.enabled === false ? 'off' : r.enabled == null ? 'unknown' : 'on';
  }

  /** 経路とそのハーネスでの状態(例: リンク経由(無効)) */
  function viaText(r: Reader) {
    const via = t(`via.${r.via}`);
    if (r.enabled === false) return t('readers.off', { via });
    if (r.enabled == null) return t('readers.unknown', { via });
    return via;
  }

  /** マウスを重ねたときの説明(記号 1 つ分) */
  function markTitle(a: Asset, h: HarnessId) {
    const r = a.readers.find((x) => x.harness === h);
    if (r) return `${HARNESS_NAME[h]}: ${viaText(r)}`;
    return detected(h) ? t('harness.notRead', { name: HARNESS_NAME[h] }) : t('harness.missing', { name: HARNESS_NAME[h] });
  }

  function readersText(a: Asset) {
    const parts = a.readers.map((r) => `${HARNESS_NAME[r.harness]}: ${viaText(r)}`);
    return parts.length ? parts.join(t('sep.list')) : t('via.none');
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
    <span role="columnheader" class="c-sw" title={t('list.switchNote2')}>{t('col.enabled')}</span>
  </div>
  {#each rows as a, i (a.id)}
    {@const off = isDisabled(a)}
    {@const unk = isUnknownState(a)}
    {@const upd = hasUpdate(a)}
    {@const part = isPartlyOff(a)}
    {@const sws = switchState(a)}
    {@const can = switchableReaders(a).length > 0}
    <!-- プラグインに含まれるものは、親のプラグインの「更新あり」を薄墨で写す(黄色にも件数にも入れない) -->
    {@const parent = upd ? undefined : parentOf(a, byId)}
    {@const via = parent?.update === 'available' ? parent : undefined}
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
      <span role="gridcell" class="c-name" translate="no" title={a.name}>{a.name}</span>
      <span role="gridcell" class="c-desc">{describe(a)}</span>
      <span role="gridcell" class="c-src" title={sourceLabel(a)}>{sourceLabel(a)}</span>
      <span role="gridcell" class="c-read">
        <span class="vh">{readersText(a)}</span>
        <!-- 記号と頭文字は目で見る分だけ(読み上げは上の文)。頭文字は列見出しの無い狭い幅だけで出す -->
        <span class="marks" aria-hidden="true">
          {#each HARNESS_ORDER as h (h)}
            <span class="mk" title={markTitle(a, h)}
              ><i class="ml" class:missing={!detected(h)}>{HARNESS_LETTER[h]}</i><Mark
                via={readerVia(a, h)}
                state={readerState(a, h)}
              /></span
            >
          {/each}
        </span>
      </span>
      <span role="gridcell" class="c-scope">{t(`scope.${a.scope}`)}</span>
      <span role="gridcell" class="c-date num" title={fmtDateLong(a.updatedAt)}>{fmtDate(a.updatedAt)}</span>
      <span role="gridcell" class="c-state">
        {#if off}<span class="st dashed">{a.stashed ? t('state.stashed') : t('state.disabled')}</span>{/if}
        {#if part}<span class="st dashed">{t('state.partly')}</span>{/if}
        {#if unk}<span class="st dotted">{t('state.unknown')}</span>{/if}
        {#if upd}<span class="st flag" title={updateTitle(a)}>{t('state.update')}</span>{/if}
        {#if via}<span class="st quiet" title={t('list.viaPluginTitle', { name: via.name })}>{t('state.viaPlugin')}</span>{/if}
        {#if a.update === 'unknown' && !off && !part}<span class="st quiet">{t('state.unknownSource')}</span>{/if}
        {#if !off && !unk && !upd && !part && a.update !== 'unknown'}<span class="st quiet en">{t('state.enabled')}</span>{/if}
      </span>
      <span class="c-meta num" aria-hidden="true">{t(`scope.${a.scope}`)}{t('sep.dot')}{fmtDate(a.updatedAt)}</span>
      <span role="gridcell" class="c-sw">
        <Switch
          state={sws}
          label={t('sw.ariaAll', { name: a.name })}
          disabled={!can || busy}
          reason={can ? t('sw.busy') : tx(a.readers.find((r) => tx(r.reason))?.reason) || t('sw.cannot')}
          tabindex={a.id === tabStop ? 0 : -1}
          onchange={() => ontoggle(a, sws !== 'on')}
        />
      </span>
    </div>
  {/each}
</div>

<style>
  .grid {
    --cols: minmax(130px, 1fr) minmax(0, 1.7fr) minmax(0, 0.9fr) 92px 72px 44px 112px 34px;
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
  /* 選んだ行では、選択の枠の内側に焦点の輪を出す(重ねると見分けられない) */
  .row.sel:focus-visible {
    outline-offset: -5px;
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
    padding-top: 4px;
    padding-bottom: 4px;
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
    align-self: center;
  }
  .head .c-read,
  .marks {
    display: flex;
    gap: 8px;
  }
  .head .c-read {
    align-self: end;
  }
  /*
   * 記号の箱は線の分だけ下に長い(12×16)。記号そのものを行の文字の中心にそろえ、線は下へ垂らす
   * (位置をずらすだけで、行の高さは変えない)
   */
  .marks {
    position: relative;
    top: 2px;
  }
  .mk {
    display: inline-flex;
    align-items: flex-start;
  }
  /* 頭文字は、列見出しの無い狭い幅だけで出す */
  .ml {
    display: none;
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
  /* 下線の 2px で行が高くならないようにする(行の高さを 1 種類にそろえる) */
  .st.dashed,
  .st.dotted {
    margin-bottom: -2px;
  }
  .st.quiet {
    font-weight: 400;
    color: var(--ink-2);
  }
  .c-sw {
    align-self: center;
    margin: -4px 0;
  }
  .c-meta {
    display: none;
  }
  @media (min-width: 1024px) {
    /* 名前は 1 行で「…」で省き、行の高さを 1 種類に保つ(全文は title と詳細の見出し) */
    .c-name {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    /* 「有効」はスイッチが示すので、状態の欄には片付ける対象だけを出す(読み上げには残す) */
    .st.en {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }
  }

  /* 出所は詳細の「更新元」にもあるので、先にたたむ */
  @media (max-width: 1439px) {
    .grid {
      --cols: minmax(130px, 1fr) minmax(120px, 1.8fr) 92px 72px 44px 112px 34px;
    }
    .c-src {
      display: none;
    }
  }
  /* 2 列のまま狭いとき: 範囲と更新日もたたむ(詳細と絞り込みで分かる) */
  @media (max-width: 1199px) {
    .grid {
      --cols: minmax(130px, 1fr) minmax(120px, 1.8fr) 92px 112px 34px;
    }
    .c-scope,
    .c-date {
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
    /* 頭文字と記号を組にする(C● P○ O· X· S/) */
    .marks {
      gap: 10px;
    }
    .ml {
      display: inline;
      margin-right: 3px;
      font: 700 var(--fs-1) / 1 var(--font);
      color: var(--ink-2);
    }
    .ml.missing {
      color: var(--ink-3);
    }
    /* 選んだ行と hover の地では淡墨が 4.5:1 に届かないので薄墨にする(未検出は横の「/」の記号でも分かる) */
    .row.sel .ml.missing,
    .row:not(.head):hover .ml.missing {
      color: var(--ink-2);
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
