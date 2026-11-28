<script lang="ts">
  import { t } from './i18n.svelte';
  import type { SwitchState } from './labels';

  let {
    id,
    state,
    label,
    disabled = false,
    reason,
    tabindex = 0,
    onchange,
  }: {
    /** 見える名前の <label for> から指すとき */
    id?: string;
    state: SwitchState;
    /** 読み上げる名前(状態は aria-checked と合わせて伝わる) */
    label: string;
    /** acm で切り替えられない、または確認中 */
    disabled?: boolean;
    /** 押せない理由(title と読み上げ) */
    reason?: string;
    tabindex?: number;
    onchange: () => void;
  } = $props();

  // role="switch" は「一部だけ」を表せないので、名前に添える
  const named = $derived(
    state === 'mixed' ? `${label}: ${t('state.partly')}` : state === 'unknown' ? `${label}: ${t('state.unknown')}` : label,
  );

  function click(e: MouseEvent) {
    // 行の「開く」に伝えない
    e.stopPropagation();
    if (!disabled) onchange();
  }

  function keydown(e: KeyboardEvent) {
    // Enter と Space はこのボタンのもの(行の操作に渡さない)
    if (e.key === 'Enter' || e.key === ' ') e.stopPropagation();
  }
</script>

<button
  {id}
  type="button"
  role="switch"
  class="sw {state}"
  aria-checked={state === 'on'}
  aria-label={disabled && reason ? `${named}: ${reason}` : named}
  aria-disabled={disabled}
  title={disabled ? reason : undefined}
  {tabindex}
  onclick={click}
  onkeydown={keydown}
>
  <span class="track" aria-hidden="true"><span class="knob"></span></span>
</button>

<style>
  .sw {
    display: inline-grid;
    place-items: center;
    width: 34px;
    height: 24px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink);
  }
  .track {
    position: relative;
    display: block;
    width: 30px;
    height: 16px;
    border: 1.5px solid currentColor;
    border-radius: 8px;
    transition: background-color 0.15s ease-out;
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    border: 1.5px solid currentColor;
    background: var(--label);
    transition: left 0.15s cubic-bezier(0.16, 1, 0.3, 1);
  }
  /* 有効: 墨で塗った溝、つまみは右 */
  .on .track {
    background: currentColor;
  }
  .on .knob {
    left: 16px;
    border-color: var(--label);
  }
  /* 無効: 破線の溝、つまみは左(色だけに頼らない) */
  .off .track {
    border-style: dashed;
  }
  /* 一部だけ有効: つまみは中央で塗る */
  .mixed .knob {
    left: 9px;
    background: currentColor;
  }
  /* 分からない: 点線の溝、つまみは中央 */
  .unknown .track {
    border-style: dotted;
  }
  .unknown .knob {
    left: 9px;
  }
  .sw:hover:not([aria-disabled='true']):not(.on) .track {
    background: var(--hover);
  }
  .sw:hover:not([aria-disabled='true']) .track {
    border-width: 2px;
  }
  .sw[aria-disabled='true'] {
    color: var(--ink-3);
    cursor: not-allowed;
  }
  .sw[aria-disabled='true'] .track {
    border-style: dashed;
  }
  /* 押せない有効: 溝を塗らず破線を見せ、つまみだけを塗る(色の濃さだけで区別しない) */
  .sw[aria-disabled='true'].on .track {
    background: none;
  }
  .sw[aria-disabled='true'].on .knob {
    background: currentColor;
    border-color: currentColor;
  }
  .sw:focus-visible {
    outline-offset: 0;
  }
</style>
