// 開発用の合成データ(実在の PC の状態ではない)。vite dev のときだけ使う。
import type { Text } from '../src/lib/text';
import type { Asset, AssetsResponse, HarnessId, Reader, Scope, Source, UpdateState, Kind } from '../src/lib/types';

/** サーバーの文の形(日本語と英語) */
export const text = (ja: string, en: string): Text => ({ ja, en });

const via = (h: HarnessId): Reader['via'] => (h === 'claude' || h === 'copilot' ? 'link' : 'shared');

/** 切り替えられるか(実際の規則に近い合成。理由の文は開発用) */
function switchOf(kind: Kind, h: HarnessId, scope: Scope): Pick<Reader, 'switchable' | 'reason'> {
  if (h === 'strata')
    return {
      switchable: false,
      reason: text(
        'Strata ではまだ切り替えられません(アプリが動いている間に設定を書き戻すため)',
        'acm cannot switch Strata yet (the app writes its settings back while it runs)',
      ),
    };
  if (kind === 'plugin' && h === 'opencode')
    return { switchable: false, reason: text('OpenCode のプラグインには無効の印がありません', 'OpenCode has no mark that disables a plugin') };
  if (scope !== 'user' && kind !== 'mcp')
    return { switchable: false, reason: text('プロジェクト単位の資産は、まだ切り替えられません', 'acm cannot switch project items yet') };
  return { switchable: true };
}

/** 一部のハーネスだけ無効にする */
function partly(x: Asset, off: HarnessId[]): Asset {
  return { ...x, readers: x.readers.map((r) => (off.includes(r.harness) ? { ...r, enabled: false } : r)) };
}

/**
 * 状態が分からない(Copilot の settings.json の enabledPlugins に記録が無く、状態は acm の読まない
 * config.json にある)。サーバーはどれか 1 つが有効なら有効にまとめるので、読んでいるハーネスも資産も null にする
 */
function unknownState(x: Asset): Asset {
  return { ...x, enabled: null, readers: x.readers.map((r) => ({ ...r, enabled: null })) };
}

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
  const readers = hs.map(
    (harness): Reader => ({
      harness,
      via: kind === 'skill' ? via(harness) : 'direct',
      enabled: state !== 'off',
      ...switchOf(kind, harness, scope),
    }),
  );
  return {
    id: `${kind}:${name}`,
    kind,
    name,
    description,
    readers,
    scope,
    source,
    enabled: state !== 'off',
    update: state === 'available' ? 'available' : source.kind === 'manual' ? 'unknown' : 'unchecked',
    updatedAt,
    path: kind === 'skill' ? `~/.agents/skills/${name}` : kind === 'mcp' || kind === 'plugin' ? undefined : `~/.claude/${kind}s/${name}.md`,
    sharedRealPath: readers.length > 1,
    contentFile: kind === 'skill' ? 'SKILL.md' : kind === 'agent' || kind === 'command' ? `${name}.md` : undefined,
    project: scope === 'project' ? '~/dev/sample-app' : scope === 'local' ? '~/dev/sample-app' : undefined,
  };
}

function mcp(asset: Asset, summary: Asset['mcp']): Asset {
  return { ...asset, description: '', mcp: summary };
}

export const sampleContent = (name: string) => `---
name: ${name}
description: 合成データの説明文(開発用)
---

# ${name}

これは開発サーバーだけで使う合成データです。実在の skill の本文ではありません。

## 使いどころ

- 一覧で選んだときに、詳細ペインで中身を確かめる
- 長い行が折り返されることを確かめるための、とても長い 1 行の文章をここに置いています。表示の幅に合わせて折り返されるはずです。

## 長い例

${Array.from({ length: 60 }, (_, i) => `- 行 ${i + 1}`).join('\n')}
`;

const gh = (label: string): Source => ({ kind: 'github', label });
const plugin = (label: string): Source => ({ kind: 'plugin', label });
const manual: Source = { kind: 'manual', label: '' };

