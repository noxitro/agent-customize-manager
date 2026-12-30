<script lang="ts">
  import { onMount, tick } from 'svelte';
  import AssetTable from './lib/AssetTable.svelte';
  import type Backups from './lib/Backups.svelte';
  import type Browse from './lib/Browse.svelte';
  import ConfirmDialog from './lib/ConfirmDialog.svelte';
  import Detail from './lib/Detail.svelte';
  import FilterBar from './lib/FilterBar.svelte';
  import type Help from './lib/Help.svelte';
  import Icon from './lib/Icon.svelte';
  import KindTabs from './lib/KindTabs.svelte';
  import Mark from './lib/Mark.svelte';
  import TopBar from './lib/TopBar.svelte';
  import UpdateBar from './lib/UpdateBar.svelte';
  import {
    AuthError,
    WriteError,
    cancelUpdateCheck,
    checkUpdates,
    createPlan,
    createUpdatePlan,
    fetchAssets,
    restorePlan,
    shutdown,
  } from './lib/api';
  import { DESKTOP, watchAppUpdate } from './lib/appUpdate.svelte';
  import {
    baseFilter,
    matchesQuery,
    sortAssets,
    stateFilter,
    type QuitState,
    type ScopeFilter,
    type SortKey,
    type StateFilter,
    type View,
  } from './lib/filters';
  import { fmtCount, fmtDateTime, fmtTime, i18n, t, type Key } from './lib/i18n.svelte';
  import { market, matchesMarket } from './lib/market.svelte';
  import { current as currentPrefs, flushPrefs, keyboard, loaded, setPref } from './lib/prefs.svelte';
  import { hasUpdate, isDisabled, isUnknownState, parentOf } from './lib/labels';
  import { tx } from './lib/text';
  import {
    HARNESS_NAME,
    HARNESS_ORDER,
    KINDS,
    MARKET_KINDS,
    type Asset,
    type AssetsResponse,
    type Backup,
    type HarnessId,
    type Plan,
    type Kind,
    type MarketKind,
    type UpdateMethod,
  } from './lib/types';
  import type { Text } from './lib/text';

  type Load = 'loading' | 'ready' | 'error' | 'auth';

  /** 起動時の種類タブと並べ替え(保存した設定。無ければ既定)。view は保存しない */
  const start = currentPrefs();
  let load = $state<Load>('loading');
  let data = $state<AssetsResponse>({ assets: [], harnesses: [] });
  let view = $state<View>('mine');
  let kind = $state<Kind>(start.kind);
  /** 検索語は画面ごとに持つ(自分のもの・探索) */
  let queries = $state<Record<View, string>>({ mine: '', explore: '' });
  let marketKind = $state<MarketKind>(start.marketKind);
  let marketOverlay = $state(false);
  let scope = $state<ScopeFilter>('all');
  /** 選んだハーネス。空なら絞り込まない */
  let harnessSel = $state<HarnessId[]>([]);
  let stateSel = $state<StateFilter>('all');
  let sort = $state<SortKey>(start.sort);
  let selectedId = $state<string | null>(null);
  let overlayOpen = $state(false);
  let quit = $state<QuitState>('idle');
  let narrow = $state(false);
  let searchEl: HTMLInputElement | undefined = $state();
  let table: AssetTable | undefined = $state();
  let browse: Browse | undefined = $state();
  /**
   * 探索の画面(marketplace の管理を含む)・「見方」・バックアップの一覧は、最初の画面(自分のもの)に要らないので
   * 別の JS に分けて、起動した後の空き時間に読む(127.0.0.1 から読むだけで、外へは通信しない)。読み終わる前に
   * 開いたら、そのときに読む(失敗したら、次に開いたときに読み直す)
   */
  let BrowseView = $state<typeof Browse | null>(null);
  let HelpView = $state<typeof Help | null>(null);
  let BackupsView = $state<typeof Backups | null>(null);
  const loading = new Map<string, Promise<void>>();
  function later<M>(key: string, get: () => Promise<M>, set: (m: M) => void): void {
    if (!loading.has(key)) loading.set(key, get().then(set, () => void loading.delete(key)));
  }
  const loadBrowse = () => later('browse', () => import('./lib/Browse.svelte'), (m) => (BrowseView = m.default));
  const loadHelp = () => later('help', () => import('./lib/Help.svelte'), (m) => (HelpView = m.default));
  const loadBackups = () => later('backups', () => import('./lib/Backups.svelte'), (m) => (BackupsView = m.default));
  $effect(() => {
    if (view === 'explore') loadBrowse();
  });
  $effect(() => {
    if (helpOpen) loadHelp();
  });
  $effect(() => {
    if (backupsOpen) loadBackups();
  });
  /** 骨組みを出さない読み直しの最中 */
  let refreshing = $state(false);
  /** 読み直しの最中に、もう一度頼まれた(終わったら読み直す) */
  let again = false;
  let lastFetch = 0;
  let endHeading: HTMLHeadingElement | undefined = $state();
  /** 確認の画面(切り替え・バックアップから戻す) */
  let confirm = $state<{
    heading: string;
    /** 見出しの下に添える文(どのバックアップか、など) */
    sub?: string;
    /** どの操作の確認か(主ボタンの名前を決める) */
    action: 'toggle' | 'restore' | 'undo' | 'update';
    /** 更新の方法(計画を読むまでの文。git は計画を作るときにコミットを取得する) */
    method?: UpdateMethod;
    make: () => Promise<Plan>;
    /** バックアップの一覧から開いた(やめたら一覧へ戻る) */
    fromBackups?: boolean;
    /** 適用の後に「元に戻す」を出す(戻す操作そのものには出さない) */
    undoable?: boolean;
  } | null>(null);
  let backupsOpen = $state(false);
  /** 「見方」(画面の短い説明) */
  let helpOpen = $state(false);
  const modal = $derived(confirm !== null || backupsOpen || helpOpen);

  /**
   * 更新の確認(押したときだけ。起動したときも定期にも確かめない)。scope は 'all'(全体)か資産の id。
   * 確かめている間に「止める」を押すと stopping になる(読み取りのうちは中断できる)
   */
  let check = $state<{ scope: string; stopping: boolean } | null>(null);
  let checkAbort: AbortController | null = null;
  /** 確認の知らせ(role=status)。言語を切り替えても描き直すよう、辞書のキーと値で持つ */
  let checkSay = $state<{ key: Key; params?: Record<string, string | number> }[]>([]);
  /** 確認の要求そのものが届かなかった(scope ごと。text が空なら画面の文) */
  let checkError = $state<{ scope: string; text: Text | null } | null>(null);
  /** 最後の確認で GitHub が言った残りの回数と、戻る時刻(ISO 8601) */
  let rate = $state<{ remaining?: number; resetAt?: string } | null>(null);
  /** 確認できなかったものの通知の箇条を開いている */
  let updatesOpen = $state(false);
  /** 確認・バックアップ・見方の画面を開いた元(閉じたら焦点を戻す) */
  let opener: HTMLElement | null = null;

  function remember() {
    // 開くと一覧が inert になり焦点が外れるので、その前に覚える
    if (!modal && document.activeElement instanceof HTMLElement && document.activeElement !== document.body) {
      opener = document.activeElement;
    }
  }

  async function closeModal() {
    confirm = null;
    backupsOpen = false;
    helpOpen = false;
    await tick();
    if (opener?.isConnected) opener.focus();
    else if (selectedId) table?.focusRow(selectedId);
    opener = null;
  }

  // 終了・期限切れの画面に切り替わったら、見出しへ焦点を移して読み上げさせる
  $effect(() => {
    endHeading?.focus();
  });

  // 種類タブと並べ替えを覚える(保存済みと同じ値なら送らないので、起動しただけでは送らない)
  $effect(() => setPref('kind', kind));
  $effect(() => setPref('sort', sort));
  $effect(() => setPref('marketKind', marketKind));

  /** 検索語に合う資産(種類をまたぐ)。タブの件数と「ほかの種類に一致」に使う */
  const searching = $derived(queries.mine.trim() !== '');
  const hits = $derived(data.assets.filter((a) => matchesQuery(a, queries.mine.trim())));
  const kindCounts = $derived(
    Object.fromEntries(KINDS.map((k) => [k, hits.filter((a) => a.kind === k).length])) as Record<Kind, number>,
  );
  const kindUpdates = $derived(
    Object.fromEntries(KINDS.map((k) => [k, hits.filter((a) => a.kind === k && hasUpdate(a)).length])) as Record<Kind, number>,
  );
  const otherKinds = $derived(KINDS.filter((k) => k !== kind && kindCounts[k] > 0));
  const kindAssets = $derived(data.assets.filter((a) => a.kind === kind));
  const base = $derived(baseFilter(kindAssets, { query: queries.mine, scope, harnesses: harnessSel, state: stateSel }));
  const counts = $derived({
    all: base.length,
    update: base.filter(hasUpdate).length,
    disabled: base.filter(isDisabled).length,
    unknown: base.filter(isUnknownState).length,
  });
  const rows = $derived(sortAssets(stateFilter(base, stateSel), sort));
  /** 広い幅では、選んでいなければ先頭の行のラベルを出す */
  const current = $derived(rows.find((a) => a.id === selectedId) ?? (narrow ? undefined : rows[0]));
  const harnessErrors = $derived(data.harnesses.filter((h) => h.errors?.length));
  /** 読めなかった設定の通知の 1 行(ハーネスの名前を決まった順に。どのハーネスにも属さないものは最後に acm) */
  const errorsLine = $derived.by(() => {
    const names = HARNESS_ORDER.filter((id) => harnessErrors.some((h) => h.id === id)).map((id) => HARNESS_NAME[id]);
    if (data.errors?.length) names.push('acm');
    return t('harness.errorsLine', { names: names.join(t('sep.list')) });
  });
  /** 通知の箇条を開いている(読み直しても保つ) */
  let errorsOpen = $state(false);
  const filtered = $derived(searching || scope !== 'all' || harnessSel.length > 0 || stateSel !== 'all');
  const found = $derived(data.harnesses.filter((h) => h.detected));

  // ---- 更新(P5) ----
  const byId = $derived(new Map(data.assets.map((a) => [a.id, a])));
  /** 確かめられる資産があるときだけ「更新を確認」を出す(P5 より前の acm.exe では出さない) */
  const checkable = $derived(data.assets.some((a) => a.updateInfo?.canCheck));
  /** この種類に確かめられるものがあるときだけ、絞り込みの帯に確認の鮮度を添える */
  const kindCheckable = $derived(kindAssets.some((a) => a.updateInfo?.canCheck));
  /** 「更新を確認」の説明: どこへ何回問い合わせるか(GitHub の回数・git のリポジトリ・プラグインは通信しない) */
  const checkTitle = $derived.by(() => {
    const u = data.updates;
    const parts = [t('tab.checkHint')];
    if (u?.githubQueries) parts.push(u.githubQueries === 1 ? t('tab.checkGithubOne') : t('tab.checkGithub', { n: u.githubQueries }));
    if (u?.gitRepos) parts.push(u.gitRepos === 1 ? t('tab.checkGitOne') : t('tab.checkGit', { n: u.gitRepos }));
    if (data.assets.some((a) => a.kind === 'plugin' && a.updateInfo?.canCheck)) parts.push(t('tab.checkLocal'));
    return parts.join(t('sep.sentence'));
  });
  const updFailed = $derived(data.updates?.failed ?? []);
  const failLine = $derived(t('notice.checkFailed', { names: updFailed.map((f) => f.name).join(t('sep.list')) }));
  /** GitHub の残りの回数(尽きたときと、最後の確認で 10 回以下になったときだけ。時刻は画面の地の時刻) */
  const rateLine = $derived.by(() => {
    const until = data.updates?.rateLimitedUntil;
    if (until && Date.parse(until) > Date.now()) return t('notice.rate', { n: 0, time: fmtTime(until) });
    // 戻る時刻を過ぎた残りの回数は古いので出さない
    if (rate?.remaining != null && rate.remaining <= 10 && rate.resetAt && Date.parse(rate.resetAt) > Date.now())
      return t('notice.rate', { n: rate.remaining, time: fmtTime(rate.resetAt) });
    return '';
  });
  const checkState = $derived(!check ? 'idle' : check.scope !== 'all' ? 'busy' : check.stopping ? 'stopping' : 'checking');
  const errorText = (e: { text: Text | null } | null) => (e ? tx(e.text) || t('upd.requestFailed') : '');

  async function reload() {
    load = 'loading';
    try {
      data = await fetchAssets();
      load = 'ready';
    } catch (e) {
      load = e instanceof AuthError ? 'auth' : 'error';
    }
    lastFetch = Date.now();
  }

  /** 骨組みを出さずに読み直し、選んでいる行を保つ(適用の後・再読み込み・タブに戻ったとき) */
  async function refresh() {
    // 走っている読み直しは、適用の前に始まったものかもしれない。捨てずに、終わったらもう一度読む
    if (refreshing) {
      again = true;
      return;
    }
    refreshing = true;
    try {
      do {
        again = false;
        data = await fetchAssets();
        load = 'ready';
      } while (again);
    } catch (e) {
      load = e instanceof AuthError ? 'auth' : 'error';
    } finally {
      refreshing = false;
      again = false;
      lastFetch = Date.now();
    }
  }

  /**
   * タブに戻ってきたら読み直す。開いたままの間に、ほかのプログラム(動いているハーネス)が
   * 設定を書き換えていることがあるため。確認の画面を開いている間は、差分の前提を動かさない。
   */
  function onreturn() {
    if (document.visibilityState !== 'visible' || modal || quit !== 'idle') return;
    if (load !== 'ready' || Date.now() - lastFetch < 5000) return;
    refresh();
  }

  function toggle(a: Asset, enabled: boolean, harnesses?: HarnessId[]) {
    remember();
    confirm = {
      heading: t(enabled ? 'cf.titleOn' : 'cf.titleOff', { name: a.name }),
      action: 'toggle',
      make: () => createPlan({ assetId: a.id, enabled, harnesses }),
      undoable: true,
    };
  }

  /** 更新の確認の画面(計画を作るときに新しい版を取得する。適用するまでは書かない) */
  function update(a: Asset) {
    remember();
    const method = a.updateInfo?.method;
    confirm = {
      // 計画を読むまでの題名も、サーバーの題名と同じ形にする(git はリポジトリを更新する)
      heading: t(method === 'git' ? 'cf.titleGitUpdate' : 'cf.titleUpdate', { name: a.name }),
      action: 'update',
      method,
      make: () => createUpdatePlan({ assetId: a.id }),
      undoable: true,
    };
  }

  /**
   * 更新を確認する(id を省くと、確かめられるものすべて)。押したときだけ呼ぶ。
   * 結果の状態は一覧を読み直して描き、知らせは role=status で読み上げる
   */
  async function runCheck(id?: string) {
    if (check || load !== 'ready') return;
    const one = id ? byId.get(id) : undefined;
    const scope = id ?? 'all';
    check = { scope, stopping: false };
    checkError = null;
    checkSay = [one ? { key: 'upd.checkingOne', params: { name: one.name } } : { key: 'upd.checkingAll' }];
    const ctl = new AbortController();
    checkAbort = ctl;
    try {
      const r = await checkUpdates(id ? { assetIds: [id] } : {}, ctl.signal);
      if (r.github) rate = r.github;
      await refresh();
      if (r.cancelled) checkSay = [{ key: 'upd.stopped' }];
      else if (one) checkSay = [oneResult(id!, one.name)];
      else {
        checkSay = [r.available ? { key: 'upd.found', params: { n: r.available } } : { key: 'upd.none' }];
        if (r.failed) checkSay.push({ key: 'upd.failed', params: { n: r.failed } });
      }
    } catch (e) {
      if (e instanceof AuthError) {
        load = 'auth';
      } else if (ctl.signal.aborted) {
        // 止める経路に届かなかったので、待つのをやめた(確かめた分はサーバーが記録している)
        await refresh();
        checkSay = [{ key: 'upd.stopped' }];
      } else {
        checkError = { scope, text: e instanceof WriteError ? (e.problem.lines[0] ?? null) : null };
        checkSay = [];
      }
    } finally {
      check = null;
      checkAbort = null;
    }
  }

  /** 1 件の確認の結果(読み直した一覧で決める) */
  function oneResult(id: string, name: string): { key: Key; params: Record<string, string> } {
    const a = byId.get(id);
    const key: Key = tx(a?.updateInfo?.problem)
      ? 'upd.oneFailed'
      : a?.update === 'available'
        ? 'upd.oneAvailable'
        : a?.update === 'latest'
          ? 'upd.oneLatest'
          : 'upd.oneNone';
    return { key, params: { name } };
  }

  /** 確かめている間の「止める」。止める経路が無い・届かないときは、待つのをやめる */
  async function stopCheck() {
    const run = check;
    if (!run || run.stopping) return;
    run.stopping = true;
    let ok = false;
    try {
      ok = await cancelUpdateCheck();
    } catch (e) {
      if (e instanceof AuthError) load = 'auth';
    }
    if (!ok) checkAbort?.abort();
    // 止めると言った確認が返らないときも、10 秒で待つのをやめる
    else setTimeout(() => check === run && checkAbort?.abort(), 10_000);
  }

  /** プラグインに含まれるものの「プラグインを開く」: Plugins のタブへ移り、その行を選んで焦点を置く */
  async function openPlugin(id: string) {
    const p = byId.get(id);
    if (!p) return;
    overlayOpen = false;
    kind = p.kind;
    selectedId = id;
    // 絞り込みで隠れていれば、条件を解除して出す
    if (!rows.some((r) => r.id === id)) clearFilters();
    await tick();
    table?.focusRow(id);
  }

  function restore(b: Backup) {
    backupsOpen = false;
    confirm = {
      heading: t('cf.titleRestore'),
      // git の記録はファイルを写していないので、「ファイルを戻す」ではなく作業ツリーを前のコミットへ戻すと言う
      sub: t(b.git ? 'cf.restoreSubGit' : 'cf.restoreSub', { date: fmtDateTime(b.createdAt), title: tx(b.title) }),
      action: 'restore',
      make: () => restorePlan(b.id),
      fromBackups: true,
    };
  }

  /** 適用した直後の「元に戻す」: いま作ったバックアップへ戻す確認に進む */
  function undo(backupId: string) {
    confirm = { heading: t('cf.undoTitle'), action: 'undo', make: () => restorePlan(backupId) };
  }

  /** 戻す確認を「やめる」: バックアップの一覧へ戻る */
  function backToBackups() {
    confirm = null;
    backupsOpen = true;
  }

  async function doQuit() {
    quit = 'running';
    try {
      // 直前に変えた設定を送り切ってから止める(待つのは長くても 1.5 秒)
      await Promise.race([flushPrefs(), new Promise((ok) => setTimeout(ok, 1500))]);
      await shutdown();
      quit = 'done';
    } catch (e) {
      if (e instanceof AuthError) load = 'auth';
      quit = 'failed';
    }
  }

  const kindTabs = $derived(
    KINDS.map((k) => ({
      id: k,
      label: t(`kind.${k}`),
      count: load === 'ready' ? kindCounts[k] : null,
      flag: load === 'ready' ? kindUpdates[k] : 0,
    })),
  );
  const marketReady = $derived(market.load === 'ready');
  const marketSearching = $derived(queries.explore.trim() !== '');
  const marketHits = $derived(market.data.items.filter((i) => matchesMarket(i, queries.explore.trim())));
  const marketCounts = $derived(
    Object.fromEntries(MARKET_KINDS.map((k) => [k, marketHits.filter((i) => i.kind === k).length])) as Record<MarketKind, number>,
  );
  const marketTabs = $derived(
    MARKET_KINDS.map((k) => ({ id: k, label: t(`mkind.${k}`), count: marketReady ? marketCounts[k] : null })),
  );
  const authLost = $derived(load === 'auth' || market.load === 'auth');
  const anyOverlay = $derived(overlayOpen || marketOverlay || modal);

  function clearFilters() {
    queries.mine = '';
    scope = 'all';
    harnessSel = [];
    stateSel = 'all';
  }

  /** 検索欄で ↓ か Enter: 一覧の行へ */
  function toList() {
    if (view === 'explore') browse?.focusFirst();
    else if (rows.length) table?.focusRow(current?.id ?? rows[0].id);
  }

  function selectKind(k: Kind) {
    kind = k;
    selectedId = null;
    overlayOpen = false;
  }

  /** 「ほかの種類に一致」から移る。押したボタンは消えるので、移った先の行(無ければタブ)へ焦点を移す */
  async function jumpKind(k: Kind) {
    selectKind(k);
    await tick();
    if (rows.length) table?.focusRow(rows[0].id);
    else document.getElementById(`tab-${k}`)?.focus();
  }

  async function jumpMarketKind(k: MarketKind) {
    marketKind = k;
    await tick();
    if (!browse?.focusFirst()) document.getElementById(`mtab-${k}`)?.focus();
  }

  function open(id: string) {
    selectedId = id;
    if (narrow) overlayOpen = true;
  }

  async function closeOverlay() {
    overlayOpen = false;
    await tick();
    if (selectedId) table?.focusRow(selectedId);
  }

  /** 文字を打ち込む欄か(ラジオやチェックボックスのチップ、ボタンは含めない) */
  function isTextEntry(el: Element): boolean {
    if (el.closest('textarea, select, [contenteditable]:not([contenteditable="false"])')) return true;
    return el instanceof HTMLInputElement && !['radio', 'checkbox', 'button', 'submit', 'reset', 'range', 'color', 'file'].includes(el.type);
  }

  /**
   * 数字で種類を開き(自分のものは 1–5、探索は 1–3)、R で読み直す(自分のものだけ)。
   * 一覧・絞り込み・詳細・種類タブに焦点があるときだけ効かせる(body や上部の帯では効かない)。
   * 1 文字キーの近道(/ を含む)は「見方」のスイッチで止められ、止めている間は何もしない
   * (WCAG 2.1.4 には、この止める手段で応える。設定の shortcuts)。
   * 探索の R は、ネットワークに出て GitHub の未認証の上限も減らすので、割り当てない。
   * 処理したキーのときだけ true を返す。
   */
  function shortcut(e: KeyboardEvent, target: Element): boolean {
    if (!keyboard.shortcuts) return false;
    // Ctrl+数字はブラウザのタブ移動なので奪わない
    if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing || e.repeat) return false;
    const onTabs = !!target.closest('[role="tablist"]');
    if (!onTabs && !target.closest('#work, #mwork')) return false;
    if (/^[1-9]$/.test(e.key)) {
      const n = Number(e.key);
      if (view === 'mine') {
        const k = KINDS[n - 1];
        if (!k) return false;
        if (k !== kind) {
          if (onTabs) {
            // 矢印キーと同じく、焦点はタブに置いたまま
            selectKind(k);
            tick().then(() => document.getElementById(`tab-${k}`)?.focus());
          } else jumpKind(k);
        }
        return true;
      }
      const k = MARKET_KINDS[n - 1];
      if (!k) return false;
      if (k !== marketKind) {
        if (onTabs) {
          marketKind = k;
          tick().then(() => document.getElementById(`mtab-${k}`)?.focus());
        } else jumpMarketKind(k);
      }
      return true;
    }
    if ((e.key === 'r' || e.key === 'R') && view === 'mine' && load === 'ready' && !refreshing) {
      refresh();
      return true;
    }
    return false;
  }

  function onkeydown(e: KeyboardEvent) {
    if (modal) return;
    if (e.key === 'Escape' && overlayOpen && view === 'mine') {
      e.preventDefault();
      closeOverlay();
      return;
    }
    const target = e.target;
    if (!(target instanceof Element) || anyOverlay || isTextEntry(target)) return;
    if (e.key === '/' && keyboard.shortcuts) {
      e.preventDefault();
      searchEl?.focus();
      return;
    }
    if (shortcut(e, target)) e.preventDefault();
  }

  onMount(() => {
    document.documentElement.lang = i18n.lang;
    const mq = matchMedia('(max-width: 1023px)');
    document.addEventListener('visibilitychange', onreturn);
    window.addEventListener('focus', onreturn);
    const sync = async () => {
      const wasOverlay = overlayOpen;
      narrow = mq.matches;
      if (!narrow) overlayOpen = false;
      // 幅の切り替えで焦点が失われたら、選んでいる行へ戻す
      await tick();
      if ((wasOverlay || document.activeElement === document.body) && selectedId) table?.focusRow(selectedId);
    };
    sync();
    mq.addEventListener('change', sync);
    reload();
    const unwatch = watchAppUpdate();
    const idle = requestIdleCallback(
      () => {
        loadBrowse();
        loadHelp();
        loadBackups();
      },
      { timeout: 2000 },
    );
    // 開発サーバー(meta が無い)では、後から読んだ設定で、まだ変えていない値だけを置き換える
    loaded.then((p) => {
      if (!p) return;
      if (p.kind && kind === start.kind) selectKind(p.kind);
      if (p.sort && sort === start.sort) sort = p.sort;
      if (p.marketKind && marketKind === start.marketKind) marketKind = p.marketKind;
    });
    return () => {
      mq.removeEventListener('change', sync);
      document.removeEventListener('visibilitychange', onreturn);
      window.removeEventListener('focus', onreturn);
      cancelIdleCallback(idle);
      unwatch();
    };
  });
