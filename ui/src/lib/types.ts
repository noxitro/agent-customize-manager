import type { SortKey } from './filters';
import type { Lang } from './i18n.svelte';
import type { Text } from './text';

export type Kind = 'skill' | 'mcp' | 'agent' | 'command' | 'plugin';
export type HarnessId = 'claude' | 'copilot' | 'opencode' | 'codex' | 'strata';
export type Scope = 'user' | 'project' | 'local';
/** どの置き場所から読んでいるか */
export type Via = 'direct' | 'link' | 'shared' | 'plugin';
/**
 * available: 新しい版がある / latest: 確認して最新 /
 * unchecked: 更新元は分かるがまだ確認していない / unknown: 更新元が分からない
 */
export type UpdateState = 'available' | 'latest' | 'unchecked' | 'unknown';

export interface Reader {
  harness: HarnessId;
  via: Via;
  /** このハーネスでの状態。null は「分からない」 */
  enabled: boolean | null;
  /** acm がこのハーネスで切り替えられるか(P4a) */
  switchable: boolean;
  /** 切り替えられない理由(switchable が false のとき) */
  reason?: Text;
}

export interface Source {
  kind: 'github' | 'plugin' | 'manual' | 'marketplace';
  label: string;
}

export interface Asset {
  id: string;
  kind: Kind;
  name: string;
  description: string;
  readers: Reader[];
  scope: Scope;
  source: Source;
  /** null は「読み取れない・分からない」 */
  enabled: boolean | null;
  update: UpdateState;
  /** ISO 8601。不明なら null */
  updatedAt: string | null;
  checkedAt?: string | null;
  /** 表示用。ホームは ~ に置き換え済み */
  path?: string;
  /** 複数のハーネスが同じ実体を読むとき true */
  sharedRealPath?: boolean;
  /** scope が project / local のとき、そのプロジェクトの場所(~ 置き換え済み) */
  project?: string;
  /** GET /api/assets/{id}/content で中身を読めるとき、そのファイル名(例: SKILL.md) */
  contentFile?: string;
  /** kind が mcp のときだけ。値は伏せ、形だけを出す */
  mcp?: McpSummary;
  /** 読み取りで気づいた注意(例: 設定ファイルのパースに失敗) */
  warnings?: Text[];
  /** acm が ~/.acm/disabled/ へ退避して無効にしたもの */
  stashed?: boolean;
}

export interface McpSummary {
  transport: 'stdio' | 'http' | 'sse' | 'unknown';
  /** stdio のときの実行ファイル名だけ(パスは ~ 置き換え)。引数は出さない */
  command?: string;
  argCount?: number;
  /** http/sse のとき。クエリは伏せ字にした URL */
  url?: string;
  /** 値は出さず、キー名だけ */
  envKeys?: string[];
  headerKeys?: string[];
  /** どの設定ファイルに書かれているか(~ 置き換え) */
  configFile?: string;
}

/** GET /api/assets/{id}/content の応答 */
export interface AssetContent {
  file: string;
  path: string;
  text: string;
  truncated: boolean;
}

export interface Harness {
  id: HarnessId;
  name: string;
  detected: boolean;
  /** 読み取りに失敗した設定ファイルなど(UI に注意として出す) */
  errors?: Text[];
}

export interface AssetsResponse {
  assets: Asset[];
  harnesses: Harness[];
  /** どのハーネスにも属さない問題(acm の台帳が読めないなど) */
  errors?: Text[];
}

// ---- 書き込み(P4a)。Rust の acm_core::write::display / engine と 1 対 1 ----

/** POST /api/plans の要求 */
export interface PlanRequest {
  assetId: string;
  enabled: boolean;
  /** 省略すると、読んでいるハーネスすべて */
  harnesses?: HarnessId[];
}

export interface PlanEffect {
  harness: HarnessId;
  before: boolean | null;
  /** null は「承認待ちに戻る」など、状態が決まらないとき */
  after: boolean | null;
  /** 複数の資産にかかる計画(バックアップから戻す)で、どの資産か */
  asset?: { id: string; kind: Kind; name: string };
}

/** 計画が実行する外部コマンド(P4b: 公式の CLI によるプラグインの切り替え)。シェルを介さず、引数はこのまま渡す */
export interface CliCommand {
  harness: HarnessId;
  /** 許可リストのコマンド名(claude / copilot) */
  program: string;
  args: string[];
  /** 計画を作ったときに解決した、実際に起動するファイル(~ 表記) */
  resolved: string;
  /** resolved を動かすプログラム(npm のシムのときの node.exe)。無ければ resolved を直接起動する */
  runner?: string;
}

