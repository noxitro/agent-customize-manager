<script lang="ts">
  import Icon from './Icon.svelte';
  import { appUpdate, installAppUpdate } from './appUpdate.svelte';
  import { t } from './i18n.svelte';

  /** 新しい版の準備ができたことを知らせる帯。「あとで」で、この版の知らせを閉じる */
  let later = $state('');
  const u = $derived(appUpdate.value);
  const version = $derived(u?.version ?? '');
  const installing = $derived(u?.state === 'installing');
  const show = $derived(installing || (u?.state === 'ready' && later !== version));
</script>

<div role="status">
  {#if show}
    <div class="bar">
      <Icon name="update" size={15} />
      <p>{installing ? t('app.installing', { v: version }) : t('app.ready', { v: version })}</p>
      {#if !installing}
        <button type="button" class="go" onclick={installAppUpdate}>{t('app.restart')}</button>
        <button type="button" class="later" title={t('app.laterHint')} onclick={() => (later = version)}>{t('app.later')}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    padding: 6px 20px;
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  p {
    margin-right: 6px;
  }
  button {
    border-radius: 6px;
    padding: 3px 12px;
    white-space: nowrap;
  }
  .go {
    border: 1px solid var(--accent);
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .go:hover {
    background: var(--accent-strong);
  }
  .later {
    border: 0;
    background: none;
  }
  .later:hover {
    background: var(--hover);
  }
</style>
