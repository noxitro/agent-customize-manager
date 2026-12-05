/**
 * 書き込みの失敗の読み方と描き方(api.ts の WriteError と ConfirmDialog.svelte の失敗の枠が使う)。
 * - readProblem: サーバーのエラーの本文(error・message・lines・state・left・paths・retryAt・backup・backupDir・
 *   cliOutput・plugins・manual)を読む。公式の CLI が答えた失敗のコード(Claude Code の failureCode)は、サーバーが行の文に入れる。
 * - errorView: 画面に出す行を決める(どのコードを画面の文で言い換えるか、サーバーの state を出すか、
 *   「バックアップを開く」を出すか)。
 * runes も画面の言語も読まない(訳は t と tx を引数で受け取る)ので、node のテスト
 * (scripts/test-problem.mjs)からそのまま読める。型だけの import は node が取り除く。
 */
import type { Key } from './i18n.svelte';
import type { Text } from './text';

/**
 * 失敗の中身(サーバーのエラーの本文)。
 * lines: 何が起きたか(1 文ずつ。先頭を太字にする)/ state: acm がどうしたか /
 * left: 元に戻していないパス(~ 形式)/ paths: 該当するファイル(git_dirty の未コミットの変更など。
 * left とは別の見出しで出す)/ retryAt: この時刻(ISO 8601)まで問い合わせない(rate_limited。画面の地の時刻で書く)/
 * backup: 書き換える前の写しがどこにあるかの文 / backupDir: その場所(~ 形式)/ cliOutput: CLI の出力(訳さない)/
 * plugins: CLI が理由に挙げたプラグインの名前(段 M の market_has_plugins。訳さない)/
 * manual: 利用者が自分で打つコマンド(訳さない。PowerShell で動く形)
 */
export interface Problem {
  lines: Text[];
  state?: Text;
  left: string[];
  paths: string[];
  retryAt?: string;
  backup?: Text;
  backupDir?: string;
  cliOutput?: string;
  plugins: string[];
  manual?: string;
}

/** 受け取った値が文か(ja と en を文字列で持つオブジェクト) */
export function isText(v: unknown): v is Text {
  if (v == null || typeof v !== 'object') return false;
  const o = v as Record<string, unknown>;
  return typeof o.ja === 'string' && typeof o.en === 'string';
}

const str = (v: unknown): string | undefined => (typeof v === 'string' && v !== '' ? v : undefined);
const textOf = (v: unknown): Text | undefined => (isText(v) ? v : undefined);
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((p): p is string => typeof p === 'string') : []);
/** 日時として読めるときだけ(読めない値で「NaN に戻ります」と書かない) */
const isoOf = (v: unknown): string | undefined => {
  const s = str(v);
  return s && !Number.isNaN(Date.parse(s)) ? s : undefined;
};

/**
 * エラーの本文を読む。行ごとの文(lines)を使い、無いときだけ全文(message)を 1 行にする
 * (acm のエラーは必ず lines を持つ。これは形の崩れた本文への備え)。
 * 本文がオブジェクトでない(JSON でない・配列など)ときは、中身の無い internal にする。
 */
export function readProblem(body: unknown): { code: string; problem: Problem } {
  const data: Record<string, unknown> =
    body !== null && typeof body === 'object' && !Array.isArray(body) ? (body as Record<string, unknown>) : {};
  const message = textOf(data.message);
  const lines = Array.isArray(data.lines) ? data.lines.filter(isText).filter((l) => l.ja !== '' || l.en !== '') : [];
  const problem: Problem = {
    lines: lines.length ? lines : message ? [message] : [],
    state: textOf(data.state),
    left: strings(data.left),
    paths: strings(data.paths),
    retryAt: isoOf(data.retryAt),
    backup: textOf(data.backup),
    backupDir: str(data.backupDir),
    cliOutput: str(data.cliOutput),
    plugins: strings(data.plugins),
    manual: str(data.manual),
  };
  return { code: str(data.error) ?? 'internal', problem };
}

/**
 * 作り直せば通る失敗(ファイルが変わった・期限切れ・計画の後にリモートが動いた・取得の間に上流が変わった)。
 * 「確かめ直す」を出す。サーバーの UpdateCode::retryable(409)と同じ組に、段 M の market_not_found
 * (行の id が今の一覧に無い。一覧を読み直して作り直せば通る)を足した。
 * サーバーの state(「計画を作り直してください」)はボタンと重なるので出さない
 */