export interface PlanSkipped {
  harness: HarnessId;
  reason: Text;
}

/** 書き換える 1 つのキー。値は伏せ字の規則を当てた表示用の文字列 */
export interface DiffLine {
  key: string;
  before?: string;
  after?: string;
}

/** config: ハーネスの設定 / file: 移すファイル・リンク / stash: acm の退避先 / ledger: acm の台帳 */
export type FileRole = 'config' | 'file' | 'stash' | 'ledger';
/** unlink: リンクだけを外す(リンク先はそのまま)/ link: リンクを作る */
export type FileAction = 'edit' | 'create' | 'delete' | 'unlink' | 'link';

export interface PlanFile {
  /** ~ に置き換え済み */
  path: string;
  action: FileAction;
  role: FileRole;
  lines: DiffLine[];
  truncated?: boolean;
  summary?: Text;
  /** 例: acm が書いた後にも変わっている(戻すとその変更も消える) */
  warning?: Text;
  /** 後の状態は CLI が書く予想(acm は書かず、実行の後に確かめる) */
  predicted?: boolean;
}

/** POST /api/plans と POST /api/backups/{id}/restore-plan の応答 */
export interface Plan {
  id: string;
  /** 適用のときに送り返す。計画の中身と結びついている */
  digest: string;
  kind: 'toggle' | 'restore';
  title: Text;
  assetId?: string;
  enabled?: boolean;
  createdAt: string;
  effects: PlanEffect[];
  skipped: PlanSkipped[];
  files: PlanFile[];
  /** 適用したときに元のファイルを写す場所(~ 置き換え済み) */
  backupDir: string;
  notes: Text[];
  /** 差分のどこかに伏せ字があるとき true */
  masked: boolean;
  /** 実行する外部コマンド(あれば acm は設定ファイルを書かない) */
  commands?: CliCommand[];
}

/** POST /api/plans/{id}/apply の成功時 */
export interface ApplyResult {
  ok: true;
  backupId: string;
  backupDir: string;
}

/**
 * 失敗の種類(サーバーの error)。stale: 計画の後にファイルが変わった /
 * digest_mismatch / plan_not_found / parse: 設定を読めない / denied: 認証情報のため書かない /
 * link: リンク越しになる / not_switchable / nothing_to_do /
 * verify_failed: 書いた後の確認で違った(元に戻した)/ network: サーバーに届かない
 */
export type WriteErrorCode =
  | 'stale'
  | 'digest_mismatch'
  | 'plan_not_found'
  | 'parse'
  | 'denied'
  | 'link'
  | 'not_switchable'
  | 'nothing_to_do'
  | 'verify_failed'
  | 'backup_failed'
  | 'unsupported'
  | 'not_found'
  | 'bad_request'
  | 'io'
  | 'network'
  | 'rollback_failed'
  | 'cli_not_found'
  | 'cli_unsupported'
  | 'cli_failed'
  | 'cli_unexpected'
  | 'cli_timeout'
  | 'internal';

export interface Backup {
  id: string;
  createdAt: string;
  kind: 'toggle' | 'restore';
  title: Text;
  /** applied / rolledBack / failed / pending */
  status: string;
  assetId?: string | null;
  /** ~ に置き換え済み */
  dir: string;
  files: string[];
}

export interface BackupsResponse {
  backups: Backup[];
}

export const KINDS: Kind[] = ['skill', 'mcp', 'agent', 'command', 'plugin'];
export const HARNESS_ORDER: HarnessId[] = ['claude', 'copilot', 'opencode', 'codex', 'strata'];
export const HARNESS_LETTER: Record<HarnessId, string> = {
  claude: 'C',
  copilot: 'P',
  opencode: 'O',
  codex: 'X',
  strata: 'S',
};
export const HARNESS_NAME: Record<HarnessId, string> = {
  claude: 'Claude Code',
  copilot: 'Copilot',
  opencode: 'OpenCode',
  codex: 'Codex',
  strata: 'Strata',
};

// ---- マーケット(読み取り専用)。Rust の acm_core::market::model と 1 対 1 ----

