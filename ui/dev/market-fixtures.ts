// 探索の画面の開発用の合成データ(実在の掲載ではない)。vite dev のときだけ使う。
// marketplace の管理(段 M)の形は ?mode= で切り替える: (mode なし)数行 / markets: すべての状態と出どころ・注記・
// Copilot への問い合わせの失敗 / nocodex: Codex の CLI が無い / copilotlist: Copilot への問い合わせが済んでいる /
// marketfail・marketforce: 一覧は mode なしと同じ(失敗と --force の形は write-fixtures.ts)。
// 追加・削除の適用は、mode ごとの一覧を書き換える(開発サーバーを止めると戻る)
import type { MarketDetail, MarketHarness, MarketItem, MarketResponse, MarketSource, Marketplace, MarketplaceAddForm } from '../src/lib/types';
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
    marketplaceId: 'mk-c-sample',
    installed: 'yes',
    installs: 1234,
    category: 'development',
    author: 'Fixture Team',
    updatedAt: '2026-11-01T00:00:00Z',
  }),
  plugin('claude-plugins', 'sample-marketplace', 'doc-helper', '文書の雛形を作る合成のプラグイン', {
    installs: 88,
    category: 'productivity',
    marketplaceId: 'mk-c-sample',
  }),
  plugin('claude-plugins', 'sample-marketplace', 'lsp-sample', '言語サーバーをつなぐ合成のプラグイン', { installs: 4321, marketplaceId: 'mk-c-sample' }),
  plugin('copilot-plugins', 'sample-copilot-market', 'review-kit', '同じ名前の別のプラグイン(合成)', {
    installed: 'sameName',
    marketplaceId: 'mk-p-sample',
  }),
  plugin('copilot-plugins', 'sample-copilot-market', 'chart-maker', 'グラフを描く合成のプラグイン', {
    marketplaceId: 'mk-p-sample',
    links: [
      { kind: 'homepage', url: 'https://example.com/chart-maker' },
      { kind: 'repository', url: 'https://example.com/fixture/chart-maker' },
    ],
  }),
  plugin('codex-plugins', 'sample-local', 'notes-tool', 'メモを扱う合成のプラグイン', {
    title: 'Notes Tool',
    installed: 'yes',
    marketplaceId: 'mk-x-local',
  }),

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

// ---- ハーネスの marketplace(段 M)----

const none = { plugins: 0, user: 0, project: 0, local: 0 };

type Row = Partial<Marketplace> & Pick<Marketplace, 'id' | 'harness' | 'name' | 'source'>;
const row = (p: Row): Marketplace => ({
  installed: none,
  state: 'ok',
  fetchedAt: '2026-11-12T06:13:00Z',
  fetchedBasis: 'recorded',
  layer: 'user',
  removable: true,
  ...p,
});
const github = (shown: string, gitRef?: string): Marketplace['source'] => ({ kind: 'github', shown, ...(gitRef ? { gitRef } : {}) });

const removeCommand: Record<MarketHarness, (name: string) => string> = {
  claude: (name) => `claude plugin marketplace remove ${name}`,
  copilot: (name) => `copilot plugin marketplace remove ${name}`,
  codex: (name) => `codex plugin marketplace remove ${name}`,
};

