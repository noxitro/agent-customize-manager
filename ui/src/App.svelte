<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { fetchAssets, shutdown, AuthError } from './lib/api';
  import { i18n, setLang, t, type Lang } from './lib/i18n.svelte';
  import { sourceLabel, describe, hasUpdate, isDisabled, isUnknownState } from './lib/labels';
  import { HARNESS_LETTER, HARNESS_NAME, HARNESS_ORDER, KINDS, type Asset, type Harness, type HarnessId, type Kind, type Scope } from './lib/types';
  import Segmented from './lib/Segmented.svelte';
  import AssetList from './lib/AssetList.svelte';
  import DetailPane from './lib/DetailPane.svelte';
  import Icon from './lib/Icon.svelte';

  type Load = 'loading' | 'ready' | 'error' | 'expired';
  type StateFilter = 'all' | 'update' | 'disabled';
  type SortKey = 'updated' | 'name' | 'state';

  let load: Load = $state('loading');
  let assets: Asset[] = $state([]);
  let harnesses: Harness[] = $state([]);
  let quit: 'idle' | 'busy' | 'done' | 'failed' = $state('idle');

  let view: 'mine' | 'explore' = $state('mine');
  let kind: Kind = $state('skill');
  let query = $state('');
  let scope: 'all' | Scope = $state('all');
  let picked: HarnessId[] = $state([]);
  let stateFilter: StateFilter = $state('all');
  let sort: SortKey = $state('updated');
  let selectedId: string | null = $state(null);
  let detailOpen = $state(false);
  let filtersOpen = $state(false);
  let lang: Lang = $state(i18n.lang);

  $effect(() => {
    if (lang !== i18n.lang) setLang(lang);
  });

  async function reload() {
    load = 'loading';
    try {
      const r = await fetchAssets();
      assets = r.assets;
      harnesses = r.harnesses.length ? r.harnesses : HARNESS_ORDER.map((id) => ({ id, name: HARNESS_NAME[id], detected: false }));
      load = 'ready';
    } catch (e) {
      load = e instanceof AuthError ? 'expired' : 'error';
    }
  }

  onMount(() => {
    document.documentElement.lang = i18n.lang;
    // 開発時だけ ?theme=dark|light で配色を固定できる(画面確認用)
    if (import.meta.env.DEV) {
      const theme = new URLSearchParams(location.search).get('theme');
      if (theme === 'dark' || theme === 'light') document.documentElement.dataset.theme = theme;
    }
    reload();
  });

  function onWindowKey(e: KeyboardEvent) {
    if (e.key === 'Escape' && detailOpen) closeDetail();
  }

  // 狭い幅では詳細が一覧を覆うので、開閉に合わせてフォーカスを移す
  const narrow = () => window.matchMedia('(max-width: 899px)').matches;
  async function openDetail() {
    detailOpen = true;
    if (!narrow()) return;
    await tick();
    document.querySelector<HTMLElement>('.pane .close')?.focus();
  }
  async function closeDetail() {
    const wasNarrow = detailOpen && narrow();
    detailOpen = false;
    if (!wasNarrow) return;
    await tick();
    document.querySelector<HTMLElement>('[role="listbox"]')?.focus();
  }

  async function onQuit() {
    quit = 'busy';
    try {
      await shutdown();
      quit = 'done';
    } catch (e) {
      if (e instanceof AuthError) {
        // 認証が切れているだけで、サーバーは動いている
        quit = 'idle';
        load = 'expired';
      } else if (e instanceof TypeError) {
        // 接続できない = 既に止まっている
        quit = 'done';
      } else {
        quit = 'failed';
      }
    }
  }

  const stateRank = (a: Asset) =>
    hasUpdate(a) ? 0 : isDisabled(a) ? 1 : isUnknownState(a) ? 2 : a.update === 'unknown' ? 3 : 4;

  let ofKind = $derived(assets.filter((a) => a.kind === kind));
  let counts = $derived(Object.fromEntries(KINDS.map((k) => [k, assets.filter((a) => a.kind === k).length])) as Record<Kind, number>);
  let kindUpdates = $derived(ofKind.filter(hasUpdate).length);
  let kindDisabled = $derived(ofKind.filter(isDisabled).length);

  let visible = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = ofKind.filter((a) => {
      if (scope !== 'all' && a.scope !== scope) return false;
      if (picked.length && !a.readers.some((r) => picked.includes(r.harness))) return false;
      if (stateFilter === 'update' && !hasUpdate(a)) return false;
      if (stateFilter === 'disabled' && !isDisabled(a)) return false;
      if (q && ![a.name, describe(a), sourceLabel(a.source)].some((s) => s.toLowerCase().includes(q))) return false;
      return true;
    });
    const byName = (x: Asset, y: Asset) => x.name.localeCompare(y.name);
    if (sort === 'name') list.sort(byName);
    else if (sort === 'state') list.sort((x, y) => stateRank(x) - stateRank(y) || byName(x, y));
    else list.sort((x, y) => (y.updatedAt ?? '').localeCompare(x.updatedAt ?? '') || byName(x, y));
    return list;
  });

  let filtered = $derived(scope !== 'all' || picked.length > 0 || stateFilter !== 'all' || query.trim() !== '');

  // 見えている行に選択を保つ。消えたら先頭へ。
  $effect(() => {
    if (!visible.some((a) => a.id === selectedId)) selectedId = visible[0]?.id ?? null;
  });
  let selected = $derived(assets.find((a) => a.id === selectedId) ?? null);
  // 選択が消えたら(絞り込みで 0 件など)、覆っている詳細も閉じる
  $effect(() => {
    if (detailOpen && !selected) detailOpen = false;
  });
  // 種類を替えたら、選んでいない行の詳細をいきなり全面に出さない
  $effect(() => {
    void kind;
    detailOpen = false;
  });

  let totalUpdates = $derived(assets.filter(hasUpdate).length);
  let totalDisabled = $derived(assets.filter(isDisabled).length);
  let missing = $derived(harnesses.filter((h) => !h.detected).map((h) => h.name));
  let configErrors = $derived(harnesses.flatMap((h) => h.errors ?? []));

  function togglePick(id: HarnessId) {
    picked = picked.includes(id) ? picked.filter((x) => x !== id) : [...picked, id];
  }
  function clearFilters() {
    scope = 'all';
    picked = [];
    stateFilter = 'all';
    query = '';
  }
  function onTabKey(e: KeyboardEvent) {
    const i = KINDS.indexOf(kind);
    let next = i;
    if (e.key === 'ArrowRight') next = (i + 1) % KINDS.length;
    else if (e.key === 'ArrowLeft') next = (i - 1 + KINDS.length) % KINDS.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = KINDS.length - 1;
    else return;
    e.preventDefault();
    kind = KINDS[next];
    (document.getElementById(`tab-${kind}`) as HTMLElement | null)?.focus();
  }
