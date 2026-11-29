// 開発用の合成データ(実在の PC の状態ではない)。vite dev のときだけ使う。
// 更新(P5)の状態は、どれも 1 つ以上の資産で見られる: 更新あり・最新・未確認・確認できなかった・前回の確認分・
// 無効の資産の更新あり・確かめられない・更新できない(手で実行するコマンド)・git・プラグイン(Claude・Copilot・Codex)・
// プラグインに含まれるもの(親を写す)・更新元不明。確認と更新の代役は write-fixtures.ts。
// git(段 2): 同じ作業ツリーの 2 つの skill(commit-style・review-style。早送りで更新できる)・履歴が分かれた
// skill(shell-helpers。理由と手で実行するコマンド)・確認できなかった skill(notes-sync。分離 HEAD)。
// プラグイン(段 3。公式の CLI で更新できる): Claude の更新あり(commit-commands と、それに含まれる command の commit)・
// 写しと同じ版(frontend-design)・写しでは確かめられない(security-guidance)、Copilot の違う版(independent-review)・
// 状態不明(docs-helper)・directory の marketplace(local-notes。確かめも更新もしない)。?mode=nocli で CLI が見つからない形。
import type { Text } from '../src/lib/text';
import type {
  Asset,
  AssetsResponse,
  HarnessId,
  Reader,
  Scope,
  Source,
  UpdateInfo,
  UpdatesSummary,
  UpdateState,
  Kind,
} from '../src/lib/types';

/** サーバーの文の形(日本語と英語) */
export const text = (ja: string, en: string): Text => ({ ja, en });

const HOUR = 3_600_000;
/** 今からさかのぼった日時(ISO 8601)。24 時間より古い記録は「前回の確認分」になる */
export const ago = (hours: number) => new Date(Date.now() - hours * HOUR).toISOString();

/** 確かめるときの通信の予告(サーバーの UpdateInfo.network と同じ形の文) */
export const NET_GITHUB = text('GitHub(api.github.com)に 1 回問い合わせます', 'acm asks GitHub (api.github.com) once');
export const NET_LOCAL = text('手元の marketplace の写しと比べます(通信しません)', 'acm compares it with the local copy of the marketplace (no network)');
export const netGit = (host: string) => text(`git が ${host} に問い合わせます(acm の許可リストの外です)`, `git asks ${host} (outside acm’s allow list)`);
/** 手元の marketplace の写しでは版が分からない(サーバーの text/update.rs の note::plugin_no_way と同じ文) */
const PLUGIN_NO_WAY = text(
  '手元の marketplace の写しでは確かめられません。公式の CLI が更新するときに確かめます',
  'acm cannot check it against the local copy of the marketplace. The official CLI checks this when it updates the plugin',
);
/** directory の marketplace から入れた Copilot のプラグイン(サーバーの reason::copilot_directory と同じ文) */
export const COPILOT_DIRECTORY = text(
  'directory の marketplace から入れたプラグインのため、acm では確かめられません(Copilot の CLI は、どのコマンドでもこの種のプラグインの写しを片付けることがあります)',
  'acm cannot check it because it was installed from a directory marketplace (Copilot’s CLI may clear the copies of such plugins on any command)',
);
export const FOLDER_MISSING = text('取得元の一覧に skills/docx が見つかりません', 'skills/docx was not found in the source’s file list');
/** git の確認・更新を断る理由(サーバーの git::code_text と text/update.rs の check_problem と同じ言い方) */
export const GIT_DIVERGED = text('履歴が分かれているため、早送りできません', 'acm cannot fast-forward it because the histories have diverged');
/** 分離 HEAD の作業ツリーは確かめない(サーバーの method.rs の git_check_refusal と同じ文。手で実行するコマンドも出さない) */
export const GIT_DETACHED = text(
  'HEAD が枝の上にない(分離 HEAD の)ため、acm では確かめません',
  'acm does not check it because HEAD is not on a branch (detached HEAD)',
);

