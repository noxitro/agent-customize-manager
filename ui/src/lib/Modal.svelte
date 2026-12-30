<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    labelledby,
    onescape,
    children,
  }: {
    labelledby: string;
    /** Esc で閉じる(閉じてよくないときは呼び出し側で無視する) */
    onescape: () => void;
    children: Snippet;
  } = $props();

  let box: HTMLDivElement | undefined = $state();
  /** 箱の中で最後に焦点のあった要素(焦点が箱の外へ出たら、ここへ戻す) */
  let lastInside: HTMLElement | null = null;

  const FOCUSABLE = 'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';

  const focusables = (b: HTMLElement) =>
    [...b.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null);

  /**
   * 開いている間は文書全体で受ける。焦点が body に落ちていても(背景のクリックなど)、
   * Esc で閉じられ、Tab で箱の中へ戻れる。Esc を受けるのはここ 1 か所だけ
   */
  function keydown(e: KeyboardEvent) {
    const b = box;
    if (!b) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onescape();
      return;
    }
    if (e.key !== 'Tab') return;
    // 焦点はこの箱の中を回る
    const items = focusables(b);
    if (!items.length) {
      e.preventDefault();
      b.focus();
      return;
    }
    const active = document.activeElement;
    // その向きにもう項目が無ければ、反対の端へ回す。見出し(tabindex=-1)のような項目でない要素からも、
    // 文書の順で前後を見る。箱の外(body など)からは端へ入る
    const ahead = (dir: number) =>
      active !== null && b.contains(active) && items.some((el) => active.compareDocumentPosition(el) & dir);
    if (e.shiftKey && !ahead(Node.DOCUMENT_POSITION_PRECEDING)) {
      e.preventDefault();
      items[items.length - 1].focus();
    } else if (!e.shiftKey && !ahead(Node.DOCUMENT_POSITION_FOLLOWING)) {
      e.preventDefault();
      items[0].focus();
    }
  }

  function focusin(e: FocusEvent) {
    if (e.target instanceof HTMLElement) lastInside = e.target;
  }

  /** 焦点が箱の外(背景のクリックで body など)へ出たら、箱の中へ戻す */
  function focusout(e: FocusEvent) {
    if (box && e.relatedTarget instanceof Node && box.contains(e.relatedTarget)) return;
    // 焦点の移り先が決まってから見る(閉じて箱が消えたとき、窓ごと焦点を失ったときは戻さない)
    setTimeout(() => {
      const b = box;
      if (!b?.isConnected || !document.hasFocus()) return;
      const a = document.activeElement;
      if (a && b.contains(a)) return;
      // 戻す先: 最後に焦点のあった要素 → 先頭の項目 → 箱(消えた・押せなくなった要素は飛ばす)
      for (const el of [lastInside, focusables(b)[0], b]) {
        if (!el?.isConnected || !b.contains(el)) continue;
        el.focus();
        if (document.activeElement === el) return;
      }
    });
  }
</script>

<svelte:document onkeydown={keydown} />

<div class="scrim">
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby={labelledby}
    tabindex="-1"
    bind:this={box}
    onfocusin={focusin}
    onfocusout={focusout}
  >
    {@render children()}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: start center;
    padding: 6vh 24px 24px;
    background: var(--scrim);
    overflow: auto;
    overscroll-behavior: contain;
  }
  .dialog {
    width: min(760px, 100%);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: var(--shadow-lg);
    padding: 16px 20px 18px;
  }
  .dialog:focus {
    outline: none;
  }
  @media (max-width: 759px) {
    .scrim {
      padding: 0;
      background: var(--surface);
    }
    .dialog {
      width: 100%;
      min-height: 100%;
      border: 0;
      border-radius: 0;
      padding: 14px 16px 24px;
    }
  }
</style>