export function isRetryable(code: string): boolean {
  return (
    code === 'stale' ||
    code === 'digest_mismatch' ||
    code === 'plan_not_found' ||
    code === 'remote_moved' ||
    code === 'upstream_changed' ||
    code === 'market_not_found'
  );
}

/**
 * marketplace の追加の入力の誤り(段 M)。確認の画面を開かず、追加のフォームの入力の下に出す(焦点は入力に残す)。
 * bad_request は空の入力など、要求の形の誤り
 */
export function isInputError(code: string): boolean {
  return (
    code === 'market_source_invalid' ||
    code === 'market_ref_invalid' ||
    code === 'market_name_invalid' ||
    code === 'market_reserved' ||
    code === 'market_exists' ||
    code === 'bad_request'
  );
}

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
 * 更新(P5)の失敗で、サーバーの行が無いときの見出し(acm のエラーは必ず lines を持つ。形の崩れた本文への備え)。
 * サーバーの行があれば、そちらを出す。git の更新を断る理由(段 2)はコードごとの文にし、
 * 残りの git_*(確認のときの状態)はまとめて 1 つの文にする
 */
const FALLBACK: Record<string, Key> = {
  rate_limited: 'cf.err.rateLimited',
  fetch_failed: 'cf.err.fetch',
  too_large: 'cf.err.tooLarge',
  upstream_changed: 'cf.err.upstream',
  remote_moved: 'cf.err.remoteMoved',
  cli_refused_command: 'cf.err.cliRefused',
  // 外部のコマンドの失敗(P4b の切り替えと、段 3 のプラグインの更新)。サーバーは必ず行を付けるので、これは備え
  cli_failed: 'cf.err.cliFailed',
  cli_unexpected: 'cf.err.cliUnexpected',
  cli_timeout: 'cf.err.cliTimeout',
  not_updatable: 'cf.err.notUpdatable',
  not_restorable: 'cf.err.notRestorable',
  git_dirty: 'cf.err.gitDirty',
  git_diverged: 'cf.err.gitDiverged',
  git_locked: 'cf.err.gitLocked',
  git_auth: 'cf.err.gitAuth',
  git_shallow: 'cf.err.gitShallow',
  git_lfs: 'cf.err.gitLfs',
  git_gitlink: 'cf.err.gitGitlink',
  git_symlink: 'cf.err.gitSymlink',
  git_filter: 'cf.err.gitFilter',
  // marketplace の追加・削除(段 M)。サーバーは必ず行を付けるので、これも備え
  market_source_invalid: 'cf.err.mktSource',
  market_ref_invalid: 'cf.err.mktRef',
  market_name_invalid: 'cf.err.mktName',
  market_reserved: 'cf.err.mktReserved',
  market_exists: 'cf.err.mktExists',
  market_not_found: 'cf.err.mktNotFound',
  market_not_removable: 'cf.err.mktNotRemovable',
  market_has_plugins: 'cf.err.mktHasPlugins',
};

const fallbackOf = (code: string): Key | undefined =>
  Object.hasOwn(FALLBACK, code) ? FALLBACK[code] : code.startsWith('git_') ? 'cf.err.git' : undefined;

/**
 * 該当するファイルの見出し(Problem.paths。元に戻していないパスとは別の欄)。git の更新を断る理由では、
 * そのファイルが何なのか(未コミットの変更・リンクになる・filter・LFS・submodule)を見出しで言う
 */
const PATHS_HEAD: Record<string, Key> = {
  git_dirty: 'cf.err.dirtyPaths',
  git_symlink: 'cf.err.symlinkPaths',
  git_filter: 'cf.err.filterPaths',
  git_lfs: 'cf.err.lfsPaths',
  git_gitlink: 'cf.err.gitlinkPaths',
};

const pathsHeadOf = (code: string): Key => (Object.hasOwn(PATHS_HEAD, code) ? PATHS_HEAD[code] : 'cf.err.paths');

