// 開発用の合成データ(実在の PC の状態ではない)。vite dev のときだけ使う。
import type { Asset, AssetsResponse, HarnessId, Reader, Scope, Source, UpdateState, Kind } from '../src/lib/types';

const via = (h: HarnessId): Reader['via'] => (h === 'claude' || h === 'copilot' ? 'link' : 'shared');

function a(
  kind: Kind,
  name: string,
  description: string,
  hs: HarnessId[],
  scope: Scope,
  source: Source,
  state: 'on' | 'off' | UpdateState,
  updatedAt: string,
): Asset {
  const readers = hs.map((harness) => ({ harness, via: kind === 'skill' ? via(harness) : 'direct' }) as Reader);
  return {
    id: `${kind}:${name}`,
    kind,
    name,
    description,
    readers,
    scope,
    source,
    enabled: state !== 'off',
    update: state === 'available' ? 'available' : source.kind === 'manual' ? 'unknown' : 'latest',
    updatedAt,
    checkedAt: '2026-11-15T08:30:00+09:00',
    path: kind === 'skill' ? `~/.agents/skills/${name}` : undefined,
    sharedRealPath: readers.length > 1,
  };
}

const gh = (label: string): Source => ({ kind: 'github', label });
const plugin = (label: string): Source => ({ kind: 'plugin', label });
const manual: Source = { kind: 'manual', label: '' };

export const fixture: AssetsResponse = {
  harnesses: [
    { id: 'claude', name: 'Claude Code', detected: true },
    { id: 'copilot', name: 'Copilot', detected: true },
    { id: 'opencode', name: 'OpenCode', detected: true },
    { id: 'codex', name: 'Codex', detected: true },
    { id: 'strata', name: 'Strata', detected: false },
  ],
  assets: [
    a('skill', 'impeccable', 'フロントエンドの設計・批評・仕上げ', ['claude', 'copilot'], 'user', gh('pbakaus/impeccable'), 'available', '2026-11-12'),
    a('skill', 'web-design-guidelines', 'Web Interface Guidelines への適合を確認', ['claude', 'copilot'], 'user', gh('vercel-labs/agent-skills'), 'on', '2026-08-13'),
    a('skill', 'find-skills', '目的に合う skill を探して導入を案内', ['claude', 'copilot', 'opencode', 'codex'], 'user', gh('vercel-labs/skills'), 'on', '2026-09-02'),
    a('skill', 'pptx-generator', 'PowerPoint の作成・編集・読み取り', ['claude', 'copilot'], 'user', manual, 'on', '2026-07-21'),
    a('skill', 'skill-creator', 'skill の作成・改善・評価', ['claude'], 'user', gh('anthropics/skills'), 'available', '2026-10-29'),
    a('skill', 'pdf', 'PDF の読み取り・結合・分割・フォーム入力', ['claude', 'codex'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'),
    a('skill', 'docx', 'Word 文書の作成と編集', ['claude', 'codex'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'),
    a('skill', 'webapp-testing', 'Playwright でローカルの Web アプリを検証', ['claude', 'copilot', 'opencode'], 'user', gh('anthropics/skills'), 'off', '2026-09-15'),
    a('skill', 'mcp-builder', 'MCP サーバーの設計と実装の手引き', ['claude'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'),
    a('skill', 'frontend-design', '独自性のある UI を作るための指針', ['claude', 'copilot'], 'project', plugin('frontend-design'), 'on', '2026-10-03'),
    a('skill', 'code-review', '差分の正しさを確認するレビュー手順', ['copilot'], 'user', plugin('independent-review'), 'available', '2026-11-08'),
    a('skill', 'release-notes', '変更履歴からリリースノートを作る', ['opencode', 'codex'], 'local', manual, 'on', '2026-06-30'),
    a('skill', 'db-migrate', 'マイグレーションの計画と検証', ['claude'], 'project', manual, 'off', '2026-05-18'),
    a('skill', 'commit-style', 'コミットメッセージの書式を揃える', ['claude', 'copilot', 'opencode', 'codex'], 'user', manual, 'on', '2026-04-09'),

    a('mcp', 'playwright', 'ブラウザを操作してページを検証する', ['claude', 'copilot'], 'project', gh('microsoft/playwright-mcp'), 'on', '2026-10-20'),
    a('mcp', 'github', 'Issue・PR・リポジトリの読み書き', ['copilot'], 'user', gh('github/github-mcp-server'), 'on', '2026-11-01'),
    a('mcp', 'node_repl', 'Node.js の REPL でコードを試す', ['codex'], 'user', manual, 'on', '2026-09-30'),
    a('mcp', 'filesystem', '許可したフォルダのファイルを読み書き', ['opencode'], 'user', gh('modelcontextprotocol/servers'), 'off', '2026-08-02'),

    a('agent', 'reviewer', '実装をゲートで検証して判定を返す', ['claude'], 'user', manual, 'on', '2026-10-11'),
    a('agent', 'implementer', '割り当てられたタスクを実装して自己検証', ['claude'], 'user', manual, 'on', '2026-10-11'),

    a('command', 'release', 'リリースの手順を順に実行する', ['claude'], 'user', manual, 'on', '2026-07-02'),
    a('command', 'triage', '未対応の Issue を分類する', ['opencode'], 'user', manual, 'on', '2026-06-14'),
    a('command', 'standup', '前日の作業から朝会のメモを作る', ['codex'], 'local', manual, 'on', '2026-05-29'),

    a('plugin', 'frontend-design', 'UI 制作の skill とコマンドの詰め合わせ', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-10-03'),
    a('plugin', 'independent-review', '独立したレビュー手順を追加', ['copilot'], 'user', plugin('awesome-copilot'), 'available', '2026-11-08'),
    a('plugin', 'security-guidance', '編集時にセキュリティ上の注意を出す', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-09-21'),
    a('plugin', 'docs-helper', 'ドキュメントの雛形と校正', ['copilot'], 'user', plugin('awesome-copilot'), 'on', '2026-08-30'),
    a('plugin', 'llm-wiki', 'ナレッジ wiki の参照と取り込み', ['codex'], 'user', plugin('local-marketplace'), 'on', '2026-10-17'),
  ],
};
