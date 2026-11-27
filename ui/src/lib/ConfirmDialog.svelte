<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { AuthError, WriteError, applyPlan, type Problem } from './api';
  import { t, type Key } from './i18n.svelte';
  import { tx, type TextLike } from './text';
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
  /** text はサーバーの全文(message)。problem はその構造(lines・state・backup など) */
  let err = $state<{ code: string; problem: Problem; text: TextLike } | null>(null);
  let result = $state<ApplyResult | null>(null);
  let headingEl: HTMLHeadingElement | undefined = $state();
  let actionEl: HTMLButtonElement | undefined = $state();

  function toErr(e: unknown) {
    if (e instanceof WriteError) return { code: e.code, problem: e.problem, text: e.text };
    return { code: 'internal', problem: { lines: [], left: [] }, text: '' };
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

  /** サーバーの全文(画面の言語で選ぶ) */
  const errMessage = $derived(err ? tx(err.text) : '');
  const errText = $derived.by(() => {
    if (!err) return '';
    const known: Record<string, Key> = {
      stale: 'cf.err.stale',
      verify_failed: 'cf.err.verify',
      digest_mismatch: 'cf.err.expired',
      plan_not_found: 'cf.err.expired',
      network: 'cf.err.network',
    };
    const key = known[err.code];
    return key ? t(key) : errMessage || t('cf.err.unknown');
  });
  /**
   * サーバーが失敗を構造(lines・state・left・backup・cliOutput)で返したか。
   * 今のサーバーは message を {ja, en} で返す。開発用の fixture は文字列の message だけなので、仮の分け方で描く
   */
  const structured = $derived(err != null && err.text != null && typeof err.text === 'object');
  /**
   * サーバーの文をそのまま出すとき(言い換えの無い失敗)は、1 文ずつに分けて先頭だけを太字にし、
   * CLI の出力は別の枠に出す。「何が起きたか」「いまの状態」「どこに写しがあるか」を読み分けられるように。
   * 構造で返したときはその順(何が起きたか → acm がどうしたか → 戻していないパス → 写しの場所 → CLI の出力)に描き、
   * 文字列だけのときは仮に句点と CLI の出力の目印で分ける
   */
  const CLI_MARK = 'CLI の出力: ';
  const raw = $derived(err != null && !['stale', 'verify_failed', 'digest_mismatch', 'plan_not_found', 'network'].includes(err.code) && !!errMessage);
  const errLines = $derived.by(() => {
    const none = { left: [] as string[], backup: '' };
    if (!raw || !err) return { lines: [errText], out: '', ...none };
    if (structured) {
      const p = err.problem;
      const lines = p.lines.map(tx).filter(Boolean);
      const state = tx(p.state);
      return {
        lines: [...(lines.length ? lines : [t('cf.err.unknown')]), ...(state ? [state] : [])],
        left: p.left,
        backup: tx(p.backup),
        out: p.cliOutput ?? '',
      };
    }
    const at = errText.indexOf(CLI_MARK);
    const main = at < 0 ? errText : errText.slice(0, at);
    const lines = main
      .split('。')
      .map((x) => x.trim())
      .filter(Boolean)
      .map((x) => `${x}。`);
    return { lines: lines.length ? lines : [errText], out: at < 0 ? '' : errText.slice(at + CLI_MARK.length), ...none };
  });
  /**
   * サーバーの文(どのファイルかなど)。言い換えと重ならないときだけ添える。
   * 構造で返したときは lines だけにし、state(「計画を作り直してください」など)は言い換えと重なるので出さない
   */
  const errDetail = $derived.by((): string[] => {
    if (!err || !known(err.code)) return [];
    if (structured) return err.problem.lines.map(tx).filter(Boolean);
    return errMessage ? [errMessage] : [];
  });
  function known(code: string) {
    return ['stale', 'verify_failed'].includes(code);
  }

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
  {#if (phase === 'failed' || phase === 'planError') && err}
    <div class="alert" role="alert">
      <Icon name="alert" size={15} />
      <div>
        {#each errLines.lines as line, i (i)}<p class:detail={i > 0}>{line}</p>{/each}
        {#each errDetail as line, i (i)}<p class="detail">{line}</p>{/each}
        {#if errLines.left.length}
          <p class="detail">{t('cf.err.left')}</p>
          <ul class="left" translate="no">{#each errLines.left as p, i (i)}<li>{p}</li>{/each}</ul>
        {/if}
        {#if errLines.backup}<p class="detail">{errLines.backup}</p>{/if}
        {#if errLines.out}
          <p class="detail out-title">{t('cf.cliOutput')}</p>
          <code class="out" translate="no">{errLines.out}</code>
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
      {#if phase === 'failed' && onbackups}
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
