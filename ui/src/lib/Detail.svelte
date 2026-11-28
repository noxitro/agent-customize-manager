<script lang="ts">
  import Icon from './Icon.svelte';
  import Mark from './Mark.svelte';
  import Switch from './Switch.svelte';
  import Url from './Url.svelte';
  import { AuthError, fetchContent } from './api';
  import { fmtDate, t } from './i18n.svelte';
  import { hasUpdate, isDisabled, isPartlyOff, isUnknownState, sourceLabel, switchableReaders, switchState } from './labels';
  import { textKey, tx, type Text } from './text';
  import { HARNESS_NAME, HARNESS_ORDER, type Asset, type AssetContent, type Harness, type HarnessId } from './types';

  let {
    asset,
    harnesses,
    overlay = false,
    onclose,
    onauth,
    ontoggle,
    busy = false,
  }: {
    asset: Asset;
    harnesses: Harness[];
    overlay?: boolean;
    onclose?: () => void;
    onauth: () => void;
    /** 切り替えの確認を開く(harnesses を省くと、切り替えられるハーネスすべて) */
    ontoggle: (enabled: boolean, harnesses?: HarnessId[]) => void;
    /** 確認の画面が開いている */
    busy?: boolean;
  } = $props();

  let heading: HTMLHeadingElement | undefined = $state();
  let expanded = $state(false);
  let content = $state<{ status: 'closed' | 'loading' | 'open' | 'error'; data?: AssetContent }>({ status: 'closed' });

  const LONG = 160;
  const desc = $derived(asset.description.trim());
  const long = $derived(desc.length > LONG);
  const off = $derived(isDisabled(asset));
  const unk = $derived(isUnknownState(asset));
  const detected = (id: HarnessId) => harnesses.find((h) => h.id === id)?.detected ?? false;
  const readerOf = (id: HarnessId) => asset.readers.find((r) => r.harness === id);

  // 中身の要求ごとに番号を振り、閉じた後や別の資産に移った後に届いた応答は捨てる
  let request = 0;

  // 別の資産に切り替わったら、たたみ・中身の表示を戻す
  let lastId = '';
  $effect.pre(() => {
    if (asset.id !== lastId) {
      lastId = asset.id;
      request++;
      expanded = false;
      content = { status: 'closed' };
    }
  });

  $effect(() => {
    if (overlay && heading) heading.focus();
  });

  async function toggleContent() {
    const mine = ++request;
    if (content.status === 'open' || content.status === 'loading') {
      content = { status: 'closed' };
      return;
    }
    content = { status: 'loading' };
    try {
      const data = await fetchContent(asset.id);
      if (mine === request) content = { status: 'open', data };
    } catch (e) {
      if (e instanceof AuthError) return onauth();
      if (mine === request) content = { status: 'error' };
    }
  }

  const updateLine = $derived.by(() => {
    if (hasUpdate(asset)) return { flag: true, text: t('detail.updateAvailable') };
    if (asset.update === 'latest') return { flag: false, text: t('detail.latestChecked', { date: fmtDate(asset.checkedAt) }) };
    if (asset.update === 'unknown') return { flag: false, text: t('detail.unknownSource') };
    return { flag: false, text: t('detail.unchecked') };
  });

  const sw = $derived(switchableReaders(asset));
  const all = $derived(switchState(asset));
  const partly = $derived(isPartlyOff(asset));
  /** 切り替えられないハーネスの理由(同じ理由はまとめる。言語を切り替えてもまとまりが変わらないよう、日本語で比べる) */
  const reasons = $derived.by(() => {
    const out = new Map<string, { reason: Text | undefined; names: string[] }>();
    for (const r of asset.readers) {
      const key = textKey(r.reason);
      if (r.switchable || !key) continue;
      const g = out.get(key) ?? { reason: r.reason, names: [] };
      g.names.push(HARNESS_NAME[r.harness]);
      out.set(key, g);
    }
    return [...out].map(([key, g]) => ({ key, reason: tx(g.reason), names: g.names.join(t('sep.dot').trim()) }));
  });
  const onCount = $derived(sw.filter((r) => r.enabled === true).length);
  const disableNote = $derived(
    onCount === 1
      ? t('detail.disableNoteOne', { name: HARNESS_NAME[sw.find((r) => r.enabled === true)!.harness] })
      : t('detail.disableNote', { n: onCount }),
  );
  const stateOf = (v: boolean | null) => (v === true ? 'on' : v === false ? 'off' : 'unknown') as 'on' | 'off' | 'unknown';
  /** 更新元が GitHub の owner/repo と分かるときだけ、そこへのリンクを出す */
  const repo = $derived(
    asset.source.kind === 'github' && /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(asset.source.label) ? asset.source.label : null,
  );
