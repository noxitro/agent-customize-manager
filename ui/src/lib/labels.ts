import type { Asset, McpSummary, Reader, UpdateMethod } from './types';
import { fmtDateTime, t, type Key } from './i18n.svelte';

/**
 * 出所の表記。プラグインそのものの出所は marketplace の名前、プラグインの中の skill などの出所は
 * それを含むプラグインの名前(サーバーはどちらも kind を plugin で送る)。
 * 一覧では marketplace の名前だけを出し、詳細の「更新元」(long)では marketplace であることを添える。
 * git の作業ツリーにある skill は、手で置いたものと同じ manual で届いても「git: ホスト/パス」と出す
 * (更新の方法と出所が食い違わないように)
 */
export function sourceLabel(a: Asset, long = false): string {
  const s = a.source;
  if (a.updateInfo?.method === 'git' && a.updateInfo.origin) return t('source.git', { label: a.updateInfo.origin });
  if (s.kind === 'manual' || !s.label) return t('source.manual');
  if (a.kind === 'plugin' && (s.kind === 'plugin' || s.kind === 'marketplace'))
    return long ? t('source.marketplace', { label: s.label }) : s.label;
  if (s.kind === 'plugin') return t('source.plugin', { label: s.label });
  return s.label;
}

/** 無効と分かっているときだけ true(分からない null は含めない) */
export const isDisabled = (a: Asset) => a.enabled === false;
export const isUnknownState = (a: Asset) => a.enabled == null;
/** 一覧の黄色と件数に数える「更新あり」(無効のものは数えない。詳細では update==='available' で出す) */
export const hasUpdate = (a: Asset) => a.enabled !== false && a.update === 'available';

/**
 * acm が適用まで受け持つ更新の方法。段 2 で git(早送り)を、段 3 で公式の CLI のプラグインを足した。
 * サーバーが canApply を偽で送るあいだ(git_dirty・git_diverged・CLI が見つからないなどの理由、各段のサーバーの前)は、
 * ここにあっても「更新する」は出さない(詳細に理由と手で実行するコマンドを出す)
 */
export const APPLY_METHODS: ReadonlySet<UpdateMethod> = new Set<UpdateMethod>(['skillLock', 'git', 'claudePlugin', 'copilotPlugin']);

/** 公式の CLI に更新させる方法(プラグイン) */
export const isCliMethod = (m: UpdateMethod | undefined): boolean => m === 'claudePlugin' || m === 'copilotPlugin';

/** 計画が実行するコマンドがすべて git(git の更新と、その取り消しの reset --keep) */
export function gitOnly(commands: readonly { program: string }[] | undefined): boolean {
  return !!commands?.length && commands.every((c) => c.program === 'git');
}

/**
 * 詳細の「更新する」を出すか: サーバーが適用できると言い、acm が受け持つ方法で、新しい版がある。
 * 公式の CLI のプラグインは、手元の写しで新しい版が見つからなくても(写しが古い・取得元が GitHub などで版が分からない)
 * 最初から出す(新しい版があるかは CLI が確かめ、すでに最新なら何も変えない)
 */
export function canUpdate(a: Asset): boolean {
  const u = a.updateInfo;
  if (!u?.canApply || !u.method || !APPLY_METHODS.has(u.method)) return false;
  return isCliMethod(u.method) || a.update === 'available';
}

/** 「更新する」の名前は方法の結論にする(外部のプログラムを動かすときは、その仕組みも名前に入れる) */
export function updateLabel(m: UpdateMethod | undefined, where: 'detail' | 'cf'): Key {
  if (m === 'git') return where === 'detail' ? 'detail.doGitUpdate' : 'cf.doGitUpdate';
  if (isCliMethod(m)) return where === 'detail' ? 'detail.doCliUpdate' : 'cf.doCliUpdate';
  return where === 'detail' ? 'detail.doUpdate' : 'cf.doUpdate';
}

/** プラグインに含まれるもの(viaPlugin)の親のプラグイン。一覧と詳細は、親の更新の状態を写して出す */
export function parentOf(a: Asset, byId: ReadonlyMap<string, Asset>): Asset | undefined {
  const u = a.updateInfo;
  return u?.method === 'viaPlugin' && u.parent ? byId.get(u.parent) : undefined;
}

/** 「更新あり」の札の説明: 手元 → 新しい版(確かめた日時) */
export function updateTitle(a: Asset): string | undefined {
  const u = a.updateInfo;
  const date = a.checkedAt ? fmtDateTime(a.checkedAt) : '';
  if (u?.current && u.latest) return date ? t('list.updTitle', { current: u.current, latest: u.latest, date }) : `${u.current} → ${u.latest}`;
  return date ? t('list.updChecked', { date }) : undefined;
}

/** 一覧の説明欄。MCP は説明が無いことが多いので、接続の形を出す */
export function describe(a: Asset): string {
  if (a.description) return a.description;
  if (a.mcp) return mcpLine(a.mcp);
  return '';
}

export function mcpLine(m: McpSummary): string {
  if (m.transport === 'stdio') return m.command ? `stdio${t('sep.dot')}${m.command}` : 'stdio';
  if (m.url) return `${m.transport}${t('sep.dot')}${m.url}`;
  return m.transport;
}

/** on: 切り替えられるハーネスがすべて有効 / off: すべて無効 / mixed: 一部だけ有効 / unknown: 分からない */
export type SwitchState = 'on' | 'off' | 'mixed' | 'unknown';

export const switchableReaders = (a: Asset): Reader[] => a.readers.filter((r) => r.switchable);

/** 一覧のスイッチが表す状態(切り替えられるハーネスで決める。1 つも無ければ全体で) */
export function switchState(a: Asset): SwitchState {
  const sw = switchableReaders(a);
  const rs = sw.length ? sw : a.readers;
  if (!rs.length) return a.enabled === false ? 'off' : a.enabled == null ? 'unknown' : 'on';
  const on = rs.filter((r) => r.enabled === true).length;
  const off = rs.filter((r) => r.enabled === false).length;
  if (on === rs.length) return 'on';
  if (off === rs.length) return 'off';
  if (on > 0) return 'mixed';
  return 'unknown';
}

/** 一部のハーネスだけで無効(ほかでは有効) */
export const isPartlyOff = (a: Asset) =>
  a.readers.some((r) => r.enabled === false) && a.readers.some((r) => r.enabled === true);
