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

  const FOCUSABLE = 'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onescape();
      return;
    }
    if (e.key !== 'Tab' || !box) return;
    // 焦点はこの箱の中を回る
    const items = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null);
    if (!items.length) return;
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (e.shiftKey && (active === first || active === box || !box.contains(active))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || !box.contains(active))) {
      e.preventDefault();
      first.focus();
    }
  }
</script>

<div class="scrim">
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby={labelledby}
    tabindex="-1"
    bind:this={box}
    onkeydown={keydown}
  >
    {@render children()}
  </div>
</div>

<style>
  /* 影ではなく、画面全体を包装の色で覆って前に出す */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: start center;
    padding: 6vh 24px 24px;
    background: color-mix(in srgb, var(--pack) 88%, transparent);
    overflow: auto;
    overscroll-behavior: contain;
  }
  .dialog {
    width: min(760px, 100%);
    background: var(--label);
    border: 3px solid var(--rule);
    padding: 16px 20px 18px;
  }
  .dialog:focus {
    outline: none;
  }
  @media (max-width: 759px) {
    .scrim {
      padding: 0;
      background: var(--label);
    }
    .dialog {
      width: 100%;
      min-height: 100%;
      border: 0;
      padding: 14px 16px 24px;
    }
  }
</style>
