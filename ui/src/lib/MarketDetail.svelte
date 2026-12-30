<script lang="ts">
  import Icon from './Icon.svelte';
  import Url from './Url.svelte';
  import { AuthError, fetchMarketDetail } from './api';
  import { fmtCount, fmtDateLong, fmtDateTime, t } from './i18n.svelte';
  import { displayName, setDescription } from './market.svelte';
  import { tx } from './text';
  import type { MarketDetail, MarketItem } from './types';

  let {
    item,
    overlay = false,
    onclose,
    onauth,
  }: {
    item: MarketItem;
    overlay?: boolean;
    onclose?: () => void;
    onauth: () => void;
  } = $props();

  let heading: HTMLHeadingElement | undefined = $state();
  let expanded = $state(false);
  let detail = $state<{ status: 'closed' | 'loading' | 'open' | 'error'; data?: MarketDetail }>({ status: 'closed' });

  const LONG = 220;
  const desc = $derived((detail.data?.description || item.description).trim());
  const long = $derived(desc.length > LONG);

  // 要求ごとに番号を振り、別の掲載に移った後に届いた応答は捨てる
  let request = 0;
  let lastId = '';
  $effect.pre(() => {
    if (item.id !== lastId) {
      lastId = item.id;
      request++;
      expanded = false;
      detail = { status: 'closed' };
    }
  });

  $effect(() => {
    if (overlay && heading) heading.focus();
  });

  async function toggleDetail() {
    const mine = ++request;
    if (detail.status === 'open' || detail.status === 'loading') {
      detail = { status: 'closed', data: detail.data };
      return;
    }
    detail = { status: 'loading' };
    try {
      const data = await fetchMarketDetail(item.id);
      if (mine !== request) return;
      detail = { status: data.text != null ? 'open' : 'error', data };
      setDescription(item.id, data.description);
    } catch (e) {
      if (e instanceof AuthError) return onauth();
      if (mine === request) detail = { status: 'error' };
    }
  }

  const kindLabel = $derived(t(`mkind.${item.kind}`));
</script>