</script>

<svelte:window onkeydown={onWindowKey} />

{#if quit === 'done'}
  <main class="full">
    <Icon name="power" size={24} />
    <p>{t('quit.done')}</p>
  </main>
{:else if load === 'expired'}
  <main class="full">
    <Icon name="alert" size={24} />
    <p>{t('auth.expired')}</p>
  </main>
{:else}
  <div class="app">
    <header class="bar top">
      <span class="brand">{t('app.name')}</span>
      <Segmented
        label={t('nav.view')}
        bind:value={view}
        options={[
          { value: 'mine', label: t('nav.mine') },
          { value: 'explore', label: t('nav.explore') },
        ]}
      />
      <label class="search">
        <span class="vh">{t('search.label')}</span>
        <Icon name="search" size={14} />
        <input type="search" bind:value={query} placeholder={t('search.placeholder')} autocomplete="off" spellcheck="false" />
      </label>
      <span class="sp"></span>
      <Segmented
        label={t('lang.label')}
        size="sm"
        bind:value={lang}
        options={[
          { value: 'ja', label: '日本語' },
          { value: 'en', label: 'EN' },
        ]}
      />
      <button class="btn" type="button" onclick={onQuit} disabled={quit === 'busy'}>
        <Icon name="power" size={14} />{t('quit')}
      </button>
    </header>
    {#if quit === 'failed'}<p class="banner" role="alert">{t('quit.failed')}</p>{/if}

    {#if view === 'explore'}
      <main class="full">
        <Icon name="compass" size={24} />
        <p class="strong">{t('explore.title')}</p>
        <p>{t('explore.body')}</p>
      </main>
    {:else}
      <div class="bar tabs" role="tablist" aria-label={t('kind.tabs')}>
        {#each KINDS as k (k)}
          <button
            id="tab-{k}"
            type="button"
            role="tab"
            class="tab"
            aria-selected={kind === k}
            aria-controls="panel"
            tabindex={kind === k ? 0 : -1}
            onclick={() => (kind = k)}
            onkeydown={onTabKey}
          >
            {t(`kind.${k}`)}<span class="count">{load === 'ready' ? counts[k] : ''}</span>
          </button>
        {/each}
      </div>

      <div class="bar filters" class:collapsed={!filtersOpen}>
        <button
          type="button"
          class="btn ftoggle"
          aria-expanded={filtersOpen}
          aria-controls="filter-body"
          onclick={() => (filtersOpen = !filtersOpen)}
        >
          <Icon name="filter" size={14} />{t('filter.toggle')}{#if filtered}<span class="fdot" aria-hidden="true"></span>{/if}
        </button>
        <div class="fbody" id="filter-body">
        <div class="grp">
          <span class="lbl">{t('filter.scope')}</span>
          <Segmented
            label={t('filter.scope')}
            bind:value={scope}
            options={[
              { value: 'all', label: t('filter.all') },
              { value: 'user', label: t('scope.user') },
              { value: 'project', label: t('scope.project') },
              { value: 'local', label: t('scope.local') },
            ]}
          />
        </div>
        {#if harnesses.length}
        <div class="grp" role="group" aria-label={t('filter.harness')}>
          <span class="lbl">{t('filter.harness')}</span>
          {#each harnesses as h (h.id)}
            <button
              type="button"
              class="chip"
              class:na={!h.detected}
              class:on={picked.includes(h.id)}
              aria-pressed={picked.includes(h.id)}
              disabled={!h.detected}
              onclick={() => togglePick(h.id)}
            >
              <i aria-hidden="true">{HARNESS_LETTER[h.id]}</i>{h.name}
              {#if !h.detected}<small>{t('harness.notDetected')}</small>{/if}
            </button>
          {/each}
        </div>
        {/if}
        <div class="grp">
          <span class="lbl">{t('filter.state')}</span>
          <Segmented
            label={t('filter.state')}
            bind:value={stateFilter}
            options={[
              { value: 'all', label: t('filter.all') },
              { value: 'update', label: t('state.update'), count: load === 'ready' ? kindUpdates : undefined },
              { value: 'disabled', label: t('state.disabled'), count: load === 'ready' ? kindDisabled : undefined },
            ]}
          />
        </div>
        <span class="sp"></span>
        <label class="sort">
          <Icon name="sort" size={14} />
          <span class="vh">{t('sort.label')}</span>
          <select bind:value={sort}>
            <option value="updated">{t('sort.updated')}</option>
            <option value="name">{t('sort.name')}</option>
            <option value="state">{t('sort.state')}</option>
          </select>
          <Icon name="chevron" size={14} />
        </label>
        </div>
      </div>

      {#if load === 'ready' && configErrors.length}
        <div class="notice" role="status">
          <Icon name="alert" size={14} />
          <ul>
            {#each configErrors as e, i (i)}<li>{e}</li>{/each}
          </ul>
        </div>
      {/if}

      <div class="main" class:open={detailOpen}>
        <div class="list" id="panel" role="tabpanel" aria-labelledby="tab-{kind}">
          {#if load === 'loading'}
            <p class="state" aria-live="polite">{t('list.loading')}</p>
          {:else if load === 'error'}
            <div class="state" role="alert">
              <Icon name="alert" size={20} />
              <p class="strong">{t('list.error')}</p>
              <p>{t('list.errorHint')}</p>
              <button class="btn" type="button" onclick={reload}><Icon name="refresh" size={14} />{t('list.retry')}</button>
            </div>
          {:else if ofKind.length === 0}
            <div class="state">
              <Icon name="inbox" size={20} />
              <p class="strong">{t('list.empty')}</p>
              <p>{t('list.emptyHint')}</p>
            </div>
          {:else if visible.length === 0}
            <div class="state">
              <p>{t('list.noMatch')}</p>
              <button class="btn" type="button" onclick={clearFilters}>{t('list.clearFilters')}</button>
            </div>
          {:else}
            <AssetList items={visible} {harnesses} bind:selectedId onopen={openDetail} />
            <p class="foot">
              {filtered ? t('list.countOf', { shown: visible.length, total: ofKind.length }) : t('list.count', { shown: visible.length })}
              {#if missing.length}・ {t('list.missingNote')}{/if}
            </p>
          {/if}
        </div>
        <DetailPane asset={selected} {harnesses} hint={load === 'ready' && visible.length > 0} onclose={closeDetail}
          onexpired={() => (load = 'expired')}
        />
      </div>
    {/if}

    <footer class="bar status">
      {#if load === 'ready'}
        <span class="dot" class:on={totalUpdates > 0} aria-hidden="true"></span>
        <span>
          {t('status.update', { n: totalUpdates })} ・ {t('status.disabled', { n: totalDisabled })} ・
          {missing.length ? t('status.missing', { names: missing.join('・') }) : t('status.allDetected')}
        </span>
      {/if}
    </footer>
  </div>
{/if}

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .bar {
    display: flex;
    flex: none;
    align-items: center;
    gap: 16px;
    padding: 0 16px;
  }
  .top {
    height: 52px;
    border-bottom: 1px solid var(--border);
  }
  .brand {
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
  }
  .sp {
    flex: 1;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 360px;
    min-width: 0;
    height: 30px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--field);
    color: var(--muted);
  }
  .search:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font-size: 13px;
  }
  .search input::placeholder {
    color: var(--muted);
  }
  .tabs {
    height: 48px;
    gap: 4px;
    overflow-x: auto;
  }
  .tab {
    position: relative;
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 12px;
    border: 0;
    border-radius: 15px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .tab:hover {
    color: var(--text);
    background: var(--hover);
  }
  .tab[aria-selected='true'] {
    background: var(--raised);
    color: var(--text);
    font-weight: 600;
  }
  .tab[aria-selected='true']::after {
    content: '';
    position: absolute;
    left: 50%;
    bottom: 3px;
    width: 16px;
    height: 2px;
    margin-left: -8px;
    border-radius: 1px;
    background: var(--accent);
  }
  .count {
    color: var(--muted);
    font-size: 12px;
    font-weight: 400;
    font-variant-numeric: tabular-nums;
  }
  .filters {
    flex-wrap: wrap;
    row-gap: 8px;
    min-height: 44px;
    padding-top: 7px;
    padding-bottom: 7px;
    border-bottom: 1px solid var(--border);
  }
  .fbody {
    display: contents;
  }
  .ftoggle {
    display: none;
  }
  .fdot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
  }
  .grp {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .lbl {
    margin-right: 2px;
    color: var(--muted);
    font-size: 12px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 8px 0 5px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    font-size: 12px;
    white-space: nowrap;
    cursor: pointer;
  }
  .chip:hover:not(:disabled) {
    background: var(--hover);
  }
  .chip i {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 4px;
    border: 1px solid var(--badge-border);
    background: var(--badge);
    font-size: 10px;
    font-style: normal;
    font-weight: 600;
  }
  .chip.on {
    border-color: var(--accent);
    background: var(--selected);
  }
  .chip.na {
    border-style: dashed;
    color: var(--muted);
    cursor: default;
  }
  .chip.na i {
    background: transparent;
    border: 1px dashed var(--border-strong);
    color: var(--faint);
  }
  .chip small {
    color: var(--muted);
    font-size: 11px;
  }
  .sort {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 8px 0 10px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    color: var(--text);
  }
  .sort:hover {
    background: var(--hover);
  }
  .sort:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .sort select {
    appearance: none;
    border: 0;
    outline: 0;
    background: transparent;
    font-size: 12px;
    cursor: pointer;
  }
  .sort select option {
    background: var(--surface);
    color: var(--text);
  }
  .main {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 384px;
    min-height: 0;
  }
  .list {
    container: list / inline-size;
    min-width: 0;
    overflow-y: auto;
    padding: 8px 12px 16px;
  }
  .foot {
    margin: 12px 10px 0;
    color: var(--muted);
    font-size: 12px;
  }
  .state {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    margin: 72px auto 0;
    max-width: 40ch;
    color: var(--muted);
    text-align: center;
  }
  .state p,
  .full p {
    margin: 0;
    text-wrap: balance;
    word-break: auto-phrase;
  }
  .strong {
    color: var(--text);
    font-weight: 600;
  }
  .status {
    height: 28px;
    gap: 8px;
    border-top: 1px solid var(--border);
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
  }
  .status span:last-child {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--border-strong);
  }
  .dot.on {
    background: var(--accent);
  }
  .full {
    display: flex;
    flex: 1;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    height: 100%;
    padding: 24px;
    color: var(--muted);
    text-align: center;
  }
  .notice {
    display: flex;
    flex: none;
    gap: 8px;
    align-items: flex-start;
    padding: 8px 16px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--danger) 10%, var(--bg));
    font-size: 12px;
  }
  .notice :global(.icon) {
    margin-top: 2px;
    color: var(--danger);
  }
  .notice ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .banner {
    margin: 0;
    padding: 6px 16px;
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--text);
    font-size: 12px;
  }
  .vh {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  @media (max-width: 1180px) {
    .main {
      grid-template-columns: minmax(0, 1fr) 340px;
    }
    .search {
      width: 280px;
    }
  }
  @media (max-width: 899px) {
    .top {
      flex-wrap: wrap;
      height: auto;
      padding-top: 8px;
      padding-bottom: 8px;
      row-gap: 8px;
    }
    .search {
      order: 5;
      flex: 1 1 100%;
      width: auto;
    }
    .main {
      grid-template-columns: minmax(0, 1fr);
      position: relative;
    }
    .main > :global(.pane) {
      position: absolute;
      inset: 0;
      z-index: 2;
      visibility: hidden;
    }
    .main.open > :global(.pane) {
      visibility: visible;
    }
  }
  @media (max-width: 520px) {
    .brand {
      flex: 1 1 100%;
    }
    .tabs {
      mask-image: linear-gradient(to right, #000 82%, transparent);
    }
    .filters {
      min-height: 0;
    }
    .ftoggle {
      display: inline-flex;
    }
    .fbody {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
      width: 100%;
    }
    .filters.collapsed .fbody {
      display: none;
    }
    .fbody .sp {
      display: none;
    }
  }
</style>