</script>

<svelte:window {onkeydown} />

<!-- 詳細(広い幅は右の列、狭い幅は重ねる)。更新の確認の進みと、プラグインに含まれるものの親を渡す -->
{#snippet detail(a: Asset, overlay: boolean)}
  <Detail
    asset={a}
    harnesses={data.harnesses}
    {overlay}
    onclose={overlay ? closeOverlay : undefined}
    onauth={() => (load = 'auth')}
    ontoggle={(on, hs) => toggle(a, on, hs)}
    busy={modal}
    parent={parentOf(a, byId)}
    checking={!check ? 'idle' : check.scope === 'all' || check.scope === a.id ? 'this' : 'other'}
    checkError={checkError?.scope === a.id ? errorText(checkError) : ''}
    oncheck={() => runCheck(a.id)}
    onupdate={() => update(a)}
    onopenplugin={openPlugin}
  />
{/snippet}

{#if quit === 'done' || authLost}
  <main class="end">
    <div class="end-label" role="alert">
      <h1 bind:this={endHeading} tabindex="-1">{quit === 'done' ? t('quit.doneTitle') : t('auth.title')}</h1>
      <p>{quit === 'done' ? t('quit.done') : t('auth.expired')}</p>
    </div>
  </main>
{:else}
  <div class="app">
    <header class="top" inert={anyOverlay}>
      <UpdateBar />
      <TopBar
        {view}
        onview={(v) => (view = v)}
        bind:query={queries[view]}
        placeholder={view === 'mine' ? t('search.placeholder') : t('search.placeholderMarket')}
        bind:searchEl
        ontolist={toList}
        {quit}
        onquit={DESKTOP ? undefined : doQuit}
        onbackups={() => {
          remember();
          backupsOpen = true;
        }}
        onhelp={() => {
          remember();
          helpOpen = true;
        }}
      />
      {#if view === 'mine'}
        <KindTabs
          tabs={kindTabs}
          selected={kind}
          onselect={selectKind}
          label={t('kind.tabs')}
          summary={load === 'ready'
            ? searching
              ? t('summary.hits', { n: hits.length })
              : t('summary.all', { n: data.assets.length })
            : null}
          idPrefix="tab"
          controls="work"
          keys={keyboard.shortcuts}
          onreload={load === 'ready' ? refresh : undefined}
          reloading={refreshing}
          oncheck={load === 'ready' && checkable ? () => runCheck() : undefined}
          {checkState}
          onstop={stopCheck}
          {checkTitle}
        />
      {:else}
        <KindTabs
          tabs={marketTabs}
          selected={marketKind}
          onselect={(k) => (marketKind = k)}
          label={t('mkind.tabs')}
          summary={marketReady
            ? marketSearching
              ? t('summary.hits', { n: fmtCount(marketHits.length) })
              : t('msummary.all', { n: fmtCount(market.data.items.length) })
            : null}
          idPrefix="mtab"
          controls="mwork"
          keys={keyboard.shortcuts}
        />
      {/if}
    </header>

    <main class="main" inert={modal}>
      {#if view === 'explore'}
        {#if BrowseView}
          <BrowseView
            bind:this={browse}
            kind={marketKind}
            counts={marketCounts}
            onkind={jumpMarketKind}
            query={queries.explore}
            {narrow}
            bind:overlayOpen={marketOverlay}
            onclearquery={() => (queries.explore = '')}
            onapplied={refresh}
            onbackups={() => {
              remember();
              backupsOpen = true;
            }}
          />
        {/if}
      {:else}
        <div
          class="work"
          class:solo={!narrow && !current && load !== 'loading'}
          id="work"
          role="tabpanel"
          aria-labelledby="tab-{kind}"
        >
          <section class="list" inert={overlayOpen} aria-busy={load === 'loading' || refreshing}>
            {#if data.errors?.length || harnessErrors.length}
              <!-- 1 行にたたむ(どのタブにも出るので、高さを取らない)。「詳細」で箇条を開く -->
              <div class="notice">
                <div class="notice-line">
                  <Icon name="alert" size={15} />
                  <!-- 読み上げは 1 行目だけ(開いたときに箇条を読み上げ直さない) -->
                  <p class="notice-title" role="status" title={errorsLine}>{errorsLine}</p>
                  <button
                    type="button"
                    class="notice-more"
                    aria-expanded={errorsOpen}
                    aria-controls="harness-errors"
                    onclick={() => (errorsOpen = !errorsOpen)}>{t('harness.errorsMore')}<Icon name="chevron" size={13} /></button
                  >
                </div>
                <ul id="harness-errors" hidden={!errorsOpen}>
                  {#each data.errors ?? [] as err, i (i)}<li>{tx(err)}</li>{/each}
                  {#each harnessErrors as h (h.id)}
                    {#each h.errors ?? [] as err, i (i)}<li><b>{HARNESS_NAME[h.id]}</b>: {tx(err)}</li>{/each}
                  {/each}
                </ul>
              </div>
            {/if}

            {#if updFailed.length}
              <!-- 更新を確認できなかったもの: 読めなかった設定の通知と同じ 1 行の形(読み上げは確認の知らせが受け持つ) -->
              <div class="notice">
                <div class="notice-line">
                  <Icon name="alert" size={15} />
                  <p class="notice-title" title={failLine}>{failLine}</p>
                  {#if rateLine}<span class="notice-rate num">{rateLine}</span>{/if}
                  <button
                    type="button"
                    class="notice-more"
                    aria-expanded={updatesOpen}
                    aria-controls="update-errors"
                    onclick={() => (updatesOpen = !updatesOpen)}>{t('harness.errorsMore')}<Icon name="chevron" size={13} /></button
                  >
                </div>
                <ul id="update-errors" hidden={!updatesOpen}>
                  {#each updFailed as f (f.assetId)}<li><b translate="no">{f.name}</b>: {tx(f.problem)}</li>{/each}
                </ul>
              </div>
            {/if}
            {#if checkError?.scope === 'all'}
              <p class="warn-line" role="alert"><Icon name="alert" size={14} />{errorText(checkError)}</p>
            {/if}

            {#if load === 'ready' && kindAssets.length > 0}
            <FilterBar
              bind:scope
              bind:harnessSel
              bind:status={stateSel}
              bind:sort
              harnesses={data.harnesses}
              {counts}
              shown={rows.length}
              kindTotal={kindAssets.length}
              {narrow}
              showUpdates={kindCheckable}
              updates={data.updates}
              rate={updFailed.length ? '' : rateLine}
            />
            {/if}

            <div class="scroll">
              {#if load === 'loading'}
                <div class="skeleton" role="status">
                  <span class="vh">{t('list.loading')}</span>
                  {#each Array(12) as _, i (i)}<div class="sk-row"><i></i><i></i><i></i></div>{/each}
                </div>
              {:else if load === 'error'}
                <div class="state-msg" role="alert">
                  <h2>{t('list.errorTitle')}</h2>
                  <p>{t('list.error')}</p>
                  <p>{t('list.errorHint')}</p>
                  <button type="button" class="plain" onclick={reload}>{t('list.retry')}</button>
                </div>
              {:else if kindAssets.length === 0}
                <div class="state-msg">
                  <h2>{t('list.empty')}</h2>
                  <p>{t('list.emptyHint')}</p>
                  {#if found.length}
                    <p class="found">
                      <b>{t('list.emptyFound')}</b>
                      {#each data.harnesses as h (h.id)}
                        <span class:missing={!h.detected}>{HARNESS_NAME[h.id]}{#if !h.detected}<em>{t('harness.notDetected')}</em>{/if}</span>
                      {/each}
                    </p>
                  {:else}
                    <p>{t('list.emptyNoHarness')}</p>
                  {/if}
                  <button type="button" class="plain" onclick={() => (view = 'explore')}>{t('list.openExplore')}</button>
                </div>
              {:else if rows.length === 0}
                <div class="state-msg">
                  <h2>{t('list.noMatch')}</h2>
                  {#if searching && otherKinds.length}
                    <p>{t('list.noMatchOther')}</p>
                    <div class="jump">
                      {#each otherKinds as k (k)}
                        <button type="button" class="plain" onclick={() => jumpKind(k)}>
                          {t('list.kindHits', { kind: t(`kind.${k}`), n: kindCounts[k] })}
                        </button>
                      {/each}
                    </div>
                  {/if}
                  {#if filtered}<button type="button" class="plain" onclick={clearFilters}>{t('list.clearFilters')}</button>{/if}
                </div>
              {:else}
                <AssetTable
                  bind:this={table}
                  {rows}
                  harnesses={data.harnesses}
                  label={t(`kind.${kind}`)}
                  selectedId={current?.id ?? null}
                  onselect={(id) => (selectedId = id)}
                  onopen={open}
                  ontoggle={(a, on) => toggle(a, on)}
                  busy={modal}
                  {byId}
                />
              {/if}
            </div>

            {#if load === 'ready' && rows.length > 0}
              <p class="legend">
                <span class="legend-title">{t('list.legend')}</span>
                {#each ['direct', 'link', 'shared', 'plugin', 'none', 'missing'] as const as v (v)}
                  <span class="lg"><Mark via={v} size={11} />{v === 'missing' ? t('harness.notDetected') : t(`via.${v}`)}</span>
                {/each}
                <!-- 記号の下の線(一覧の行と同じ線の言葉) -->
                <span class="lg"><Mark via="direct" state="off" size={11} />{t('legend.off')}</span>
                <span class="lg"><Mark via="direct" state="unknown" size={11} />{t('legend.unknown')}</span>
              </p>
            {/if}
          </section>

          {#if !narrow && (current || load === 'loading')}
            <aside class="detail" aria-label={t('detail.title')}>
              {#if current}
                {@render detail(current, false)}
              {/if}
            </aside>
          {:else if overlayOpen && current}
            <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="detail-title">
              {@render detail(current, true)}
            </div>
          {/if}
        </div>
      {/if}
    </main>
    <!--
      更新の確認の知らせ(確認しています… → 更新あり n 件)。inert になる帯や一覧の外に置き、
      重ねた詳細から 1 件を確かめたときも読み上げる
    -->
    <p class="vh" role="status">{checkSay.map((s) => t(s.key, s.params)).join(t('sep.sentence'))}</p>
  </div>

  {#if confirm}
    <!-- 「元に戻す」で別の確認に替わったら、作り直す(前の確認の状態を持ち越さない) -->
    {#key confirm}
      <ConfirmDialog
        heading={confirm.heading}
        sub={confirm.sub}
        action={confirm.action}
        method={confirm.method}
        assetName={(id) => byId.get(id)?.name}
        make={confirm.make}
        onclose={closeModal}
        oncancel={confirm.fromBackups ? backToBackups : undefined}
        onundo={confirm.undoable ? undo : undefined}
        onbackups={backToBackups}
        onapplied={refresh}
        onauth={() => {
          confirm = null;
          load = 'auth';
        }}
      />
    {/key}
  {/if}
  {#if helpOpen && HelpView}
    <HelpView onclose={closeModal} queries={data.updates ? { github: data.updates.githubQueries, git: data.updates.gitRepos } : undefined} />
  {/if}
  {#if backupsOpen && BackupsView}
    <BackupsView
      onclose={closeModal}
      onrestore={restore}
      onauth={() => {
        backupsOpen = false;
        load = 'auth';
      }}
    />
  {/if}
{/if}

<style>
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .top {
    background: var(--surface);
  }
  .main {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .work {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--detail-w);
    gap: 16px;
    padding: 12px 20px 16px;
  }
  .list {
    background: var(--surface);
    border: 1px solid var(--hair);
    border-radius: 10px;
    box-shadow: var(--shadow);
    padding: 0 14px 8px;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    scroll-padding-top: 40px;
  }
  .detail {
    min-height: 0;
    overflow: auto;
  }
  /* 焦点を持った要素が、下端に貼り付いた操作の欄(約 81px)の下に隠れないようにする */
  .detail,
  .sheet {
    scroll-padding-bottom: 110px;
  }
  .detail :global(.label) {
    min-height: 100%;
  }
  /* 詳細に出すものが無いとき(0 件・失敗・該当なし)は、一覧を全幅にする */
  .work.solo {
    grid-template-columns: minmax(0, 1fr);
  }
  /* 錆色の全周 1px の枠(左だけに太い線は引かない) */
  .notice {
    margin-top: 8px;
    padding: 2px 4px 2px 10px;
    background: var(--warn-bg);
    color: var(--warn);
    border: 1px solid currentColor;
    border-radius: 6px;
  }
  .notice-line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 22px;
  }
  .notice-line :global(svg) {
    flex: none;
  }
  .notice-title {
    flex: 1;
    min-width: 0;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .notice-more {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: 0;
    background: none;
    color: inherit;
    font-weight: 600;
    padding: 1px 6px;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .notice-more:hover {
    background: var(--surface);
  }
  .notice-more[aria-expanded='true'] :global(svg) {
    transform: rotate(180deg);
  }
  .notice ul {
    margin: 2px 0 3px 23px;
    color: var(--ink);
    font-size: var(--fs-1);
  }
  .notice ul[hidden] {
    display: none;
  }
  .notice + .notice {
    margin-top: 4px;
  }
  /* 回数の上限の時刻は省かない(名前の並びは「…」で省く) */
  .notice-rate {
    flex: none;
    font-weight: 600;
    white-space: nowrap;
  }
  /* 更新の確認の要求が届かなかった(全周 1px の錆色の枠の 1 行) */
  .warn-line {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
    padding: 3px 10px;
    color: var(--warn);
    background: var(--warn-bg);
    border: 1px solid currentColor;
    font-weight: 600;
    border-radius: 6px;
  }
  .warn-line :global(svg) {
    flex: none;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    padding-top: 6px;
    font-size: var(--fs-1);
    color: var(--ink-2);
  }
  .legend-title {
    font-weight: 600;
    color: var(--ink);
  }
  .lg {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .sk-row {
    display: grid;
    grid-template-columns: 1fr 2fr 1fr;
    gap: 16px;
    padding: 11px 8px;
    border-bottom: 1px solid var(--hair);
  }
  .sk-row i {
    height: 10px;
    background: var(--hair-2);
    animation: pulse 1.2s ease-in-out infinite alternate;
  }
  @keyframes pulse {
    to {
      opacity: 0.45;
    }
  }
  .state-msg {
    padding: 28px 8px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
  }
  .state-msg > * {
    max-width: 60ch;
  }
  .list > .scroll:first-child,
  .notice + .scroll {
    margin-top: 12px;
  }
  .state-msg h2 {
    font-size: var(--fs-4);
    font-weight: 600;
  }
  .state-msg p {
    color: var(--ink-2);
  }
  .found {
    display: flex;
    flex-wrap: wrap;
    max-width: none;
    gap: 2px 14px;
    margin-top: 6px;
    padding: 6px 0;
    border-top: 1px solid var(--hair);
    border-bottom: 1px solid var(--hair);
  }
  .found b {
    color: var(--ink);
    font-weight: 600;
  }
  .found span {
    color: var(--ink);
  }
  .found .missing {
    color: var(--ink-3);
    border-bottom: 1px dashed currentColor;
  }
  .found em {
    font-style: normal;
    margin-left: 5px;
  }
  .jump {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    max-width: none;
  }
  .jump .plain {
    margin-top: 2px;
  }
  .plain {
    margin-top: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 5px 14px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover {
    background: var(--hover);
  }
  .end {
    display: grid;
    place-items: start center;
    padding-top: 12vh;
    grid-template-columns: minmax(0, 1fr);
  }
  .end {
    height: 100%;
  }
  .end-label {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 20px 24px;
    width: min(520px, calc(100vw - 32px));
  }
  .end-label h1:focus {
    outline: none;
  }
  .end-label h1 {
    font-size: var(--fs-5);
    font-weight: 700;
    border-bottom: 1px solid var(--line);
    padding-bottom: 8px;
    margin-bottom: 10px;
  }
  .end-label p {
    color: var(--ink-2);
  }
  .sheet {
    position: fixed;
    inset: 0;
    z-index: 10;
    overflow: auto;
    overscroll-behavior: contain;
    background: var(--surface);
  }

  @media (max-width: 1499px) {
    .work {
      --detail-w: 400px;
    }
  }
  @media (max-width: 1279px) {
    .work {
      --detail-w: 360px;
    }
  }
  @media (max-width: 1023px) {
    .work {
      grid-template-columns: minmax(0, 1fr);
      padding: 0;
    }
    .list {
      border: 0;
      border-radius: 0;
      padding: 0 16px 8px;
    }
  }
</style>