/** 掲載の種類 */
export type MarketKind = 'mcp' | 'plugin' | 'skill';
/** 掲載元(アダプタ)。表示順 */
export type MarketSourceId = 'mcp-registry' | 'claude-plugins' | 'copilot-plugins' | 'codex-plugins' | 'skill-repos';
/**
 * yes: 確実に一致(プラグインは「名前@marketplace」、skill は .skill-lock.json の取得元、MCP は接続先 URL)/
 * sameName: 名前だけが一致(同じものとは限らない)/ no: 一致なし
 */
export type MarketInstalled = 'yes' | 'sameName' | 'no';
/**
 * ok: 読めた / partial: 一部の marketplace・リポジトリだけ読めなかった /
 * stale: 通信に失敗し、前回の取得分を出している /
 * error: 何も読めなかった / none: 登録された marketplace が無い
 */
export type MarketSourceState = 'ok' | 'partial' | 'stale' | 'error' | 'none';
/** network: いま取得 / cache: 24 時間以内の取得分 / disk: ハーネスが持つ手元の写し / mixed: 混在 */
export type MarketOrigin = 'network' | 'cache' | 'disk' | 'mixed';

export interface MarketLink {
  kind: 'homepage' | 'repository' | 'source';
  /** サーバーが https だけに絞ったもの */
  url: string;
}

export interface MarketMcp {
  remotes?: { transport: string; url?: string }[];
  packages?: { registry: string; identifier: string; version?: string; transport?: string }[];
}

export interface MarketItem {
  id: string;
  source: MarketSourceId;
  kind: MarketKind;
  name: string;
  title?: string;
  /** 1 行。skill は詳細で SKILL.md を取得するまで空のことがある */
  description: string;
  version?: string;
  /** marketplace の名前、または skill の owner/repo */
  catalog: string;
  links?: MarketLink[];
  installed: MarketInstalled;
  category?: string;
  author?: string;
  /** ISO 8601 */
  updatedAt?: string;
  installs?: number;
  mcp?: MarketMcp;
  deprecated?: boolean;
  /** true なら GET /api/market/items/{id} で SKILL.md などを取得できる */
  hasDetail?: boolean;
  /** 掲載元の中での場所(skill: skills/x/SKILL.md) */
  path?: string;
}

export interface MarketSource {
  id: MarketSourceId;
  name: string;
  kind: MarketKind;
  harness?: HarnessId;
  state: MarketSourceState;
  origin?: MarketOrigin;
  /** ISO 8601。掲載元の中で一番古い取得日時 */
  fetchedAt: string | null;
  count: number;
  /** 読んだ marketplace / リポジトリ */
  catalogs?: string[];
  /** 失敗や注意(画面にそのまま出す文) */
  messages?: Text[];
  /** MCP Registry を先頭のページで打ち切ったとき */
  limited?: { pages: number; shown: number };
}

/** GET /api/market と POST /api/market/refresh の応答 */
export interface MarketResponse {
  sources: MarketSource[];
  items: MarketItem[];
}

/** GET /api/market/items/{id} の応答 */
export interface MarketDetail {
  id: string;
  description: string;
  file?: string;
  /** プレーンテキスト(HTML として描画しない) */
  text?: string;
  truncated: boolean;
  fetchedAt: string | null;
  origin?: MarketOrigin;
  /** 取得できなかった理由 */
  message?: Text;
}

export const MARKET_KINDS: MarketKind[] = ['mcp', 'plugin', 'skill'];

// ---- 画面の設定(~/.acm/prefs.json。GET・PATCH /api/prefs)----

/** 探索の並べ替え(種類ごと。種類に無い並べ替えは持たない) */
export interface MarketSorts {
  mcp?: 'name' | 'updated';
  plugin?: 'name' | 'updated' | 'installs';
  skill?: 'name';
}

/**
 * 次の起動でも使う画面の設定。保存したキーだけを持つ(無いキーは既定)。
 * view・検索語・絞り込みは保存しない(起動しただけで通信したり、行が理由も示されずに消えたりするため)
 */
export interface Prefs {
  lang?: Lang;
  /** 自分のもの: 種類タブ */
  kind?: Kind;
  /** 自分のもの: 並べ替え */
  sort?: SortKey;
  /** 探索: 種類タブ */
  marketKind?: MarketKind;
  marketSort?: MarketSorts;
  /** 1 文字キーの近道(/・数字・R)を使うか。無ければ使う(「見方」のスイッチで止める。WCAG 2.1.4) */
  shortcuts?: boolean;
}
