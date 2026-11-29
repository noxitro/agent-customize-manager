<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { AuthError, WriteError, applyPlan } from './api';
  import { fmtTime, t, type Key } from './i18n.svelte';
  import { gitOnly, isCliMethod, updateLabel } from './labels';
  import { errorView, isRetryable, type Problem } from './problem';
  import { sentence, tx } from './text';
  import { HARNESS_NAME, type ApplyResult, type HarnessId, type Plan, type UpdateMethod } from './types';

  let {
    heading,
    sub,
    action,
    method,
    assetName,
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
    /**
     * どの操作の確認か(主ボタンの名前に使う)。toggle: スイッチ / restore: バックアップから戻す /
     * undo: 適用の直後の「元に戻す」/ update: 資産の更新(P5)
     */
    action: 'toggle' | 'restore' | 'undo' | 'update';
    /** 更新の方法(計画を読むまでの文に使う。git は計画を作るときにコミットを取得する) */
    method?: UpdateMethod;
    /** 資産の id から名前を引く(同じ作業ツリーで変わる、ほかの資産を名前で出す) */
    assetName?: (id: string) => string | undefined;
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
    return { code: 'internal', problem: { lines: [], left: [], paths: [] } };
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
  const retryable = $derived(err != null && isRetryable(err.code));

  /**
   * 失敗の描き方(problem.ts の errorView。どのコードを画面の文で言い換えるか、サーバーの state を
   * 出すか、「バックアップを開く」を出すか)。t と tx は画面の言語を読むので、言語を替えると描き直る
   */
  const errView = $derived(err ? errorView(err.code, err.problem, t, tx, fmtTime) : null);

  /** 更新の計画の中身(kind が update のとき。更新を戻す計画でもサーバーが付けることがある) */
  const u = $derived(plan?.update);
  /** 実行するコマンドがすべて git(git の更新と、その取り消し) */
  const git = $derived(gitOnly(plan?.commands));
  /**
   * バックアップから git の更新を戻す計画(reset --keep の取り消しと、取り消しの記録から戻すときの、同じ早送りの
   * やり直し)。サーバーは更新の中身(update)を付けない。作業ツリーはコマンドの作業フォルダー(cwd)で分かる
   */
  const gitUndo = $derived(git && plan?.kind !== 'update');
  /** そのうち reset --keep で取り消すもの(やり直しは merge --ff-only) */
  const gitReset = $derived(gitUndo && !!plan?.commands?.some((c) => c.args.includes('reset')));
  /** 取り消しの記録から戻す、同じ早送りのやり直し(サーバーは更新の中身を付けないので、ここで言う) */
  const gitRedo = $derived(gitUndo && !gitReset);
  /** コマンドが早送り(merge --ff-only)。git の更新とやり直しの両方 */
  const gitFastForward = $derived(git && !!plan?.commands?.some((c) => c.args.includes('--ff-only')));
  /** git の作業ツリーの更新の計画(計画を作るときに、git がコミットを取得してある) */
  const gitUpdate = $derived(u?.method === 'git' && plan?.kind === 'update');
  /** git の作業ツリーと枝(フックと設定は、サーバーが中身の注意の文にして送る) */
  const g = $derived(u?.git);
  /** git のコマンドが動く作業ツリー(~ 形式) */
  const gitTree = $derived(g?.toplevel ?? plan?.commands?.find((c) => c.cwd)?.cwd);
  /**
   * 公式の CLI でのプラグインの更新の計画(段 3)。acm は書かず、CLI が書き換え、acm では戻せない。
   * 持ち込みうるもの(brings)と Copilot が片付けうる写し(cleanup)は、サーバーの plugin から画面が言う
   * (サーバーは中身の注意に同じことを書かない)
   */
  const cliUpdate = $derived(!!u && isCliMethod(u.method) && plan?.kind === 'update');
  /** CLI が書き換える予想・持ち込みうるもの・Copilot が片付けうる写し */
  const pu = $derived(cliUpdate ? u?.plugin : undefined);
  /** どのハーネスの CLI か */
  const cliHarness = $derived<HarnessId>(pu?.harness ?? (u?.method === 'copilotPlugin' ? 'copilot' : 'claude'));
  /**
   * 手元の marketplace の写しで読んだ、新しい版が持ち込みうるもの(1 行ずつ。名前は訳さない)。
   * 名前を読めなかった MCP・LSP のサーバーは、種類だけを出す
   */
  const brings = $derived.by(() => {
    const b = pu?.brings;
    if (!b?.known) return [];
    const out: { what: string; names: string[] }[] = [];
    if (b.hooks) out.push({ what: t('cf.upd.bHooks'), names: [] });
    if (b.mcpServers.length || b.mcpUnnamed) out.push({ what: t('cf.upd.bMcp'), names: b.mcpServers });
    if (b.lspServers.length || b.lspUnnamed) out.push({ what: t('cf.upd.bLsp'), names: b.lspServers });
    if (b.dependencies.length) out.push({ what: t('cf.upd.bDeps'), names: b.dependencies });
    if (b.bin) out.push({ what: t('cf.upd.bBin'), names: [] });
    return out;
  });
  /**
   * 写しの場所の文。外部のコマンドの失敗のサーバーの文は「書き換える前の設定は {dir} にあります」だが、
   * git はファイルを写さず、元のコミットの記録だけを残すので、そのことを言う。公式の CLI の更新は、
   * 書き換える前の設定ファイルを記録のために写すだけで、acm はそこから戻さないので、そのことを言う
   */
  const errBackup = $derived(
    errView?.backup && errView.backupDir && (git || cliUpdate)
      ? t(git ? 'cf.doneGit' : 'cf.doneCli', { dir: errView.backupDir })
      : (errView?.backup ?? ''),
  );
  /** 見出しはサーバーの題名(計画を読むまでは、開いた側が渡した同じ形の題名) */
  const title = $derived((u || gitUndo) && plan ? tx(plan.title) || heading : heading);
  /** 同じ作業ツリーで変わる、ほかの資産(サーバーが id で送る。更新する資産は除く。名前を引けないものは数だけ) */
  const affected = $derived.by(() => {
    const ids = (u?.affectedAssets ?? []).filter((id) => id !== plan?.assetId);
    const names = ids.map((id) => assetName?.(id)).filter((n): n is string => !!n);
    return { names, more: ids.length - names.length };
  });
  /** skill のフォルダーのファイルの一覧を開いている(中でスクロールする箱は作らず、その場で伸ばす) */
  let listOpen = $state(false);
  const METHOD: Record<UpdateMethod, Key> = {
    skillLock: 'detail.upd.m.skillLock',
    git: 'detail.upd.m.git',
    claudePlugin: 'detail.upd.m.claudePlugin',
    copilotPlugin: 'detail.upd.m.copilotPlugin',
    viaPlugin: 'detail.viaPlugin',
  };
  /** git と公式の CLI は、acm の許可リストの外へ接続する */
  const outside = $derived(u != null && u.method !== 'skillLock');
  /** 戻せる範囲(方法ごとに 1 か所で言う) */
  const undoNote = $derived(
    u?.undo === 'git' ? t('cf.upd.undoGit') : u?.undo === 'none' ? t('cf.upd.undoNone') : t('cf.upd.undoFull'),
  );
  /** 更新の中身を持たない計画(git の取り消し)で、適用の結果が言う版の前 → 後 */
  const doneRange = $derived(
    !u && result?.outcome?.kind === 'updated' && result.outcome.from && result.outcome.to
      ? { from: result.outcome.from, to: result.outcome.to }
      : null,
  );
  /** 更新して何かが変わった(すでに最新だった・CLI が飛ばしたときは「元に戻す」を出さない) */
  const changed = $derived(result?.outcome == null || result.outcome.kind === 'updated');
  /**
   * 版を変えずに中身が入れ替わった(Copilot の CLI は「すでに最新」でもファイルを入れ替えることがあり、
   * サーバーはプラグインのフォルダーを前後で比べて updated にする。どのファイルかはサーバーの補足が言う)
   */
  const sameVersion = $derived(
    result?.outcome?.kind === 'updated' && !!result.outcome.from && result.outcome.from === result.outcome.to,
  );
  /**
   * サーバーの文(終わりの無い 1 節)を、画面の文と並べて出すときの形。公式の CLI の計画の「中身の注意」と
   * 「補足」は画面の文(句点で終わる)と混ざるので、句点を足して揃える
   */
  const said = (v: Parameters<typeof tx>[0]) => (cliUpdate ? sentence(tx(v)) : tx(v));
  /** Copilot の CLI が片付けうるもの(directory の marketplace のプラグインの写しと enabledPlugins の項目) */
  const cleanupShown = $derived(!!pu && (pu.cleanup.length > 0 || (pu.cleanupEntries?.length ?? 0) > 0));
  /** 進行中の文(CLI の更新は依存のパッケージを入れるので長くかかることがある) */
  const running = $derived(
    plan?.commands?.length
      ? plan.commands.every((c) => c.program === 'git')
        ? t('cf.runningGit')
        : cliUpdate
          ? t('cf.runningCliUpdate')
          : t('cf.runningCli')
      : t('cf.applying'),
  );
  /** 計画を読むまでの文(git は計画を作るときにコミットを取得する。公式の CLI の計画は通信も CLI の起動もしない) */
  const loadingText = $derived(
    action !== 'update'
      ? t('cf.loading')
      : method === 'git'
        ? t('cf.loadingGitUpdate')
        : isCliMethod(method)
          ? t('cf.loadingCliUpdate')
          : t('cf.loadingUpdate'),
  );

  const stateText = (v: boolean | null | undefined, after: boolean) =>
    v === true ? t('cf.state.on') : v === false ? t('cf.state.off') : after ? t('cf.state.unknown') : t('cf.state.was');

  /**
   * 主ボタンの名前は、この画面の結論(何が起きるか)にする。「適用」は手順の名詞として、
   * 見出し(適用しました)と進行中の文(適用しています…)にだけ残す。
   * CLI の計画は外部のプログラムを動かすので、仕組みも名前に入れる。
   */
  const applyLabel = $derived.by(() => {
    // git の更新の取り消しは git reset --keep を動かすので、仕組みも名前に入れる
    if (action === 'undo') return t(gitUndo ? 'cf.doGitUndo' : 'cf.undo');
    if (action === 'restore' || plan?.kind === 'restore') return t(gitUndo ? 'cf.doGitRestore' : 'cf.doRestore');
    // 更新は方法の結論(更新する・git で更新する・CLI で更新する)
    if (action === 'update' || plan?.kind === 'update') return t(updateLabel(u?.method, 'cf'));
    const on = plan?.enabled === true;
    if (plan?.commands?.length) return t(on ? 'cf.doCliOn' : 'cf.doCliOff');
    return t(on ? 'cf.doOn' : 'cf.doOff');
  });

  /** 伏せ字があるか(サーバーが差分から決める) */
  const masked = $derived(plan?.masked === true);

  /** 「書き換えるもの」の欄に出すものがある(中身の無い見出しは出さない) */
  const changesShown = $derived(
    !!plan &&
      (plan.files.length > 0 ||
        !!pu ||
        !!u?.folder ||
        (gitUpdate && !!g?.toplevel) ||
        affected.names.length > 0 ||
        affected.more > 0 ||
        !!u?.otherFiles ||
        gitUndo ||
        masked),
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

<!-- 版の前 → 後(等幅。新しい版は太字で、黄色にしない) -->
{#snippet versionLine(from: string, to: string)}
  <span class="ver" translate="no">{from}</span><span class="arrow"
    ><span class="vh">→</span><svg width="14" height="10" viewBox="0 0 14 10" aria-hidden="true"
      ><path d="M1 5h11M8.5 1.5 12 5 8.5 8.5" fill="none" stroke="currentColor" stroke-width="1.5" /></svg
    ></span
  ><b class="ver" translate="no">{to}</b>
{/snippet}

<!-- git のコミットの範囲(abc1234..def5678 の形のまま写せるよう、間に空白を入れない。先の版は太字) -->
{#snippet rangeLine(from: string, to: string)}
  <span class="ver" translate="no">{from}..<b>{to}</b></span>
{/snippet}

<Modal labelledby="cf-title" onescape={escape}>
  <header>
    <h2 id="cf-title" bind:this={headingEl} tabindex="-1">
      {phase === 'done'
        ? t('cf.doneTitle')
        : phase === 'failed'
          ? t('cf.failedTitle')
          : phase === 'planError'
            ? t(action === 'update' ? 'cf.planFailedUpdate' : action === 'toggle' ? 'cf.planFailedTitle' : 'cf.planFailedRestore')
            : title}
    </h2>
    {#if phase === 'done' || phase === 'failed' || phase === 'planError'}<p class="sub">{title}</p>{/if}
    {#if sub && phase !== 'done'}<p class="sub">{sub}</p>{/if}
  </header>

  <div class="status" role="status" aria-live="polite">
    {#if phase === 'loading'}
      <p class="msg">{loadingText}</p>
    {:else if phase === 'applying'}
      <p class="msg">{running}</p>
    {:else if phase === 'done' && result}
      <!-- git はファイルを写さない(バックアップには元のコミットの記録だけを残す)。公式の CLI の更新は写しても戻せない -->
      <p class="msg ok">{t(git ? 'cf.doneGit' : cliUpdate ? 'cf.doneCli' : 'cf.doneBackup', { dir: result.backupDir })}</p>
    {/if}
  </div>
  {#if (phase === 'failed' || phase === 'planError') && errView}
    <div class="alert" role="alert">
      <Icon name="alert" size={15} />
      <div>
        <p>{errView.head}</p>
        {#each errView.detail as line, i (i)}<p class="detail">{line}</p>{/each}
        {#if errView.retry}<p class="detail">{errView.retry}</p>{/if}
        {#if errView.state}<p class="detail">{errView.state}</p>{/if}
        {#if errView.hint}<p class="detail">{errView.hint}</p>{/if}
        {#if errView.paths.length}
          <!-- 該当するファイル(git の未コミットの変更など)。元に戻していないパスとは別の見出しで出す -->
          <p class="detail">{errView.pathsHead}</p>
          <ul class="left" translate="no">{#each errView.paths as p, i (i)}<li>{p}</li>{/each}</ul>
        {/if}
        {#if errView.left.length}
          <p class="detail">{t('cf.err.left')}</p>
          <ul class="left" translate="no">{#each errView.left as p, i (i)}<li>{p}</li>{/each}</ul>
        {/if}
        {#if errBackup}<p class="detail">{errBackup}</p>{/if}
        {#if errView.out}
          <p class="detail out-title">{t(git ? 'cf.gitOutput' : 'cf.cliOutput')}</p>
          <code class="out" translate="no">{errView.out}</code>
        {/if}
      </div>
    </div>
  {/if}

  {#if plan && phase === 'done' && (plan.effects.length || u || doneRange || result?.notes?.length)}
    <!-- 適用した後: 何が変わったかだけを残す -->
    <dl class="kv">
      {#if plan.effects.length || u || doneRange}
        <dt>{t('cf.changed')}</dt>
        <dd>
          {#if u}
            {#if result?.outcome?.kind === 'upToDate'}
              <!-- すでに最新だったのは失敗ではない(錆色にしない)。Copilot の CLI は版が同じでも中身を入れ替えることが
                   あるので、「何も変わっていない」とは言わず、CLI の答えとして言う(前後の中身はサーバーの補足が言う) -->
              <p>{t(cliHarness === 'copilot' && cliUpdate ? 'cf.doneUpToDateCopilot' : 'cf.doneUpToDate')}</p>
            {:else if result?.outcome?.kind === 'skipped'}
              <p>{t('cf.doneSkipped')}</p>
            {:else}
              <p class="vline">{@render versionLine(result?.outcome?.from ?? u.from, result?.outcome?.to ?? u.to)}</p>
              {#if u.restart}<p class="note">{t(sameVersion ? 'cf.doneRestartSame' : 'cf.doneRestart')}</p>{/if}
            {/if}
          {:else if doneRange}
            <!-- 更新の中身の無い計画(git の取り消し)でも、サーバーが返した前 → 後を出す -->
            <p class="vline">{@render versionLine(doneRange.from, doneRange.to)}</p>
          {/if}
          {#if plan.effects.length}{@render effectList(plan.effects)}{/if}
        </dd>
      {/if}
      {#if result?.notes?.length}
        <!-- 結果についての注意(git の更新の後に追跡しているファイルが綺麗でない、など。失敗ではない) -->
        <dt>{t('cf.notes')}</dt>
        <dd><ul class="notes">{#each result.notes as n, i (i)}<li>{said(n)}</li>{/each}</ul></dd>
      {/if}
    </dl>
  {/if}

  {#if plan && phase !== 'done'}
    <dl class="kv">
      {#if u}
        <!-- 更新: 更新元・版の前後・影響するハーネス(切り替えの「有効 → 無効」の代わり) -->
        <dt>{t('cf.upd.source')}</dt>
        <dd>
          <span class="path strong" translate="no">{u.origin}</span>
          <p class="note">{t(METHOD[u.method])}</p>
          {#if g?.branch}
            <!-- git: 早送りする枝(訳さない) -->
            <p class="note branch">{t('cf.upd.branch')}<span class="path ink" translate="no">{g.branch}</span></p>
          {/if}
        </dd>
        <dt>{t('cf.upd.version')}</dt>
        <dd>
          <p class="vline">
            <!-- git の更新はコミットの範囲(abc1234..def5678)、ほか(取り消しを含む)は今の版 → 後の版。
                 公式の CLI のプラグインで新しい版を acm が知らないときは、後の版の代わりに「CLI が決めます」(訳す文なので等幅にしない) -->
            {#if gitUpdate}{@render rangeLine(u.from, u.to)}{:else if u.to}{@render versionLine(u.from, u.to)}{:else}<span
                class="ver"
                translate="no">{u.from}</span
              ><span class="arrow"
                ><span class="vh">→</span><svg width="14" height="10" viewBox="0 0 14 10" aria-hidden="true"
                  ><path d="M1 5h11M8.5 1.5 12 5 8.5 8.5" fill="none" stroke="currentColor" stroke-width="1.5" /></svg
                ></span
              ><b class="decides">{t('cf.upd.toCli')}</b>{/if}
            {#if u.commits}<span class="note">{u.commits.count === 1 ? t('cf.upd.commitsOne') : t('cf.upd.commits', { n: u.commits.count })}</span>{/if}
          </p>
          {#if cliUpdate}
            <!-- 手元の marketplace の写しの版は「違う版」(古いこともある)で、CLI が入れる版とは限らない。知らなければ
                 そう言う(写しの版が入っている版と同じなら、写しが古いこともあると言う)。Copilot の CLI は版が同じでも
                 中身を入れ替えることがあるので、「何も変えない」は Claude Code にだけ言う -->
            <p class="note">{u.to ? t('cf.upd.toFromCopy') : pu?.copySame ? t('cf.upd.toCopySame') : t('cf.upd.toUnknown')}</p>
            {#if cliHarness === 'copilot'}
              <p class="note">{t('cf.upd.sameCopilot')}</p>
            {:else if !u.to}
              <p class="note">{t('cf.upd.noopClaude')}</p>
            {/if}
          {/if}
          {#if u.commits?.list.length}
            <!-- コミットの題は外部の文なので訳さない(サーバーが最大 50 件を 1 行ずつに整えて送る) -->
            <ol class="commits" translate="no">
              {#each u.commits.list as c, i (i)}<li><code>{c.sha}</code><span>{c.subject}</span></li>{/each}
            </ol>
            {#if u.commits.count > u.commits.list.length}<p class="note">{t('cf.upd.more', { n: u.commits.count - u.commits.list.length })}</p>{/if}
          {/if}
        </dd>
        {#if u.readers.length}
          <!-- git がリンク先の実体を書き換え、同じ実体を読むハーネスすべてに及ぶことは、サーバーの中身の注意が言う -->
          <dt>{t('cf.effects')}</dt>
          <dd>
            <p class="hn">{u.readers.map((h) => HARNESS_NAME[h]).join(t('sep.list'))}</p>
            {#if u.restart}<p class="note">{t('cf.doneRestart')}</p>{/if}
          </dd>
        {/if}
      {/if}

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
                {#if c.cwd}<p class="resolved">{t('cf.cwd')}<span class="path" translate="no">{c.cwd}</span></p>{/if}
              </li>
            {/each}
          </ol>
          <!-- 設定ファイルを書かないこと・結果を確かめることは、サーバーの補足が言う。ここでは重ならない事実だけ -->
          <p class="note">{t('cf.commandsNote')}</p>
          {#if !git && plan.commands.some((c) => c.cwd)}
            <!-- 公式の CLI(更新と切り替え)の作業フォルダーは空の ~/.acm/run(CLI の範囲の自動判定と、信頼したフォルダーの
                 判定を避ける)。承認の要るコマンドを acm は承認しない(-y・--accept-command を付けない)ことは、サーバーの
                 中身の注意が言う -->
            <p class="note">{t('cf.upd.cwdRun')}</p>
          {/if}
          {#if gitFastForward}<p class="note">{t('cf.upd.ffOnly')}</p>{/if}
          {#if git}
            <!-- フックと fsmonitor は止める(作業ツリーにあるフックの名前は、サーバーの中身の注意が言う) -->
            <p class="note">{t('cf.upd.hooksOff')}</p>
          {/if}
        </dd>
      {/if}

      {#if changesShown}
      <dt>{u || gitUndo ? t('cf.upd.changes') : t('cf.files')}</dt>
      <dd>
        {#if pu}
          <!-- 公式の CLI が書き換えると予想するもの(acm は書かない。サーバーの文を 1 つずつ。パスは文の中) -->
          <div class="cli">
            <p class="fhead"><span class="fname">{t('cf.upd.cliWrites')}</span></p>
            {#if pu.predicted.length}
              <ul class="writes">{#each pu.predicted as w, i (i)}<li>{tx(w)}</li>{/each}</ul>
            {/if}
            {#if cleanupShown}
              <!-- Copilot の CLI が片付けうる、directory の marketplace から入れたプラグインの写しと、settings.json の
                   enabledPlugins の項目(錆色の注意で場所と名前を出す。acm では戻せない)。Copilot 1.0.114 は写しを作らず
                   項目だけを書くので、写しが無くても項目を出す。片付けは偽 HOME の実測では起きなかった(docs/PLAN.md)ので
                   「ことがあります」と言う。実行の後は、ここに出した項目が外れたときだけ注意にする -->
              <div class="warn">
                <Icon name="alert" size={13} />
                <div>
                  <p>{t('cf.upd.cleanup', { names: pu.cleanupMarkets.join(t('sep.list')) })}</p>
                  {#if pu.cleanup.length}
                    <p class="sub-head">{t('cf.upd.cleanupCopies')}</p>
                    <ul class="plist cleanup-copies" translate="no">{#each pu.cleanup as n, i (i)}<li>{n}</li>{/each}</ul>
                    {#if pu.cleanupMore}<p class="note">{t('cf.upd.more', { n: pu.cleanupMore })}</p>{/if}
                  {/if}
                  {#if pu.cleanupEntries.length}
                    <p class="sub-head">{t('cf.upd.cleanupEntries', { file: pu.settings })}</p>
                    <ul class="plist cleanup-entries" translate="no">{#each pu.cleanupEntries as n, i (i)}<li>{n}</li>{/each}</ul>
                    {#if pu.cleanupEntriesMore}<p class="note">{t('cf.upd.more', { n: pu.cleanupEntriesMore })}</p>{/if}
                  {/if}
                </div>
              </div>
            {:else if pu.cleanupMarkets.length}
              <!-- directory の marketplace はあるが、いま片付けられうる写しも項目も無い(錆色にしない) -->
              <p class="note">{t('cf.upd.cleanupNone', { names: pu.cleanupMarkets.join(t('sep.list')) })}</p>
            {/if}
          </div>
        {/if}
        {#if gitUpdate && g?.toplevel && !u?.folder}
          <!-- git の作業ツリー(ファイルの一覧はサーバーが送るときだけ。下に、同じ作業ツリーの資産とほかのファイルの数) -->
          <p class="fhead"><span class="fname">{t('cf.upd.worktree')}</span><span class="path" translate="no">{g.toplevel}</span></p>
        {/if}
        {#if u?.folder}
          {@const f = u.folder}
          <!-- skill のフォルダー(git は作業ツリー): 追加・変更・削除の数と、開く一覧(中でスクロールする箱は作らない) -->
          <div class="folder">
            <p class="fhead">
              <span class="fname">{u.method === 'git' ? t('cf.upd.worktree') : t('cf.upd.folder')}</span>
              {#if f.root}<span class="path" translate="no">{f.root}</span>{/if}
            </p>
            <p class="counts num">
              <span>{t('cf.upd.added', { n: f.added })}</span><span>{t('cf.upd.modified', { n: f.modified })}</span><span
                >{t('cf.upd.removed', { n: f.removed })}</span
              >
              {#if f.paths.length}
                <button type="button" class="more" aria-expanded={listOpen} aria-controls="cf-folder" onclick={() => (listOpen = !listOpen)}
                  >{t('cf.upd.list')}<Icon name="chevron" size={13} /></button
                >
              {/if}
            </p>
            {#if f.paths.length}
              <ul id="cf-folder" class="fpaths" hidden={!listOpen}>
                {#each f.paths as p, i (i)}<li><span class="path" translate="no">{p.path}</span><span class="act">{t(`cf.upd.act.${p.action}`)}</span></li>{/each}
                {#if f.more}<li class="note">{t('cf.upd.more', { n: f.more })}</li>{/if}
              </ul>
            {/if}
            {#if f.overwrittenLocal.length}
              <!-- 手元で変えたファイルを上書きする(錆色の注意。バックアップから戻せる) -->
              <div class="warn">
                <Icon name="alert" size={13} />
                <div>
                  <p>{t('cf.upd.overwritten')}</p>
                  <ul class="plist" translate="no">{#each f.overwrittenLocal as p, i (i)}<li>{p}</li>{/each}</ul>
                </div>
              </div>
            {/if}
            {#if f.kept.length}
              <p class="note">{t('cf.upd.kept')}</p>
              <ul class="plist" translate="no">{#each f.kept as p, i (i)}<li>{p}</li>{/each}</ul>
              {#if f.keptMore}<p class="note">{t('cf.upd.more', { n: f.keptMore })}</p>{/if}
            {/if}
            {#if f.executables.length}
              <p class="note">{t('cf.upd.executables')}</p>
              <ul class="plist" translate="no">{#each f.executables as p, i (i)}<li>{p}</li>{/each}</ul>
            {/if}
          </div>
        {/if}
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
        {#if affected.names.length || affected.more}
          <!-- 同じ作業ツリーの下で acm が一覧に出している、ほかの資産(名前は訳さない) -->
          <p class="note">{t('cf.upd.affected')}</p>
          <ul class="plist names" translate="no">
            {#each affected.names as n, i (i)}<li>{n}</li>{/each}
            {#if affected.more}<li class="note">{t('cf.upd.more', { n: affected.more })}</li>{/if}
          </ul>
        {/if}
        {#if u?.otherFiles}
          <p class="note">{u.otherFiles === 1 ? t('cf.upd.otherFilesOne') : t('cf.upd.otherFiles', { n: u.otherFiles })}</p>
        {/if}
        {#if gitReset && !plan.files.length}
          <!-- git の取り消し: 書き換えるファイルは git が決める(reset --keep は手元の変更があれば止まる)。
               git の更新の実行できる印の増減は、サーバーの中身の注意が言う -->
          <p class="note">{gitTree ? t('cf.gitReset', { path: gitTree }) : t('cf.gitResetNoPath')}</p>
        {:else if gitRedo && !plan.files.length}
          <!-- やり直し: 同じ早送りで、作業ツリーを更新の後のコミットへ進める(変わるファイルはサーバーの補足が言う) -->
          <p class="note">{gitTree ? t('cf.gitRedo', { path: gitTree }) : t('cf.gitRedoNoPath')}</p>
        {/if}
        {#if masked}<p class="note">{t('cf.masked')}</p>{/if}
      </dd>
      {/if}

      {#if u?.network.length}
        <!-- 通信: どこへ・何を・何回(git と CLI は acm の許可リストの外へ接続する)。git が計画を作るときに取得済みで、
             .git にオブジェクトだけを書いたことは、サーバーの文(what と中身の注意)が言う。この PC の上のリモートでは、
             サーバーは通信の段を送らない。公式の CLI の計画では、サーバーは必ず接続先を送る(Claude Code は Anthropic、
             Copilot は GitHub)。接続先を決めるのは CLI なので、予想であることを添える -->
        <dt>{t('cf.upd.network')}</dt>
        <dd>
          <ul class="net">
            {#each u.network as n, i (i)}
              <li>
                <span class="path strong" translate="no">{n.host}</span><span>{tx(n.what)}</span>{#if n.count != null}<span class="note num"
                    >{n.count === 1 ? t('cf.upd.once') : t('cf.upd.times', { n: n.count })}</span
                  >{/if}
              </li>
            {/each}
          </ul>
          {#if cliUpdate}<p class="note">{t('cf.upd.netCli')}</p>{/if}
          {#if outside}<p class="note">{t('cf.upd.outside')}</p>{/if}
        </dd>
      {/if}

      <!-- git の設定(名前と範囲)とフックの名前は、サーバーが中身の注意の文にして送る(値は出さない) -->

      {#if pu || u?.cautions.length}
        <dt>{t('cf.upd.cautions')}</dt>
        <dd>
          <ul class="notes">
            {#if pu}
              <!-- 公式の CLI の更新が持ち込みうるもの(docs/PLAN.md の P5 のユーザーの判断: 確認の画面で先に見せる)。
                   手元の marketplace の写しで読んだもの(サーバーの brings)。写しに無ければ、前もって分からないと言う。
                   失敗でも警告でもないので錆色にせず、先頭の項目を墨にして読ませる -->
              {#if !pu.brings.known}
                <!-- 写しにこのプラグインが無いか、写しの版が入っている版と同じ(写しの中身は入っているもの)。どちらも前もって分からない -->
                <li class="lead">{t(pu.copySame ? 'cf.upd.bringsUnknownSame' : 'cf.upd.bringsUnknown')}</li>
              {:else if brings.length}
                <li class="lead">
                  {t('cf.upd.bringsHead')}
                  <ul class="plist brings">
                    {#each brings as b, i (i)}<li>{b.what}{#if b.names.length}{' '}<span class="bnames" translate="no">{b.names.join(t('sep.list'))}</span>{/if}</li>{/each}
                  </ul>
                </li>
                <li>{t('cf.upd.bringsCopy')}</li>
              {:else}
                <li class="lead">{t('cf.upd.bringsNone')}</li>
              {/if}
              <li>{t('cf.upd.bringsStart', { name: HARNESS_NAME[cliHarness] })}</li>
              <li>{t('cf.upd.bringsUnchecked')}</li>
            {/if}
            {#each u?.cautions ?? [] as c, i (i)}<li>{said(c)}</li>{/each}
          </ul>
        </dd>
      {/if}

      {#if plan.notes.length}
        <dt>{t('cf.notes')}</dt>
        <dd><ul class="notes">{#each plan.notes as n, i (i)}<li>{tx(n)}</li>{/each}</ul></dd>
      {/if}

      <dt>{t('cf.backup')}</dt>
      <dd>
        <span class="path" translate="no">{plan.backupDir}</span>
        <!-- CLI の計画は自動では戻さず、戻すときも CLI を使わない。その限界をここ 1 か所で言う -->
        <!-- 更新は、戻せる範囲(full / git / none)を方法ごとにここ 1 か所で言う。git の取り消しはファイルを写さない -->
        <!-- やり直し(取り消しの記録から戻す早送り)は、git の更新と同じく reset --keep でまた取り消せる -->
        <p class="note">
          {gitReset
            ? t('cf.gitRestoreBackup')
            : gitUndo
              ? t('cf.upd.undoGit')
              : u
                ? undoNote
                : plan.commands?.length
                  ? t('cf.backupNoteCli')
                  : t('cf.backupNote')}
        </p>
      </dd>
    </dl>
  {/if}

  <footer class="actions">
    {#if phase === 'ready' || phase === 'applying'}
      <button type="button" class="primary" bind:this={actionEl} onclick={apply} aria-disabled={phase === 'applying'} aria-busy={phase === 'applying'}>
        {phase === 'applying' ? running : applyLabel}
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
      <!-- 「元に戻す」は戻せる更新(full・git)で、何かが変わったときだけ -->
      {#if phase === 'done' && result && onundo && changed && u?.undo !== 'none'}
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
  /* 出力の改行は残す(git は複数行で理由を言う) */
  .alert .out {
    display: block;
    margin-top: 2px;
    padding: 4px 8px;
    background: var(--label);
    border: 1px solid var(--hair);
    color: var(--ink);
    font: var(--fs-1) / 1.6 var(--mono);
    white-space: pre-wrap;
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
  /* ---- 更新(P5) ---- */
  .strong {
    font-weight: 700;
  }
  .vline {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 8px;
  }
  .ver {
    font: var(--fs-1) / 1.6 var(--mono);
    font-variant-numeric: tabular-nums;
  }
  b.ver,
  .ver b {
    font-weight: 800;
  }
  .vline .note {
    margin-top: 0;
  }
  .commits {
    list-style: none;
    margin: 4px 0 0;
    padding: 0;
    font-size: var(--fs-1);
  }
  .commits li {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 8px;
    overflow-wrap: anywhere;
  }
  .commits code {
    font-family: var(--mono);
    color: var(--ink-2);
  }
  .folder + .files:not(:empty) {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--hair);
  }
  .fname {
    font-weight: 700;
  }
  .counts {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
    margin-top: 2px;
  }
  .more {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: 0;
    background: none;
    padding: 1px 2px;
    font-weight: 700;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .more:hover {
    text-decoration-thickness: 2px;
  }
  .more[aria-expanded='true'] :global(svg) {
    transform: rotate(180deg);
  }
  .fpaths {
    list-style: none;
    margin: 4px 0 0;
    padding: 0;
  }
  .fpaths[hidden] {
    display: none;
  }
  .fpaths li {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0 12px;
    padding: 1px 0;
    border-bottom: 1px solid var(--hair);
  }
  .fpaths li.note {
    border-bottom: 0;
  }
  .plist {
    margin: 2px 0 0;
    padding-left: 1.4em;
    font: var(--fs-1) / 1.6 var(--mono);
    overflow-wrap: anywhere;
  }
  .warn .plist {
    color: var(--ink);
  }
  /* 片付けうる写しと項目の小見出し(錆色の注意の中で、一覧の前に置く) */
  .warn .sub-head {
    margin-top: 6px;
  }
  .net {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .net li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 8px;
  }
  .net .note {
    margin-top: 0;
  }
  /* ---- git の更新(P5 段 2) ---- */
  .branch {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 8px;
  }
  .path.ink {
    color: var(--ink);
    font-weight: 700;
  }
  .plist.names {
    font-family: var(--font);
    font-weight: 700;
  }
  .plist.names .note {
    font-weight: 400;
    margin-top: 0;
  }
  /* ---- 公式の CLI でのプラグインの更新(P5 段 3) ---- */
  .cli + .files:not(:empty) {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--hair);
  }
  /* CLI が書き換えると予想するもの(サーバーの文を 1 行ずつ。間に細い線) */
  .writes {
    list-style: none;
    margin: 2px 0 0;
    padding: 0;
  }
  .writes li {
    padding: 2px 0;
    overflow-wrap: anywhere;
  }
  .writes li + li {
    border-top: 1px solid var(--hair);
  }
  /* 後の版の代わりの「CLI が決めます」(訳す文なので等幅にしない) */
  .decides {
    font-weight: 700;
  }
  /* 中身の注意の先頭(持ち込みうるもの)は墨で読ませる。錆色にはしない */
  .notes li.lead {
    color: var(--ink);
  }
  /* 持ち込みうるものの一覧: 種類は本文の字、名前は等幅(訳さない) */
  .plist.brings {
    font-family: var(--font);
  }
  .plist.brings li {
    color: var(--ink);
    margin-top: 0;
  }
  .bnames {
    margin-left: 4px;
    font-family: var(--mono);
    overflow-wrap: anywhere;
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
