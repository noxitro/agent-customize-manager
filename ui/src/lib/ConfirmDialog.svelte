<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { AuthError, WriteError, applyPlan, type Problem } from './api';
  import { t, type Key } from './i18n.svelte';
  import { tx } from './text';
  import { HARNESS_NAME, type ApplyResult, type Plan } from './types';

  let {
    heading,
    sub,
    action,
    make,
    onclose,
    oncancel,
    onundo,
    onbackups,
    onapplied,
    onauth,
  }: {
    heading: string;
    /** 見出しの下に添える文(どのバックアップへ戻すのか、など) */
    sub?: string;
    /** どの操作の確認か(主ボタンの名前に使う)。toggle: スイッチ / restore: バックアップから戻す / undo: 適用の直後の「元に戻す」 */
    action: 'toggle' | 'restore' | 'undo';
    /** 計画を作る(差分を出すだけで、まだ書かない) */
    make: () => Promise<Plan>;
    onclose: () => void;
    /** 適用する前に「やめる」(省くと onclose)。バックアップの一覧から来たときは一覧へ戻す */
    oncancel?: () => void;
    /** 適用した直後の「元に戻す」(渡したときだけ出す)。いま作ったバックアップの id を受け取る */
    onundo?: (backupId: string) => void;
    /** 適用に失敗した後の「バックアップを開く」 */
    onbackups?: () => void;
    /** 適用できた(一覧を読み直す) */
    onapplied: () => void;
    onauth: () => void;
  } = $props();

  type Phase = 'loading' | 'ready' | 'planError' | 'applying' | 'done' | 'failed';
  let phase = $state<Phase>('loading');
  let plan = $state<Plan | null>(null);
  /** problem はサーバーが返した失敗の構造(lines・state・left・backup・cliOutput) */
  let err = $state<{ code: string; problem: Problem } | null>(null);
  let result = $state<ApplyResult | null>(null);
  let headingEl: HTMLHeadingElement | undefined = $state();
  let actionEl: HTMLButtonElement | undefined = $state();

  function toErr(e: unknown) {
    if (e instanceof WriteError) return { code: e.code, problem: e.problem };
    return { code: 'internal', problem: { lines: [], left: [] } };
  }

  async function load() {
    phase = 'loading';
    plan = null;
    err = null;
    try {
      plan = await make();
      phase = 'ready';
    } catch (e) {
      if (e instanceof AuthError) return onauth();
      err = toErr(e);
      phase = 'planError';
    }
    await tick();
    headingEl?.focus();
  }

  async function apply() {
    if (!plan || phase !== 'ready') return;
    phase = 'applying';
    try {
      result = await applyPlan(plan);
      phase = 'done';
      onapplied();
    } catch (e) {
      if (e instanceof AuthError) return onauth();
      err = toErr(e);
      phase = 'failed';
    }
    await tick();
    actionEl?.focus();
  }

  /** 適用する前にやめる */
  function cancel() {
    (oncancel ?? onclose)();
  }

  /** 「閉じる」と Esc は同じ出口: 適用した後は閉じ、適用していなければ「やめる」と同じ */
  function close() {
    if (phase === 'done') onclose();
    else cancel();
  }

  function escape() {
    if (phase !== 'applying') close();
  }

  /** 作り直せば通る失敗(ファイルが変わった・期限切れ) */
  const retryable = $derived(
    err != null && ['stale', 'digest_mismatch', 'plan_not_found'].includes(err.code),
  );

  /**
   * 画面の文で言い換える失敗。サーバーの state(「元に戻しました」「計画を作り直してください」)は
   * 言い換えや「確かめ直す」のボタンと重なるので、これらのコードでは出さない
   */
  const KNOWN: Record<string, Key> = {
    stale: 'cf.err.stale',
    verify_failed: 'cf.err.verify',
    digest_mismatch: 'cf.err.expired',
    plan_not_found: 'cf.err.expired',
    network: 'cf.err.network',
  };

  /**
   * 失敗の描き方。サーバーが分けて返した順(何が起きたか → acm がどうしたか → 戻していないパス →
   * 写しの場所 → CLI の出力)に、1 文ずつ別の行と枠で出す(句点では分けない)。先頭の行だけを太字にする。
   * 文を選ぶ順は、知っているコードの言い換え → サーバーの lines → 「理由は分かりませんでした」
   */
  const errView = $derived.by(() => {
    if (!err) return null;
    const p = err.problem;
    const lines = p.lines.map(tx).filter(Boolean);
    let head: string;
    let detail: string[];
    let state = '';
    if (err.code === 'stale') {
      // ファイルが変わった・CLI の起動先が変わったの両方がこのコード。どちらかはサーバーの行が言う
      head = lines[0] ?? t('cf.err.stale');
      detail = [...lines.slice(1), t('cf.err.staleNothing')];
    } else if (err.code === 'verify_failed') {
      // どのファイルが違ったかは、サーバーの行が言う
      head = t('cf.err.verify');
      detail = lines;
    } else if (KNOWN[err.code]) {
      head = t(KNOWN[err.code]);
      detail = [];
    } else {
      head = lines[0] ?? t('cf.err.unknown');
      detail = lines.slice(1);
      state = tx(p.state);
    }
    return { head, detail, state, left: p.left, backup: tx(p.backup), out: p.cliOutput ?? '', backupDir: p.backupDir };
  });

  const stateText = (v: boolean | null | undefined, after: boolean) =>
    v === true ? t('cf.state.on') : v === false ? t('cf.state.off') : after ? t('cf.state.unknown') : t('cf.state.was');

  /**
   * 主ボタンの名前は、この画面の結論(何が起きるか)にする。「適用」は手順の名詞として、
   * 見出し(適用しました)と進行中の文(適用しています…)にだけ残す。
   * CLI の計画は外部のプログラムを動かすので、仕組みも名前に入れる。
   */
  const applyLabel = $derived.by(() => {
    if (action === 'undo') return t('cf.undo');
    if (action === 'restore' || plan?.kind === 'restore') return t('cf.doRestore');
    const on = plan?.enabled === true;
    if (plan?.commands?.length) return t(on ? 'cf.doCliOn' : 'cf.doCliOff');
    return t(on ? 'cf.doOn' : 'cf.doOff');
  });

  /** 伏せ字があるか。サーバーが masked を返す前は、差分の文字で確かめる */
  const masked = $derived(
    plan?.masked ?? plan?.files.some((f) => f.lines.some((l) => `${l.before ?? ''}${l.after ?? ''}`.includes('••••'))) ?? false,
  );

  onMount(() => {
    load();
  });