const defaultRows = (): Record<MarketHarness, Marketplace[]> => ({
  claude: [
    row({
      id: 'mk-c-official',
      harness: 'claude',
      name: 'sample-official',
      source: github('example-org/sample-official'),
      plugins: 42,
      owner: 'Fixture Team',
      default: true,
      autoUpdate: 'officialDefault',
      layer: 'default',
      removable: false,
      fetchedAt: '2026-11-14T01:57:00Z',
      reason: text('Claude Code が最初から持つ marketplace は、acm では削除しません', 'acm does not remove a marketplace that Claude Code comes with'),
      manual: removeCommand.claude('sample-official'),
    }),
    row({
      id: 'mk-c-sample',
      harness: 'claude',
      name: 'sample-marketplace',
      source: github('example-org/sample-marketplace', 'main'),
      plugins: 3,
      installed: { plugins: 1, user: 1, project: 0, local: 0 },
      owner: 'Fixture Team',
      autoUpdate: 'explicit',
    }),
    row({
      id: 'mk-c-local',
      harness: 'claude',
      name: 'local-tools',
      source: { kind: 'directory', shown: '~/dev/local-tools' },
      plugins: 2,
      installed: { plugins: 2, user: 1, project: 1, local: 0 },
      fetchedAt: null,
      fetchedBasis: 'inPlace',
      removable: false,
      reason: text(
        'プロジェクトの範囲で入れたプラグインがあるため、acm では削除しません(CLI がその記録も消すため)',
        'acm does not remove it because a plugin from it is installed at project scope (the CLI would delete that record too)',
      ),
      manual: removeCommand.claude('local-tools'),
      caution: text('プロジェクトのフォルダーの中で打つと、そのプロジェクトの設定も消えます', 'Run inside a project’s folder, the command also removes that project’s settings'),
    }),
  ],
  copilot: [
    row({
      id: 'mk-p-built',
      harness: 'copilot',
      name: 'sample-builtin',
      source: github('example-org/sample-builtin'),
      plugins: 12,
      fetchedBasis: 'copyTime',
      default: true,
      layer: 'builtIn',
      removable: false,
      reason: text('Copilot に組み込まれているため、削除できません', 'It cannot be removed because it is built into Copilot'),
    }),
    row({
      id: 'mk-p-sample',
      harness: 'copilot',
      name: 'sample-copilot-market',
      source: github('example-org/sample-copilot-market'),
      plugins: 2,
      installed: { plugins: 1, user: 1, project: 0, local: 0 },
    }),
  ],
  codex: [
    row({
      id: 'mk-x-local',
      harness: 'codex',
      name: 'sample-local',
      source: { kind: 'directory', shown: '~/codex/sample-local' },
      plugins: 1,
      installed: { plugins: 1, user: 1, project: 0, local: 0 },
      fetchedAt: null,
      fetchedBasis: 'inPlace',
    }),
  ],
});

