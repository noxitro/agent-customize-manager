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
  warnings?: string[];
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
  errors?: string[];
}

export interface AssetsResponse {
  assets: Asset[];
  harnesses: Harness[];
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
  messages?: string[];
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
  message?: string;
}

export const MARKET_KINDS: MarketKind[] = ['mcp', 'plugin', 'skill'];
