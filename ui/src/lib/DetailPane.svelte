<script lang="ts">
  import { HARNESS_LETTER, HARNESS_ORDER, type Asset, type AssetContent, type Harness } from './types';
  import { t, fmtDate } from './i18n.svelte';
  import { sourceLabel, isDisabled, isUnknownState } from './labels';
  import { fetchContent, AuthError } from './api';
  import Icon from './Icon.svelte';

  let {
    asset,
    harnesses,
    hint = true,
    onclose,
    onexpired,
  }: {
    asset: Asset | null;
    harnesses: Harness[];
    hint?: boolean;
    onclose: () => void;
    onexpired: () => void;
  } = $props();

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
  let stateText = $derived(
    !asset ? '' : isUnknownState(asset) ? t('state.unknown') : isDisabled(asset) ? t('state.disabled') : t('state.enabled'),
  );

  // 中身の表示。資産が替わったら閉じる
  // seq は要求の世代。古い要求の結果で新しい表示を上書きしない
  type View = { id: string; seq: number; status: 'loading' | 'ready' | 'error'; doc?: AssetContent };
  let view: View | null = $state(null);
  let seq = 0;
  // 長い説明は 4 行でたたむ。資産が替わったらたたみ直す
  let expandedId: string | null = $state(null);
  let longDesc = $derived((asset?.description.length ?? 0) > 140);
  $effect(() => {
    if (view && view.id !== asset?.id) view = null;
    if (expandedId && expandedId !== asset?.id) expandedId = null;
  });
  async function openContent() {
    if (!asset) return;
    const id = asset.id;
    const mine = ++seq;
    view = { id, seq: mine, status: 'loading' };
    try {
      const doc = await fetchContent(id);
      if (view?.seq === mine) view = { id, seq: mine, status: 'ready', doc };
    } catch (e) {
      if (e instanceof AuthError) return onexpired();
      if (view?.seq === mine) view = { id, seq: mine, status: 'error' };
    }
  }
</script>

<aside class="pane" aria-label={asset?.name ?? t('detail.none')}>
  <button class="close" type="button" onclick={onclose} aria-label={t('detail.close')}>
    <Icon name="close" />
  </button>
  {#if asset}
    <header class="ph">
      <span class="tile" aria-hidden="true">{asset.name.slice(0, 1)}</span>
      <div>
        <h2>{asset.name}</h2>
        {#if asset.description}
          <p class:clamp={longDesc && expandedId !== asset.id}>{asset.description}</p>
          {#if longDesc}
            <button
              class="link more"
              type="button"
              aria-expanded={expandedId === asset.id}
              onclick={() => (expandedId = expandedId === asset.id ? null : asset.id)}
            >
              {expandedId === asset.id ? t('detail.less') : t('detail.more')}
            </button>
          {/if}
        {/if}
      </div>
    </header>
    <div class="meta">
      <span
        class="sw"
        class:on={asset.enabled === true}
        class:unknown={isUnknownState(asset)}
        aria-hidden="true"
        title={t('detail.notYetShort')}
      ></span>
      <span>{stateText}</span>
      <span class="sep" aria-hidden="true">・</span>
      <span class="muted">{t('col.scope')}</span>
      <em class="pill">{t(`scope.${asset.scope}`)}</em>
    </div>
    {#if isUnknownState(asset)}
      <p class="note">{t('detail.stateUnknown')}</p>
    {/if}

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

    {#if asset.mcp}
      {@const m = asset.mcp}
      <section>
        <h3>{t('mcp.title')}</h3>
        <dl class="kv">
          <dt>{t('mcp.transport')}</dt>
          <dd>{m.transport}</dd>
          {#if m.command}
            <dt>{t('mcp.command')}</dt>
            <dd class="mono">{m.command}</dd>
          {/if}
          {#if m.argCount !== undefined}
            <dt>{t('mcp.args')}</dt>
            <dd>{m.argCount ? t('mcp.argsMasked', { n: m.argCount }) : t('mcp.none')}</dd>
          {/if}
          {#if m.url}
            <dt>{t('mcp.url')}</dt>
            <dd class="mono">{m.url}</dd>
          {/if}
          {#if m.envKeys?.length}
            <dt>{t('mcp.env')}</dt>
            <dd><span class="mono">{m.envKeys.join(', ')}</span> <span class="muted">{t('mcp.valuesMasked')}</span></dd>
          {/if}
          {#if m.headerKeys?.length}
            <dt>{t('mcp.headers')}</dt>
            <dd><span class="mono">{m.headerKeys.join(', ')}</span> <span class="muted">{t('mcp.valuesMasked')}</span></dd>
          {/if}
          {#if m.configFile}
            <dt>{t('mcp.configFile')}</dt>
            <dd class="mono">{m.configFile}</dd>
          {/if}
        </dl>
      </section>
    {/if}

    {#if asset.project}
      <section>
        <h3>{t('detail.project')}</h3>
        <p class="path">{asset.project}</p>
      </section>
    {/if}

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

    {#if asset.contentFile}
      <section>
        {#if view?.id === asset.id}
          <div class="doc-head">
            <h3>{asset.contentFile}</h3>
            <button class="link" type="button" onclick={() => (view = null)}>{t('content.hide')}</button>
          </div>
          {#if view.status === 'loading'}
            <p class="muted" aria-live="polite">{t('list.loading')}</p>
          {:else if view.status === 'error'}
            <p class="muted" role="alert">{t('content.error')}</p>
          {:else if view.doc}
            <!-- スクロールする領域はキーボードで動かせるようにフォーカスを受ける -->
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <pre class="doc" tabindex="0" role="region" aria-label={asset.contentFile}>{view.doc.text}</pre>
            {#if view.doc.truncated}<p class="note">{t('content.truncated')}</p>{/if}
          {/if}
        {:else}
          <button class="btn" type="button" onclick={openContent}>
            <Icon name="file" size={14} />{t('content.show', { file: asset.contentFile })}
          </button>
        {/if}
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
        {:else if asset.update === 'unchecked'}
          {t('detail.unchecked')}
        {:else}
          {t('detail.unknownSource')}
        {/if}
      </p>
    </section>

    {#if asset.warnings?.length}
      <section>
        <h3>{t('detail.warnings')}</h3>
        <ul class="warn">
          {#each asset.warnings as w, i (i)}<li>{w}</li>{/each}
        </ul>
      </section>
    {/if}

    <section>
      <div class="act">
        <button class="btn" type="button" disabled>
          {isDisabled(asset) ? t('detail.enable') : isUnknownState(asset) ? t('detail.toggle') : t('detail.disable')}
        </button>
        <button class="btn pri" type="button" disabled={true}>
          <Icon name="refresh" size={14} />
          {t('detail.checkUpdate')}
        </button>
      </div>
      {#if asset.enabled === true && readerCount > 0}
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
  .sw.unknown {
    background: transparent;
    border: 1px dashed var(--border-strong);
  }
  .sw.unknown::after {
    display: none;
  }
  .kv {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 6px 10px;
    margin: 0;
    font-size: 13px;
  }
  .kv dt {
    color: var(--muted);
    font-size: 12px;
    line-height: 19px;
  }
  .kv dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--mono);
    font-size: 12px;
  }
  .ph p.clamp {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    overflow: hidden;
  }
  .more {
    margin-top: 4px;
  }
  .doc-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-text);
    font-size: 12px;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .doc {
    max-height: 360px;
    margin: 0;
    padding: 10px 12px;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    font-family: var(--mono);
    font-size: 12px;
    line-height: 1.55;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .warn {
    margin: 0;
    padding-left: 18px;
    font-size: 12px;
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
