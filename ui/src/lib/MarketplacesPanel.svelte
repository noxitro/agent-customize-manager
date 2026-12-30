<script lang="ts" module>
  import type { MarketHarness } from './types';

  /** 追加のフォームの状態。確認の画面に替えて戻っても残すよう、開いた側(Browse)が持つ */
  export interface AddFormState {
    open: boolean;
    source: string;
    gitRef: string;
  }

  export const emptyForms = (): Record<MarketHarness, AddFormState> => ({
    claude: { open: false, source: '', gitRef: '' },
    copilot: { open: false, source: '', gitRef: '' },
    codex: { open: false, source: '', gitRef: '' },
  });

  /**
   * パネルの中の焦点の置き場所。heading: パネルの見出し / group: ハーネスの群の見出し / row: 行の名前
   * (id か名前で引き、無ければ群の見出し)/ remove: その行の「削除…」/ review: 追加のフォームの確認のボタン /
   * ask: 「Copilot に一覧を問い合わせる」
   */
  export type PanelFocus =
    | { to: 'heading' }
    | { to: 'group'; harness: MarketHarness }
    | { to: 'row'; harness: MarketHarness; id?: string; name?: string }
    | { to: 'remove'; harness: MarketHarness; id: string }
    | { to: 'review'; harness: MarketHarness }
    | { to: 'ask' };
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import MarketplaceAddForm, { type AddPlanned } from './MarketplaceAddForm.svelte';
  import Modal from './Modal.svelte';
  import { fmtCount, fmtDateTime, fmtDateTimeLong, t, type Key } from './i18n.svelte';
  import { MARKET_SOURCE, inMarketplace } from './market.svelte';
  import { sentence, tx } from './text';
  import {
    HARNESS_NAME,
    MARKET_HARNESSES,
    type MarketItem,
    type MarketPlanRequest,
    type MarketSource,
    type Marketplace,
    type MarketplaceState,
  } from './types';

  let {
    sources,
    items,
    forms,
    focus,
    say,
    reloadFailed,
    onclose,
    onplanned,
    onremove,
    onask,
    onshow,
    onauth,
  }: {
    /** 掲載元(ハーネスの 3 つを使う)。パネルを開いても通信しない(持っている一覧を描く) */
    sources: MarketSource[];
    /** 掲載(行の「掲載を見る」の件数) */
    items: MarketItem[];
    forms: Record<MarketHarness, AddFormState>;
    /** 焦点の置き場所。替わるたびに焦点を移す */
    focus: PanelFocus;
    /** 読み上げる知らせ(「「名前」を追加しました」など) */
    say: string;
    /** 適用の後の読み直しに失敗した(前の一覧のまま) */
    reloadFailed: boolean;
    onclose: () => void;
    onplanned: (req: MarketPlanRequest, planned: AddPlanned) => void;
    onremove: (m: Marketplace) => void;
    onask: () => void;
    onshow: (m: Marketplace) => void;
    onauth: () => void;
  } = $props();

  let headingEl: HTMLHeadingElement | undefined = $state();

  const groups = $derived(
    MARKET_HARNESSES.flatMap((harness) => {
      const source = sources.find((s) => s.id === MARKET_SOURCE[harness]);
      return source ? [{ harness, source, rows: source.markets ?? [] }] : [];
    }),
  );

  /** 行ごとの掲載の数(「掲載を見る(n)」。0 件ならボタンを出さない) */
  const counts = $derived.by(() => {
    const plugins = items.filter((i) => i.kind === 'plugin');
    return new Map(groups.flatMap((g) => g.rows.map((m) => [m.id, plugins.filter((i) => inMarketplace(i, m)).length] as const)));
  });

  /** 状態の線の形(DESIGN.md の言葉。bad: 錆色の破線と警告の記号) */
  const LOOK: Record<MarketplaceState, 'quiet' | 'dotted' | 'dashed' | 'bad'> = {
    ok: 'quiet',
    stale: 'dotted',
    notFetched: 'quiet',
    inaccessible: 'bad',
    missing: 'bad',
    invalid: 'bad',
    unsupported: 'quiet',
    networkPath: 'quiet',
    off: 'dashed',
  };

  /**
   * 行の注記が問題(錆色)か。Copilot の読めない種類は、ほかの marketplace まで読めなくするので警告にする
   * (docs/PLAN.md の段 M)
   */
  const trouble = (m: Marketplace) =>
    LOOK[m.state] === 'bad' || m.state === 'stale' || (m.state === 'unsupported' && m.harness === 'copilot');

  const LAYER: Partial<Record<Marketplace['layer'], Key>> = {
    knownOnly: 'mkt.layer.knownOnly',
    declaredOnly: 'mkt.layer.declaredOnly',
    copyOnly: 'mkt.layer.copyOnly',
    cliOnly: 'mkt.layer.cliOnly',
    personal: 'mkt.layer.personal',
  };

  function basis(m: Marketplace): string {
    const b = m.fetchedBasis;
    if (!b) return '';
    if (b === 'recorded')
      return m.harness === 'claude'
        ? t('mkt.basis.recordedClaude')
        : m.harness === 'copilot'
          ? t('mkt.basis.recordedCopilot')
          : t('mkt.basis.recorded', { harness: HARNESS_NAME[m.harness] });
    return t(`mkt.basis.${b}`);
  }

  /** 導入数の title: 範囲の内訳 */
  function breakdown(m: Marketplace): string {
    const parts = (['user', 'project', 'local'] as const)
      .filter((s) => m.installed[s] > 0)
      .map((s) => t('mkt.scopeCount', { scope: t(`scope.${s}`), n: m.installed[s] }));
    return parts.length ? parts.join(t('sep.dot')) : t('mkt.installedNone');
  }

  /** manifest を読んでいない状態(取得していない・読まない種類や場所) */
  const NOT_READ: readonly MarketplaceState[] = ['notFetched', 'inaccessible', 'unsupported', 'networkPath'];
  const pluginsWhy = (m: Marketplace) =>
    t(m.layer === 'builtIn' ? 'mkt.pluginsBuiltIn' : NOT_READ.includes(m.state) ? 'mkt.pluginsNotRead' : 'mkt.pluginsUnknown');
  /** 所有者が出せない理由。「manifest に無い」と言うのは、manifest を読めた行だけ */
  const ownerWhy = (m: Marketplace) =>
    t(
      m.layer === 'builtIn' || (m.state !== 'ok' && m.state !== 'stale')
        ? 'mkt.ownerNotRead'
        : m.harness === 'codex'
          ? 'mkt.ownerCodex'
          : 'mkt.ownerUnknown',
    );
  /**
   * サーバーの文(終わりの無い 1 節)を、パネルの文(句点で終わる)と並べるときの形。句点を足して揃える
   * (確認の画面の said と同じ)
   */
  const said = (v: Parameters<typeof tx>[0]) => sentence(tx(v));
  /** 掲載元の注記のうち、ハーネスの注記(notes)と同じ文を除いたもの(0 行のときに 2 回出さない) */
  const otherMessages = (s: (typeof groups)[number]['source']) => {
    const noted = new Set((s.notes ?? []).map((n) => tx(n)));
    return (s.messages ?? []).filter((m) => !noted.has(tx(m)));
  };

  function targetOf(f: PanelFocus): HTMLElement | null {
    const by = (id: string) => document.getElementById(id);
    switch (f.to) {
      case 'heading':
        return headingEl ?? null;
      case 'group':
        return by(`mkt-g-${f.harness}`);
      case 'row': {
        const rows = groups.find((g) => g.harness === f.harness)?.rows ?? [];
        const m = rows.find((x) => x.id === f.id) ?? rows.find((x) => x.name.toLowerCase() === f.name?.toLowerCase());
        return (m ? by(`mkt-r-${m.id}`) : null) ?? by(`mkt-g-${f.harness}`);
      }
      case 'remove':
        return by(`mkt-rm-${f.id}`) ?? by(`mkt-g-${f.harness}`);
      case 'review':
        return by(`mkt-add-${f.harness}`)?.querySelector<HTMLElement>('button[type="submit"]') ?? by(`mkt-g-${f.harness}`);
      case 'ask':
        return by('mkt-ask') ?? by('mkt-g-copilot');
    }
  }

  // 開いたときと、置き場所が替わったとき(適用の後の読み直しで行が増減した後)だけ焦点を移す
  let placed: PanelFocus | null = null;
  $effect(() => {
    const f = focus;
    if (f === placed) return;
    placed = f;
    tick().then(() => (targetOf(f) ?? headingEl)?.focus());
  });

  async function toggleAdd(harness: MarketHarness) {
    const form = forms[harness];
    form.open = !form.open;
    if (!form.open) return;
    await tick();
    document.getElementById(`mkt-src-${harness}`)?.focus();
  }