<article class="label" class:overlay aria-labelledby="mdetail-title">
  {#if overlay}
    <button type="button" class="back" onclick={onclose}>
      <Icon name="back" size={14} />{t('detail.back')}
    </button>
  {/if}

  <header>
    <h2 id="mdetail-title" bind:this={heading} tabindex="-1" translate="no">{displayName(item)}</h2>
    {#if desc}
      <p class="desc" class:clamp={long && !expanded} id="mdetail-desc">{desc}</p>
      {#if long}
        <button type="button" class="link" aria-expanded={expanded} aria-controls="mdetail-desc" onclick={() => (expanded = !expanded)}>
          {expanded ? t('detail.less') : t('detail.more')}
        </button>
      {/if}
    {:else if item.hasDetail}
      <p class="desc quiet">{t('mdetail.noDesc')}</p>
    {/if}
  </header>

  <dl class="kv">
    <dt>{t('mdetail.installed')}</dt>
    <dd>
      {#if item.installed === 'yes'}
        <span class="st yes">{t('minst.yes')}</span>
        <p class="note">{t('mdetail.yesNote')}</p>
      {:else if item.installed === 'sameName'}
        <span class="st same">{t('minst.sameName')}</span>
        <p class="note">{t('mdetail.sameNameNote')}</p>
      {:else}
        <span class="st none">{t('minst.no')}</span>
      {/if}
    </dd>

    <dt>{t('mdetail.kind')}</dt>
    <dd>{kindLabel}{#if item.deprecated}<span class="sep">{t('sep.dot').trim()}</span><span class="dep">{t('mitem.deprecated')}</span>{/if}</dd>

    <dt>{t('mdetail.source')}</dt>
    <dd>{t(`msrc.${item.source}`)}</dd>

    <dt>{t('mdetail.catalog')}</dt>
    <dd translate="no">{item.catalog}</dd>

    {#if displayName(item) !== item.name}
      <dt>{t('mdetail.name')}</dt>
      <dd class="path" translate="no">{item.name}</dd>
    {/if}

    {#if item.version}
      <dt>{t('mdetail.version')}</dt>
      <dd class="num" translate="no">{item.version}</dd>
    {/if}

    {#if item.author}
      <dt>{t('mdetail.author')}</dt>
      <dd translate="no">{item.author}</dd>
    {/if}

    {#if item.category}
      <dt>{t('mdetail.category')}</dt>
      <dd translate="no">{item.category}</dd>
    {/if}

    {#if item.updatedAt}
      <dt>{t('mdetail.updated')}</dt>
      <dd class="num">{fmtDateLong(item.updatedAt) ?? item.updatedAt}</dd>
    {/if}

    {#if item.installs != null}
      <dt>{t('mdetail.installs')}</dt>
      <dd class="num">{fmtCount(item.installs)}</dd>
    {/if}

    {#if item.mcp && (item.mcp.remotes?.length || item.mcp.packages?.length)}
      <dt>{t('mdetail.connect')}</dt>
      <dd>
        <!-- 縦に積む(項目名が上、中身が下)。URL と識別子は外側の欄の幅をすべて使い、ホスト名の途中で折らない -->
        <dl class="sub stack">
          {#each item.mcp.remotes ?? [] as r, i (i)}
            <dt>{t('mdetail.remote')}</dt>
            <dd><span class="tag">{r.transport}</span>{#if r.url}<Url url={r.url} block />{/if}</dd>
          {/each}
          {#each item.mcp.packages ?? [] as p, i (i)}
            <dt>{t('mdetail.package')}</dt>
            <dd>
              <span class="tag">{p.registry}</span>{#if p.transport}<span class="quiet-inline">{p.transport}</span>{/if}
              <span class="path ident" translate="no">{p.identifier}{p.version ? `@${p.version}` : ''}</span>
            </dd>
          {/each}
        </dl>
      </dd>
    {/if}

    {#if item.path}
      <dt>{t('mdetail.path')}</dt>
      <dd class="path" translate="no">{item.path}</dd>
    {/if}

    {#if item.links?.length}
      <dt>{t('mdetail.links')}</dt>
      <dd>
        <ul class="links">
          {#each item.links as l (l.url)}
            <li>
              <a href={l.url} target="_blank" rel="noopener noreferrer">
                <span class="lk">{t(`mlink.${l.kind}`)}</span><Icon name="external" size={12} /><span class="vh">{t('mlink.external')}</span>
              </a>
              <span class="url-line"><Url url={l.url} block /></span>
            </li>
          {/each}
        </ul>
      </dd>
    {/if}

    {#if item.hasDetail}
      <dt>SKILL.md</dt>
      <dd>
        <button type="button" class="link file" aria-expanded={detail.status === 'open'} onclick={toggleDetail}>
          <Icon name="file" size={14} />
          {detail.status === 'open' ? t('mdetail.skillHide') : t('mdetail.skillShow')}
        </button>
        {#if detail.status === 'closed'}<p class="note">{t('mdetail.skillNote')}</p>{/if}
      </dd>
    {/if}
  </dl>

  {#if detail.status === 'loading'}
    <p class="content-msg" role="status">{t('mdetail.skillLoading')}</p>
  {:else if detail.status === 'error'}
    <p class="content-msg err" role="alert">{tx(detail.data?.message) || t('mdetail.skillError')}</p>
  {:else if detail.status === 'open' && detail.data?.text != null}
    <section class="content" aria-label="SKILL.md">
      <p class="content-head">
        <span>{detail.data.file ?? 'SKILL.md'}</span>
        {#if detail.data.fetchedAt}<span class="when num">{t('mdetail.asOf', { date: fmtDateTime(detail.data.fetchedAt) })}</span>{/if}
      </p>
      {#if tx(detail.data.message)}<p class="note">{tx(detail.data.message)}</p>{/if}
      {#if detail.data.truncated}<p class="note">{t('content.truncated')}</p>{/if}
      <pre>{detail.data.text}</pre>
    </section>
  {/if}

  <footer class="actions">
    <button type="button" disabled aria-describedby="install-later">
      <Icon name="lock" size={13} />{t('mdetail.install')}
    </button>
    <p class="note" id="install-later">{t('mdetail.installNote')}</p>
  </footer>
</article>

<style>
  .label {
    background: var(--surface);
    border: 1px solid var(--hair);
    border-radius: 10px;
    box-shadow: var(--shadow);
    padding: 16px 18px 18px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .overlay {
    border: 0;
    border-radius: 0;
    box-shadow: none;
    min-height: 100%;
    padding: 12px 16px 24px;
  }
  .back {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 0;
    background: none;
    padding: 6px 0;
    margin-bottom: 8px;
    font-weight: 600;
    color: var(--ink-2);
  }
  header {
    border-bottom: 1px solid var(--hair);
    padding-bottom: 10px;
  }
  h2 {
    font-size: var(--fs-5);
    font-weight: 700;
    line-height: 1.15;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  h2:focus {
    outline: none;
  }
  .desc {
    margin-top: 4px;
    color: var(--ink-2);
    max-width: 65ch;
    overflow-wrap: anywhere;
  }
  .desc.quiet {
    color: var(--ink-3);
  }
  .desc.clamp {
    display: -webkit-box;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .link {
    border: 0;
    background: none;
    padding: 4px 0;
    color: var(--accent-text);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .link:hover {
    text-decoration-thickness: 2px;
  }
  .file {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .kv {
    display: grid;
    grid-template-columns: 96px 1fr;
  }
  .kv > dt,
  .kv > dd {
    padding: 7px 0;
    border-bottom: 1px solid var(--hair);
  }
  .kv > dt {
    font-weight: 600;
    color: var(--ink-2);
    padding-right: 8px;
  }
  .kv > dd {
    padding-left: 12px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .path {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 600;
  }
  .st.yes {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.same {
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.none {
    font-weight: 400;
    color: var(--ink-2);
  }
  .dep {
    font-weight: 600;
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .sep {
    color: var(--ink-3);
    margin: 0 4px;
  }
  .note {
    color: var(--ink-2);
    font-size: var(--fs-1);
    margin-top: 4px;
    max-width: 65ch;
  }
  .sub {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 12px;
  }
  .sub dt {
    color: var(--ink-2);
  }
  .sub dd {
    min-width: 0;
  }
  .sub.stack {
    grid-template-columns: minmax(0, 1fr);
    row-gap: 2px;
  }
  .sub.stack dt:not(:first-child) {
    border-top: 1px solid var(--hair);
    margin-top: 4px;
    padding-top: 4px;
  }
  .tag {
    display: inline-block;
    font-size: var(--fs-1);
    font-weight: 600;
    border: 1px solid var(--hair);
    padding: 0 4px;
    margin-right: 6px;
    border-radius: 4px;
  }
  .quiet-inline {
    color: var(--ink-2);
    font-size: var(--fs-1);
  }
  .ident {
    display: block;
  }
  .links li + li {
    margin-top: 4px;
  }
  .links a {
    display: inline-flex;
    align-items: center;
    min-height: 24px;
    gap: 4px;
    color: var(--accent-text);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .links a:hover {
    text-decoration-thickness: 2px;
  }
  .url-line {
    display: block;
    color: var(--ink-2);
  }
  .content-msg {
    padding: 10px 0;
    color: var(--ink-2);
  }
  .content-msg.err {
    color: var(--warn);
  }
  .content {
    margin-top: 12px;
    border-top: 1px solid var(--line);
    padding-top: 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .content-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-weight: 600;
    margin-bottom: 6px;
  }
  .content-head .when {
    font-weight: 400;
    color: var(--ink-2);
  }
  /* 中身は詳細の 1 本のスクロールで読む(pre の中ではスクロールしない) */
  pre {
    margin: 0;
    background: var(--pre);
    border: 1px solid var(--hair);
    padding: 10px 12px;
    font: var(--fs-1) / 1.6 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    border-radius: 6px;
  }
  .actions {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .actions button {
    width: 100%;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 7px 10px;
    border: 1px solid var(--hair);
    background: none;
    color: var(--ink-3);
    font-weight: 600;
    border-radius: 6px;
  }
  .actions button:disabled {
    cursor: not-allowed;
  }
</style>
