<script lang="ts">
  import type { Asset, Harness } from './types';
  import Readers from './Readers.svelte';
  import { t, fmtDate } from './i18n.svelte';
  import { sourceLabel, describe, hasUpdate, isDisabled, isUnknownState } from './labels';

  let {
    items,
    harnesses,
    selectedId = $bindable(),
    onopen,
  }: {
    items: Asset[];
    harnesses: Harness[];
    selectedId: string | null;
    onopen: () => void;
  } = $props();

  let listEl: HTMLUListElement | undefined = $state();
  const stateText = (a: Asset) =>
    a.enabled == null ? t('state.unknown') : a.enabled ? t('state.enabled') : t('state.disabled');

  function select(id: string, open = true) {
    selectedId = id;
    if (open) onopen();
  }

  function onkeydown(e: KeyboardEvent) {
    if (!items.length) return;
    const i = items.findIndex((a) => a.id === selectedId);
    let next = i;
    if (e.key === 'ArrowDown') next = Math.min(items.length - 1, i + 1);
    else if (e.key === 'ArrowUp') next = Math.max(0, i - 1);
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = items.length - 1;
    else if (e.key === 'Enter' || e.key === ' ') {
      if (i >= 0) onopen();
      e.preventDefault();
      return;
    } else return;
    e.preventDefault();
    select(items[next].id, false);
    listEl?.querySelector(`[data-id="${CSS.escape(items[next].id)}"]`)?.scrollIntoView({ block: 'nearest' });
  }
</script>

<div class="head" aria-hidden="true">
  <span></span><span>{t('col.name')}</span><span class="c-desc">{t('col.description')}</span><span class="c-src"
    >{t('col.source')}</span
  ><span>{t('col.readers')}</span><span class="c-scope">{t('col.scope')}</span><span class="num c-date"
    >{t('col.updated')}</span
  ><span class="c-state">{t('col.state')}</span><span>{t('col.enabled')}</span>
</div>
{#snippet statePill(a: Asset)}
  {#if isDisabled(a)}
    <em class="pill">{t('state.disabled')}</em>
  {:else if hasUpdate(a)}
    <em class="pill up">{t('state.update')}</em>
  {:else if isUnknownState(a)}
    <em class="pill">{t('state.unknown')}</em>
  {:else if a.update === 'unknown'}
    <em class="pill">{t('state.unknownSource')}</em>
  {/if}
{/snippet}

<ul
  bind:this={listEl}
  class="rows"
  role="listbox"
  tabindex="0"
  aria-label={t('kind.tabs')}
  aria-activedescendant={selectedId ? `row-${selectedId}` : undefined}
  {onkeydown}
>
  {#each items as a (a.id)}
    <!-- キーボード操作は listbox(ul)が aria-activedescendant で受け持つ -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <li
      id="row-{a.id}"
      data-id={a.id}
      role="option"
      aria-selected={a.id === selectedId}
      class:sel={a.id === selectedId}
      class:off={isDisabled(a)}
      onclick={() => select(a.id)}
    >
      <span class="tile" aria-hidden="true">{a.name.slice(0, 1)}</span>
      <span class="name">
        <span class="n">{a.name}</span>
        <span class="d-inline"><span class="st-inline">{@render statePill(a)}</span>{describe(a)}</span>
      </span>
      <span class="d c-desc">{describe(a)}</span>
      <span class="s c-src">{sourceLabel(a.source)}</span>
      <Readers readers={a.readers} {harnesses} />
      <span class="s c-scope">{t(`scope.${a.scope}`)}</span>
      <span class="s num c-date">{fmtDate(a.updatedAt)}</span>
      <span class="c-state">{@render statePill(a)}</span>
      <span
        class="sw"
        class:on={a.enabled === true}
        class:unknown={isUnknownState(a)}
        aria-hidden="true"
        title={t('detail.notYetShort')}
      ></span>
      <span class="vh">{stateText(a)}</span>
    </li>
  {/each}
</ul>

<style>
  .head,
  li {
    display: grid;
    grid-template-columns: 24px minmax(120px, 168px) minmax(0, 1fr) minmax(0, 168px) 96px 76px 44px 76px 28px;
    column-gap: 10px;
    align-items: center;
    padding: 0 10px;
    white-space: nowrap;
  }
  .head {
    height: 30px;
    margin: 0 0 4px;
    border-bottom: 1px solid var(--border);
    color: var(--muted);
    font-size: 12px;
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    outline: none;
  }
  .rows:focus-visible {
    box-shadow: inset 0 0 0 2px var(--focus);
    border-radius: 8px;
  }
  li {
    position: relative;
    height: 38px;
    border-radius: 6px;
    cursor: pointer;
  }
  li > :global(*) {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  li:hover {
    background: var(--hover);
  }
  li.sel {
    background: var(--selected);
  }
  .tile {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    background: var(--raised);
    border: 1px solid var(--border);
    font-size: 12px;
    font-weight: 600;
    text-transform: lowercase;
  }
  li.sel .tile {
    background: var(--tile-sel);
  }
  .name {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .n {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  li.off .n {
    color: var(--muted);
  }
  .st-inline {
    display: none;
  }
  .st-inline :global(.pill) {
    margin-right: 6px;
  }
  .d-inline {
    display: none;
    color: var(--muted);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .d,
  .s {
    color: var(--muted);
    font-size: 12px;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .pill {
    display: inline-block;
    padding: 0 7px;
    border: 1px solid var(--border-strong);
    border-radius: 9px;
    color: var(--muted);
    font-size: 11px;
    font-style: normal;
    line-height: 18px;
  }
  .pill.up {
    border-color: var(--accent);
    color: var(--accent-text);
  }
  .sw {
    position: relative;
    opacity: 0.6;
    cursor: default;
    width: 28px;
    height: 16px;
    border-radius: 8px;
    background: var(--border-strong);
  }
  .sw::after {
    content: '';
    position: absolute;
    top: 2px;
    left: 2px;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--knob-off);
  }
  .sw.on {
    background: var(--accent);
  }
  .sw.unknown {
    background: transparent;
    border: 1px dashed var(--border-strong);
  }
  .sw.unknown::after {
    display: none;
  }
  .sw.on::after {
    left: 14px;
    background: #fff;
  }
  .vh {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  /* 一覧の幅に応じて列を落とす(詳細ペインの有無で幅が変わるので container query) */
  @container list (max-width: 900px) {
    .head,
    li {
      grid-template-columns: 24px minmax(120px, 168px) minmax(0, 1fr) 96px 76px 44px 76px 28px;
    }
    .c-src {
      display: none;
    }
  }
  @container list (max-width: 700px) {
    .head,
    li {
      grid-template-columns: 24px minmax(0, 1fr) 96px 44px 76px 28px;
    }
    .c-desc,
    .c-scope {
      display: none;
    }
    li {
      height: 50px;
    }
    .d-inline {
      display: block;
    }
  }
  @container list (max-width: 480px) {
    .head {
      display: none;
    }
    li {
      grid-template-columns: 24px minmax(0, 1fr) 96px 28px;
    }
    .c-date,
    .c-state {
      display: none;
    }
    .st-inline {
      display: inline;
    }
  }
</style>