</script>

<!-- 手で打つコマンド(訳さない)と、acm の外で動くことの注記 -->
{#snippet manualCommand(cmd: string)}
  <code class="manual" translate="no">{cmd}</code>
  <p class="quiet-note">{t('mkt.manualNote')}</p>
{/snippet}

{#snippet info(text: string)}
  <p class="info"><Icon name="info" size={13} /><span>{text}</span></p>
{/snippet}

<Modal labelledby="mkt-title" onescape={onclose}>
  <header>
    <h2 id="mkt-title" bind:this={headingEl} tabindex="-1">{t('mkt.title')}</h2>
    <p class="sub">{t('mkt.note')}</p>
  </header>

  <p class="vh" role="status">{say}</p>
  {#if reloadFailed}
    <p class="warn-line" role="alert"><Icon name="alert" size={14} />{t('mkt.reloadFailed')}</p>
  {/if}

  {#each groups as g (g.harness)}
    {@const name = HARNESS_NAME[g.harness]}
    {@const form = forms[g.harness]}
    <section class="group" aria-labelledby="mkt-g-{g.harness}">
      <div class="ghead">
        <h3 id="mkt-g-{g.harness}" tabindex="-1" translate="no">{name}</h3>
        {#if g.source.detected === false}<span class="undetected">{t('harness.notDetected')}</span>{/if}
        {#if g.source.cli}
          <p class="clipath">
            <span>{t('mkt.cli')}:</span> <span class="mono" translate="no">{g.source.cli.resolved}</span>{#if g.source.cli.runner}<span
                >{t('cf.runByPre')}<span class="mono" translate="no">{g.source.cli.runner}</span>{t('cf.runByPost')}</span
              >{/if}
          </p>
        {/if}
      </div>

      {#if g.harness === 'copilot'}
        {#if !g.source.cliList?.ok}{@render info(t('mkt.limit.copilot'))}{/if}
        {@render info(t('mkt.limit.copilotPrivate'))}
      {:else if g.harness === 'codex'}
        {@render info(t('mkt.limit.codex'))}
      {/if}
      {#each g.source.notes ?? [] as n, i (i)}{@render info(said(n))}{/each}
      {#if g.rows.length === 0}
        <!-- 行が 1 つも無いときだけ、掲載元の注記を出す(行があるときは、同じ文が行に出る) -->
        {#each otherMessages(g.source) as msg, i (i)}
          {#if g.source.state === 'error'}
            <p class="msg bad"><Icon name="alert" size={13} /><span>{said(msg)}</span></p>
          {:else}
            {@render info(said(msg))}
          {/if}
        {/each}
      {/if}

      <div class="tools">
        {#if g.source.add?.can}
          <button
            type="button"
            class="plain"
            aria-expanded={form.open}
            aria-controls="mkt-addbox-{g.harness}"
            aria-label={t('mkt.addAria', { harness: name })}
            onclick={() => toggleAdd(g.harness)}>{t('mkt.add')}</button
          >
        {/if}
        {#if g.harness === 'copilot'}
          <button type="button" class="plain" id="mkt-ask" aria-describedby="mkt-asknote" onclick={onask}>{t('mkt.ask')}</button>
        {/if}
      </div>
      {#if g.harness === 'copilot'}
        <p class="quiet-note" id="mkt-asknote">{t('mkt.askNote')}</p>
        {#if g.source.cliList}
          {#if g.source.cliList.ok}
            <p class="asked num">{t('mkt.askedAt', { time: fmtDateTime(g.source.cliList.ranAt) })}</p>
          {:else}
            <p class="msg bad">
              <Icon name="alert" size={13} /><span
                >{t('mkt.askFailedAt', { time: fmtDateTime(g.source.cliList.ranAt) })}
                {said(g.source.cliList.problem)}</span
              >
            </p>
          {/if}
        {/if}
      {/if}

      {#if g.source.add && !g.source.add.can}
        <!-- 追加できない理由(CLI が無い・書く場所が移されているなど)と、手で打つコマンド -->
        <div class="cannot">
          <p>{said(g.source.add.reason)}</p>
          {#if g.source.add.manual}{@render manualCommand(g.source.add.manual)}{/if}
        </div>
      {:else if g.source.add}
        <div id="mkt-addbox-{g.harness}">
          {#if form.open}
            <MarketplaceAddForm
              harness={g.harness}
              forms={g.source.add.forms}
              bind:source={forms[g.harness].source}
              bind:gitRef={forms[g.harness].gitRef}
              {onplanned}
              {onauth}
            />
          {/if}
        </div>
      {/if}

      {#if g.rows.length === 0}
        <!-- ハーネスの注記があるときは、それが無いことの理由を言っている -->
        {#if !g.source.notes?.length}<p class="empty">{t('mkt.empty')}</p>{/if}
      {:else}
        <ul class="rows">
          {#each g.rows as m (m.id)}
            {@const n = counts.get(m.id) ?? 0}
            <li class="row">
              <div class="line1">
                <h4 id="mkt-r-{m.id}" tabindex="-1" translate="no">{m.name}</h4>
                {#if m.default}<span class="mark" title={t('mkt.mark.defaultTitle', { harness: name })}>{t('mkt.mark.default')}</span>{/if}
                {#if m.layer === 'builtIn'}<span class="mark" title={t('mkt.mark.builtInTitle', { harness: name })}
                    >{t('mkt.mark.builtIn')}</span
                  >{/if}
                {#if m.autoUpdate}<span class="mark" title={t(m.autoUpdate === 'explicit' ? 'mkt.mark.autoExplicit' : 'mkt.mark.autoOfficial')}
                    >{t('mkt.mark.autoUpdate')}</span
                  >{/if}
                {#if LAYER[m.layer]}<span class="layer">{t(LAYER[m.layer]!)}</span>{/if}
                <span class="st {LOOK[m.state]}"
                  >{#if LOOK[m.state] === 'bad'}<Icon name="alert" size={12} />{/if}{t(`mkt.st.${m.state}`)}</span
                >
                {#if n > 0 || m.removable}
                  <span class="ops">
                    {#if n > 0}
                      <button type="button" class="plain" aria-label={t('mkt.showAria', { name: m.name, n: fmtCount(n) })} onclick={() => onshow(m)}
                        >{t('mkt.show', { n: fmtCount(n) })}</button
                      >
                    {/if}
                    {#if m.removable}
                      <button
                        type="button"
                        class="plain"
                        id="mkt-rm-{m.id}"
                        aria-label={t('mkt.removeAria', { name: m.name })}
                        onclick={() => onremove(m)}>{t('mkt.remove')}</button
                      >
                    {/if}
                  </span>
                {/if}
              </div>

              <dl class="facts">
                <div class="from">
                  <dt>{t('mkt.col.from')}</dt>
                  <dd>
                    <span>{t(`mkt.kind.${m.source.kind}`)}</span>
                    {#if m.source.shown}<span class="mono" translate="no"
                        >{m.source.shown}{#if m.source.gitRef}#{m.source.gitRef}{/if}</span
                      >{/if}
                    {#if m.source.sub}<span class="mono sub-path" translate="no">{m.source.sub}</span>{/if}
                  </dd>
                </div>
                <div>
                  <dt>{t('mkt.col.plugins')}</dt>
                  <dd class="num">
                    {#if m.plugins != null}{fmtCount(m.plugins)}{:else}<span title={pluginsWhy(m)}
                        ><span aria-hidden="true">—</span><span class="vh">{pluginsWhy(m)}</span></span
                      >{/if}
                  </dd>
                </div>
                <div>
                  <dt>{t('mkt.col.installed')}</dt>
                  <dd class="num">
                    <span title={breakdown(m)}>{fmtCount(m.installed.plugins)}<span class="vh">({breakdown(m)})</span></span>
                  </dd>
                </div>
                <div>
                  <dt>{t('mkt.col.owner')}</dt>
                  <dd>
                    {#if m.owner}<span translate="no">{m.owner}</span>{:else}<span title={ownerWhy(m)}
                        ><span aria-hidden="true">—</span><span class="vh">{ownerWhy(m)}</span></span
                      >{/if}
                  </dd>
                </div>
                <div>
                  <dt>{t('mkt.col.fetched')}</dt>
                  <dd class="num">
                    {#if m.fetchedBasis === 'inPlace'}{t('mkt.basis.inPlace')}{:else if m.fetchedAt}<span
                        title={[basis(m), fmtDateTimeLong(m.fetchedAt)].filter(Boolean).join(t('sep.dot'))}
                        >{fmtDateTime(m.fetchedAt)}<span class="vh">({basis(m)})</span></span
                      >{:else}<span title={t('mkt.never')}
                        ><span aria-hidden="true">—</span><span class="vh">{t('mkt.never')}</span></span
                      >{/if}
                  </dd>
                </div>
              </dl>

              {#each m.messages ?? [] as msg, i (i)}
                <p class="msg" class:bad={trouble(m)}>
                  <Icon name={trouble(m) ? 'alert' : 'info'} size={13} /><span>{said(msg)}</span>
                </p>
              {/each}
              {#if !m.removable && (m.reason || m.byHand || m.manual)}
                <!-- 理由 → 手で外す手順かコマンド → そのコマンドの注意、の順 -->
                <div class="cannot">
                  {#if m.reason}<p>{said(m.reason)}</p>{/if}
                  {#if m.byHand}<p>{said(m.byHand)}</p>{/if}
                  {#if m.manual}{@render manualCommand(m.manual)}{/if}
                  {#if m.caution}<p class="caution">{said(m.caution)}</p>{/if}
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/each}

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
  h2:focus {
    outline: none;
  }
  .sub {
    margin-top: 4px;
    color: var(--ink-2);
    max-width: 70ch;
  }
  .warn-line {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
    padding: 4px 10px;
    color: var(--warn);
    background: var(--warn-bg);
    border: 1px solid currentColor;
    font-weight: 600;
    border-radius: 6px;
  }
  .group {
    padding: 12px 0 4px;
  }
  .group + .group {
    border-top: 1px solid var(--line);
  }
  .ghead {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
  }
  h3 {
    font-size: var(--fs-4);
    font-weight: 600;
  }
  .undetected {
    color: var(--ink-3);
    font-size: var(--fs-1);
  }
  .clipath {
    font-size: var(--fs-1);
    color: var(--ink-2);
    overflow-wrap: anywhere;
    min-width: 0;
  }
  .mono {
    font-family: var(--mono);
    font-size: var(--fs-1);
    overflow-wrap: anywhere;
  }
  .info,
  .msg {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin-top: 4px;
    font-size: var(--fs-1);
    max-width: 90ch;
  }
  .info :global(svg),
  .msg :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .info > span,
  .msg > span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .msg {
    color: var(--ink-2);
  }
  .msg.bad {
    color: var(--warn);
  }
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  .tools:empty {
    display: none;
  }
  .quiet-note {
    margin-top: 3px;
    font-size: var(--fs-1);
    color: var(--ink-2);
    max-width: 80ch;
  }
  .asked {
    margin-top: 4px;
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .cannot {
    margin-top: 4px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .cannot .caution {
    color: var(--ink);
  }
  .manual {
    display: block;
    margin-top: 2px;
    padding: 3px 8px;
    background: var(--pre);
    border: 1px solid var(--hair);
    color: var(--ink);
    font: var(--fs-1) / 1.6 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    border-radius: 6px;
  }
  .empty {
    margin-top: 8px;
    padding: 6px 0;
    border-top: 1px solid var(--hair);
    color: var(--ink-2);
  }
  .rows {
    margin-top: 8px;
    border-top: 1px solid var(--line);
  }
  .row {
    padding: 7px 0 8px;
    border-bottom: 1px solid var(--hair);
  }
  .row:last-child {
    border-bottom: 0;
  }
  .line1 {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 10px;
  }
  h4 {
    margin: 0;
    font-size: var(--fs-2);
    font-weight: 600;
    overflow-wrap: anywhere;
    min-width: 0;
  }
  /* 既定・組み込み・自動更新は印(押せる絞り込みのチップと区別できるよう、枠を付けない) */
  .mark {
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .layer {
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .st {
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .st.quiet {
    font-weight: 400;
    color: var(--ink-2);
  }
  .st.dotted {
    box-shadow: inset 0 0 0 1px var(--line);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.dashed {
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st.bad {
    color: var(--warn);
    background: var(--badge);
    border-radius: 999px;
    padding: 0 8px;
  }
  .st :global(svg) {
    display: inline;
    vertical-align: -1px;
    margin-right: 3px;
  }
  .ops {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-left: auto;
    align-self: center;
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 1px 16px;
    margin-top: 3px;
    font-size: var(--fs-1);
  }
  .facts > div {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 5px;
    min-width: 0;
  }
  .facts dt {
    color: var(--ink-2);
    font-weight: 600;
  }
  .facts dd {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .from {
    flex-basis: 100%;
  }
  .from dd {
    display: flex;
    flex-wrap: wrap;
    gap: 0 8px;
  }
  .sub-path {
    color: var(--ink-2);
  }
  .plain {
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 3px 12px;
    font-weight: 600;
    font-size: var(--fs-1);
    border-radius: 6px;
  }
  .plain:hover {
    background: var(--hover);
  }
  .actions {
    margin-top: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .actions .plain {
    padding: 6px 18px;
    font-size: var(--fs-2);
  }
  @media (max-width: 759px) {
    .facts {
      flex-direction: column;
    }
    .facts > div {
      display: grid;
      grid-template-columns: 7.5em minmax(0, 1fr);
      gap: 0 8px;
    }
    .from {
      flex-basis: auto;
    }
    .ops {
      margin-left: 0;
      flex-basis: 100%;
      margin-top: 3px;
    }
  }
</style>