/**
 * リンク先の実体が git の作業ツリーにある skill(段 2: 早送りで更新できる)。
 * 手で実行するコマンドは、acm が更新できないときだけ出す(サーバーの method.rs と同じ)
 */
const gitInfo = (origin: string, branch: string | undefined, current: string, more: Partial<UpdateInfo> = {}): UpdateInfo => ({
  method: 'git',
  canCheck: true,
  canApply: true,
  origin,
  gitRef: branch,
  current,
  network: netGit(origin.split('/')[0]),
  ...more,
});

/** 更新の確かめ方と、確かめた記録を重ねる(サーバーの update::annotate と state::overlay の代わり) */
function upd(x: Asset, u: { update?: UpdateState; checkedAt?: string | null; info: UpdateInfo }): Asset {
  return { ...x, update: u.update ?? x.update, checkedAt: u.checkedAt ?? null, updateInfo: u.info };
}

/** skills ツールのロックファイルで入れた skill(GitHub の取得元とフォルダー) */
const lock = (repo: string, folder: string, more: Partial<UpdateInfo> = {}): UpdateInfo => ({
  method: 'skillLock',
  canCheck: true,
  canApply: true,
  origin: repo,
  pathInRepo: folder,
  network: NET_GITHUB,
  ...more,
});

/**
 * 公式の CLI のプラグイン(段 3: CLI が見つかれば更新できる。サーバーの method.rs の plugin_info と同じく、
 * 手で実行するコマンドは更新できないときだけ。?mode=nocli は write-fixtures.ts の assetsFor が作る)
 */
const pluginInfo = (method: 'claudePlugin' | 'copilotPlugin', key: string, more: Partial<UpdateInfo> = {}): UpdateInfo => ({
  method,
  canCheck: true,
  canApply: true,
  origin: key,
  network: NET_LOCAL,
  ...more,
});

