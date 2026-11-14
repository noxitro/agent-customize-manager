export type Kind = 'skill' | 'mcp' | 'agent' | 'command' | 'plugin';
export type HarnessId = 'claude' | 'copilot' | 'opencode' | 'codex' | 'strata';
export type Scope = 'user' | 'project' | 'local';
/** どの置き場所から読んでいるか */
export type Via = 'direct' | 'link' | 'shared' | 'plugin';
export type UpdateState = 'available' | 'latest' | 'unknown';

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
  enabled: boolean;
  update: UpdateState;
  /** ISO 8601。不明なら null */
  updatedAt: string | null;
  checkedAt?: string | null;
  /** 表示用。ホームは ~ に置き換え済み */
  path?: string;
  /** 複数のハーネスが同じ実体を読むとき true */
  sharedRealPath?: boolean;
}

export interface Harness {
  id: HarnessId;
  name: string;
  detected: boolean;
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
