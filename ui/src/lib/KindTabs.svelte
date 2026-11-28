<script lang="ts" generics="Id extends string">
  import { untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import { t } from './i18n.svelte';

  /** 包装の上の種類タブ。自分のもの(資産の種類)と探索(掲載の種類)で共用する */
  let {
    tabs,
    selected,
    onselect,
    label,
    summary,
    idPrefix,
    controls,
    onreload,
    reloading = false,
    keys = false,
    oncheck,
    checkState = 'idle',
    onstop,
    checkTitle,
  }: {
    /** flag: その種類の「更新あり」の件数(0 や未指定なら札を出さない) */
    tabs: { id: Id; label: string; count: number | null; flag?: number }[];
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
    /** 一覧を読み直す(渡したときだけ右端にボタンを出す) */
    onreload?: () => void;
    reloading?: boolean;
    /**
     * 数字キーで種類を開ける(App の近道)。各タブと再読み込みのボタンに aria-keyshortcuts を付ける。
     * 1 文字キーの近道を止めている間は false(効かないキーを読み上げさせない)
     */
    keys?: boolean;
    /**
     * 全体の更新の確認(渡したときだけ「再読み込み」の左に出す)。押したときだけ確かめる。
     * 1 文字キーは割り当てない(通信して GitHub の未認証の上限も減らすため。探索の「再取得」と同じ)
     */
    oncheck?: () => void;
    /** checking: 全体を確かめている / stopping: 止めている / busy: 1 件の確認が走っている(押せない) */
    checkState?: 'idle' | 'checking' | 'stopping' | 'busy';
    /** 確かめている間の「止める」(読み取りのうちは中断できる) */
    onstop?: () => void;
    /** 「更新を確認」の説明(どこへ何回問い合わせるか) */
    checkTitle?: string;
  } = $props();

  const running = $derived(checkState === 'checking' || checkState === 'stopping');
  let checkEl: HTMLButtonElement | undefined = $state();
  /** 「止める」に焦点があった(確認が終わってボタンが消えたら、焦点を「更新を確認」へ戻す) */
  let stopHadFocus = false;
  /** ボタンが消えたとき(移り先が無い)は覚えたままにする。利用者がほかへ移したときだけ忘れる */
  function stopBlur(e: FocusEvent) {
    if (e.relatedTarget) stopHadFocus = false;
  }
  $effect(() => {
    if (running || !stopHadFocus) return;
    stopHadFocus = false;
    if (document.activeElement === document.body || document.activeElement === null) checkEl?.focus();
  });

  function name(tab: { label: string; count: number | null; flag?: number }) {
    if (tab.count == null) return undefined;
    return tab.flag ? `${tab.label} ${tab.count}${t('sep.list')}${t('tab.updates', { n: tab.flag })}` : `${tab.label} ${tab.count}`;
  }

  const els: HTMLButtonElement[] = $state([]);
  let strip: HTMLDivElement | undefined = $state();

  /**
   * 選んでから利用者が帯を手で動かしていなければ true。タブの幅が変わったとき(件数が描かれた・検索で
   * 件数が変わった)に見せ直すのは、この間だけ(手で送って読んでいるほかの種類の件数を、打つたびに戻さない)
   */
  let auto = true;
  /** reveal() が最後に見た帯の位置。scroll の出来事がこの位置と違えば、手で動かしたとみなす */
  let lastSet = 0;
  /** 帯の幅(窓を狭めたかを、タブの幅の変化と分けて知る) */
  let stripWidth = -1;

  /**
   * 選んだタブを帯の見える位置へ送る。帯だけを横に動かす(scrollIntoView は文書まで動かす)。
   * 位置は矩形の差で測る(.tabs は position:static なので、offsetLeft の基準が帯にならない)
   */
  function reveal() {
    if (!strip) return;
    const el = els[tabs.findIndex((tab) => tab.id === selected)];
    if (el) {
      const s = strip.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      if (r.left < s.left) strip.scrollLeft += r.left - s.left;
      else if (r.right > s.right) strip.scrollLeft += r.right - s.right;
    }
    // 動かさなかったときも記録する(タブに焦点を当てたときにブラウザが送った分を、手の操作と取り違えない)
    lastSet = strip.scrollLeft;
  }

  function onscroll() {
    if (strip && Math.abs(strip.scrollLeft - lastSet) > 1) auto = false;
  }

  // 選んだときに見せる。焦点を当てずに選んだとき(保存した設定から戻した・行の上で数字キーを押した)も含む。
  // 依存は選んだタブだけ: タブの配列は検索の 1 文字や読み直しのたびに作り直されるので、それでは動かさない
  $effect(() => {
    void selected;
    if (!strip) return;
    auto = true;
    untrack(reveal);
  });

  // 帯の幅が変わったとき(窓を狭めた)は見せ直す。タブの幅が変わったとき(件数や文字が描かれた)は、
  // 選んでから手で動かしていない間だけ見せ直す
  $effect(() => {
    if (!strip) return;
    const ro = new ResizeObserver((entries) => {
      let resized = false;
      for (const e of entries) {
        if (e.target !== strip) continue;
        // 最初の通知(observe した直後)は幅の変化に数えない
        if (stripWidth >= 0 && e.contentRect.width !== stripWidth) resized = true;
        stripWidth = e.contentRect.width;
      }
      if (resized || auto) reveal();
    });
    ro.observe(strip);
    for (const el of els) if (el) ro.observe(el);
    return () => ro.disconnect();
  });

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
  <div class="tabs" role="tablist" aria-label={label} bind:this={strip} {onscroll}>
    {#each tabs as tab, i (tab.id)}
      <button
        bind:this={els[i]}
        type="button"
        role="tab"
        id="{idPrefix}-{tab.id}"
        aria-selected={selected === tab.id}
        aria-controls={controls}
        aria-label={name(tab)}
        aria-keyshortcuts={keys ? String(i + 1) : undefined}
        tabindex={selected === tab.id ? 0 : -1}
        class:on={selected === tab.id}
        onclick={() => onselect(tab.id)}
        onkeydown={(e) => onkeydown(e, i)}
      >
        {tab.label}{#if tab.count != null}<span class="n num">{tab.count}</span>{/if}{#if tab.flag}<span
            class="flag num"
            title={t('tab.updates', { n: tab.flag })}>{tab.flag}</span
          >{/if}
      </button>
    {/each}
  </div>
  <div class="side">
    {#if summary}<p class="all num">{summary}</p>{/if}
    {#if oncheck}
      <!-- 確かめている間は破線の枠で押せない(名前も「確認しています…」に替わる)。狭い幅では記号だけ -->
      <button
        bind:this={checkEl}
        type="button"
        class="pk"
        title={running ? t('tab.checking') : checkTitle}
        aria-disabled={checkState !== 'idle'}
        aria-busy={running}
        onclick={() => checkState === 'idle' && oncheck()}
      >
        <Icon name="update" size={14} /><span>{running ? t('tab.checking') : t('tab.checkAll')}</span>
      </button>
      {#if running && onstop}
        <button
          type="button"
          class="pk"
          title={t('tab.stopHint')}
          aria-disabled={checkState === 'stopping'}
          aria-busy={checkState === 'stopping'}
          onfocus={() => (stopHadFocus = true)}
          onblur={stopBlur}
          onclick={() => checkState === 'checking' && onstop()}
        >
          <Icon name="close" size={14} /><span>{checkState === 'stopping' ? t('tab.stopping') : t('tab.stop')}</span>
        </button>
      {/if}
    {/if}
    {#if onreload}
      <button
        type="button"
        class="pk reload"
        title={t('list.reloadHint')}
        aria-keyshortcuts={keys ? 'R' : undefined}
        aria-disabled={reloading}
        aria-busy={reloading}
        onclick={() => !reloading && onreload()}
      >
        <Icon name="refresh" size={14} /><span>{reloading ? t('list.reloading') : t('list.reload')}</span>
      </button>
    {/if}
  </div>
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
    min-width: 0;
    gap: 2px;
    overflow-x: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--pack-line) transparent;
  }
  .tabs button {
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
  .tabs button:hover {
    color: var(--pack-ink);
    background: var(--pack-deep);
  }
  .tabs button.on {
    background: var(--label);
    color: var(--ink);
  }
  .tabs button:focus-visible {
    outline-color: var(--pack-ink);
    outline-offset: -4px;
  }
  .tabs button.on:focus-visible {
    outline-color: var(--focus);
  }
  /* 黄色は「更新あり」だけ: その種類に片付ける対象が何件あるか */
  .flag {
    align-self: center;
    background: var(--flag);
    color: var(--flag-ink);
    padding: 0 5px;
    font-size: var(--fs-1);
    font-weight: 800;
    line-height: 1.4;
  }
  .side {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-bottom: 7px;
  }
  /* 包装の上のボタン(更新を確認・止める・再読み込み) */
  .pk {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 10px;
    border: 1.5px solid var(--pack-line);
    background: none;
    color: var(--pack-ink);
    font-weight: 700;
    white-space: nowrap;
  }
  .pk:hover:not([aria-disabled='true']) {
    background: var(--pack-deep);
    border-color: var(--pack-ink);
  }
  .pk:focus-visible {
    outline-color: var(--pack-ink);
  }
  .pk[aria-disabled='true'] {
    cursor: progress;
    border-style: dashed;
    color: var(--pack-ink-2);
  }
  .n {
    font-weight: 400;
    font-size: var(--fs-2);
  }
  /* 件数の要約とボタンの間は広めに空ける(ボタンどうしは 8px) */
  .all {
    color: var(--pack-ink-2);
    white-space: nowrap;
    margin-right: 6px;
  }
  /* 狭い幅では、件数の要約よりタブを優先する */
  @media (max-width: 1023px) {
    .all {
      display: none;
    }
  }
  @media (max-width: 759px) {
    .row {
      padding: 0 16px;
      gap: 8px;
    }
    .tabs button {
      padding: 8px 12px 9px;
    }
    .side {
      padding-bottom: 5px;
    }
    .side {
      gap: 6px;
    }
    .pk {
      padding: 5px 8px;
    }
    /* 狭い幅では記号だけ(名前は title と読み上げに残す) */
    .pk span {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }
  }
</style>