/** 失敗の枠に出すもの。backupDir があるときだけ「バックアップを開く」を出す */
export interface ErrorView {
  head: string;
  detail: string[];
  /** 問い合わせを再開できる時刻の文(rate_limited で retryAt があるとき) */
  retry: string;
  state: string;
  left: string[];
  /** 該当するファイルと、その見出し(left とは別の欄) */
  paths: string[];
  pathsHead: string;
  /**
   * acm がしないことと、利用者にできること(cli_refused_command: acm は承認しない / market_has_plugins: acm は
   * --force を付け直さない。無ければ空)
   */
  hint: string;
  /** CLI が理由に挙げたプラグインの名前と、その見出し(market_has_plugins。無ければ空) */
  plugins: string[];
  pluginsHead: string;
  /** 利用者が自分で打つコマンド(訳さない。無ければ空) */
  manual: string;
  backup: string;
  out: string;
  backupDir?: string;
}

/**
 * 失敗の描き方。サーバーが分けて返した順(何が起きたか → 再開できる時刻 → acm がどうしたか →
 * acm がしないことと利用者にできること → 該当するファイル → 戻していないパス → 写しの場所 → CLI の出力)に、
 * 1 文ずつ別の行と枠で出す
 * (句点では分けない)。先頭の行だけを太字にする。
 * 文を選ぶ順は、知っているコードの言い換え → サーバーの lines → コードごとの画面の文 → 「理由は分かりませんでした」。
 * t は画面の辞書、tx はサーバーの文を画面の言語で選ぶ関数(i18n.svelte.ts と text.ts のもの)、
 * time は ISO 8601 の時刻を画面の言語の時刻にする関数(i18n.svelte.ts の fmtTime)
 */
export function errorView(
  code: string,
  p: Problem,
  t: (key: Key, params?: Record<string, string | number>) => string,
  tx: (v: Text | null | undefined) => string,
  time: (iso: string) => string = (iso) => iso,
): ErrorView {
  const lines = p.lines.map(tx).filter(Boolean);
  // プロトタイプの名前(toString など)はコードではない
  const known = Object.hasOwn(KNOWN, code) ? KNOWN[code] : undefined;
  const fallback = fallbackOf(code);
  let head: string;
  let detail: string[];
  let state = '';
  if (code === 'stale') {
    // ファイルが変わった・CLI の起動先が変わった・git の HEAD が動いたのどれもこのコード。どれかはサーバーの行が言う。
    // 「何も書いていません」を足すのは、何も実行する前に分かった失敗(サーバーが state の「作り直してください」を
    // 付ける)だけ。確かめのコマンドを実行してから断ったもの(Copilot の数えるプラグインが違う)は state が無く、
    // 何をしなかったかはサーバーの行が言う
    head = lines[0] ?? t('cf.err.stale');
    detail = [...lines.slice(1), ...(p.state ? [t('cf.err.staleNothing')] : [])];
  } else if (code === 'verify_failed' && !p.backupDir) {
    // acm が書いたファイルの確かめ(元に戻した)。どのファイルが違ったかは、サーバーの行が言う。
    // 外部のコマンド(git・CLI)の確かめは巻き戻さず、写しの場所を持って届くので、下の一般の形で
    // サーバーの行と state(元に戻していません)を出す(「すべて元に戻しました」と言わない)
    head = t('cf.err.verify');
    detail = lines;
  } else if (known && code !== 'verify_failed') {
    head = t(known);
    detail = [];
  } else {
    head = lines[0] ?? (fallback ? t(fallback) : t('cf.err.unknown'));
    detail = lines.slice(1);
    // 作り直せば通る失敗は、state の代わりに「確かめ直す」のボタンが言う
    if (!isRetryable(code)) state = tx(p.state);
  }
  const retry = code === 'rate_limited' && p.retryAt ? t('cf.err.retryAt', { time: time(p.retryAt) }) : '';
  const pathsHead = p.paths.length ? t(pathsHeadOf(code)) : '';
  // 承認の要るコマンド(shownCommand)は acm が承認しない(-y も --accept-command も付けない。docs/PLAN.md の P5 のユーザーの判断)。出口を言う。
  // Copilot が導入済みのプラグインを理由に断った削除(段 M)は、確かめていない一覧で外さないよう --force を付け直さない
  const hint =
    code === 'cli_refused_command' ? t('cf.err.cliRefusedHint') : code === 'market_has_plugins' ? t('cf.err.forceHint') : '';
  return {
    head,
    detail,
    retry,
    state,
    left: p.left,
    paths: p.paths,
    pathsHead,
    hint,
    plugins: p.plugins,
    pluginsHead: p.plugins.length ? t('cf.err.pluginsHead') : '',
    manual: p.manual ?? '',
    backup: tx(p.backup),
    out: p.cliOutput ?? '',
    backupDir: p.backupDir,
  };
}