export const fixture: AssetsResponse = {
  harnesses: [
    { id: 'claude', name: 'Claude Code', detected: true },
    {
      id: 'copilot',
      name: 'Copilot',
      detected: true,
      errors: [
        text(
          '~/.copilot/mcp-config.json を読めませんでした(JSON の形式が正しくありません)。合成データの例です。',
          'Could not read ~/.copilot/mcp-config.json (it is not valid JSON). This is synthetic data.',
        ),
      ],
    },
    { id: 'opencode', name: 'OpenCode', detected: true },
    { id: 'codex', name: 'Codex', detected: true },
    { id: 'strata', name: 'Strata', detected: false },
  ],
  assets: [
    a('skill', 'impeccable', 'フロントエンドの設計・批評・仕上げ', ['claude', 'copilot'], 'user', gh('pbakaus/impeccable'), 'available', '2026-11-12'),
    a('skill', 'web-design-guidelines', 'Web Interface Guidelines への適合を確認', ['claude', 'copilot'], 'user', gh('vercel-labs/agent-skills'), 'on', '2026-08-13'),
    partly(a('skill', 'find-skills', '目的に合う skill を探して導入を案内', ['claude', 'copilot', 'opencode', 'codex'], 'user', gh('vercel-labs/skills'), 'on', '2026-09-02'), ['copilot']),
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
    a('skill', 'commit-style', 'コミットメッセージの書式を揃える', ['claude', 'copilot', 'opencode', 'codex', 'strata'], 'user', manual, 'on', '2026-04-09'),

    mcp(a('mcp', 'playwright', '', ['claude'], 'project', manual, 'on', '2026-10-20'), {
      transport: 'stdio', command: 'npx', argCount: 2, configFile: '~/dev/sample-app/.mcp.json',
    }),
    mcp(a('mcp', 'github', '', ['copilot'], 'user', manual, 'on', '2026-11-01'), {
      transport: 'http', url: 'https://api.example.com/mcp/?…', headerKeys: ['Authorization'], configFile: '~/.copilot/mcp-config.json',
    }),
    mcp(a('mcp', 'node_repl', '', ['codex'], 'user', manual, 'on', '2026-09-30'), {
      transport: 'stdio', command: 'node.exe', argCount: 1, envKeys: ['NODE_OPTIONS'], configFile: '~/.codex/config.toml',
    }),
    mcp(a('mcp', 'filesystem', '', ['opencode'], 'user', manual, 'off', '2026-08-02'), {
      transport: 'stdio', command: 'npx', argCount: 3, configFile: '~/.config/opencode/opencode.jsonc',
    }),
    {
      ...mcp(a('mcp', 'sqlite', '', ['claude'], 'user', manual, 'off', '2026-07-12'), {
        transport: 'stdio', command: 'uvx', argCount: 2, envKeys: ['DB_PATH'], configFile: '~/.claude.json',
      }),
      stashed: true,
      path: '~/.claude.json',
    },

    a('agent', 'reviewer', '実装をゲートで検証して判定を返す', ['claude'], 'user', manual, 'on', '2026-10-11'),
    a('agent', 'implementer', '割り当てられたタスクを実装して自己検証', ['claude'], 'user', manual, 'on', '2026-10-11'),

    a('command', 'release', 'リリースの手順を順に実行する', ['claude'], 'user', manual, 'on', '2026-07-02'),
    a('command', 'triage', '未対応の Issue を分類する', ['opencode'], 'user', manual, 'on', '2026-06-14'),
    a('command', 'standup', '前日の作業から朝会のメモを作る', ['codex'], 'local', manual, 'on', '2026-05-29'),

    a('plugin', 'frontend-design', 'UI 制作の skill とコマンドの詰め合わせ', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-10-03'),
    a('plugin', 'independent-review', '独立したレビュー手順を追加', ['copilot'], 'user', plugin('awesome-copilot'), 'available', '2026-11-08'),
    a('plugin', 'security-guidance', '編集時にセキュリティ上の注意を出す', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-09-21'),
    unknownState(a('plugin', 'docs-helper', 'ドキュメントの雛形と校正', ['copilot'], 'user', plugin('awesome-copilot'), 'on', '2026-08-30')),
    a('plugin', 'llm-wiki', 'ナレッジ wiki の参照と取り込み', ['codex'], 'user', plugin('local-marketplace'), 'on', '2026-10-17'),
  ],
};
