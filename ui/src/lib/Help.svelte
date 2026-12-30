<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Mark from './Mark.svelte';
  import { appUpdate, checkAppUpdate, installAppUpdate } from './appUpdate.svelte';
  import Modal from './Modal.svelte';
  import Switch from './Switch.svelte';
  import { t, type Key } from './i18n.svelte';
  import { keyboard, setShortcuts } from './prefs.svelte';
  import { tx } from './text';

  /**
   * 「見方」: 画面の言葉(ハーネス・範囲・実体・記号・状態・スイッチ・更新・キー操作)の短い説明。
   * キー操作の段に、1 文字キーの近道(/・数字・R)を止めるスイッチを置く(WCAG 2.1.4 の止める手段)
   */
  let {
    onclose,
    queries,
  }: {
    onclose: () => void;
    /** いま全体を確認したときの問い合わせの数(GitHub の回数・git のリポジトリの数)。無ければ出さない */
    queries?: { github: number; git: number };
  } = $props();

  /**
   * 更新の段(確かめ方・書かないこと・接続先・git で更新するとき・CLI で更新するとき・戻せる範囲・確かめられない場合)。
   * git の段は、リンク先の実体を書き換える例外(早送りだけ・未コミットの変更があれば断る・フックを動かさない)を言う。
   * CLI の段は、公式の CLI が持ち込みうるもの・接続先・承認の要るコマンドを acm が承認しないこと・Copilot の片付けを言う
   */
  const updates = [
    ['help.upd.how', 'help.upd.howBody'],
    ['help.upd.write', 'help.upd.writeBody'],
    ['help.upd.net', 'help.upd.netBody'],
    ['help.upd.git', 'help.upd.gitBody'],
    ['help.upd.cli', 'help.upd.cliBody'],
    ['help.upd.undo', 'help.upd.undoBody'],
    ['help.upd.cannot', 'help.upd.cannotBody'],
  ] as const satisfies readonly (readonly [Key, Key])[];

  /** marketplace の状態の見本(管理の画面と同じ札。bad: 赤い文字と警告の記号) */
  const marketStates: { label: Key; body: Key; look: 'quiet' | 'dotted' | 'dashed' | 'bad' }[] = [
    { label: 'mkt.st.ok', body: 'help.mkt.st.ok', look: 'quiet' },
    { label: 'mkt.st.stale', body: 'help.mkt.st.stale', look: 'dotted' },
    { label: 'mkt.st.notFetched', body: 'help.mkt.st.notFetched', look: 'quiet' },
    { label: 'mkt.st.inaccessible', body: 'help.mkt.st.inaccessible', look: 'bad' },
    { label: 'mkt.st.missing', body: 'help.mkt.st.missing', look: 'bad' },
    { label: 'mkt.st.invalid', body: 'help.mkt.st.invalid', look: 'bad' },
    { label: 'mkt.st.unsupported', body: 'help.mkt.st.unsupported', look: 'quiet' },
    { label: 'mkt.st.networkPath', body: 'help.mkt.st.networkPath', look: 'quiet' },
    { label: 'mkt.st.off', body: 'help.mkt.st.off', look: 'dashed' },
  ];

  /** このアプリの版と、アプリ自身の更新 */
  const app = $derived(appUpdate.value);
  const appBusy = $derived(app?.state === 'checking' || app?.state === 'downloading' || app?.state === 'installing');
  const appSay = $derived.by(() => {
    const v = app?.version ?? '';
    switch (app?.state) {
      case 'checking':
        return t('app.checking');
      case 'downloading':
        return t('app.downloading', { v });
      case 'ready':
        return t('app.ready', { v });
      case 'installing':
        return t('app.installing', { v });
      case 'latest':
        return t('app.latest');
      case 'failed':
        return tx(app.problem ?? null);
      default:
        return '';
    }
  });

  let headingEl: HTMLHeadingElement | undefined = $state();

  const scopes = [
    ['scope.user', 'help.scopeUser'],
    ['scope.project', 'help.scopeProject'],
    ['scope.local', 'help.scopeLocal'],
  ] as const satisfies readonly (readonly [Key, Key])[];

  const marks = ['direct', 'link', 'shared', 'plugin', 'none', 'missing'] as const;

  /** 見本の語は、一覧の状態の欄と同じ札で描く(dashed: グレー、dotted: 枠だけ、flag: 琥珀色、quiet: 札なし) */
  const states: { label: Key; body: Key; look?: 'dashed' | 'dotted' | 'flag' | 'quiet' }[] = [
    { label: 'state.enabled', body: 'help.stEnabled' },
    { label: 'state.disabled', body: 'help.stDisabled', look: 'dashed' },
    { label: 'state.partly', body: 'help.stPartly', look: 'dashed' },
    { label: 'state.unknown', body: 'help.stUnknown', look: 'dotted' },
    { label: 'state.update', body: 'help.stUpdate', look: 'flag' },
    { label: 'state.viaPlugin', body: 'help.stViaPlugin', look: 'quiet' },
    { label: 'state.unknownSource', body: 'detail.unknownSource', look: 'quiet' },
    { label: 'state.stashed', body: 'help.stStashed', look: 'dashed' },
  ];

  /** キーの名前は訳さない(どの言語でもキーの刻印と同じ) */
  const keys: { keys: string[]; range?: boolean; body: Key }[] = [
    { keys: ['/'], body: 'help.key.search' },
    { keys: ['↓', 'Enter'], body: 'help.key.toList' },
    { keys: ['↑', '↓', 'Home', 'End', 'PageUp', 'PageDown'], body: 'help.key.move' },
    { keys: ['Enter'], body: 'help.key.open' },
    { keys: ['←', '→'], body: 'help.key.tabs' },
    { keys: ['1', '5'], range: true, body: 'help.key.kind' },
    { keys: ['R'], body: 'help.key.reload' },
    { keys: ['Esc'], body: 'help.key.close' },
  ];

  onMount(async () => {
    await tick();
    headingEl?.focus();
  });
