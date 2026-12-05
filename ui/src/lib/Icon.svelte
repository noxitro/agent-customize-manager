<script lang="ts">
  type Name =
    | 'search'
    | 'close'
    | 'chevron'
    | 'power'
    | 'back'
    | 'file'
    | 'alert'
    | 'info'
    | 'help'
    | 'filter'
    | 'lock'
    | 'refresh'
    | 'external'
    | 'history'
    | 'update'
    | 'manage';
  let { name, size = 16 }: { name: Name; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  {#if name === 'search'}
    <circle cx="7" cy="7" r="4.5" /><path d="M10.4 10.4 14 14" />
  {:else if name === 'close'}
    <path d="M3.5 3.5l9 9M12.5 3.5l-9 9" />
  {:else if name === 'chevron'}
    <path d="M4 6l4 4 4-4" />
  {:else if name === 'power'}
    <path d="M8 2v6" /><path d="M4.6 4.2a5.5 5.5 0 1 0 6.8 0" />
  {:else if name === 'back'}
    <path d="M10 3.5 5.5 8l4.5 4.5" />
  {:else if name === 'file'}
    <path d="M4 1.75h5l3 3v9.5H4z" /><path d="M9 1.75v3h3" />
  {:else if name === 'alert'}
    <path d="M8 1.9 14.6 13.6H1.4z" /><path d="M8 6.2v3.4" /><path d="M8 11.6v.1" />
  {:else if name === 'info'}
    <circle cx="8" cy="8" r="6.2" /><path d="M8 7.2v3.6" /><path d="M8 5v.1" />
  {:else if name === 'help'}
    <circle cx="8" cy="8" r="6.2" /><path d="M6.3 6.3a1.8 1.8 0 1 1 2.5 1.6c-.5.3-.8.6-.8 1.2v.3" /><path d="M8 11.5v.1" />
  {:else if name === 'filter'}
    <path d="M2 3.5h12M4.5 8h7M7 12.5h2" />
  {:else if name === 'refresh'}
    <path d="M13 3.5v3.2H9.8" /><path d="M12.6 6.7A5.2 5.2 0 1 0 13.2 9.6" />
  {:else if name === 'external'}
    <path d="M9.5 2.5h4v4" /><path d="M13.5 2.5 7.5 8.5" /><path d="M12 9.5v4H2.5V4h4" />
  {:else if name === 'history'}
    <path d="M2.6 3.2v3h3" /><path d="M2.9 6.2A5.3 5.3 0 1 1 3 10" /><path d="M8 4.8V8l2.2 1.4" />
  {:else if name === 'update'}
    <!-- 更新を確認: 受け皿へ降りる矢印(再読み込みの丸い矢印と見分ける) -->
    <path d="M8 2.2v8" /><path d="M4.9 7.3 8 10.4l3.1-3.1" /><path d="M2.5 11.2v2.6h11v-2.6" />
  {:else if name === 'manage'}
    <!-- marketplace を管理: 3 本のつまみ(設定の記号。再取得の丸い矢印と見分ける) -->
    <path d="M2 4h3M8 4h6M2 8h7M12 8h2M2 12h1M6 12h8" /><circle cx="6.5" cy="4" r="1.5" /><circle cx="10.5" cy="8" r="1.5" /><circle
      cx="4.5"
      cy="12"
      r="1.5"
    />
  {:else if name === 'lock'}
    <rect x="3" y="7" width="10" height="7" /><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
  {/if}
</svg>