</script>

{#snippet effectList(list: Plan['effects'])}
  <ul class="effects">
    {#each list as e, i (i)}
      <li class:named={e.asset}>
        {#if e.asset}<span class="an" translate="no">{e.asset.name}<small>{t(`kind.${e.asset.kind}`)}</small></span>{/if}
        <span class="hn">{HARNESS_NAME[e.harness]}</span>
        <span class="st" class:dashed={e.before === false} class:dotted={e.before == null}>{stateText(e.before, false)}</span>
        <span class="arrow"><span class="vh">→</span>
          <svg width="14" height="10" viewBox="0 0 14 10" aria-hidden="true"><path d="M1 5h11M8.5 1.5 12 5 8.5 8.5" fill="none" stroke="currentColor" stroke-width="1.5" /></svg>
        </span>
        <b class="st" class:dashed={e.after === false} class:dotted={e.after == null}>{stateText(e.after, true)}</b>
      </li>
    {/each}
  </ul>
{/snippet}

<Modal labelledby="cf-title" onescape={escape}>
  <header>
    <h2 id="cf-title" bind:this={headingEl} tabindex="-1">
      {phase === 'done' ? t('cf.doneTitle') : phase === 'failed' ? t('cf.failedTitle') : phase === 'planError' ? t('cf.planFailedTitle') : heading}
    </h2>
    {#if phase === 'done' || phase === 'failed' || phase === 'planError'}<p class="sub">{heading}</p>{/if}
    {#if sub && phase !== 'done'}<p class="sub">{sub}</p>{/if}
  </header>

  <div class="status" role="status" aria-live="polite">
    {#if phase === 'loading'}
      <p class="msg">{t('cf.loading')}</p>
    {:else if phase === 'applying'}
      <p class="msg">{plan?.commands?.length ? t('cf.runningCli') : t('cf.applying')}</p>
    {:else if phase === 'done' && result}
      <p class="msg ok">{t('cf.doneBackup', { dir: result.backupDir })}</p>
    {/if}
  </div>
  {#if (phase === 'failed' || phase === 'planError') && errView}
    <div class="alert" role="alert">
      <Icon name="alert" size={15} />
      <div>
        <p>{errView.head}</p>
        {#each errView.detail as line, i (i)}<p class="detail">{line}</p>{/each}
        {#if errView.state}<p class="detail">{errView.state}</p>{/if}
        {#if errView.left.length}
          <p class="detail">{t('cf.err.left')}</p>
          <ul class="left" translate="no">{#each errView.left as p, i (i)}<li>{p}</li>{/each}</ul>
        {/if}
        {#if errView.backup}<p class="detail">{errView.backup}</p>{/if}
        {#if errView.out}
          <p class="detail out-title">{t('cf.cliOutput')}</p>
          <code class="out" translate="no">{errView.out}</code>
        {/if}
      </div>
    </div>
  {/if}

  {#if plan && phase === 'done' && plan.effects.length}
    <!-- 適用した後: 何が変わったかだけを残す -->
    <dl class="kv">
      <dt>{t('cf.changed')}</dt>
      <dd>{@render effectList(plan.effects)}</dd>
    </dl>
  {/if}

  {#if plan && phase !== 'done'}
    <dl class="kv">
      {#if plan.effects.length}
        <dt>{t('cf.effects')}</dt>
        <dd>{@render effectList(plan.effects)}</dd>
      {/if}

      {#if plan.skipped.length}
        <dt>{t('cf.skipped')}</dt>
        <dd>
          <ul class="skipped">
            {#each plan.skipped as s (s.harness)}<li><b>{HARNESS_NAME[s.harness]}</b>: {tx(s.reason)}</li>{/each}
          </ul>
        </dd>
      {/if}

      {#if plan.commands?.length}
        <dt>{t('cf.commands')}</dt>
        <dd>
          <ol class="cmds">
            {#each plan.commands as c, i (i)}
              <li>
                <code translate="no"><span class="prog">{c.program}</span> {c.args.join(' ')}</code>
                <!-- 括弧・パス・ラベルを並べて描く(span の間に空白を入れない) -->
                <p class="resolved">{t('cf.resolved')}<span class="path" translate="no">{c.resolved}</span>{#if c.runner}<span class="runner">{t('cf.runByPre')}<span class="rpath" translate="no">{c.runner}</span>{t('cf.runByPost')}</span>{/if}</p>
              </li>
            {/each}
          </ol>
          <!-- 設定ファイルを書かないこと・結果を確かめることは、サーバーの補足が言う。ここでは重ならない事実だけ -->
          <p class="note">{t('cf.commandsNote')}</p>
        </dd>
      {/if}

      <dt>{t('cf.files')}</dt>
      <dd>
        <ol class="files">
          {#each plan.files as f, i (i)}
            <li class="file">
              <p class="fhead">
                <span class="path" translate="no">{f.path}</span>
                <span class="act">{t(`cf.role.${f.role}`)}{t('sep.dot')}{f.predicted ? t('cf.predicted') : t(`cf.act.${f.action}`)}</span>
              </p>
              {#if tx(f.warning)}<p class="warn"><Icon name="alert" size={13} />{tx(f.warning)}</p>{/if}
              {#if tx(f.summary)}<p class="note">{tx(f.summary)}</p>{/if}
              {#if f.lines.length}
                <table>
                  <caption class="vh">{f.path}</caption>
                  <thead><tr><th scope="col">{t('cf.colKey')}</th><th scope="col">{t('cf.colBefore')}</th><th scope="col">{t('cf.colAfter')}</th></tr></thead>
                  <tbody>
                    {#each f.lines as l, j (j)}
                      <tr>
                        <th scope="row" translate="no">{l.key}</th>
                        <td class:none={l.before == null} translate="no">{l.before ?? t('cf.absent')}</td>
                        <td class:none={l.after == null} class:added={l.after != null} translate="no">{l.after ?? t('cf.absent')}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
                {#if f.truncated}<p class="note">{t('cf.truncated')}</p>{/if}
              {/if}
            </li>
          {/each}
        </ol>
        {#if masked}<p class="note">{t('cf.masked')}</p>{/if}
      </dd>

      {#if plan.notes.length}
        <dt>{t('cf.notes')}</dt>
        <dd><ul class="notes">{#each plan.notes as n, i (i)}<li>{tx(n)}</li>{/each}</ul></dd>
      {/if}

      <dt>{t('cf.backup')}</dt>
      <dd>
        <span class="path" translate="no">{plan.backupDir}</span>
        <!-- CLI の計画は自動では戻さず、戻すときも CLI を使わない。その限界をここ 1 か所で言う -->
        <p class="note">{plan.commands?.length ? t('cf.backupNoteCli') : t('cf.backupNote')}</p>
      </dd>
    </dl>
  {/if}

  <footer class="actions">
    {#if phase === 'ready' || phase === 'applying'}
      <button type="button" class="primary" bind:this={actionEl} onclick={apply} aria-disabled={phase === 'applying'} aria-busy={phase === 'applying'}>
        {phase === 'applying' ? (plan?.commands?.length ? t('cf.runningCli') : t('cf.applying')) : applyLabel}
      </button>
      <button type="button" class="plain" onclick={cancel} aria-disabled={phase === 'applying'} disabled={phase === 'applying'}>{t('cf.cancel')}</button>
    {:else if retryable}
      <button type="button" class="primary" bind:this={actionEl} onclick={load}><Icon name="refresh" size={14} />{t('cf.replan')}</button>
      <button type="button" class="plain" onclick={cancel}>{t('cf.cancel')}</button>
    {:else}
      <button type="button" class="plain" bind:this={actionEl} onclick={close}>{t('cf.close')}</button>
      <!-- 書き換える前の写しが残っている失敗(CLI の失敗・戻し切れなかった失敗)だけ -->
      {#if phase === 'failed' && onbackups && errView?.backupDir}
        <button type="button" class="plain" onclick={onbackups}><Icon name="history" size={14} />{t('cf.openBackups')}</button>
      {/if}
      {#if phase === 'done' && result && onundo}
        {@const id = result.backupId}
        <button type="button" class="plain" onclick={() => onundo(id)}><Icon name="history" size={14} />{t('cf.undo')}</button>
      {/if}
    {/if}
  </footer>
</Modal>

<style>
  header {
    border-bottom: var(--bar) solid var(--rule);
    padding-bottom: 8px;
  }
  h2 {
    font-size: var(--fs-5);
    font-weight: 900;
    line-height: 1.15;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  /* 開いたときに焦点を置く見出し(操作できる要素ではないので輪は出さない) */
  h2:focus {
    outline: none;
  }
  .sub {
    margin-top: 4px;
    color: var(--ink-2);
  }
  .status:empty {
    display: none;
  }
  .msg {
    padding: 10px 0 2px;
    color: var(--ink-2);
  }
  .msg.ok {
    color: var(--ink);
    font-weight: 700;
  }
  .alert {
    display: flex;
    gap: 10px;
    margin-top: 12px;
    padding: 8px 12px;
    background: var(--warn-bg);
    color: var(--warn);
    border: 1px solid currentColor;
  }
  .alert :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .alert p {
    font-weight: 700;
  }
  .alert .detail {
    font-weight: 400;
    color: var(--ink);
    font-size: var(--fs-1);
    margin-top: 2px;
    overflow-wrap: anywhere;
  }
  .alert .out-title {
    font-weight: 800;
    margin-top: 6px;
  }
  .alert .left {
    margin: 2px 0 0;
    padding-left: 1.4em;
    color: var(--ink);
    font: var(--fs-1) / 1.6 var(--mono);
    overflow-wrap: anywhere;
  }
  .alert .out {
    display: block;
    margin-top: 2px;
    padding: 4px 8px;
    background: var(--label);
    border: 1px solid var(--hair);
    color: var(--ink);
    font: var(--fs-1) / 1.6 var(--mono);
    overflow-wrap: anywhere;
  }
  .alert > div {
    min-width: 0;
  }
  .kv {
    display: grid;
    grid-template-columns: 112px minmax(0, 1fr);
    margin-top: 2px;
  }
  .kv > dt,
  .kv > dd {
    padding: 8px 0;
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
  .effects li.named {
    grid-template-columns: minmax(120px, auto) minmax(96px, auto) auto 20px auto;
  }
  .an {
    font-weight: 800;
    overflow-wrap: anywhere;
  }
  .an small {
    margin-left: 6px;
    font-weight: 400;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .cmds {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .cmds code {
    display: block;
    font: var(--fs-1) / 1.6 var(--mono);
    background: var(--pre);
    border: 1px solid var(--hair);
    padding: 4px 8px;
    overflow-wrap: anywhere;
  }
  .cmds li + li {
    margin-top: 4px;
  }
  .resolved {
    margin: 2px 0 0;
    font-size: var(--fs-1);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .resolved .path {
    margin-left: 6px;
    color: var(--ink);
  }
  .resolved .rpath {
    font-family: var(--mono);
    color: var(--ink);
  }
  .prog {
    font-weight: 700;
  }
  .effects li {
    display: grid;
    grid-template-columns: minmax(96px, auto) auto 20px auto;
    justify-content: start;
    align-items: center;
    gap: 8px;
    padding: 1px 0;
  }
  .hn {
    font-weight: 700;
  }
  .arrow {
    display: inline-flex;
    color: var(--ink-2);
  }
  .st {
    white-space: nowrap;
  }
  .dashed {
    border-bottom: 2px dashed currentColor;
  }
  .dotted {
    border-bottom: 2px dotted currentColor;
  }
  .skipped li,
  .notes li {
    color: var(--ink-2);
    padding: 1px 0;
  }
  .skipped b {
    color: var(--ink);
  }
  .notes li + li {
    margin-top: 4px;
  }
  .files {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .file + .file {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--hair);
  }
  .fhead {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 2px 12px;
  }
  .path {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .fhead .path {
    font-weight: 700;
  }
  .act {
    color: var(--ink-2);
    font-size: var(--fs-1);
    white-space: nowrap;
  }
  .warn {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    color: var(--warn);
    font-size: var(--fs-1);
    margin-top: 4px;
  }
  .warn :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .note {
    color: var(--ink-2);
    font-size: var(--fs-1);
    margin-top: 4px;
  }
  table {
    width: 100%;
    margin-top: 6px;
    border-collapse: collapse;
    font: var(--fs-1) / 1.5 var(--mono);
    table-layout: fixed;
  }
  thead th {
    font: 800 var(--fs-1) / 1.5 var(--font);
    text-align: left;
    border-bottom: var(--mid) solid var(--rule);
    padding: 2px 8px 2px 0;
  }
  thead th:first-child {
    width: 38%;
  }
  tbody th,
  td {
    text-align: left;
    vertical-align: top;
    padding: 3px 8px 3px 0;
    border-bottom: 1px solid var(--hair);
    overflow-wrap: anywhere;
    font-weight: 400;
  }
  tbody th {
    font-weight: 700;
  }
  td.none {
    color: var(--ink-3);
    font-family: var(--font);
  }
  td.added {
    background: var(--sel);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 14px;
    padding-top: 12px;
    border-top: var(--mid) solid var(--rule);
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 18px;
    border: 1.5px solid var(--rule);
    font-weight: 700;
  }
  .primary {
    background: var(--ink);
    color: var(--label);
  }
  .primary:hover:not([aria-disabled='true']) {
    background: var(--pack);
    border-color: var(--pack);
    color: var(--pack-ink);
  }
  .primary[aria-disabled='true'] {
    cursor: progress;
    border-style: dashed;
    background: var(--label);
    color: var(--ink-2);
  }
  .plain {
    background: var(--label);
  }
  .plain:hover:not(:disabled) {
    background: var(--ink);
    color: var(--label);
  }
  .plain:disabled {
    cursor: not-allowed;
    border-style: dashed;
    color: var(--ink-3);
  }
  @media (max-width: 759px) {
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
    thead th:first-child {
      width: 34%;
    }
  }
</style>
