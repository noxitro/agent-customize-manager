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
