<script lang="ts" generics="Id extends string">
  /** 包装の上の種類タブ。自分のもの(資産の種類)と探索(掲載の種類)で共用する */
  let {
    tabs,
    selected,
    onselect,
    label,
    summary,
    idPrefix,
    controls,
  }: {
    tabs: { id: Id; label: string; count: number | null }[];
    selected: Id;
    onselect: (id: Id) => void;
    /** タブ群の名前(読み上げ用) */
    label: string;
    /** 右端の「すべての種類で n 件」。読み込み前は null */
    summary: string | null;
    /** タブの id の接頭辞(パネルの aria-labelledby と揃える) */
    idPrefix: string;
    /** タブが切り替えるパネルの id */
    controls: string;
  } = $props();

  const els: HTMLButtonElement[] = $state([]);

  function onkeydown(e: KeyboardEvent, i: number) {
    const n = tabs.length;
    let next = -1;
    if (e.key === 'ArrowRight') next = (i + 1) % n;
    else if (e.key === 'ArrowLeft') next = (i - 1 + n) % n;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = n - 1;
    if (next < 0) return;
    e.preventDefault();
    onselect(tabs[next].id);
    els[next]?.focus();
  }
</script>

<div class="row">
  <div class="tabs" role="tablist" aria-label={label}>
    {#each tabs as tab, i (tab.id)}
      <button
        bind:this={els[i]}
        type="button"
        role="tab"
        id="{idPrefix}-{tab.id}"
        aria-selected={selected === tab.id}
        aria-controls={controls}
        aria-label={tab.count != null ? `${tab.label} ${tab.count}` : undefined}
        tabindex={selected === tab.id ? 0 : -1}
        class:on={selected === tab.id}
        onclick={() => onselect(tab.id)}
        onkeydown={(e) => onkeydown(e, i)}
      >
        {tab.label}{#if tab.count != null}<span class="n num">{tab.count}</span>{/if}
      </button>
    {/each}
  </div>
  {#if summary}<p class="all num">{summary}</p>{/if}
</div>

<style>
  .row {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 16px;
    padding: 0 24px;
  }
  .tabs {
    display: flex;
    gap: 2px;
    overflow-x: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--pack-line) transparent;
  }
  button {
    display: flex;
    align-items: baseline;
    gap: 7px;
    border: 0;
    background: none;
    color: var(--pack-ink-2);
    padding: 9px 16px 10px;
    font-weight: 700;
    font-size: var(--fs-3);
    white-space: nowrap;
  }
  button:hover {
    color: var(--pack-ink);
    background: var(--pack-deep);
  }
  button.on {
    background: var(--label);
    color: var(--ink);
  }
  button:focus-visible {
    outline-color: var(--pack-ink);
    outline-offset: -4px;
  }
  button.on:focus-visible {
    outline-color: var(--focus);
  }
  .n {
    font-weight: 400;
    font-size: var(--fs-2);
  }
  .all {
    color: var(--pack-ink-2);
    padding-bottom: 10px;
    white-space: nowrap;
  }
  @media (max-width: 759px) {
    .row {
      padding: 0 16px;
    }
    .all {
      display: none;
    }
    button {
      padding: 8px 12px 9px;
    }
  }
</style>
