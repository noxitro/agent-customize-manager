<script lang="ts">
  /**
   * URL の表示。ホスト名を 1 つのインラインの箱にして、行に入るときはホスト名の途中で折らない
   * (行より長いときだけ箱の中で折る)。コピーした文字は元の URL と同じ。
   * new URL() は使わない(伏せ字の ?… などが符号化されて、元の文字と変わるため)。
   */
  let { url, block = false }: { url: string; block?: boolean } = $props();
  const p = $derived(/^([a-z][a-z0-9+.-]*:\/\/)([^/?#]*)(.*)$/i.exec(url));
</script>

<!-- 選んでコピーした文字に空白が混ざらないよう、要素の間に空白を置かない -->
<span class="url" class:block translate="no">{#if p}{p[1]}<span class="host">{p[2]}</span>{p[3]}{:else}{url}{/if}</span>

<style>
  .url {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .block {
    display: block;
  }
  .host {
    display: inline-block;
    max-width: 100%;
  }
</style>
