<script lang="ts">
  import { HARNESS_LETTER, HARNESS_ORDER, type Asset, type Harness } from './types';
  import { t, fmtDate } from './i18n.svelte';
  import { sourceLabel } from './labels';
  import Icon from './Icon.svelte';

  let {
    asset,
    harnesses,
    hint = true,
    onclose,
  }: { asset: Asset | null; harnesses: Harness[]; hint?: boolean; onclose: () => void } = $props();

  let rows = $derived(
    asset
      ? HARNESS_ORDER.map((id) => {
          const h = harnesses.find((x) => x.id === id);
          const r = asset.readers.find((x) => x.harness === id);
          return {
            id,
            letter: HARNESS_LETTER[id],
            name: h?.name ?? id,
            state: !h?.detected ? 'missing' : r ? 'on' : 'off',
            note: !h?.detected ? t('harness.notDetected') : r ? t(`via.${r.via}`) : '—',
          };
        })
      : [],
  );
  let readerCount = $derived(asset?.readers.length ?? 0);
  let writable = $derived(asset?.scope === 'user');
</script>

<aside class="pane" aria-label={asset?.name ?? t('detail.none')}>
  {#if asset}
    <button class="close" type="button" onclick={onclose} aria-label={t('detail.close')}>
      <Icon name="close" />
    </button>
    <header class="ph">
      <span class="tile" aria-hidden="true">{asset.name.slice(0, 1)}</span>
      <div>
        <h2>{asset.name}</h2>
        <p>{asset.description}</p>
      </div>
    </header>
    <div class="meta">
      <span class="sw" class:on={asset.enabled} aria-hidden="true" title={t('detail.notYetShort')}></span>
      <span>{asset.enabled ? t('state.enabled') : t('state.disabled')}</span>
      <span class="sep" aria-hidden="true">・</span>
      <span class="muted">{t('col.scope')}</span>
      <em class="pill">{t(`scope.${asset.scope}`)}</em>
    </div>

    <section>
      <h3>{t('detail.readers')}</h3>
      <ul class="hr">
        {#each rows as r (r.id)}
          <li class={r.state}>
            <i class={r.state} aria-hidden="true">{r.letter}</i>
            <span class="hn">{r.name}</span>
            <span class="muted">{r.note}</span>
          </li>
        {/each}
      </ul>
    </section>

    {#if asset.sharedRealPath && readerCount > 1}
      <section>
        <h3>{t('detail.realOne')}</h3>
        <p>{t('detail.realOneBody', { n: readerCount })}</p>
        {#if asset.path}<p class="path">{asset.path}</p>{/if}
      </section>
    {:else if asset.path}
      <section>
        <h3>{t('detail.location')}</h3>
        <p class="path">{asset.path}</p>
      </section>
    {/if}

    <section>
      <h3>{t('detail.source')}</h3>
      <p>{sourceLabel(asset.source)}</p>
      <p class="muted">
        {#if asset.update === 'available'}
          <span class="up">{t('detail.updateAvailable')}</span>
        {:else if asset.update === 'latest'}
          {t('detail.latestChecked', { date: fmtDate(asset.checkedAt ?? asset.updatedAt) })}
        {:else}
          {t('detail.unknownSource')}
        {/if}
      </p>
    </section>

    <section>
      <div class="act">
        <button class="btn" type="button" disabled>
          {asset.enabled ? t('detail.disable') : t('detail.enable')}
        </button>
        <button class="btn pri" type="button" disabled={true}>
          <Icon name="refresh" size={14} />
          {t('detail.checkUpdate')}
        </button>
      </div>
      {#if asset.enabled && readerCount > 0}
        <p class="note">
          {readerCount > 1
            ? t('detail.disableNote', { n: readerCount })
            : t('detail.disableNoteOne', { name: rows.find((r) => r.state === 'on')?.name ?? '' })}
        </p>
      {/if}
      <p class="note">{writable ? t('detail.notYet') : t('detail.readOnlyScope')}</p>
    </section>
  {:else if hint}
    <p class="empty">{t('detail.none')}</p>
  {/if}
</aside>

<style>
  .pane {
    position: relative;
    height: 100%;
    overflow-y: auto;
    padding: 20px 20px 24px;
    background: var(--surface);
    border-left: 1px solid var(--border);
  }
  .close {
    display: none;
    position: absolute;
    top: 12px;
    right: 12px;
    width: 32px;
    height: 32px;
    place-items: center;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  .ph {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    padding-right: 36px;
  }
  .tile {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 8px;
    background: var(--raised);
    border: 1px solid var(--border);
    font-size: 18px;
    font-weight: 600;
    text-transform: lowercase;
  }
  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    line-height: 22px;
    overflow-wrap: anywhere;
  }
  .ph p {
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 12px;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 14px;
    font-size: 12px;
  }
  .sep {
    color: var(--muted);
  }
  section {
    margin-top: 16px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }
  h3 {
    margin: 0 0 8px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
  }
  section p {
    margin: 0;
    font-size: 13px;
  }
  section p + p {
    margin-top: 2px;
  }
  .muted {
    color: var(--muted);
    font-size: 12px;
  }
  .up {
    color: var(--accent-text);
  }
  .path {
    margin-top: 6px;
    font-family: var(--mono);
    font-size: 12px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .hr {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .hr li {
    display: grid;
    grid-template-columns: 16px 104px 1fr;
    gap: 10px;
    align-items: center;
    height: 28px;
    font-size: 13px;
  }
  .hr li.off .hn,
  .hr li.missing .hn {
    color: var(--muted);
  }
  .hr i {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 4px;
    border: 1px solid var(--border);
    font-size: 10px;
    font-style: normal;
    font-weight: 600;
    color: var(--faint);
  }
  .hr i.on {
    background: var(--badge-on);
    border-color: var(--badge-on);
    color: var(--badge-on-text);
  }
  .hr i.missing {
    border-style: dashed;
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
  .sw {
    position: relative;
    opacity: 0.6;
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
  .sw.on::after {
    left: 14px;
    background: #fff;
  }
  .act {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .note {
    margin-top: 8px !important;
    color: var(--muted);
    font-size: 12px !important;
  }
  .empty {
    margin: 40px 0 0;
    color: var(--muted);
    text-align: center;
    font-size: 13px;
  }

  @media (max-width: 899px) {
    .pane {
      border-left: 0;
    }
    .close {
      display: grid;
    }
  }
</style>
