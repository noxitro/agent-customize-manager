<script lang="ts">
  import Icon from './Icon.svelte';
  import { fmtDateTime, fmtDateTimeLong, t } from './i18n.svelte';
  import { HARNESS_LETTER, HARNESS_ORDER, HARNESS_NAME, type Harness, type HarnessId, type UpdatesSummary } from './types';
  import type { ScopeFilter, SortKey, StateFilter } from './filters';

  let {
    scope = $bindable(),
    harnessSel = $bindable(),
    status = $bindable(),
    sort = $bindable(),
    harnesses,
    counts,
    shown,
    kindTotal,
    narrow,
    showUpdates = false,
    updates,
    rate = '',
  }: {
    scope: ScopeFilter;
    harnessSel: HarnessId[];
    status: StateFilter;
    sort: SortKey;
    harnesses: Harness[];
    counts: { all: number; update: number; disabled: number; unknown: number };
    shown: number;
    kindTotal: number;
    narrow: boolean;
    /** 件数の要約に、更新の確認の鮮度を添える(この種類に確かめられるものがあるときだけ) */
    showUpdates?: boolean;
    /** 保存した更新の確認の全体(無ければ「更新は未確認」) */
    updates?: UpdatesSummary;
    /** GitHub の残りの回数の文(残りが少ないか尽きたときだけ。失敗の通知に出すときは空) */
    rate?: string;
  } = $props();

  /**
   * 更新の確認の鮮度。未確認と前回の確認分は、線を引かない薄墨の文字にする(点線は「状態不明」の意味のため)。
   * 黄色にもしない(黄色は「更新あり」の札と件数だけ)
   */
  const freshness = $derived.by(() => {
    const at = updates?.checkedAt;
    if (!at) return t('filter.neverChecked');
    const date = fmtDateTime(at);
    return updates?.stale ? t('filter.previousCheck', { date }) : t('filter.checkedAt', { date });
  });

  let open = $state(false);

  const detected = (id: HarnessId) => harnesses.find((h) => h.id === id)?.detected ?? false;
  const scopes: ScopeFilter[] = ['all', 'user', 'project', 'local'];
  /** 「状態不明」は、あるとき(か選んでいるとき)だけ出す */
  const states = $derived<StateFilter[]>(
    counts.unknown > 0 || status === 'unknown' ? ['all', 'update', 'disabled', 'unknown'] : ['all', 'update', 'disabled'],
  );
  const scopeLabel = (s: ScopeFilter) => (s === 'all' ? t('filter.all') : t(`scope.${s}`));
  const stateLabel = (s: StateFilter) =>
    s === 'all' ? t('filter.all') : s === 'update' ? t('state.update') : s === 'disabled' ? t('state.disabled') : t('state.unknown');
  const stateCount = (s: StateFilter) =>
    s === 'all' ? counts.all : s === 'update' ? counts.update : s === 'disabled' ? counts.disabled : counts.unknown;

  const active = $derived(
    (scope !== 'all' ? 1 : 0) +
      (status !== 'all' ? 1 : 0) +
      (harnessSel.length > 0 ? 1 : 0),
  );

  function toggleHarness(id: HarnessId, on: boolean) {
    harnessSel = on ? [...harnessSel.filter((h) => h !== id), id] : harnessSel.filter((h) => h !== id);
  }
</script>

<div class="filters">
  {#if narrow}
    <button type="button" class="toggle" aria-expanded={open} aria-controls="filter-groups" onclick={() => (open = !open)}>
      <Icon name="filter" size={14} />{t('filter.toggle')}{#if active}<span class="badge num">{active}</span>{/if}
      <Icon name="chevron" size={14} />
    </button>
  {/if}

  <div class="groups" id="filter-groups" hidden={narrow && !open}>
    <fieldset>
      <legend>{t('filter.state')}</legend>
      {#each states as s (s)}
        <label class="chip" class:flag={s === 'update' && counts.update > 0}>
          <input type="radio" name="state" value={s} bind:group={status} />
          <span>{stateLabel(s)}<b class="num">{stateCount(s)}</b></span>
        </label>
      {/each}
    </fieldset>

    <fieldset>
      <legend>{t('filter.scope')}</legend>
      {#each scopes as s (s)}
        <label class="chip">
          <input type="radio" name="scope" value={s} bind:group={scope} />
          <span>{scopeLabel(s)}</span>
        </label>
      {/each}
    </fieldset>

    <fieldset>
      <legend>{t('filter.harness')}</legend>
      {#each HARNESS_ORDER as id (id)}
        {@const ok = detected(id)}
        <label class="chip harness" class:missing={!ok} title={ok ? HARNESS_NAME[id] : t('harness.missing', { name: HARNESS_NAME[id] })}>
          <input
            type="checkbox"
            checked={ok && harnessSel.includes(id)}
            disabled={!ok}
            onchange={(e) => toggleHarness(id, e.currentTarget.checked)}
          />
          <span><i aria-hidden="true">{HARNESS_LETTER[id]}</i>{HARNESS_NAME[id]}{#if !ok}<em>{t('harness.notDetected')}</em>{/if}</span>
        </label>
      {/each}
    </fieldset>

    <label class="sort">
      <span>{t('sort.label')}</span>
      <span class="select">
        <select bind:value={sort}>
          <option value="updated">{t('sort.updated')}</option>
          <option value="state">{t('sort.state')}</option>
          <option value="name">{t('sort.name')}</option>
        </select>
        <Icon name="chevron" size={14} />
      </span>
    </label>
  </div>

  <div class="right">
    {#if showUpdates}
      <!-- 件数の読み上げ(aria-live)とは分ける: 確認の結果は App の role=status が知らせる -->
      <p class="fresh num" title={fmtDateTimeLong(updates?.checkedAt)}>
        <span>{freshness}</span>{#if rate}<span class="rate">{rate}</span>{/if}
      </p>
    {/if}
    <p class="sum num" aria-live="polite">
      {shown === kindTotal ? t('list.count', { shown }) : t('list.countOf', { total: kindTotal, shown })}
    </p>
  </div>
</div>

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 24px;
    padding: 8px 0 6px;
  }
  .groups {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 24px;
  }
  .groups:not([hidden]) {
    display: contents;
  }
  .groups[hidden] {
    display: none;
  }
  fieldset {
    display: flex;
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
  .chip i {
    font-style: normal;
    font-weight: 600;
    color: var(--ink-3);
  }
  .chip em {
    font-style: normal;
    font-weight: 400;
  }
  .chip:hover span {
    background: var(--hover);
  }
  .chip input:checked + span i {
    color: inherit;
  }
  .chip input:checked + span {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent-text);
  }
  .chip.flag input:not(:checked) + span b {
    background: var(--flag);
    color: var(--flag-ink);
    font-weight: 600;
    padding: 0 8px;
    border-radius: 999px;
  }
  .chip input:focus-visible + span {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .chip.missing span {
    border-color: var(--hair);
    color: var(--ink-3);
    background: none;
  }
  .chip.missing input {
    cursor: not-allowed;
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
  .right {
    margin-left: auto;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: baseline;
    gap: 2px 14px;
  }
  .sum,
  .fresh {
    color: var(--ink-2);
    font-size: var(--fs-1);
    white-space: nowrap;
  }
  .fresh {
    display: flex;
    flex-wrap: wrap;
    gap: 0 10px;
  }
  .rate {
    color: var(--ink);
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
      order: 3;
    }
    fieldset {
      flex-wrap: wrap;
    }
    legend {
      width: 100%;
      margin-bottom: 4px;
    }
  }
</style>
