<script lang="ts">
  import type { Via } from './types';

  /**
   * 読み込みの経路を形で表す記号(色に頼らない)。
   * 直接 ● / リンク ○ / 共有の置き場所 ◎ / プラグイン経由 ▲ / 読まない · / 未検出 /
   * state を渡すと、記号の 2px 下に状態の線を描く(一覧の行と同じ線の言葉): off は破線(記号は淡墨)、
   * unknown は点線、on は線なし。どれでも箱の高さは同じにして、行の中の位置をそろえる。
   */
  let {
    via,
    size = 12,
    state,
  }: { via: Via | 'none' | 'missing'; size?: number; state?: 'on' | 'off' | 'unknown' } = $props();

  const height = $derived(state ? (size * 16) / 12 : size);
</script>

<svg
  class="mark {via}"
  class:dim={state === 'off'}
  width={size}
  {height}
  viewBox={state ? '0 0 12 16' : '0 0 12 12'}
  aria-hidden="true"
  focusable="false"
>
  {#if via === 'direct'}
    <circle cx="6" cy="6" r="4.6" fill="currentColor" />
  {:else if via === 'link'}
    <circle cx="6" cy="6" r="4.1" fill="none" stroke="currentColor" stroke-width="1.6" />
  {:else if via === 'shared'}
    <circle cx="6" cy="6" r="4.6" fill="none" stroke="currentColor" stroke-width="1.3" />
    <circle cx="6" cy="6" r="2" fill="currentColor" />
  {:else if via === 'plugin'}
    <path d="M6 1.4 10.9 10.2H1.1z" fill="currentColor" />
  {:else if via === 'none'}
    <circle cx="6" cy="6" r="1.1" fill="currentColor" />
  {:else}
    <path d="M3 10 9 2" stroke="currentColor" stroke-width="1.2" />
  {/if}
  {#if state === 'off'}
    <!-- 長い破線 2 本(そのハーネスで無効) -->
    <path d="M0 15H12" stroke="currentColor" stroke-width="2" stroke-dasharray="4 2" />
  {:else if state === 'unknown'}
    <!-- 丸い点 4 つ(状態不明。CSS の 2px dotted に近い) -->
    <path d="M1 15H11" stroke="currentColor" stroke-width="2" stroke-dasharray="0 3" stroke-linecap="round" />
  {/if}
</svg>

<style>
  .mark {
    display: block;
    flex: none;
  }
  .none,
  .missing,
  .dim {
    color: var(--ink-3);
  }
</style>