/** ?mode=markets: すべての状態・出どころの行を足す */
const everyState = (rows: Record<MarketHarness, Marketplace[]>) => {
  const url = (name: string): Marketplace['source'] => ({ kind: 'url', shown: `https://plugins.fixture.example/${name}/marketplace.json` });
  rows.claude.push(
    row({
      id: 'mk-c-stale',
      harness: 'claude',
      name: 'stale-market',
      source: url('stale'),
      plugins: 5,
      state: 'stale',
      fetchedBasis: 'cache',
      messages: [
        text(
          '取得できなかったため、前回の取得分を表示しています。接続できませんでした(合成の例)',
          'It could not be fetched, so the previous copy is shown. Could not connect (synthetic example)',
        ),
      ],
    }),
    row({
      id: 'mk-c-private',
      harness: 'claude',
      name: 'private-market',
      source: github('example-org/private-market'),
      state: 'inaccessible',
      fetchedAt: null,
      fetchedBasis: undefined,
      messages: [text('サインインせずに取得すると HTTP 404 でした(非公開か、存在しません)', 'Fetching without signing in returned HTTP 404 (it is private or does not exist)')],
    }),
    row({
      id: 'mk-c-gone',
      harness: 'claude',
      name: 'gone-market',
      source: { kind: 'directory', shown: '~/dev/gone-market' },
      state: 'missing',
      fetchedAt: null,
      fetchedBasis: 'inPlace',
      messages: [text('フォルダーが見つかりません', 'The folder was not found')],
    }),
    row({
      id: 'mk-c-broken',
      harness: 'claude',
      name: 'broken-market',
      source: { kind: 'file', shown: '~/dev/broken/marketplace.json' },
      state: 'invalid',
      fetchedAt: null,
      fetchedBasis: 'inPlace',
      messages: [text('marketplace.json を JSON として読めません', 'marketplace.json cannot be read as JSON')],
    }),
    row({
      id: 'mk-c-npm',
      harness: 'claude',
      name: 'npm-market',
      source: { kind: 'unknown', shown: '@fixture/market' },
      state: 'unsupported',
      fetchedAt: null,
      fetchedBasis: undefined,
      messages: [text('acm は npm の取得元を読みません', 'acm does not read npm sources')],
    }),
    row({
      id: 'mk-c-share',
      harness: 'claude',
      name: 'share-market',
      source: { kind: 'directory', shown: '\\\\fileserver\\plugins' },
      state: 'networkPath',
      fetchedAt: null,
      fetchedBasis: undefined,
      messages: [text('ネットワーク上の場所にあるため読みません', 'acm does not read it because it is on a network location')],
    }),
    row({
      id: 'mk-c-directory',
      harness: 'claude',
      name: 'claude-directory',
      source: { kind: 'builtIn', shown: '' },
      state: 'off',
      fetchedAt: null,
      fetchedBasis: undefined,
      layer: 'builtIn',
      removable: false,
      reason: text('Claude Code の組み込みのため、削除できません', 'It cannot be removed because it is built into Claude Code'),
    }),
    row({
      id: 'mk-c-known',
      harness: 'claude',
      name: 'known-only-market',
      source: { kind: 'git', shown: 'https://git.fixture.example/very/long/path/to/a/marketplace/repository-with-a-long-name.git' },
      plugins: 4,
      layer: 'knownOnly',
    }),
    row({
      id: 'mk-c-declared',
      harness: 'claude',
      name: 'declared-market',
      source: github('example-org/declared-market'),
      state: 'notFetched',
      fetchedAt: null,
      fetchedBasis: undefined,
      layer: 'declaredOnly',
      removable: false,
      reason: text('取得していないため、CLI では削除できません', 'It has not been fetched, so the CLI cannot remove it'),
      byHand: text(
        '手で外すときは、~/.claude/settings.json の extraKnownMarketplaces.declared-market を削除します',
        'To remove it by hand, delete extraKnownMarketplaces.declared-market from ~/.claude/settings.json',
      ),
      messages: [
        text(
          '設定で宣言されているだけで、Claude Code はまだ取得していません。サインインが要るか、つながらない可能性があります',
          'It is only declared in the settings and Claude Code has not fetched it yet. It may need you to sign in, or it may be unreachable',
        ),
      ],
    }),
  );
  rows.copilot.push(
    row({
      id: 'mk-p-copy',
      harness: 'copilot',
      name: 'copy-only-market',
      source: { kind: 'unknown', shown: '' },
      plugins: 1,
      layer: 'copyOnly',
      fetchedBasis: 'copyTime',
      removable: false,
      reason: text('登録を読めないため、acm では削除しません', 'acm does not remove it because it cannot read its registration'),
    }),
    row({
      id: 'mk-p-npm',
      harness: 'copilot',
      name: 'npm-copilot-market',
      source: { kind: 'unknown', shown: '@fixture/copilot-market' },
      state: 'unsupported',
      fetchedAt: null,
      fetchedBasis: undefined,
      messages: [
        text(
          'この種類の登録があると、Copilot はほかの marketplace も読めなくなります',
          'With a registration of this kind, Copilot cannot read the other marketplaces either',
        ),
      ],
    }),
  );
  rows.codex.push(
    row({
      id: 'mk-x-personal',
      harness: 'codex',
      name: 'personal',
      source: { kind: 'file', shown: '~/.agents/plugins/marketplace.json' },
      plugins: 0,
      layer: 'personal',
      fetchedAt: null,
      fetchedBasis: 'inPlace',
      removable: false,
      reason: text('Codex の個人の marketplace はファイルを直接直します', 'Edit the file of Codex’s personal marketplace directly'),
    }),
  );
};

const CLI: Record<MarketHarness, { resolved: string; runner?: string }> = {
  claude: { resolved: '~/.local/bin/claude.exe' },
  copilot: { resolved: '~/AppData/Roaming/npm/node_modules/@github/copilot/npm-loader.js', runner: 'C:/Program Files/nodejs/node.exe' },
  codex: { resolved: '~/AppData/Local/fixture/codex.exe' },
};
const FORMS: Record<MarketHarness, MarketplaceAddForm[]> = {
  claude: ['ownerRepo', 'https', 'folder', 'jsonFile'],
  copilot: ['ownerRepo', 'https', 'folder'],
  codex: ['ownerRepo', 'https', 'folder'],
};

