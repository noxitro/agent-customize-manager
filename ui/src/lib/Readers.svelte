<script lang="ts">
  import { HARNESS_LETTER, HARNESS_ORDER, type Harness, type HarnessId, type Reader } from './types';
  import { t } from './i18n.svelte';

  let { readers, harnesses }: { readers: Reader[]; harnesses: Harness[] } = $props();

  const nameOf = (id: HarnessId) => harnesses.find((h) => h.id === id)?.name ?? id;
  const detected = (id: HarnessId) => harnesses.find((h) => h.id === id)?.detected ?? false;

  let slots = $derived(
    HARNESS_ORDER.map((id) => {
      const on = readers.some((r) => r.harness === id);
      const state = !detected(id) ? 'missing' : on ? 'on' : 'off';
      const title =
        state === 'missing'
          ? t('harness.missing', { name: nameOf(id) })
          : state === 'on'
            ? t('harness.reads', { name: nameOf(id) })
            : t('harness.notRead', { name: nameOf(id) });
      return { id, letter: HARNESS_LETTER[id], state, title };
    }),
  );
  let summary = $derived(
    slots
      .filter((s) => s.state === 'on')
      .map((s) => nameOf(s.id))
      .join('・'),
  );
</script>

<span class="readers" role="img" aria-label={summary ? t('harness.reads', { name: summary }) : '—'}>
  {#each slots as s (s.id)}
    <i class={s.state} title={s.title}>{s.letter}</i>
  {/each}
</span>

<style>
  .readers {
    display: inline-flex;
    gap: 3px;
  }
  i {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 4px;
    border: 1px solid var(--border);
    font-size: 10px;
    font-style: normal;
    font-weight: 600;
    line-height: 1;
    color: var(--faint);
  }
  i.on {
    background: var(--badge-on);
    border-color: var(--badge-on);
    color: var(--badge-on-text);
  }
  i.missing {
    border-style: dashed;
    color: var(--faint);
  }
</style>