</script>

<article class="label" class:overlay aria-labelledby="detail-title">
  {#if overlay}
    <button type="button" class="back" onclick={onclose}>
      <Icon name="back" size={14} />{t('detail.back')}
    </button>
  {/if}

  <header>
    <h2 id="detail-title" bind:this={heading} tabindex="-1" translate="no">{asset.name}</h2>
    {#if desc}
      <p class="desc" class:clamp={long && !expanded} id="detail-desc">{desc}</p>
      {#if long}
        <button type="button" class="link" aria-expanded={expanded} aria-controls="detail-desc" onclick={() => (expanded = !expanded)}>
          {expanded ? t('detail.less') : t('detail.more')}
        </button>
      {/if}
    {/if}
  </header>

  <dl class="kv">
    <dt>{t('detail.state')}</dt>
    <dd>
      <span class="st" class:dashed={off || partly} class:dotted={unk}>
        {asset.stashed ? t('state.stashed') : off ? t('state.disabled') : unk ? t('state.unknown') : partly ? t('state.partly') : t('state.enabled')}
      </span>
      <span class="sep">{t('sep.dot').trim()}</span>{t(`scope.${asset.scope}`)}
      {#if unk}<p class="note">{t('detail.stateUnknown')}</p>{/if}
    </dd>

    <dt>{t('col.readers')}</dt>
    <dd>
      <ul class="readers">
        {#each HARNESS_ORDER as h (h)}
          {@const r = readerOf(h)}
          {@const ok = detected(h)}
          <li class:dim={!r}>
            <Mark via={r ? r.via : ok ? 'none' : 'missing'} />
            <span class="who">
              <span class="hn">{HARNESS_NAME[h]}</span>
              <span class="via">{r ? t(`via.${r.via}`) : ok ? t('via.none') : t('harness.notDetected')}</span>
            </span>
            <span class="rs">
              {#if r}
                <span class="rstate" class:dashed={r.enabled === false} class:dotted={r.enabled == null}>
                  {r.enabled === true ? t('state.enabled') : r.enabled === false ? t('state.disabled') : t('state.unknown')}
                </span>
                <Switch
                  state={stateOf(r.enabled)}
                  label={t('sw.ariaOne', { name: asset.name, harness: HARNESS_NAME[h] })}
                  disabled={!r.switchable || busy}
                  reason={r.switchable ? t('sw.busy') : tx(r.reason) || t('sw.cannot')}
                  onchange={() => ontoggle(r.enabled !== true, [h])}
                />
              {/if}
            </span>
          </li>
        {/each}
      </ul>
      {#if reasons.length}
        <ul class="reasons">
          {#each reasons as x (x.key)}<li><b>{x.names}</b>: {x.reason}</li>{/each}
        </ul>
      {:else if sw.length > 1}
        <p class="note">{t('detail.switchHint')}</p>
      {/if}
    </dd>

    {#if asset.sharedRealPath}
      <dt>{t('detail.real')}</dt>
      <dd>{t('detail.realOneShort', { n: asset.readers.length })}</dd>
    {/if}

    {#if asset.project}
      <dt>{t('detail.project')}</dt>
      <dd class="path" translate="no">{asset.project}</dd>
    {/if}

    {#if asset.path}
      <dt>{t('detail.location')}</dt>
      <dd class="path" translate="no">{asset.path}</dd>
    {/if}

    {#if asset.mcp}
      {@const m = asset.mcp}
      <dt>{t('mcp.title')}</dt>
      <dd>
        <dl class="sub">
          <dt>{t('mcp.transport')}</dt>
          <dd>{m.transport}</dd>
          {#if m.command}<dt>{t('mcp.command')}</dt><dd class="path" translate="no">{m.command}</dd>{/if}
          {#if m.transport === 'stdio' || m.argCount != null}
            <dt>{t('mcp.args')}</dt>
            <dd>{m.argCount ? t('mcp.argsMasked', { n: m.argCount }) : t('mcp.none')}</dd>
          {/if}
          {#if m.url}<dt>{t('mcp.url')}</dt><dd><Url url={m.url} /></dd>{/if}
          {#if m.envKeys?.length}
            <dt>{t('mcp.env')}</dt>
            <dd><span class="keys">{#each m.envKeys as k (k)}<code>{k}</code>{/each}</span><span class="masked">{t('mcp.valuesMasked')}</span></dd>
          {/if}
          {#if m.headerKeys?.length}
            <dt>{t('mcp.headers')}</dt>
            <dd><span class="keys">{#each m.headerKeys as k (k)}<code>{k}</code>{/each}</span><span class="masked">{t('mcp.valuesMasked')}</span></dd>
          {/if}
          {#if m.configFile}<dt>{t('mcp.configFile')}</dt><dd class="path" translate="no">{m.configFile}</dd>{/if}
        </dl>
      </dd>
    {/if}

    <dt>{t('detail.source')}</dt>
    <dd>
      {#if repo}
        <a class="ext" href="https://github.com/{repo}" target="_blank" rel="noopener noreferrer" translate="no">
          {repo}<Icon name="external" size={12} /><span class="vh">{t('mlink.external')}</span>
        </a>
      {:else}
        {sourceLabel(asset, true)}
      {/if}
    </dd>

    <dt>{t('detail.update')}</dt>
    <dd><span class:flag={updateLine.flag}>{updateLine.text}</span></dd>

    {#if asset.warnings?.length}
      <dt>{t('detail.warnings')}</dt>
      <dd>
        <ul class="warn">
          {#each asset.warnings as w, i (i)}<li><Icon name="alert" size={14} /><span>{tx(w)}</span></li>{/each}
        </ul>
      </dd>
    {/if}

    {#if asset.contentFile && asset.kind !== 'mcp'}
      <dt>{t('detail.content')}</dt>
      <dd>
        <button type="button" class="link file" aria-expanded={content.status === 'open'} onclick={toggleContent}>
          <Icon name="file" size={14} />
          {content.status === 'open' ? t('content.hide') : t('content.show', { file: asset.contentFile })}
        </button>
      </dd>
    {/if}
  </dl>

  {#if content.status === 'loading'}
    <p class="content-msg" role="status">{t('content.loading')}</p>
  {:else if content.status === 'error'}
    <p class="content-msg err" role="alert">{t('content.error')}</p>
  {:else if content.status === 'open' && content.data}
    <section class="content" aria-label={content.data.file}>
      <p class="content-head"><span>{content.data.file}</span><span class="path">{content.data.path}</span></p>
      {#if content.data.truncated}<p class="note">{t('content.truncated')}</p>{/if}
      <pre>{content.data.text}</pre>
    </section>
  {/if}

  <footer class="actions">
    <div class="btns">
      {#if sw.length}
        <button type="button" class="go" disabled={busy} onclick={() => ontoggle(all !== 'on')}>
          {all === 'on' ? (sw.length > 1 ? t('detail.allOff') : t('detail.disable')) : sw.length > 1 ? t('detail.allOn') : t('detail.enable')}
        </button>
      {/if}
      <button type="button" class="later" disabled aria-describedby="not-yet">
        <Icon name="lock" size={13} />{t('detail.checkUpdate')}
      </button>
    </div>
    <p class="note" id="not-yet">
      {#if asset.stashed}{t('detail.stashedNote')}{:else if !sw.length}{t('detail.noSwitch')}{:else if all === 'on' && onCount}{disableNote}{/if}
      {t('detail.updateNotYet')}
    </p>
  </footer>
</article>

<style>
  /* 下の余白は、操作の欄の padding-bottom(10px)と合わせて 18px にする */
  .label {
    background: var(--label);
    border: 3px solid var(--rule);
    padding: 16px 18px 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .overlay {
    border: 0;
    min-height: 100%;
    padding: 12px 16px 8px;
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
    font-weight: 700;
    color: var(--ink-2);
  }
  header {
    border-bottom: var(--bar) solid var(--rule);
    padding-bottom: 10px;
  }
  h2 {
    font-size: var(--fs-5);
    font-weight: 900;
    line-height: 1.15;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  /* 重ねた詳細を開いたときに焦点を置く見出し(操作できる要素ではないので輪は出さない) */
  h2:focus {
    outline: none;
  }
  .desc {
    margin-top: 4px;
    color: var(--ink-2);
    max-width: 65ch;
  }
  .desc.clamp {
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .link {
    border: 0;
    background: none;
    padding: 4px 0;
    color: var(--ink);
    font-weight: 700;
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
    border-bottom: 1px solid var(--rule);
  }
  .kv > dt {
    font-weight: 800;
    border-right: 1px solid var(--rule);
    padding-right: 8px;
  }
  .kv > dd {
    padding-left: 12px;
    min-width: 0;
  }
  .path {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 800;
  }
  .dashed {
    border-bottom: 2px dashed currentColor;
  }
  .dotted {
    border-bottom: 2px dotted currentColor;
  }
  .sep {
    color: var(--ink-3);
    margin: 0 4px;
  }
  .note {
    color: var(--ink-2);
    font-size: var(--fs-1);
    margin-top: 4px;
  }
  .readers li {
    display: grid;
    grid-template-columns: 12px minmax(0, 1fr) auto;
    gap: 8px;
    align-items: center;
    min-height: 26px;
  }
  /* 名前と経路は 1 行に並べ、入らない幅では経路を下へ送る(名前は省略しない) */
  .who {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 8px;
    min-width: 0;
  }
  .readers .hn {
    white-space: nowrap;
  }
  .rs {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    min-width: 78px;
  }
  .rstate {
    font-size: var(--fs-1);
    font-weight: 700;
    white-space: nowrap;
  }
  .readers li.dim .rs {
    min-width: 0;
  }
  .reasons {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .reasons b {
    color: var(--ink);
  }
  .readers li.dim {
    color: var(--ink-3);
  }
  .via {
    font-size: var(--fs-1);
    color: var(--ink-2);
    white-space: nowrap;
  }
  .readers li.dim .via {
    color: inherit;
  }
  .ext {
    display: inline-flex;
    align-items: center;
    min-height: 24px;
    gap: 5px;
    font-weight: 700;
    overflow-wrap: anywhere;
  }
  .ext:hover {
    text-decoration-thickness: 2px;
  }
  .sub {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 3px 12px;
  }
  .sub dt {
    color: var(--ink-2);
  }
  .keys {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-right: 6px;
  }
  code {
    font-family: var(--mono);
    font-size: var(--fs-1);
    border: 1px solid var(--hair);
    padding: 0 4px;
  }
  .masked {
    display: block;
    color: var(--ink-2);
    font-size: var(--fs-1);
  }
  .flag {
    background: var(--flag);
    color: var(--flag-ink);
    font-weight: 800;
    padding: 0 6px;
  }
  .warn li {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    color: var(--warn);
  }
  .warn :global(svg) {
    margin-top: 3px;
    flex: none;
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
    border-top: var(--mid) solid var(--rule);
    padding-top: 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .content-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-weight: 800;
    margin-bottom: 6px;
  }
  .content-head .path {
    font-weight: 400;
    color: var(--ink-2);
    text-align: right;
  }
  pre {
    margin: 0;
    background: var(--pre);
    border: 1px solid var(--hair);
    padding: 10px 12px;
    font: var(--fs-1) / 1.6 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  /*
   * 中身は詳細の 1 本のスクロールで読む(pre の中ではスクロールしない)。操作の欄はスクロールする箱の下端に
   * 貼り付け、中身を開いても押し出されないようにする。区切りは上の中線だけで、影は付けない
   */
  .actions {
    position: sticky;
    bottom: 0;
    z-index: 1;
    background: var(--label);
    margin-top: 14px;
    padding-top: 12px;
    padding-bottom: 10px;
    border-top: var(--mid) solid var(--rule);
  }
  .btns {
    display: flex;
    gap: 8px;
  }
  .btns {
    flex-wrap: wrap;
  }
  .btns button {
    flex: 1 1 auto;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 7px 10px;
    font-weight: 700;
  }
  .go {
    border: 1.5px solid var(--rule);
    background: var(--label);
  }
  .go:hover:not(:disabled) {
    background: var(--ink);
    color: var(--label);
  }
  .go:disabled {
    cursor: progress;
    border-style: dashed;
    color: var(--ink-3);
  }
  .later {
    border: 1.5px dashed var(--ink-3);
    background: none;
    color: var(--ink-3);
  }
  .later:disabled {
    cursor: not-allowed;
  }
</style>
