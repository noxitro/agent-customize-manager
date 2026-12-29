<script lang="ts">
  import Icon from './Icon.svelte';
  import Mark from './Mark.svelte';
  import Switch from './Switch.svelte';
  import Url from './Url.svelte';
  import { AuthError, fetchContent } from './api';
  import { fmtDateTime, fmtDateTimeLong, t, type Key } from './i18n.svelte';
  import {
    canUpdate,
    isCliMethod,
    isDisabled,
    isPartlyOff,
    isUnknownState,
    sourceLabel,
    switchableReaders,
    switchState,
    updateLabel,
  } from './labels';
  import { textKey, tx, type Text } from './text';
  import { HARNESS_NAME, HARNESS_ORDER, type Asset, type AssetContent, type Harness, type HarnessId, type UpdateMethod } from './types';

  let {
    asset,
    harnesses,
    overlay = false,
    onclose,
    onauth,
    ontoggle,
    busy = false,
    parent,
    checking = 'idle',
    checkError = '',
    oncheck,
    onupdate,
    onopenplugin,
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
    /** プラグインに含まれるもの(viaPlugin)の親のプラグイン。更新の状態は親のものを写して出す */
    parent?: Asset;
    /** this: この資産を確かめている(全体の確認を含む)/ other: ほかの確認が走っている */
    checking?: 'idle' | 'this' | 'other';
    /** この資産の確認の要求が届かなかったときの文 */
    checkError?: string;
    /** この資産だけ更新を確認する(押したときだけ) */
    oncheck: () => void;
    /** 更新の確認の画面を開く */
    onupdate: () => void;
    /** 親のプラグインの行へ移る */
    onopenplugin: (id: string) => void;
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

  /**
   * 更新の段に出す資産。プラグインに含まれるものは親のプラグインの状態を写す(自分では「更新あり」にならない)。
   * 無効の資産の「更新あり」も、詳細には出す(一覧の黄色と件数には数えない)
   */
  const via = $derived(asset.updateInfo?.method === 'viaPlugin');
  const shown = $derived(via && parent ? parent : asset);
  const info = $derived(shown.updateInfo);
  const METHOD: Record<UpdateMethod, Key> = {
    skillLock: 'detail.upd.m.skillLock',
    git: 'detail.upd.m.git',
    claudePlugin: 'detail.upd.m.claudePlugin',
    copilotPlugin: 'detail.upd.m.copilotPlugin',
    viaPlugin: 'detail.viaPlugin',
  };
  /** 方法の 2 行目(訳さない): owner/repo・skills/x・ref / ホスト/パス・枝 / name@marketplace。折り返しは区切りの所で */
  const originParts = $derived([info?.origin, info?.pathInRepo, info?.gitRef].filter((v): v is string => !!v));
  const checkedDate = $derived(shown.checkedAt ? fmtDateTime(shown.checkedAt) : '');
  /** 「更新する」を出す(新しい版があり、acm が適用まで受け持つ方法のとき。公式の CLI のプラグインは確かめる前から) */
  const applyable = $derived(!via && canUpdate(asset));
  /** 確認か更新のボタンを出す(更新元不明・プラグインに含まれるものには出さない) */
  const updButton = $derived(!via && !!asset.updateInfo && (asset.updateInfo.canCheck || applyable));
  const updLabel = $derived(
    checking === 'this' ? t('detail.checking') : applyable ? t(updateLabel(asset.updateInfo?.method, 'detail')) : t('detail.checkUpdate'),
  );
  /** ボタンは 1 つの要素のまま名前を替える(確認の後に「更新する」に替わっても、焦点はボタンに残る) */
  function updAction() {
    if (busy || checking !== 'idle') return;
    if (applyable) onupdate();
    else oncheck();
  }
  /**
   * 操作の欄の注意: 更新するときは取得して見せること(git は、確認の画面を開くと git がコミットを取得して
   * .git に書くこと。公式の CLI は、確認の画面で実行するコマンド・持ち込まれうるもの・接続先を先に見せること。
   * 新しい版を確かめていなければ、すでに最新なら CLI は何も変えないこと(Copilot は、版が同じでも中身を入れ替える
   * ことがあること)も添える)、確認するときは通信の予告
   */
  const updNote = $derived.by(() => {
    if (!updButton || checking === 'this') return '';
    const m = asset.updateInfo?.method;
    if (!applyable) return tx(asset.updateInfo?.network);
    if (m === 'git') return t('detail.updateNoteGit');
    if (isCliMethod(m)) {
      // Copilot の CLI は、版が同じでもプラグインの中身を入れ替えることがある(何も変えない、とは言わない)
      const noop = t(m === 'copilotPlugin' ? 'detail.cliNoopCopilot' : 'detail.cliNoop');
      return asset.update === 'available' ? t('detail.updateNoteCli') : `${t('detail.updateNoteCli')}${t('sep.sentence')}${noop}`;
    }
    return t('detail.updateNote');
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
    <dd>
      {#if !asset.updateInfo}
        {t('detail.unknownSource')}
      {:else}
        {#if shown.update === 'available'}
          <p class="upd-state"><span class="flag">{t('detail.updateAvailable')}</span></p>
        {:else if shown.update === 'latest' && !tx(info?.problem)}
          <p class="upd-state st">{t('detail.latest')}</p>
        {/if}
        <!-- MCP の「接続」と同じ入れ子の表: 方法・手元・新しい版・確認・理由・手で実行するコマンド -->
        <dl class="sub upd">
          {#if via}
            <dt>{t('detail.upd.method')}</dt>
            <dd>
              {t('detail.viaPlugin')}
              {#if parent}<span class="block" translate="no">{parent.name}</span>{/if}
            </dd>
          {:else if asset.updateInfo.method}
            <dt>{t('detail.upd.method')}</dt>
            <dd>
              {t(METHOD[asset.updateInfo.method])}
              {#if originParts.length}
                <span class="block path" translate="no"
                  >{#each originParts as p, i (i)}{#if i}<span class="dot">{t('sep.dot')}</span>{/if}<span class="part">{p}</span>{/each}</span
                >
              {/if}
            </dd>
          {/if}
          {#if info?.current}
            <dt>{t('detail.upd.current')}</dt>
            <dd class="ver num" translate="no">{info.current}</dd>
          {/if}
          {#if shown.update === 'available' && info?.latest}
            <dt>{t('detail.upd.latest')}</dt>
            <dd class="ver num new" translate="no">{info.latest}</dd>
          {/if}
          {#if info}
            <dt>{t('detail.upd.checked')}</dt>
            <dd title={fmtDateTimeLong(shown.checkedAt)}>
              {#if tx(info.problem)}
                <span class="failed"><Icon name="alert" size={13} />{t('detail.upd.failed')}</span>
                <span class="block why">{tx(info.problem)}</span>
                {#if checkedDate}<span class="block quiet num">{checkedDate}</span>{/if}
              {:else if checkedDate}
                <!-- 補足(遅れているコミットの数・marketplace の写しの版)があれば、「新しい版は見つかりません」の代わりにそれを出す -->
                <span class="num">
                  {info.stale
                    ? t('filter.previousCheck', { date: checkedDate })
                    : shown.update === 'unchecked' && !tx(info.note)
                      ? t('detail.upd.noNewer', { date: checkedDate })
                      : checkedDate}
                </span>
                {#if tx(info.note)}<span class="block quiet">{tx(info.note)}</span>{/if}
              {:else if info.canCheck}
                <!-- 未確認は線を引かない薄墨の文字(点線は「状態不明」の意味) -->
                <span class="quiet">{t('detail.upd.never')}</span>
              {:else}
                <span class="quiet">{t('detail.upd.cannotCheck')}</span>
              {/if}
            </dd>
          {/if}
          {#if !via && tx(info?.reason)}
            <dt>{t('detail.upd.reason')}</dt>
            <dd>{tx(info?.reason)}</dd>
          {/if}
          {#if !via && info?.manual}
            <!-- コマンドは長いので、項目名を上に置いて表の幅いっぱいに出す -->
            <dt class="wide">{t('detail.manual')}</dt>
            <dd class="wide">
              <code class="cmd" translate="no">{info.manual}</code>
              <span class="block quiet"
                >{t('detail.manualNote')}{#if info.method === 'git'}{t('sep.sentence')}{t('detail.manualGit')}{/if}</span
              >
            </dd>
          {/if}
        </dl>
        {#if via && parent}<p class="note">{t('detail.viaPluginNote', { name: parent.name })}</p>{/if}
      {/if}
    </dd>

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
      {#if via && parent}
        <button type="button" class="go" disabled={busy} onclick={() => onopenplugin(parent.id)}>{t('detail.openPlugin')}</button>
      {:else if updButton}
        <!-- 普通のボタン(主ボタンは確認の画面にだけ置く)。確かめている間は破線の枠で押せない -->
        <button
          type="button"
          class="go"
          class:wait={checking !== 'idle'}
          aria-disabled={busy || checking !== 'idle'}
          aria-busy={checking === 'this'}
          aria-describedby={updNote ? 'detail-note-upd' : undefined}
          onclick={updAction}
        >
          <Icon name="update" size={13} />{updLabel}
        </button>
      {/if}
    </div>
    <p class="note">
      {#if asset.stashed}{t('detail.stashedNote')}{:else if !sw.length}{t('detail.noSwitch')}{:else if all === 'on' && onCount}{disableNote}{/if}
      <!-- 更新の注意は別の行(サーバーの通信の予告は句点で終わらないので、切り替えの注意とつなげない) -->
      {#if updNote}<span class="block" id="detail-note-upd">{updNote}</span>{/if}
    </p>
    {#if checkError}<p class="note err" role="alert"><Icon name="alert" size={13} />{checkError}</p>{/if}
  </footer>
</article>

<style>
  /* 下の余白は、操作の欄の padding-bottom(10px)と合わせて 18px にする */
  .label {
    background: var(--surface);
    border: 1px solid var(--hair);
    border-radius: 10px;
    box-shadow: var(--shadow);
    padding: 16px 18px 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .overlay {
    border: 0;
    border-radius: 0;
    box-shadow: none;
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
  }
  .path {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 600;
  }
  .dashed {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .dotted {
    box-shadow: inset 0 0 0 1px var(--line);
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
    font-weight: 600;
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
    color: var(--accent-text);
    font-weight: 600;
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
    border-radius: 4px;
  }
  .masked {
    display: block;
    color: var(--ink-2);
    font-size: var(--fs-1);
  }
  .flag {
    background: var(--flag);
    color: var(--flag-ink);
    font-weight: 600;
    padding: 0 8px;
    border-radius: 999px;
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
    border-radius: 6px;
  }
  /*
   * 中身は詳細の 1 本のスクロールで読む(pre の中ではスクロールしない)。操作の欄はスクロールする箱の下端に
   * 貼り付け、中身を開いても押し出されないようにする。区切りは上の中線だけで、影は付けない
   */
  .actions {
    position: sticky;
    bottom: 0;
    z-index: 1;
    background: var(--surface);
    margin-top: 14px;
    padding-top: 12px;
    padding-bottom: 10px;
    border-top: 1px solid var(--line);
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
    font-weight: 600;
  }
  .go {
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 6px;
  }
  .go:hover:not(:disabled) {
    background: var(--hover);
  }
  .go:disabled {
    cursor: progress;
    color: var(--ink-3);
  }
  /* 確かめている間・確認の画面が開いている間(aria-disabled。焦点は残す) */
  .go[aria-disabled='true'] {
    color: var(--ink-3);
  }
  .go.wait {
    cursor: progress;
  }
  .go[aria-disabled='true']:hover {
    background: var(--surface);
  }
  .note.err {
    display: flex;
    gap: 5px;
    align-items: flex-start;
    color: var(--warn);
  }
  .note.err :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .upd-state {
    margin-bottom: 4px;
  }
  .sub.upd {
    margin-top: 2px;
  }
  .sub .wide {
    grid-column: 1 / -1;
  }
  .sub dd.wide {
    margin-top: -2px;
  }
  /* 出所の区切りの所でだけ折り返す(1 つの部分が欄より長いときは、その中でも折る) */
  .part {
    display: inline-block;
    max-width: 100%;
  }
  .dot {
    color: var(--ink-3);
  }
  .block {
    display: block;
  }
  .quiet {
    color: var(--ink-2);
  }
  /* 版とハッシュは等幅・数字をそろえる。新しい版は太字(黄色にしない) */
  .ver {
    font-family: var(--mono);
    font-size: var(--fs-1);
  }
  .ver.new {
    font-weight: 600;
  }
  .failed {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--warn);
    font-weight: 600;
  }
  .why {
    color: var(--warn);
  }
  .cmd {
    display: block;
    margin: 1px 0 3px;
    padding: 3px 6px;
    background: var(--pre);
    overflow-wrap: anywhere;
  }
</style>