/** プラグインに含まれるもの: 自分では「更新あり」にならず、画面は親の状態を写す */
const viaPlugin = (parent: string): UpdateInfo => ({ method: 'viaPlugin', canCheck: false, canApply: false, parent });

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
/** git の作業ツリーにある skill の出所(サーバーの scan と同じく、種類は github で「git: ホスト/パス」) */
const gitSource = (origin: string): Source => ({ kind: 'github', label: `git: ${origin}` });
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
    // 更新あり(更新できる)
    upd(a('skill', 'impeccable', 'フロントエンドの設計・批評・仕上げ', ['claude', 'copilot'], 'user', gh('pbakaus/impeccable'), 'available', '2026-11-12'), {
      checkedAt: ago(1),
      info: lock('pbakaus/impeccable', 'skills/impeccable', { current: 'a1b2c3d', latest: 'e4f5a6b' }),
    }),
    // 最新
    upd(a('skill', 'web-design-guidelines', 'Web Interface Guidelines への適合を確認', ['claude', 'copilot'], 'user', gh('vercel-labs/agent-skills'), 'on', '2026-08-13'), {
      update: 'latest',
      checkedAt: ago(1),
      info: lock('vercel-labs/agent-skills', 'skills/web-design-guidelines', { current: '9f8e7d6', latest: '9f8e7d6' }),
    }),
    // 更新ありだが acm では更新できない(理由と手で実行するコマンド)
    partly(
      upd(a('skill', 'find-skills', '目的に合う skill を探して導入を案内', ['claude', 'copilot', 'opencode', 'codex'], 'user', gh('vercel-labs/skills'), 'on', '2026-09-02'), {
        update: 'available',
        checkedAt: ago(1),
        info: lock('vercel-labs/skills', 'skills/find-skills', {
          current: '3c4d5e6',
          latest: '7a8b9c0',
          canApply: false,
          reason: text('コピーで入れた skill のため、acm では更新できません', 'acm cannot update it because it was installed as a copy'),
          manual: 'npx skills update -g',
        }),
      }),
      ['copilot'],
    ),
    // 更新元不明(更新の情報なし)
    a('skill', 'pptx-generator', 'PowerPoint の作成・編集・読み取り', ['claude', 'copilot'], 'user', manual, 'on', '2026-07-21'),
    // 更新あり(手元で変えたファイルを上書きする計画になる)
    upd(a('skill', 'skill-creator', 'skill の作成・改善・評価', ['claude'], 'user', gh('anthropics/skills'), 'available', '2026-10-29'), {
      checkedAt: ago(1),
      info: lock('anthropics/skills', 'skills/skill-creator', { current: '1a2b3c4', latest: '5d6e7f8' }),
    }),
    // 未確認(確かめられるが、まだ確かめていない)
    upd(a('skill', 'pdf', 'PDF の読み取り・結合・分割・フォーム入力', ['claude', 'codex'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'), {
      info: lock('anthropics/skills', 'skills/pdf', { current: '0b1c2d3' }),
    }),
    // 確認できなかった
    upd(a('skill', 'docx', 'Word 文書の作成と編集', ['claude', 'codex'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'), {
      checkedAt: ago(1),
      info: lock('anthropics/skills', 'skills/docx', { current: '4e5f6a7', problem: FOLDER_MISSING }),
    }),
    // 無効の資産の更新あり(一覧の黄色と件数には数えない。詳細には出す)
    upd(a('skill', 'webapp-testing', 'Playwright でローカルの Web アプリを検証', ['claude', 'copilot', 'opencode'], 'user', gh('anthropics/skills'), 'off', '2026-09-15'), {
      update: 'available',
      checkedAt: ago(1),
      info: lock('anthropics/skills', 'skills/webapp-testing', { current: '8899aab', latest: 'ccddeef' }),
    }),
    // 前回の確認分(24 時間より古い記録)
    upd(a('skill', 'mcp-builder', 'MCP サーバーの設計と実装の手引き', ['claude'], 'user', gh('anthropics/skills'), 'on', '2026-09-15'), {
      update: 'latest',
      checkedAt: ago(50),
      info: lock('anthropics/skills', 'skills/mcp-builder', { current: '2468ace', latest: '2468ace', stale: true }),
    }),
    // 確かめられない(理由だけ)
    upd(a('skill', 'brand-guidelines', 'ブランドの色と書体を守る', ['claude'], 'user', gh('anthropics/skills'), 'on', '2026-03-02'), {
      info: {
        method: 'skillLock',
        canCheck: false,
        canApply: false,
        origin: 'anthropics/skills',
        reason: text('ロックファイルの版が 3 ではないため、acm では確かめません', 'acm does not check it because the lock file is not version 3'),
      },
    }),
    // プラグインに含まれるもの(親のプラグインの状態を写す)
    upd(a('skill', 'frontend-design', '独自性のある UI を作るための指針', ['claude', 'copilot'], 'project', plugin('frontend-design'), 'on', '2026-10-03'), {
      info: viaPlugin('plugin:frontend-design'),
    }),
    upd(a('skill', 'code-review', '差分の正しさを確認するレビュー手順', ['copilot'], 'user', plugin('independent-review'), 'on', '2026-11-08'), {
      info: viaPlugin('plugin:independent-review'),
    }),
    a('skill', 'release-notes', '変更履歴からリリースノートを作る', ['opencode', 'codex'], 'local', manual, 'on', '2026-06-30'),
    a('skill', 'db-migrate', 'マイグレーションの計画と検証', ['claude'], 'project', manual, 'off', '2026-05-18'),
    // リンク先が git の作業ツリー(段 2: 早送りで更新できる。出所は「git: ホスト/パス」)。
    // commit-style と review-style は同じ作業ツリー(~/dotfiles)にあり、1 回の更新で両方が変わる
    upd(a('skill', 'commit-style', 'コミットメッセージの書式を揃える', ['claude', 'copilot', 'opencode', 'codex', 'strata'], 'user', gitSource('github.com/example/dotfiles'), 'on', '2026-04-09'), {
      update: 'available',
      checkedAt: ago(1),
      info: gitInfo('github.com/example/dotfiles', 'main', 'bead123', {
        latest: 'c0ffee1',
        note: text('リモートに新しいコミットが 3 件あります', 'The remote has 3 new commits'),
      }),
    }),
    upd(a('skill', 'review-style', 'レビューの観点と書き方を揃える', ['claude', 'copilot'], 'user', gitSource('github.com/example/dotfiles'), 'on', '2026-04-09'), {
      update: 'available',
      checkedAt: ago(1),
      info: gitInfo('github.com/example/dotfiles', 'main', 'bead123', {
        latest: 'c0ffee1',
        note: text('リモートに新しいコミットが 3 件あります', 'The remote has 3 new commits'),
      }),
    }),
    // 履歴が分かれている(更新ありだが早送りできない。確認が記録した理由だけで、手で実行するコマンドは出さない:
    // サーバーの state.rs の lay_git と同じ)
    upd(a('skill', 'shell-helpers', 'PowerShell と bash の小さな関数集', ['claude'], 'user', gitSource('git.example.org/tools/shell-helpers'), 'on', '2026-06-02'), {
      update: 'available',
      checkedAt: ago(1),
      info: gitInfo('git.example.org/tools/shell-helpers', 'main', '5a6b7c8', {
        latest: 'd1e2f3a',
        canApply: false,
        reason: GIT_DIVERGED,
      }),
    }),
    // 分離 HEAD: acm は確かめない(理由だけ。git pull は枝の上でないと止まるので、手で実行するコマンドも出さない)
    upd(a('skill', 'notes-sync', 'メモを決まった書式でまとめる', ['copilot'], 'user', gitSource('github.com/example/notes'), 'on', '2026-05-11'), {
      update: 'unchecked',
      info: gitInfo('github.com/example/notes', undefined, '0a1b2c3', {
        canCheck: false,
        canApply: false,
        reason: GIT_DETACHED,
        network: undefined,
      }),
    }),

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
    // プラグインに含まれるもの(親の commit-commands の「更新あり」を写す)
    upd(a('command', 'commit', '変更を確かめてコミットを作る', ['claude'], 'user', plugin('commit-commands'), 'on', '2026-10-21'), {
      info: viaPlugin('plugin:commit-commands'),
    }),
    a('command', 'triage', '未対応の Issue を分類する', ['opencode'], 'user', manual, 'on', '2026-06-14'),
    a('command', 'standup', '前日の作業から朝会のメモを作る', ['codex'], 'local', manual, 'on', '2026-05-29'),

    // 手元の写しでは新しい版が見つからない(「最新」とは言わない)
    upd(a('plugin', 'frontend-design', 'UI 制作の skill とコマンドの詰め合わせ', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-10-03'), {
      update: 'unchecked',
      checkedAt: ago(1),
      info: pluginInfo('claudePlugin', 'frontend-design@claude-plugins-official', {
        current: '1.0.0',
        latest: '1.0.0',
        note: text(
          '手元の marketplace の写しと同じ版です(写しが古いことがあります)',
          'It has the same version as the local copy of the marketplace (the copy may be out of date)',
        ),
      }),
    }),
    // 手元の写しに違う版がある
    upd(a('plugin', 'independent-review', '独立したレビュー手順を追加', ['copilot'], 'user', plugin('awesome-copilot'), 'available', '2026-11-08'), {
      checkedAt: ago(1),
      info: pluginInfo('copilotPlugin', 'independent-review@awesome-copilot', {
        current: '1.2.0',
        latest: '1.3.0',
        note: text('手元の marketplace の写しには、違う版があります', 'The local copy of the marketplace has a different version'),
      }),
    }),
    // 手元の写しでは確かめられない(取得元が GitHub などで、写しに版が無い。新しい版があるかは CLI が確かめる)
    upd(a('plugin', 'security-guidance', '編集時にセキュリティ上の注意を出す', ['claude'], 'user', plugin('claude-plugins-official'), 'on', '2026-09-21'), {
      update: 'unchecked',
      checkedAt: ago(1),
      info: pluginInfo('claudePlugin', 'security-guidance@claude-plugins-official', { current: '0.4.1', note: PLUGIN_NO_WAY }),
    }),
    // Claude の更新あり(CLI で更新すると、含まれる command の commit も「プラグインに更新あり」でなくなる)
    upd(a('plugin', 'commit-commands', 'コミットと PR の作成を助けるコマンド', ['claude'], 'user', plugin('claude-plugins-official'), 'available', '2026-10-21'), {
      checkedAt: ago(1),
      info: pluginInfo('claudePlugin', 'commit-commands@claude-plugins-official', {
        current: '1.0.0',
        latest: '1.1.0',
        note: text('手元の marketplace の写しには、違う版があります', 'The local copy of the marketplace has a different version'),
      }),
    }),
    unknownState(
      upd(a('plugin', 'docs-helper', 'ドキュメントの雛形と校正', ['copilot'], 'user', plugin('awesome-copilot'), 'on', '2026-08-30'), {
        info: pluginInfo('copilotPlugin', 'docs-helper@awesome-copilot', { current: '2.0.0' }),
      }),
    ),
    // directory の marketplace から入れた Copilot のプラグイン(確かめず、手で実行するコマンドも出さない。
    // Copilot の CLI でほかのプラグインを更新すると、この写しが片付けられることがある)
    upd(a('plugin', 'local-notes', '手元のメモを整える', ['copilot'], 'user', plugin('my-folder-market'), 'on', '2026-07-08'), {
      info: { method: 'copilotPlugin', canCheck: false, canApply: false, origin: 'local-notes@my-folder-market', current: '0.1.0', reason: COPILOT_DIRECTORY },
    }),
    // Codex のプラグイン(公式の CLI に 1 件ずつの更新が無い)
    upd(a('plugin', 'llm-wiki', 'ナレッジ wiki の参照と取り込み', ['codex'], 'user', plugin('local-marketplace'), 'on', '2026-10-17'), {
      info: {
        canCheck: false,
        canApply: false,
        reason: text('Codex の公式の CLI には、プラグインを 1 件ずつ更新するコマンドがありません', 'Codex’s official CLI has no command to update a single plugin'),
      },
    }),
  ],
};