/** プラグインの掲載元に、marketplace の行と追加の可否を付ける */
function withMarkets(s: MarketSource, rows: Record<MarketHarness, Marketplace[]>, mode: string | null): MarketSource {
  const h = s.harness as MarketHarness | undefined;
  if (s.kind !== 'plugin' || !h) return s;
  const noCodex = mode === 'nocodex' && h === 'codex';
  const out: MarketSource = {
    ...s,
    markets: noCodex ? [] : rows[h],
    detected: !noCodex,
    cli: noCodex ? undefined : CLI[h],
    add: noCodex
      ? {
          can: false,
          reason: text('Codex の CLI(codex)が見つからないため、追加できません', 'It cannot add because the Codex CLI (codex) was not found'),
          manual: 'codex plugin marketplace add <source>',
          forms: FORMS[h],
        }
      : { can: true, forms: FORMS[h] },
  };
  if (mode === 'markets' && h === 'claude') {
    out.notes = [
      text(
        'claude.ai から同期した marketplace は、この一覧には出しません',
        'Marketplaces synced from claude.ai are not shown in this list',
      ),
    ];
  }
  if (mode === 'markets' && h === 'copilot') {
    out.cliList = {
      ranAt: '2026-11-15T02:00:00Z',
      ok: false,
      problem: text('Copilot の CLI が終了コード 1 で終わりました(合成の例)', 'Copilot’s CLI exited with code 1 (synthetic example)'),
    };
  }
  if (mode === 'copilotlist' && h === 'copilot') {
    out.cliList = { ranAt: '2026-11-15T03:00:00Z', ok: true };
    out.markets = [
      ...rows[h],
      row({
        id: 'mk-p-org',
        harness: 'copilot',
        name: 'org-market',
        source: { kind: 'unknown', shown: '' },
        fetchedAt: null,
        fetchedBasis: undefined,
        state: 'notFetched',
        layer: 'cliOnly',
        cliListed: true,
        removable: true,
      }),
    ];
  }
  if (mode === 'nocodex' && h === 'codex') out.state = 'none';
  const ranAt = listed.get(mode ?? '');
  if (ranAt && h === 'copilot') out.cliList = { ranAt, ok: true };
  return out;
}

/** mode ごとの一覧(追加・削除の適用で書き換える) */
const states = new Map<string, Record<MarketHarness, Marketplace[]>>();

export function marketRows(mode: string | null): Record<MarketHarness, Marketplace[]> {
  const key = mode ?? '';
  let rows = states.get(key);
  if (!rows) {
    rows = defaultRows();
    if (mode === 'markets') everyState(rows);
    states.set(key, rows);
  }
  return rows;
}

export function findMarketRow(mode: string | null, id: string): Marketplace | undefined {
  return Object.values(marketRows(mode))
    .flat()
    .find((m) => m.id === id);
}

/** Copilot への問い合わせを適用した mode */
const listed = new Map<string, string>();

export function markMarketListed(mode: string | null) {
  listed.set(mode ?? '', new Date().toISOString());
}

/** 削除した marketplace の掲載は一覧から消す */
const removedMarkets = new Set<string>();

export function removeMarketRow(mode: string | null, id: string) {
  const rows = marketRows(mode);
  for (const h of Object.keys(rows) as MarketHarness[]) rows[h] = rows[h].filter((m) => m.id !== id);
  removedMarkets.add(`${mode ?? ''}:${id}`);
}

export function addMarketRow(mode: string | null, m: Partial<Marketplace> & Pick<Marketplace, 'id' | 'harness' | 'name' | 'source'>) {
  const rows = marketRows(mode);
  rows[m.harness as MarketHarness] = [...rows[m.harness as MarketHarness], row({ plugins: 0, ...m })];
}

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
  const rows = marketRows(mode);
  return {
    sources: sources.map((s) => withMarkets(s, rows, mode)),
    items: items.filter((i) => !i.marketplaceId || !removedMarkets.has(`${mode ?? ''}:${i.marketplaceId}`)),
  };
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
