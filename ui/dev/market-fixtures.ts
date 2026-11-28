// 探索の画面の開発用の合成データ(実在の掲載ではない)。vite dev のときだけ使う。
import type { MarketDetail, MarketItem, MarketResponse, MarketSource } from '../src/lib/types';
import { text } from './fixtures';

const AT = '2026-11-15T03:20:00Z';

let n = 0;
function item(p: Partial<MarketItem> & Pick<MarketItem, 'source' | 'kind' | 'name' | 'catalog'>): MarketItem {
  n += 1;
  return {
    id: `fx${String(n).padStart(14, '0')}`,
    description: '',
    installed: 'no',
    ...p,
  };
}

const mcp = (name: string, description: string, extra: Partial<MarketItem> = {}) =>
  item({
    source: 'mcp-registry',
    kind: 'mcp',
    name: `io.example.fixture/${name}`,
    catalog: 'registry.example.invalid',
    description,
    version: '1.0.0',
    updatedAt: '2026-10-02T00:00:00Z',
    mcp: { remotes: [{ transport: 'streamable-http', url: `https://${name}.fixture.example/mcp` }] },
    links: [{ kind: 'repository', url: `https://example.com/fixture/${name}` }],
    ...extra,
  });

const plugin = (source: MarketItem['source'], catalog: string, name: string, description: string, extra: Partial<MarketItem> = {}) =>
  item({ source, kind: 'plugin', name, catalog, description, version: '0.3.0', ...extra });

const skill = (catalog: string, name: string, extra: Partial<MarketItem> = {}) =>
  item({
    source: 'skill-repos',
    kind: 'skill',
    name,
    catalog,
    path: `skills/${name}/SKILL.md`,
    hasDetail: true,
    links: [{ kind: 'source', url: `https://example.com/${catalog}/tree/HEAD/skills/${name}` }],
    ...extra,
  });

const items: MarketItem[] = [
  mcp('weather-notes', '天気の予報を取得する合成のサーバー(開発用)', { title: 'Weather Notes', installed: 'yes' }),
  mcp('sample-files', 'ファイルの読み書きをする合成のサーバー', {
    mcp: { packages: [{ registry: 'npm', identifier: '@fixture/sample-files', version: '1.0.0', transport: 'stdio' }] },
  }),
  mcp('ticket-board', '課題の一覧を読む合成のサーバー', { installed: 'sameName' }),
  mcp('old-search', '検索をする合成のサーバー(非推奨の例)', { deprecated: true }),
  mcp(
    'very-long-identifier-for-wrapping-checks-in-the-list-and-the-detail-label',
    'とても長い説明の例です。一覧では 1 行に収めて省略し、詳細では最後まで表示されることを確かめるための文章を、ここに長く置いています。'.repeat(3),
  ),
  ...Array.from({ length: 24 }, (_, i) => mcp(`bulk-${String(i + 1).padStart(2, '0')}`, `一覧の密度を確かめるための合成のサーバー ${i + 1}`)),

  plugin('claude-plugins', 'sample-marketplace', 'review-kit', 'レビューの手順をまとめた合成のプラグイン', {
    installed: 'yes',
    installs: 1234,
    category: 'development',
    author: 'Fixture Team',
    updatedAt: '2026-11-01T00:00:00Z',
  }),
  plugin('claude-plugins', 'sample-marketplace', 'doc-helper', '文書の雛形を作る合成のプラグイン', { installs: 88, category: 'productivity' }),
  plugin('claude-plugins', 'sample-marketplace', 'lsp-sample', '言語サーバーをつなぐ合成のプラグイン', { installs: 4321 }),
  plugin('copilot-plugins', 'sample-copilot-market', 'review-kit', '同じ名前の別のプラグイン(合成)', { installed: 'sameName' }),
  plugin('copilot-plugins', 'sample-copilot-market', 'chart-maker', 'グラフを描く合成のプラグイン', {
    links: [
      { kind: 'homepage', url: 'https://example.com/chart-maker' },
      { kind: 'repository', url: 'https://example.com/fixture/chart-maker' },
    ],
  }),
  plugin('codex-plugins', 'sample-local', 'notes-tool', 'メモを扱う合成のプラグイン', { title: 'Notes Tool', installed: 'yes' }),

  skill('example-org/sample-skills', 'sample-pdf', { installed: 'yes', description: 'PDF を扱う合成の skill' }),
  skill('example-org/sample-skills', 'sample-sheets'),
  skill('example-org/sample-skills', 'sample-slides', { installed: 'sameName' }),
  skill('fixture-labs/agent-samples', 'sample-guidelines'),
];