/**
 * 更新の確認の全体(サーバーの UpdatesSummary の代わり)。失敗の一覧と問い合わせの数は、資産の今の記録から作り直す。
 * 確かめた日時・古さ・回数の上限は、前の値を引き継ぐ
 */
export function summarize(data: AssetsResponse, prev?: UpdatesSummary): UpdatesSummary {
  const lockRepos = new Set(
    data.assets.filter((x) => x.updateInfo?.method === 'skillLock' && x.updateInfo.canCheck).map((x) => `${x.updateInfo?.origin}@${x.updateInfo?.gitRef ?? 'HEAD'}`),
  );
  const gitRepos = new Set(data.assets.filter((x) => x.updateInfo?.method === 'git' && x.updateInfo.canCheck).map((x) => x.updateInfo?.origin));
  return {
    checkedAt: prev?.checkedAt,
    stale: prev?.stale,
    rateLimitedUntil: prev?.rateLimitedUntil,
    githubQueries: lockRepos.size,
    gitRepos: gitRepos.size,
    failed: data.assets.filter((x) => x.updateInfo?.problem).map((x) => ({ assetId: x.id, name: x.name, problem: x.updateInfo!.problem! })),
  };
}

/** まだ何も確かめていない状態に戻す(?mode=updates の最初の一覧) */
export function forgetChecks(data: AssetsResponse) {
  for (const x of data.assets) {
    if (!x.updateInfo) continue;
    x.checkedAt = null;
    x.update = 'unchecked';
    x.updateInfo.latest = undefined;
    x.updateInfo.problem = undefined;
    x.updateInfo.note = undefined;
    x.updateInfo.stale = false;
  }
  data.updates = { githubQueries: 0, gitRepos: 0, failed: [] };
  data.updates = summarize(data, undefined);
}

fixture.updates = summarize(fixture, { checkedAt: ago(1), githubQueries: 0, gitRepos: 0, failed: [] });