</script>

<Modal labelledby="help-title" onescape={onclose}>
  <header>
    <h2 id="help-title" bind:this={headingEl} tabindex="-1">{t('help.title')}</h2>
  </header>

  <dl class="kv">
    <dt>{t('help.harness')}</dt>
    <dd><p>{t('help.harnessBody')}</p></dd>

    <dt>{t('filter.scope')}</dt>
    <dd>
      <dl class="sub">
        {#each scopes as [label, body] (label)}<dt>{t(label)}</dt><dd>{t(body)}</dd>{/each}
      </dl>
    </dd>

    <dt>{t('detail.real')}</dt>
    <dd><p>{t('help.realBody')}</p></dd>

    <dt>{t('list.legend')}</dt>
    <dd>
      <p>{t('help.marksBody')}</p>
      <ul class="marks">
        {#each marks as v (v)}
          <li><Mark via={v} />{v === 'missing' ? t('harness.notDetected') : t(`via.${v}`)}</li>
        {/each}
        <li><Mark via="direct" state="off" />{t('legend.off')}</li>
        <li><Mark via="direct" state="unknown" />{t('legend.unknown')}</li>
      </ul>
    </dd>

    <dt>{t('col.state')}</dt>
    <dd>
      <dl class="sub states">
        {#each states as s (s.label)}
          <dt><span class="st {s.look ?? ''}">{t(s.label)}</span></dt>
          <dd>{t(s.body)}</dd>
        {/each}
      </dl>
    </dd>

    <dt>{t('help.switch')}</dt>
    <dd><p>{t('help.switchBody')}</p></dd>

    <dt>{t('help.update')}</dt>
    <dd>
      <dl class="sub">
        {#each updates as [label, body] (label)}
          <dt>{t(label)}</dt>
          <dd>
            {t(body)}
            {#if label === 'help.upd.net' && queries}<span class="block">{t('help.upd.count', { n: queries.github, g: queries.git })}</span>{/if}
          </dd>
        {/each}
      </dl>
    </dd>

    <dt>{t('help.mkt')}</dt>
    <dd>
      <dl class="sub">
        <dt>{t('help.mkt.list')}</dt>
        <dd>{t('help.mkt.listBody')}</dd>
        <dt>{t('help.mkt.marks')}</dt>
        <dd>{t('help.mkt.marksBody')}</dd>
        <dt>{t('help.mkt.states')}</dt>
        <dd>
          <dl class="sub states">
            {#each marketStates as s (s.label)}
              <dt>
                <span class="st {s.look}">{#if s.look === 'bad'}<Icon name="alert" size={12} />{/if}{t(s.label)}</span>
              </dt>
              <dd>{t(s.body)}</dd>
            {/each}
          </dl>
        </dd>
        <dt>{t('help.mkt.run')}</dt>
        <dd>{t('help.mkt.runBody')}</dd>
        <dt>{t('help.mkt.undo')}</dt>
        <dd>{t('help.mkt.undoBody')}</dd>
        <dt>{t('help.mkt.limits')}</dt>
        <dd>{t('help.mkt.limitsBody')}</dd>
      </dl>
    </dd>

    <dt>{t('help.keys')}</dt>
    <dd>
      <table class="keys">
        <caption class="vh">{t('help.keys')}</caption>
        <tbody>
          {#each keys as k (k.body)}
            <tr>
              <th scope="row" translate="no">
                {#if k.range}<kbd>{k.keys[0]}</kbd><span class="to">–</span><kbd>{k.keys[1]}</kbd>{:else}{#each k.keys as key, i (i)}<kbd>{key}</kbd>{/each}{/if}
              </th>
              <td>{t(k.body)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      <div class="pref">
        <Switch
          id="help-shortcuts"
          state={keyboard.shortcuts ? 'on' : 'off'}
          label={t('help.shortcuts')}
          onchange={() => setShortcuts(!keyboard.shortcuts)}
        />
        <label for="help-shortcuts">{t('help.shortcuts')}</label>
      </div>
      <p class="note">{t('help.keyScope')}</p>
    </dd>
    {#if app}
      <dt>{t('app.about')}</dt>
      <dd>
        <p>{t('app.version', { v: app.current })}</p>
        {#if app.supported}
          <div class="app">
            {#if app.state === 'ready'}
              <button type="button" class="plain" onclick={installAppUpdate}>{t('app.restart')}</button>
            {:else}
              <button type="button" class="plain" aria-disabled={appBusy} onclick={() => !appBusy && checkAppUpdate()}>{t('app.check')}</button>
            {/if}
            <span role="status" class:err={app.state === 'failed'}>{appSay}</span>
          </div>
        {/if}
        <p class="note">{t(app.supported ? 'app.auto' : 'app.manual')}</p>
      </dd>
    {/if}
  </dl>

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
    letter-spacing: -0.01em;
  }
  /* 開いたときに焦点を置く見出し(操作できる要素ではないので輪は出さない) */
  h2:focus {
    outline: none;
  }
  .kv {
    display: grid;
    grid-template-columns: 112px minmax(0, 1fr);
    margin-top: 2px;
  }
  .kv > dt,
  .kv > dd {
    padding: 8px 0;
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
  /* 最後の段は、下の中線(操作の区切り)だけで閉じる */
  .kv > dt:nth-last-child(2),
  .kv > dd:last-child {
    border-bottom: 0;
  }
  p {
    max-width: 65ch;
  }
  .sub {
    display: grid;
    grid-template-columns: fit-content(40%) minmax(0, 1fr);
    gap: 3px 12px;
  }
  .sub dt {
    font-weight: 600;
  }
  .sub dd {
    color: var(--ink-2);
  }
  .states {
    margin-top: 1px;
  }
  .block {
    display: block;
    margin-top: 2px;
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
  .flag {
    background: var(--flag);
    color: var(--flag-ink);
    padding: 0 8px;
    border-radius: 999px;
  }
  .quiet {
    font-weight: 400;
    color: var(--ink-2);
  }
  .bad {
    color: var(--warn);
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
    white-space: nowrap;
  }
  .bad :global(svg) {
    display: inline;
    vertical-align: -1px;
    margin-right: 3px;
  }
  .marks {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: 3px 16px;
    margin-top: 6px;
  }
  .marks li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .keys {
    width: 100%;
    border-collapse: collapse;
  }
  .keys th,
  .keys td {
    text-align: left;
    vertical-align: top;
    padding: 3px 0;
    border-bottom: 1px solid var(--hair);
  }
  /* キーの列は狭く取り、キーが多い行だけ折り返す(説明をキーの近くに置く) */
  .keys th {
    width: 12.5em;
    padding-right: 12px;
    font-weight: 400;
  }
  .keys td {
    color: var(--ink-2);
  }
  kbd {
    display: inline-block;
    margin: 1px 4px 1px 0;
    font: 600 var(--fs-1) / 1 var(--font);
    border: 1px solid var(--hair);
    padding: 2px 6px;
    border-radius: 4px;
  }
  .to {
    margin-right: 4px;
  }
  /*
   * 近道のスイッチ: 一覧と同じ形のスイッチに、見える名前を添える(名前を押しても切り替わる)。
   * スイッチとの間の空きと上下の余りは名前の padding で取り、押しても何も起きない所を作らない
   */
  .pref {
    display: flex;
    align-items: center;
    margin-top: 8px;
  }
  .pref label {
    padding: 2px 0 2px 6px;
    font-weight: 600;
    cursor: pointer;
  }
  .note {
    margin-top: 6px;
    color: var(--ink-2);
    font-size: var(--fs-1);
  }
  .app {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    margin-top: 6px;
  }
  .app .err {
    color: var(--warn);
  }
  .plain[aria-disabled='true'] {
    cursor: progress;
    color: var(--ink-3);
  }
  .actions {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .plain {
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 6px 18px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover {
    background: var(--hover);
  }
  @media (max-width: 759px) {
    /* 入れ子の一覧(marketplace の状態など)は 1 段組にする。2 段のままだと説明が数文字の幅になる */
    .sub .sub {
      grid-template-columns: minmax(0, 1fr);
    }
    .sub .sub dd {
      margin-bottom: 4px;
    }
    .bad {
      white-space: normal;
    }
    .kv {
      grid-template-columns: minmax(0, 1fr);
    }
    .kv > dt {
      border-right: 0;
      border-bottom: 0;
      padding-bottom: 0;
    }
    .kv > dd {
      padding-left: 0;
    }
    .keys th {
      width: 9em;
    }
  }
</style>
