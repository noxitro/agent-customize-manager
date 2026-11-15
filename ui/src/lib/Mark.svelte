<script lang="ts">
  import type { Via } from './types';

  /**
   * 読み込みの経路を形で表す記号(色に頼らない)。
   * 直接 ● / リンク ○ / 共有の置き場所 ◎ / プラグイン経由 ▲ / 読まない · / 未検出 /
   */
  let { via, size = 12 }: { via: Via | 'none' | 'missing'; size?: number } = $props();
</script>

<svg class="mark {via}" width={size} height={size} viewBox="0 0 12 12" aria-hidden="true" focusable="false">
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
</svg>

<style>
  .mark {
    display: block;
    flex: none;
  }
  .none,
  .missing {
    color: var(--ink-3);
  }
</style>
