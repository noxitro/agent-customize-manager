<script lang="ts">
  import Icon from './Icon.svelte';
  import { i18n, t, type Lang } from './i18n.svelte';
  import { keyboard, setLang } from './prefs.svelte';
  import type { QuitState, View } from './filters';

  let {
    view,
    onview,
    query = $bindable(''),
    placeholder,
    quit,
    onquit,
    onbackups,
    onhelp,
    ontolist,
    searchEl = $bindable(),
  }: {
    view: View;
    onview: (v: View) => void;
    query: string;
    placeholder: string;
    quit: QuitState;
    /** ブラウザで開いたときだけ(専用のウィンドウは閉じれば終わる) */
    onquit?: () => void;
    /** バックアップの一覧を開く */
    onbackups: () => void;
    /** 「見方」(画面の短い説明)を開く */
    onhelp: () => void;
    /** 検索欄で ↓ か Enter: 一覧の行へ移る */
    ontolist: () => void;
    searchEl?: HTMLInputElement;
  } = $props();

  function searchKey(e: KeyboardEvent) {
    // 変換中の Enter は確定に使う
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'ArrowDown' || e.key === 'Enter') {
      e.preventDefault();
      ontolist();
    }
  }

  const langs: { id: Lang; label: string }[] = [
    { id: 'ja', label: '日本語' }, // i18n-allow: 言語の自称(どちらの言語でも同じ名前で出す)
    { id: 'en', label: 'EN' },
  ];
</script>

<div class="bar">
  <h1 class="brand">{t('app.name')}</h1>

  <div class="views" role="group" aria-label={t('nav.view')}>
    {#each ['mine', 'explore'] as const as v (v)}
      <button type="button" class:on={view === v} aria-pressed={view === v} onclick={() => onview(v)}>
        {t(v === 'mine' ? 'nav.mine' : 'nav.explore')}
      </button>
    {/each}
  </div>

  <label class="search">
    <span class="vh">{t('search.label')}</span>
    <Icon name="search" />
    <input
      bind:this={searchEl}
      bind:value={query}
      type="search"
      {placeholder}
      autocomplete="off"
      spellcheck="false"
      onkeydown={searchKey}
    />
    <!-- 1 文字キーの近道を止めている間は、効かない / の印を出さない -->
    {#if keyboard.shortcuts}<kbd aria-hidden="true">/</kbd>{/if}
  </label>

  <div class="end">
    <!-- 1100px 以下は記号だけ(名前は title と読み上げに残す) -->
    <button type="button" class="pack-btn help" aria-haspopup="dialog" title={t('help.open')} onclick={onhelp}>
      <Icon name="help" size={14} /><span class="lbl">{t('help.open')}</span>
    </button>
    <button type="button" class="pack-btn bk" onclick={onbackups}>
      <Icon name="history" size={14} /><span class="bk-label">{t('bk.open')}</span>
    </button>
    <div class="lang" role="group" aria-label={t('lang.label')}>
      {#each langs as l (l.id)}
        <button
          type="button"
          lang={l.id}
          class:on={i18n.lang === l.id}
          aria-pressed={i18n.lang === l.id}
          onclick={() => setLang(l.id)}>{l.label}</button
        >
      {/each}
    </div>
    {#if onquit}
    <div class="quit">
      {#if quit === 'failed'}
        <span class="quit-msg" role="alert">{t('quit.failed')}</span>
      {/if}
      <button
        type="button"
        class="quit-btn"
        onclick={() => quit !== 'running' && onquit?.()}
        aria-disabled={quit === 'running'}
        aria-busy={quit === 'running'}
      >
        <Icon name="power" size={14} />
        {quit === 'running' ? t('quit.running') : t('quit')}
      </button>
    </div>
    {/if}
  </div>
</div>

<style>
  .bar {
    display: grid;
    grid-template-columns: auto auto minmax(220px, 480px) 1fr;
    align-items: center;
    gap: 16px;
    padding: 10px 20px 6px;
  }
  .brand {
    font-size: var(--fs-3);
    font-weight: 600;
    white-space: nowrap;
  }
  /* 2 択の切り替え: 溝の中で、選んだほうだけが白い面になる */
  .views,
  .lang {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: 8px;
    background: var(--badge);
  }
  .views button,
  .lang button {
    border: 0;
    border-radius: 6px;
    background: none;
    padding: 4px 14px;
    color: var(--ink-2);
    white-space: nowrap;
  }
  .lang button {
    padding: 2px 9px;
    font-size: var(--fs-1);
  }
  .views button:hover,
  .lang button:hover {
    color: var(--ink);
  }
  .views button.on,
  .lang button.on {
    background: var(--surface);
    color: var(--ink);
    font-weight: 600;
    box-shadow: 0 1px 2px rgb(20 24 31 / 18%);
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--surface);
    color: var(--ink-2);
  }
  .search:focus-within {
    border-color: var(--focus);
    box-shadow: 0 0 0 1px var(--focus);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    color: var(--ink);
    outline: none;
    text-overflow: ellipsis;
  }
  .search input::placeholder {
    color: var(--ink-3);
    text-overflow: ellipsis;
  }
  .search input::-webkit-search-cancel-button {
    filter: grayscale(1);
  }
  kbd {
    font: 600 var(--fs-1) / 1 var(--font);
    border: 1px solid var(--hair);
    border-radius: 4px;
    padding: 2px 6px;
    color: var(--ink-3);
  }
  .end {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
  }
  .lang {
    margin-left: 6px;
  }
  .quit {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .quit-msg {
    background: var(--warn-bg);
    color: var(--warn);
    border-radius: 6px;
    padding: 3px 8px;
    font-weight: 600;
  }
  .pack-btn,
  .quit-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--ink-2);
    white-space: nowrap;
  }
  .pack-btn:hover,
  .quit-btn:hover:not([aria-disabled='true']) {
    background: var(--badge);
    color: var(--ink);
  }
  .quit-btn[aria-disabled='true'] {
    cursor: progress;
    color: var(--ink-3);
  }

  @media (max-width: 1100px) {
    .bar {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }
    .brand,
    .help .lbl {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }
    .help {
      padding: 4px 8px;
    }
  }
  @media (max-width: 759px) {
    .bar {
      grid-template-columns: minmax(0, 1fr) auto auto;
      gap: 10px;
      padding: 10px 16px;
    }
    .brand {
      position: static;
      width: auto;
      height: auto;
      overflow: visible;
      clip-path: none;
      font-size: var(--fs-3);
      white-space: normal;
    }
    .views {
      grid-row: 2;
      grid-column: 1;
      justify-self: start;
    }
    .search {
      grid-row: 3;
      grid-column: 1 / -1;
    }
    kbd {
      display: none;
    }
    /* 狭い幅では、言語と終了を 1 段目、バックアップを 2 段目に置く */
    .end {
      display: contents;
    }
    .lang {
      grid-row: 1;
      grid-column: 2;
    }
    .quit {
      grid-row: 1;
      grid-column: 3;
      flex-direction: row-reverse;
    }
    /* 2 段目は「自分のもの/探索 … 見方(記号) バックアップ」 */
    .help {
      grid-row: 2;
      grid-column: 2;
      justify-self: end;
    }
    .pack-btn.bk {
      grid-row: 2;
      grid-column: 3;
      justify-self: end;
    }
    .quit-msg {
      position: absolute;
      top: 52px;
      right: 16px;
      z-index: 5;
    }
  }
</style>
