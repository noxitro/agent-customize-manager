<script lang="ts">
  type Name = 'search' | 'sort' | 'close' | 'refresh' | 'alert' | 'inbox' | 'compass' | 'power' | 'chevron' | 'filter' | 'file';
  let { name, size = 16 }: { name: Name; size?: number } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#if name === 'search'}
    <circle cx="7" cy="7" r="4.25" /><path d="M10.25 10.25 13.5 13.5" />
  {:else if name === 'sort'}
    <path d="M5 3v10M2.75 10.75 5 13l2.25-2.25M11 13V3M8.75 5.25 11 3l2.25 2.25" />
  {:else if name === 'close'}
    <path d="M4 4l8 8M12 4l-8 8" />
  {:else if name === 'refresh'}
    <path d="M13 8a5 5 0 1 1-1.46-3.54" /><path d="M13 2.75V5.5h-2.75" />
  {:else if name === 'alert'}
    <path d="M8 2.5 14 13H2L8 2.5Z" /><path d="M8 6.5v3M8 11.25v.01" />
  {:else if name === 'inbox'}
    <path d="M2.5 9.5 4 3.5h8l1.5 6v3h-11v-3Z" /><path d="M2.5 9.5h3.25l.75 1.5h3l.75-1.5h3.25" />
  {:else if name === 'compass'}
    <circle cx="8" cy="8" r="5.75" /><path d="m10.25 5.75-1.25 3.25-3.25 1.25 1.25-3.25 3.25-1.25Z" />
  {:else if name === 'power'}
    <path d="M8 2.5V8" /><path d="M4.82 4.5a4.75 4.75 0 1 0 6.36 0" />
  {:else if name === 'filter'}
    <path d="M2.5 4h11M4.75 8h6.5M7 12h2" />
  {:else if name === 'file'}
    <path d="M4 1.75h5.25L12 4.5v9.75H4V1.75Z" /><path d="M9 1.75V4.75h3M6 8h4M6 10.5h4" />
  {:else if name === 'chevron'}
    <path d="m4.5 6.25 3.5 3.5 3.5-3.5" />
  {/if}
</svg>

<style>
  .icon {
    flex: none;
    display: block;
  }
</style>