function count(id: MarketSource['id']) {
  return items.filter((i) => i.source === id).length;
}

const sources: MarketSource[] = [
  { id: 'mcp-registry', name: 'MCP Registry', kind: 'mcp', state: 'ok', origin: 'network', fetchedAt: AT, count: count('mcp-registry'), catalogs: ['registry.example.invalid'], limited: { pages: 5, shown: count('mcp-registry') } },
  { id: 'claude-plugins', name: 'Claude Code plugins', kind: 'plugin', harness: 'claude', state: 'ok', origin: 'disk', fetchedAt: '2026-11-14T01:57:00Z', count: count('claude-plugins'), catalogs: ['sample-marketplace'] },
  { id: 'copilot-plugins', name: 'Copilot plugins', kind: 'plugin', harness: 'copilot', state: 'ok', origin: 'disk', fetchedAt: '2026-11-12T06:13:00Z', count: count('copilot-plugins'), catalogs: ['sample-copilot-market'] },
  { id: 'codex-plugins', name: 'Codex plugins', kind: 'plugin', harness: 'codex', state: 'ok', origin: 'disk', fetchedAt: '2026-10-20T15:22:00Z', count: count('codex-plugins'), catalogs: ['sample-local'] },
  { id: 'skill-repos', name: 'Skill repositories', kind: 'skill', state: 'ok', origin: 'cache', fetchedAt: AT, count: count('skill-repos'), catalogs: ['example-org/sample-skills', 'fixture-labs/agent-samples'] },
];

export function marketFixture(mode: string | null): MarketResponse {
  if (mode === 'empty') {
    return {
      items: [],
      sources: sources.map((s) => ({ ...s, state: 'none', count: 0, origin: undefined, fetchedAt: null, catalogs: [], limited: undefined })),
    };
  }
  if (mode === 'partial') {
    return {
      items: items.filter((i) => i.source !== 'mcp-registry' && i.source !== 'copilot-plugins'),
      sources: sources.map((s) =>
        s.id === 'mcp-registry'
          ? { ...s, state: 'error', count: 0, origin: undefined, fetchedAt: null, catalogs: [], limited: undefined, messages: [text('MCP Registry: 時間内に応答がありませんでした(合成の例)', 'MCP Registry: no response in time (synthetic example)')] }
          : s.id === 'copilot-plugins'
            ? { ...s, state: 'error', count: 0, origin: undefined, fetchedAt: null, catalogs: [], messages: [text('sample-copilot-market: 見つかりませんでした(HTTP 404)(合成の例)', 'sample-copilot-market: not found (HTTP 404) (synthetic example)')] }
            : s.id === 'claude-plugins'
              ? { ...s, state: 'partial', messages: [text('second-sample-market: ネットワーク上の場所にあるため読みません(合成の例)', 'second-sample-market: acm does not read it because it is on a network location (synthetic example)')] }
            : s.id === 'skill-repos'
              ? { ...s, state: 'stale', messages: [
                    text(
                      'example-org/sample-skills: 取得できなかったため、前回の取得分を表示しています。接続できませんでした(合成の例)',
                      'example-org/sample-skills: could not fetch it, so the previous copy is shown. Could not connect (synthetic example)',
                    ),
                  ] }
              : s.id === 'codex-plugins'
                ? { ...s, state: 'none', count: 0, origin: undefined, fetchedAt: null, catalogs: [], messages: [text('Codex に登録された marketplace はありません', 'No marketplace is registered for Codex')] }
                : s,
      ),
    };
  }
  return { sources, items };
}

export function marketDetail(id: string): MarketDetail | null {
  const it = items.find((i) => i.id === id);
  if (!it) return null;
  if (!it.hasDetail) return { id, description: it.description, truncated: false, fetchedAt: null };
  if (it.name === 'sample-slides') {
    return {
      id,
      description: '',
      truncated: false,
      fetchedAt: null,
      message: text('SKILL.md を取得できませんでした。見つかりませんでした(HTTP 404)(合成の例)', 'Could not fetch SKILL.md. Not found (HTTP 404) (synthetic example)'),
    };
  }
  const description = `${it.name} の説明(合成データ)`;
  return {
    id,
    description,
    file: 'SKILL.md',
    text: `---\nname: ${it.name}\ndescription: ${description}\n---\n\n# ${it.name}\n\nこれは開発サーバーだけで使う合成データです。<script>alert(1)</script> はテキストとして出るはずです。\n`,
    truncated: false,
    fetchedAt: AT,
    origin: 'network',
  };
}
