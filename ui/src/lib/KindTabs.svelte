<script lang="ts">
  import { KINDS, type Kind } from './types';
  import { t } from './i18n.svelte';

  let {
    kind,
    onkind,
    counts,
    total,
  }: { kind: Kind; onkind: (k: Kind) => void; counts: Record<Kind, number> | null; total: number } = $props();

  const tabs: HTMLButtonElement[] = $state([]);

  function onkeydown(e: KeyboardEvent, i: number) {
    let next = -1;
    if (e.key === 'ArrowRight') next = (i + 1) % KINDS.length;
    else if (e.key === 'ArrowLeft') next = (i - 1 + KINDS.length) % KINDS.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = KINDS.length - 1;
    if (next < 0) return;
    e.preventDefault();
    onkind(KINDS[next]);
    tabs[next]?.focus();
  }
</script>

<div class="row">
  <div class="tabs" role="tablist" aria-label={t('kind.tabs')}>
    {#each KINDS as k, i (k)}
      <button
        bind:this={tabs[i]}
        type="button"
        role="tab"
        id="tab-{k}"
        aria-selected={kind === k}
        aria-controls="work"
        aria-label={counts ? `${t(`kind.${k}`)} ${counts[k]}` : undefined}
        tabindex={kind === k ? 0 : -1}
        class:on={kind === k}
        onclick={() => onkind(k)}
        onkeydown={(e) => onkeydown(e, i)}
      >
        {t(`kind.${k}`)}{#if counts}<span class="n num">{counts[k]}</span>{/if}
      </button>
    {/each}
  </div>
  {#if counts}<p class="all num">{t('summary.all', { n: total })}</p>{/if}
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
