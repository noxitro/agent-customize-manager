/**
 * 書き込みの失敗の読み方と描き方(api.ts の WriteError と ConfirmDialog.svelte の失敗の枠が使う)。
 * - readProblem: サーバーのエラーの本文(error・message・lines・state・left・backup・backupDir・cliOutput)を読む。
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
 * left: 元に戻していないパス(~ 形式)/ backup: 書き換える前の写しがどこにあるかの文 /
 * backupDir: その場所(~ 形式)/ cliOutput: CLI の出力(訳さない)
 */
export interface Problem {
  lines: Text[];
  state?: Text;
  left: string[];
  backup?: Text;
  backupDir?: string;
  cliOutput?: string;
}

/** 受け取った値が文か(ja と en を文字列で持つオブジェクト) */
export function isText(v: unknown): v is Text {
  if (v == null || typeof v !== 'object') return false;
  const o = v as Record<string, unknown>;
  return typeof o.ja === 'string' && typeof o.en === 'string';
}

const str = (v: unknown): string | undefined => (typeof v === 'string' && v !== '' ? v : undefined);
const textOf = (v: unknown): Text | undefined => (isText(v) ? v : undefined);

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
    left: Array.isArray(data.left) ? data.left.filter((p): p is string => typeof p === 'string') : [],
    backup: textOf(data.backup),
    backupDir: str(data.backupDir),
    cliOutput: str(data.cliOutput),
  };
  return { code: str(data.error) ?? 'internal', problem };
}

/** 作り直せば通る失敗(ファイルが変わった・期限切れ)。「確かめ直す」を出す */
export function isRetryable(code: string): boolean {
  return code === 'stale' || code === 'digest_mismatch' || code === 'plan_not_found';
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

/** 失敗の枠に出すもの。backupDir があるときだけ「バックアップを開く」を出す */
export interface ErrorView {
  head: string;
  detail: string[];
  state: string;
  left: string[];
  backup: string;
  out: string;
  backupDir?: string;
}

/**
 * 失敗の描き方。サーバーが分けて返した順(何が起きたか → acm がどうしたか → 戻していないパス →
 * 写しの場所 → CLI の出力)に、1 文ずつ別の行と枠で出す(句点では分けない)。先頭の行だけを太字にする。
 * 文を選ぶ順は、知っているコードの言い換え → サーバーの lines → 「理由は分かりませんでした」。
 * t は画面の辞書、tx はサーバーの文を画面の言語で選ぶ関数(i18n.svelte.ts と text.ts のもの)
 */
export function errorView(
  code: string,
  p: Problem,
  t: (key: Key) => string,
  tx: (v: Text | null | undefined) => string,
): ErrorView {
  const lines = p.lines.map(tx).filter(Boolean);
  // プロトタイプの名前(toString など)はコードではない
  const known = Object.hasOwn(KNOWN, code) ? KNOWN[code] : undefined;
  let head: string;
  let detail: string[];
  let state = '';
  if (code === 'stale') {
    // ファイルが変わった・CLI の起動先が変わったの両方がこのコード。どちらかはサーバーの行が言う
    head = lines[0] ?? t('cf.err.stale');
    detail = [...lines.slice(1), t('cf.err.staleNothing')];
  } else if (code === 'verify_failed') {
    // どのファイルが違ったかは、サーバーの行が言う
    head = t('cf.err.verify');
    detail = lines;
  } else if (known) {
    head = t(known);
    detail = [];
  } else {
    head = lines[0] ?? t('cf.err.unknown');
    detail = lines.slice(1);
    state = tx(p.state);
  }
  return { head, detail, state, left: p.left, backup: tx(p.backup), out: p.cliOutput ?? '', backupDir: p.backupDir };
}
