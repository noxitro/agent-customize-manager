<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { AuthError, fetchBackups } from './api';
  import { fmtDateTime, t, type Key } from './i18n.svelte';
  import { tx } from './text';
  import type { Backup } from './types';

  let {
    onclose,
    onrestore,
    onauth,
  }: {
    onclose: () => void;
    /** 「この時点に戻す」: 確認の画面へ(戻す計画を作る) */
    onrestore: (b: Backup) => void;
    onauth: () => void;
  } = $props();

  let load = $state<'loading' | 'ready' | 'error'>('loading');
  let list = $state<Backup[]>([]);
  let headingEl: HTMLHeadingElement | undefined = $state();

  async function reload() {
    load = 'loading';
    try {
      list = (await fetchBackups()).backups;
      load = 'ready';
    } catch (e) {
      if (e instanceof AuthError) return onauth();
      load = 'error';
    }
  }

  const statusKey = (s: string): Key =>
    s === 'applied' ? 'bk.st.applied' : s === 'rolledBack' ? 'bk.st.rolledBack' : s === 'failed' ? 'bk.st.failed' : 'bk.st.pending';
  const KIND: Record<Backup['kind'], Key> = {
    toggle: 'bk.kind.toggle',
    restore: 'bk.kind.restore',
    update: 'bk.kind.update',
    market: 'bk.kind.market',
  };

  onMount(async () => {
    await tick();
    headingEl?.focus();
    await reload();
  });
</script>

<Modal labelledby="bk-title" onescape={onclose}>
  <header>
    <h2 id="bk-title" bind:this={headingEl} tabindex="-1">{t('bk.title')}</h2>
    <p class="sub">{t('bk.note')}</p>
  </header>

  <div class="body" aria-busy={load === 'loading'}>
    {#if load === 'loading'}
      <p class="msg" role="status">{t('bk.loading')}</p>
    {:else if load === 'error'}
      <div class="alert" role="alert"><Icon name="alert" size={15} /><p>{t('bk.error')}</p></div>
      <button type="button" class="plain" onclick={reload}>{t('list.retry')}</button>
    {:else if list.length === 0}
      <p class="msg">{t('bk.empty')}</p>
    {:else}
      <ol class="list">
        {#each list as b (b.id)}
          <li>
            <div class="head">
              <span class="when num">{fmtDateTime(b.createdAt)}</span>
              <span class="kind">{t(KIND[b.kind])}</span>
              <span class="status" class:dashed={b.status !== 'applied'}>{t(statusKey(b.status))}</span>
            </div>
            <p class="title">{tx(b.title)}</p>
            {#if b.git}
              <!-- git の更新: ファイルは写さず、作業ツリーと元のコミットだけを記録する(戻すのは reset --keep) -->
              <p class="git">
                <span>{t('cf.upd.worktree')}</span>
                <span class="path" translate="no">{b.git.toplevel}</span>{#if b.git.branch}<span class="dot">{t('sep.dot')}</span><span
                    class="path"
                    translate="no">{b.git.branch}</span
                  >{/if}<span class="dot">{t('sep.dot')}</span><span class="path num" translate="no">{b.git.from}..{b.git.to}</span>
              </p>
            {/if}
            {#if b.files.length}
              <ul class="paths">
                {#each b.files as f, i (i)}<li class="path" translate="no">{f}</li>{/each}
              </ul>
            {:else if b.kept?.length}
              <!-- 公式の CLI での更新: CLI が書き換える前のファイルを記録のために写したが、acm はそこから戻さない(files は空) -->
              <p class="none">{t('bk.copiesOnly')}</p>
              <ul class="paths">
                {#each b.kept as f, i (i)}<li class="path" translate="no">{f}</li>{/each}
              </ul>
            {:else if b.kind === 'update' || b.kind === 'market' || b.git}
              <p class="none">{t('bk.noFiles')}</p>
            {/if}
            <p class="where"><span>{t('bk.where')}</span> <span class="path" translate="no">{b.dir}</span></p>
            {#if b.git && b.status === 'applied' && b.restorable !== false}
              <!-- git で戻せる条件(reset --keep・早送りのやり直し)を、押す前に言う(PRODUCT.md の「戻せる」の例外) -->
              <p class="none">{t(b.git.restoreBy === 'merge' ? 'bk.gitRedo' : 'bk.gitUndo')}</p>
            {/if}
            {#if b.kind === 'market'}
              <!-- marketplace の追加・削除は acm では戻せない: 「戻す」は出さず、理由だけを出す -->
              <p class="why">{tx(b.reason) || t('bk.mktReason')}</p>
            {:else if b.status === 'applied' && b.restorable === false}
              <!-- acm では戻せない記録(公式の CLI による更新など): 押せなくし、理由を添える -->
              <button type="button" class="plain" disabled aria-describedby="bk-why-{b.id}">
                <Icon name="history" size={14} />{t('bk.restore')}
              </button>
              <p class="why" id="bk-why-{b.id}">{tx(b.reason) || t('cf.err.notRestorable')}</p>
            {:else if b.status === 'applied'}
              <button type="button" class="plain" onclick={() => onrestore(b)}>
                <Icon name="history" size={14} />{t('bk.restore')}
              </button>
            {/if}
          </li>
        {/each}
      </ol>
    {/if}
  </div>

  <footer class="actions">
    <button type="button" class="plain" onclick={onclose}>{t('cf.close')}</button>
  </footer>
</Modal>

<style>
  header {
    border-bottom: 1px solid var(--hair);
    padding-bottom: 8px;
  }
  h2 {
    font-size: var(--fs-5);
    font-weight: 700;
    line-height: 1.15;
  }
  h2:focus {
    outline: none;
  }
  .sub {
    margin-top: 4px;
    color: var(--ink-2);
  }
  .msg {
    padding: 14px 0;
    color: var(--ink-2);
  }
  .alert {
    display: flex;
    gap: 10px;
    margin: 12px 0 4px;
    padding: 8px 12px;
    background: var(--warn-bg);
    color: var(--warn);
    border: 1px solid currentColor;
    font-weight: 600;
    border-radius: 6px;
  }
  .alert :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .list > li {
    padding: 10px 0;
    border-bottom: 1px solid var(--line);
  }
  /* 最後の項目は、下の中線(操作の区切り)だけで閉じる */
  .list > li:last-child {
    border-bottom: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    align-items: baseline;
  }
  .when {
    font-weight: 600;
  }
  .kind {
    color: var(--ink-2);
    font-size: var(--fs-1);
  }
  .status {
    margin-left: auto;
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .dashed {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .title {
    margin-top: 2px;
    overflow-wrap: anywhere;
  }
  .paths {
    margin-top: 4px;
  }
  .path {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .paths .path {
    color: var(--ink-2);
  }
  .where {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  /* git の更新の記録: 作業ツリー・枝・コミットの範囲(区切りの所で折り返す) */
  .git {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .git > span:first-child {
    margin-right: 6px;
  }
  .git .path {
    color: var(--ink);
  }
  .dot {
    color: var(--ink-3);
  }
  .none {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .plain {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 5px 14px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover:not(:disabled) {
    background: var(--hover);
  }
  .plain:disabled {
    cursor: not-allowed;
    border-color: var(--hair);
    color: var(--ink-3);
  }
  .why {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
    max-width: 65ch;
  }
  .actions {
    padding-top: 6px;
    border-top: 1px solid var(--line);
  }
</style>
