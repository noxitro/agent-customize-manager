<script lang="ts" generics="V extends string">
  type Option = { value: V; label: string; count?: number };
  let {
    options,
    value = $bindable(),
    label,
    size = 'md',
  }: { options: Option[]; value: V; label: string; size?: 'sm' | 'md' } = $props();
</script>

<div class="seg {size}" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={value === o.value}
      class:on={value === o.value}
      onclick={() => (value = o.value)}
    >
      {o.label}{#if o.count !== undefined}<span class="count">{o.count}</span>{/if}
    </button>
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    flex: none;
    gap: 2px;
    padding: 2px;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 24px;
    padding: 0 10px;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 12px;
    white-space: nowrap;
    cursor: pointer;
  }
  .sm button {
    height: 22px;
    padding: 0 8px;
  }
  button:hover {
    color: var(--text);
  }
  button.on {
    background: var(--raised);
    color: var(--text);
    box-shadow: 0 1px 2px var(--shadow);
  }
  .count {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
</style>
