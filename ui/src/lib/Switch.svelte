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
    width: 38px;
    height: 24px;
    padding: 0;
    border: 0;
    background: none;
  }
  /* 有効は青の溝でつまみは右、無効はグレーの溝でつまみは左(色だけに頼らない) */
  .track {
    position: relative;
    display: block;
    width: 32px;
    height: 18px;
    border-radius: 9px;
    background: var(--ink-3);
    transition: background-color 0.15s ease-out;
  }
  .knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: #fff;
    transition: left 0.15s cubic-bezier(0.16, 1, 0.3, 1);
  }
  .on .track {
    background: var(--accent);
  }
  .on .knob {
    left: 17px;
  }
  /* 一部だけ有効・分からない: つまみは中央。分からないほうは溝を塗らない */
  .mixed .track {
    background: var(--accent);
  }
  .mixed .knob,
  .unknown .knob {
    left: 10px;
  }
  .unknown .track {
    background: none;
    box-shadow: inset 0 0 0 1.5px var(--ink-3);
  }
  .unknown .knob {
    background: var(--ink-3);
  }
  .sw:hover:not([aria-disabled='true']) .track {
    filter: brightness(0.92);
  }
  .sw[aria-disabled='true'] {
    cursor: not-allowed;
  }
  .sw[aria-disabled='true'] .track {
    opacity: 0.45;
  }
  .sw:focus-visible {
    outline-offset: 0;
    border-radius: 6px;
  }
</style>
