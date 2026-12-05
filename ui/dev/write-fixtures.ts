// 開発サーバーだけで使う書き込み API の代役(合成データ。実際のファイルには何も書かない)。
// サーバーの文は {ja, en}、失敗はサーバーと同じ構造(lines・state・left・paths・retryAt・backup・backupDir・cliOutput)で返す。
// ?mode=planfail: 計画を作れない / ?mode=stale: 適用の直前にファイルが変わった /
// ?mode=stalecli: 適用の直前に CLI の起動先が変わった / ?mode=applyfail: 書いた後の確認で違った /
// ?mode=clifail: CLI が狙った状態にしなかった(CLI の計画のとき)/ ?mode=rollbackfail: 失敗して戻し切れなかった /
// ?mode=empty: バックアップなし
// 更新(P5。updateDevApi が受ける。vite.config.ts の plugins に devApi より前に足す):
// (mode なし): 前に確かめた記録(更新あり・最新・確認できなかった・前回の確認分などが混ざる)/
// ?mode=updates: 開発サーバーを起動して最初の一覧は何も確かめていない。「更新を確認」で見つかる(止めるも試せる)/
// ?mode=ratelimit: GitHub の回数の上限(確認でロックの skill が上限で止まり、計画は rate_limited と retryAt)/
// ?mode=offline: 通信できない(確認で GitHub と git が fetch_failed、計画も fetch_failed)/
// ?mode=gitdirty: git の作業ツリーに未コミットの変更がある(確認の理由に出る。計画は git_dirty と該当するファイル)/
// ?mode=updatefail: 更新の計画を作れない(取得の間に上流が変わった)
// git の作業ツリーの更新(P5 段 2。commit-style・review-style の ~/dotfiles):
// (mode なし): 早送りの計画(3 件のコミット・変わるファイル・同じ作業ツリーの資産。実行できる印の増減・設定の名前・
//   フックはサーバーと同じく中身の注意の文)→ 適用 →
//   「元に戻す」で git reset --keep の計画 / バックアップの一覧の git の記録から戻す(HEAD が動いていれば断る)
// 確認: ?mode=gitahead(手元が先)/ ?mode=gitauth(認証を求めた)/ ?mode=gitgone(追跡先の枝が消えた)/ ?mode=offline
// 計画を作れない: ?mode=gitdirty / gitdiverged / gitlocked / gitauth / gitshallow / gitlfs / gitgitlink /
//   gitsymlink / gitfilter / offline / remotemoved(1 回目だけ。「確かめ直す」で通る)
// 計画: ?mode=gitmany(64 件のコミット。50 件と「ほかに 14 件」)/ ?mode=gitbare(サーバーが git の欄を送らない形)
// 適用: ?mode=gitstale(HEAD が動いた)/ gitfail(merge が失敗)/ gittimeout / gitverify(確かめで違った。巻き戻さない)/
//   gitunclean(成功。適用の後に追跡しているファイルが綺麗でない注意)
// 取り消し: ?mode=gitundodirty(計画を作れない)/ ?mode=gitfail(reset --keep が失敗)
// 公式の CLI でのプラグインの更新(P5 段 3。commit-commands・frontend-design・security-guidance は Claude、
// independent-review・docs-helper は Copilot):
// (mode なし): CLI の計画(コマンドと作業フォルダー・書き換える予想・持ち込みうるもの・Copilot が片付けうる写し・通信。
//   サーバーの update.plugin と同じ形)→ 適用 → 更新した(版の前 → 後)。バックアップの一覧には「acm では戻せない」
//   記録(kept の写しだけ)が足される
// 一覧: ?mode=nocli(CLI が見つからない: 理由と手で実行するコマンド)
// 計画: ?mode=pluginplanfail(not_updatable)
// 適用: ?mode=pluginuptodate(すでに最新)/ pluginskipped(CLI が飛ばした。理由は補足)/ plugincleanup(成功。Copilot が
//   directory の marketplace の写しを片付けた注意)/ pluginfail(cli_failed。failureCode はサーバーの行の文)/
//   pluginrefused(cli_refused_command)/ pluginnojson・pluginother(cli_unexpected)/ plugintimeout(cli_timeout)/
//   pluginverify(CLI は更新したと答えたが、記録の版が違う。cli_failed。巻き戻さない)/
//   pluginstale(計画の後に記録が変わった。「確かめ直す」)
// marketplace の管理(段 M。一覧の形は market-fixtures.ts。POST /api/market/plans は updateDevApi が受ける):
// 追加の入力の誤り(どの mode でも): file:・ssh:・git@・http:・「?」を含む(market_source_invalid)/ ブランチ・タグに使えない字(market_ref_invalid)/
//   「reserved」を含む(market_reserved)/ 登録済みの取得元(market_exists)。「already」を含むと、適用の結果が
//   「すでに登録されていた」になる / ?mode=marketfail: 追加の適用が cli_failed、Copilot の削除が market_has_plugins /
// ?mode=marketforce: Copilot の削除がプラグインごと(--force。50 件を超える一覧と、コメントが消える注意)/
// ?mode=copilotlist: 片付ける写しが無い
import type { Plugin } from 'vite';
import type { Text } from '../src/lib/text';
import {
  HARNESS_NAME,
  type Asset,
  type AssetsResponse,
  type Backup,
  type CliCommand,
  type HarnessId,
  type MarketHarness,
  type MarketPlanRequest,
  type MarketPlanView,
  type Marketplace,
  type Plan,
  type PlanFile,
  type PlanRequest,
  type UpdateCheckRequest,
  type UpdateCheckResponse,
  type UpdateInfo,
  type UpdatePlanView,
  type UpdateState,
} from '../src/lib/types';
import { COPILOT_DIRECTORY, FOLDER_MISSING, fixture, forgetChecks, summarize, text } from './fixtures';
import { addMarketRow, findMarketRow, markMarketListed, marketRows, removeMarketRow } from './market-fixtures';

/** 更新の記録(どの資産をどの版からどの版にしたか。戻すときに使う。git は作業ツリーも) */
interface UpdateDone {
  assetId: string;
  from: string;
  to: string;
  /** git の作業ツリー(~ 形式) */
  toplevel?: string;
}
/** depth: 戻す操作の深さ(更新の記録は 0、その取り消しは 1、やり直しは 2…。×N の題名に使う) */
type DevBackup = Backup & { title: Text; update?: UpdateDone; depth?: number; base?: Text };

/** git の作業ツリー(合成データ) */
interface GitTree {
  toplevel: string;
  branch: string;
  /** 一覧の出所(ホスト/パス) */
  origin: string;
  /** リモートの先端(合成データの「新しい版」) */
  remote: string;
  /** その作業ツリーの下で acm が一覧に出している資産 */
  assets: string[];
}

const TREES: GitTree[] = [
  { toplevel: '~/dotfiles', branch: 'main', origin: 'github.com/example/dotfiles', remote: 'c0ffee1', assets: ['skill:commit-style', 'skill:review-style'] },
  { toplevel: '~/src/shell-helpers', branch: 'main', origin: 'git.example.org/tools/shell-helpers', remote: 'd1e2f3a', assets: ['skill:shell-helpers'] },
  { toplevel: '~/src/notes', branch: 'main', origin: 'github.com/example/notes', remote: '0a1b2c3', assets: ['skill:notes-sync'] },
];
const treeOf = (assetId: string) => TREES.find((x) => x.assets.includes(assetId));
const treeAt = (top: string) => TREES.find((x) => x.toplevel === top);
const assetOf = (id: string) => fixture.assets.find((x) => x.id === id);
/** 作業ツリーの HEAD(合成データでは、その下の資産の手元の版) */
const headOf = (tree: GitTree) => assetOf(tree.assets[0])?.updateInfo?.current;

/** git の取り消し(reset --keep)の計画が、どの作業ツリーをどのコミットからどのコミットへ戻すか */
interface GitReset {
  tree: GitTree;
  from: string;
  to: string;
  /** 取り消しの記録から戻す、同じ早送りのやり直し(merge --ff-only) */
  redo: boolean;
  /** 戻す操作の深さと、更新の題名(新しい記録に引き継ぐ) */
  depth: number;
  base: Text;
}

/** 公式の CLI でのプラグインの更新(段 3)。to が空なら、適用のときに合成の新しい版を作る */
interface PluginUpdate {
  assetId: string;
  harness: HarnessId;
  from: string;
  to: string;
  /** 実行の前に記録のためだけに写すファイル(バックアップの kept。acm はここから戻さない) */
  kept: string[];
}

const plans = new Map<
  string,
  {
    plan: Plan;
    title: Text;
    req?: PlanRequest;
    restore?: string;
    update?: UpdateDone;
    undoUpdate?: UpdateDone;
    gitReset?: GitReset;
    plugin?: PluginUpdate;
    market?: MarketHeld;
  }
>();
const backups: DevBackup[] = [
  {
    // git の作業ツリーの更新の記録(ファイルは写さない。戻すのは git reset --keep)
    id: '20261128-203000-d9e8f7',
    createdAt: '2026-11-28T20:30:00Z',
    kind: 'update',
    restorable: true,
    title: text('「commit-style」のリポジトリを git で更新する', 'Update the repository of “commit-style” with git'),
    status: 'applied',
    dir: '~/.acm/backups/20261128-203000-d9e8f7',
    files: [],
    git: { toplevel: '~/dotfiles', branch: 'main', from: '7e6d5c4', to: 'bead123', restoreBy: 'reset' },
    update: { assetId: 'skill:commit-style', from: '7e6d5c4', to: 'bead123', toplevel: '~/dotfiles' },
  },
  {
    id: '20261114-091500-a1b2c3',
    createdAt: '2026-11-14T09:15:00Z',
    kind: 'toggle',
    title: text('「pdf」を Claude Code で無効にする', 'Disable “pdf” in Claude Code'),
    status: 'applied',
    dir: '~/.acm/backups/20261114-091500-a1b2c3',
    files: ['~/.claude/settings.json'],
  },
  {
    id: '20261127-181200-c3d4e5',
    createdAt: '2026-11-27T18:12:00Z',
    kind: 'update',
    restorable: true,
    title: text('「mcp-builder」を更新する', 'Update “mcp-builder”'),
    status: 'applied',
    dir: '~/.acm/backups/20261127-181200-c3d4e5',
    files: ['~/.agents/skills/mcp-builder/SKILL.md', '~/.agents/skills/mcp-builder/reference/servers.md', '~/.agents/.skill-lock.json'],
    update: { assetId: 'skill:mcp-builder', from: '1357bdf', to: '2468ace' },
  },
  {
    // 公式の CLI で更新した記録(段 3 で作られる形。acm では戻せない)
    id: '20261120-101500-f6a7b8',
    createdAt: '2026-11-20T10:15:00Z',
    kind: 'update',
    restorable: false,
    reason: text(
      '公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)',
      'acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)',
    ),
    title: text('「security-guidance」を更新する', 'Update “security-guidance”'),
    status: 'applied',
    dir: '~/.acm/backups/20261120-101500-f6a7b8',
    // 戻すファイルは無く、CLI が書き換える前の写しは記録のためだけ(サーバーの GET /api/backups の kept)
    files: [],
    kept: ['~/.claude/plugins/installed_plugins.json', '~/.claude/settings.json'],
  },
  {
    // marketplace を足した記録(段 M。acm では戻せない)
    id: '20261110-080000-b7c8d9',
    createdAt: '2026-11-10T08:00:00Z',
    kind: 'market',
    restorable: false,
    reason: text(
      '公式の CLI で追加・削除した marketplace は、acm では戻せません。',
      'acm cannot restore a marketplace added or removed by the official CLI.',
    ),
    title: text('Claude Code に marketplace「sample-marketplace」を追加する', 'Add the marketplace “sample-marketplace” to Claude Code'),
    status: 'applied',
    dir: '~/.acm/backups/20261110-080000-b7c8d9',
    files: [],
    kept: ['~/.claude/plugins/known_marketplaces.json', '~/.claude/settings.json'],
  },
];
let seq = 0;

/** 失敗の構造(サーバーの Problem と同じ) */
interface Fail {
  lines: Text[];
  state?: Text;
  left?: string[];
  /** 該当するファイル(git の未コミットの変更など) */
  paths?: string[];
  /** この時刻(ISO 8601)まで問い合わせない */
  retryAt?: string;
  backup?: { dir: string; text: Text };
  cliOutput?: string;
  /** CLI が理由に挙げたプラグインと、自分で打つコマンド(market_has_plugins) */
  plugins?: string[];
  manual?: string;
}

/** サーバーのエラーの本文と同じ形。message は lines・state・戻していないパス・backup をつないだ全文 */
function fail(status: number, error: string, p: Fail): { status: number; body: unknown } {
  const left = p.left?.length
    ? [text(`元に戻していないパス: ${p.left.join('、')}。`, `Paths acm did not put back: ${p.left.join(', ')}.`)]
    : [];
  const parts = [...p.lines, ...(p.state ? [p.state] : []), ...left, ...(p.backup ? [p.backup.text] : [])];
  const body: Record<string, unknown> = {
    error,
    message: text(parts.map((x) => x.ja).join(''), parts.map((x) => x.en).join(' ')),
    lines: p.lines,
  };
  if (p.state) body.state = p.state;
  if (p.left?.length) body.left = p.left;
  if (p.paths?.length) body.paths = p.paths;
  if (p.retryAt) body.retryAt = p.retryAt;
  if (p.backup) {
    body.backup = p.backup.text;
    body.backupDir = p.backup.dir;
  }
  if (p.cliOutput) body.cliOutput = p.cliOutput;
  if (p.plugins?.length) body.plugins = p.plugins;
  if (p.manual) body.manual = p.manual;
  return { status, body };
}

const REPLAN = text('計画を作り直してください。', 'Check again.');

const CONFIG: Record<HarnessId, string> = {
  claude: '~/.claude/settings.json',
  copilot: '~/.copilot/settings.json',
  opencode: '~/.config/opencode/opencode.jsonc',
  codex: '~/.codex/config.toml',
  strata: '~/.strata/data/state.json',
};

/** プラグインは公式の CLI で切り替える(Claude Code・Copilot) */
function pluginKey(a: Asset): string {
  return `${a.name}@${a.source.label || 'marketplace'}`;
}

function commandFor(a: Asset, h: HarnessId, on: boolean): CliCommand | null {
  if (a.kind !== 'plugin' || (h !== 'claude' && h !== 'copilot')) return null;
  const verb = on ? 'enable' : 'disable';
  return h === 'claude'
    ? {
        harness: h,
        program: 'claude',
        args: ['plugin', verb, pluginKey(a), '--scope', 'user', '--json'],
        resolved: '~/.local/bin/claude.exe',
      }
    : {
        harness: h,
        program: 'copilot',
        args: ['plugin', verb, pluginKey(a)],
        resolved: '~/AppData/Roaming/npm/node_modules/@github/copilot/npm-loader.js',
        runner: 'C:/Program Files/nodejs/node.exe',
      };
}

const ledgerNote = (n: number) =>
  text(`台帳を更新します(${n} 件を記録)`, n === 1 ? 'Updates the ledger (1 entry recorded)' : `Updates the ledger (${n} entries recorded)`);

function fileFor(a: Asset, h: HarnessId, on: boolean): PlanFile[] {
  const q = JSON.stringify(a.name);
  if (commandFor(a, h, on)) {
    const path = h === 'claude' ? '~/.claude/settings.json' : '~/.copilot/settings.json';
    return [{ path, action: 'edit', role: 'config', predicted: true, lines: [{ key: `enabledPlugins."${pluginKey(a)}"`, before: String(!on), after: String(on) }] }];
  }
  if (a.stashed) {
    return [
      { path: a.path ?? CONFIG[h], action: 'edit', role: 'config', lines: [{ key: `mcpServers.${a.name}`, after: '{"command": "uvx", "args": ["••••", "••••"], "env": {"DB_PATH": "••••"}}' }] },
      { path: '~/.acm/disabled/ledger.json', action: 'edit', role: 'ledger', lines: [], summary: ledgerNote(0) },
    ];
  }
  if (a.kind === 'mcp' && h === 'claude' && a.scope === 'user') {
    return [
      { path: '~/.claude.json', action: 'edit', role: 'config', lines: [{ key: `mcpServers.${a.name}`, before: '{"type": "stdio", "command": "node.exe", "args": ["••••"], "env": {"API_KEY": "••••"}}' }] },
      { path: '~/.acm/disabled/ledger.json', action: 'create', role: 'ledger', lines: [], summary: ledgerNote(1) },
    ];
  }
  if (a.kind === 'agent' && h === 'copilot') {
    return [
      {
        path: `~/.acm/disabled/0f1e2d3c4b5a6978/${a.name}.agent.md`,
        action: 'create',
        role: 'stash',
        lines: [],
        summary: text('退避したファイルの置き場所(acm が管理)', 'Where the moved file is kept (managed by acm)'),
      },
      {
        path: `~/.copilot/agents/${a.name}.agent.md`,
        action: 'delete',
        role: 'file',
        lines: [],
        summary: text('1,204 バイトのファイルを消します', 'Deletes a 1,204-byte file'),
      },
      { path: '~/.acm/disabled/ledger.json', action: 'create', role: 'ledger', lines: [], summary: ledgerNote(1) },
    ];
  }
  const key: Record<HarnessId, string> = {
    claude: a.kind === 'agent' ? 'permissions.deny[]' : `skillOverrides.${a.name}`,
    copilot: 'disabledSkills[]',
    opencode: a.kind === 'mcp' ? `mcp.${a.name}.enabled` : `permission.skill.${a.name}`,
    codex: a.kind === 'mcp' ? `mcp_servers.${a.name}.enabled` : 'skills.config[]',
    strata: '',
  };
  const val: Record<HarnessId, string> = {
    claude: a.kind === 'agent' ? JSON.stringify(`Agent(${a.name})`) : '"off"',
    copilot: q,
    opencode: a.kind === 'mcp' ? 'false' : '"deny"',
    codex: a.kind === 'mcp' ? 'false' : `{"name": ${q}, "enabled": false}`,
    strata: '',
  };
  const line = on ? { key: key[h], before: val[h] } : { key: key[h], after: val[h] };
  return [{ path: CONFIG[h], action: 'edit', role: 'config', lines: [line] }];
}

function newPlan(p: Omit<Plan, 'id' | 'digest' | 'createdAt' | 'backupDir' | 'masked'>): Plan {
  const id = `dev${++seq}`;
  const stamp = `20261115-1${String(seq).padStart(5, '0')}-dev${seq}`;
  // サーバーと同じく、差分のどこかに伏せ字があれば masked
  const masked = p.files.some((f) => f.lines.some((l) => `${l.before ?? ''}${l.after ?? ''}`.includes('••••')));
  return { ...p, id, digest: `digest-${id}`, createdAt: new Date().toISOString(), backupDir: `~/.acm/backups/${stamp}`, masked };
}

/** 切り替えの題名(サーバーの Subject::title と同じ形) */
function toggleTitle(name: string, hs: HarnessId[], on: boolean): Text {
  const ja = hs.map((h) => HARNESS_NAME[h]).join('・');
  const en = hs.map((h) => HARNESS_NAME[h]).join(', ');
  return on ? text(`「${name}」を ${ja} で有効にする`, `Enable “${name}” in ${en}`) : text(`「${name}」を ${ja} で無効にする`, `Disable “${name}” in ${en}`);
}

export function makePlan(data: AssetsResponse, req: PlanRequest, mode: string | null): { status: number; body: unknown } {
  const a = data.assets.find((x) => x.id === req.assetId);
  if (!a) {
    return fail(404, 'not_found', {
      lines: [text('この資産は見つかりません。', 'This asset was not found.'), text('一覧を読み直してください。', 'Reload the list.')],
    });
  }
  if (mode === 'planfail') {
    // 壊れた OpenCode の opencode.jsonc を読んだときのサーバーの文(toggle.rs の a_broken_file_is_named_by_its_format と同じ組)
    return fail(422, 'parse', {
      lines: [
        text(
          '~/.config/opencode/opencode.jsonc を読めませんでした(JSONC の形式が正しくありません)。',
          'Could not read ~/.config/opencode/opencode.jsonc (it is not valid JSONC).',
        ),
      ],
    });
  }
  const want = (h: HarnessId) => !req.harnesses || req.harnesses.includes(h);
  const rs = a.readers.filter((r) => want(r.harness) && r.enabled !== req.enabled);
  const go = rs.filter((r) => r.switchable);
  // 合成データの理由はどれも {ja, en}(fixtures.ts の switchOf)
  const skipped = rs.filter((r) => !r.switchable).map((r) => ({ harness: r.harness, reason: (r.reason as Text | undefined) ?? text('', '') }));
  if (!go.length) {
    return skipped.length
      ? fail(422, 'not_switchable', { lines: [skipped[0].reason] })
      : fail(409, 'nothing_to_do', {
          lines: [req.enabled ? text('すでに有効です。', 'It is already enabled.') : text('すでに無効です。', 'It is already disabled.')],
        });
  }
  const notes: Text[] = [];
  if (a.kind === 'mcp' && a.scope === 'user' && go.some((r) => r.harness === 'claude') && !req.enabled) {
    notes.push(
      text(
        'Claude Code には、この MCP サーバーを全体で無効にする印がありません。設定から項目を外して ~/.acm/disabled/ledger.json に記録し、有効にするときに同じ場所へ戻します',
        'Claude Code has no mark that disables this MCP server everywhere. acm removes the entry from the settings, records it in ~/.acm/disabled/ledger.json, and puts it back in the same place when you enable it',
      ),
    );
  }
  const commands = go.map((r) => commandFor(a, r.harness, req.enabled)).filter((c): c is CliCommand => c !== null);
  if (commands.length) {
    const h = commands[0].harness;
    const name = h ? HARNESS_NAME[h] : '';
    notes.push(
      text(
        `${name} の公式の CLI で切り替えます。acm は設定ファイルを書かず、実行の後に結果を確かめます`,
        `acm switches it with the official ${name} CLI. acm does not write the settings file; it checks the result after the run`,
      ),
    );
  }
  const title = toggleTitle(a.name, go.map((r) => r.harness), req.enabled);
  const plan = newPlan({
    kind: 'toggle',
    title,
    assetId: a.id,
    enabled: req.enabled,
    effects: go.map((r) => ({ harness: r.harness, before: r.enabled, after: req.enabled })),
    skipped,
    files: go.flatMap((r) => fileFor(a, r.harness, req.enabled)),
    notes,
    commands,
  });
  plans.set(plan.id, { plan, title, req });
  return { status: 200, body: plan };
}

export function restorePlanOf(id: string, mode: string | null = null): { status: number; body: unknown } {
  const b = backups.find((x) => x.id === id);
  if (!b) return fail(404, 'not_found', { lines: [text('このバックアップは見つかりません。', 'This backup was not found.')] });
  if (b.restorable === false) return fail(422, 'not_restorable', { lines: [b.reason ?? text('acm では戻せません。', 'acm cannot restore it.')] });
  if (b.git) return gitResetPlan(b, mode);
  const title = text(`バックアップから戻す: ${b.title.ja}`, `Restore from backup: ${b.title.en}`);
  if (b.update) {
    // ロックの skill の更新を戻す: フォルダーのファイルを丸ごと、ロックファイルは 3 つの値だけを書き戻す
    const key = `skills.${b.update.assetId.replace(/^skill:/, '')}`;
    const plan = newPlan({
      kind: 'restore',
      title,
      effects: [],
      skipped: [],
      files: [
        ...b.files
          .filter((p) => !p.endsWith('.skill-lock.json'))
          .map((path): PlanFile => ({ path, action: 'edit', role: 'file', lines: [], summary: text('更新の前の中身に戻します', 'Puts back the contents from before the update') })),
        {
          path: '~/.agents/.skill-lock.json',
          action: 'edit',
          role: 'config',
          lines: [
            { key: `${key}.skillFolderHash`, before: JSON.stringify(fullSha(b.update.to)), after: JSON.stringify(fullSha(b.update.from)) },
            { key: `${key}.updatedAt`, before: '"2026-11-27T18:12:00.512Z"', after: '"2026-09-15T07:41:09.003Z"' },
            { key: `${key}.commit`, after: JSON.stringify(fullSha('9d0e1f2')) },
          ],
        },
      ],
      notes: [text('ほかの skill のロックファイルの記録は、そのまま残します', 'The lock file entries of the other skills stay as they are')],
    });
    plans.set(plan.id, { plan, title, restore: id, undoUpdate: b.update });
    return { status: 200, body: plan };
  }
  const plan = newPlan({
    kind: 'restore',
    title,
    effects: [{ harness: 'claude', before: false, after: true, asset: { id: 'skill:pdf', kind: 'skill', name: 'pdf' } }],
    skipped: [],
    files: b.files.map((path) => ({
      path,
      action: 'edit',
      role: 'config',
      lines: [{ key: 'skillOverrides.pdf', before: '"off"' }],
      warning: path.endsWith('.claude.json')
        ? text('acm が書いた後にも変わっています。戻すと、その後の変更も消えます', 'It changed again after acm wrote it. Restoring also removes those later changes')
        : undefined,
    })),
    notes: [],
  });
  plans.set(plan.id, { plan, title, restore: id });
  return { status: 200, body: plan };
}

/** 適用: 合成データの状態を変え、バックアップを 1 件足す */
export function applyPlanOf(data: AssetsResponse, id: string, digest: string, mode: string | null): { status: number; body: unknown } {
  const held = plans.get(id);
  if (!held) {
    return fail(404, 'plan_not_found', {
      lines: [text('計画の期限が切れたか、すでに使われました。', 'The plan has expired or was already used.')],
      state: REPLAN,
    });
  }
  if (digest !== held.plan.digest) {
    return fail(409, 'digest_mismatch', {
      lines: [text('確認した内容と計画が一致しません。', 'What you checked does not match the plan.')],
      state: REPLAN,
    });
  }
  plans.delete(id);
  const dir = held.plan.backupDir;
  // marketplace の操作(ほかの mode の失敗は当てない)
  if (held.market) return applyMarket(held.market, held.title, dir, mode);
  // git の更新と取り消し(ほかの mode の失敗は、git の計画には当てない)
  const gitTree = held.update?.toplevel ? treeAt(held.update.toplevel) : held.gitReset?.tree;
  if (gitTree) return applyGit(held, gitTree, dir, mode);
  // 公式の CLI でのプラグインの更新(ほかの mode の失敗は当てない)
  if (held.plugin) return applyPlugin(held.plugin, held.title, dir, mode);
  if (mode === 'stale') {
    return fail(409, 'stale', { lines: [text('~/.claude.json が計画の後に変わりました。', '~/.claude.json changed after the plan was made.')], state: REPLAN });
  }
  if (mode === 'stalecli') {
    return fail(409, 'stale', {
      lines: [text('CLI(claude)の起動先が計画の後に変わりました。', 'The program the claude CLI runs changed after the plan was made.')],
      state: REPLAN,
    });
  }
  if (mode === 'applyfail') {
    return fail(500, 'verify_failed', {
      lines: [text('書いた後の確認で ~/.claude/settings.json が計画と違いました。', 'After writing, ~/.claude/settings.json did not match the plan.')],
      state: text('元に戻しました。', 'acm put everything back.'),
    });
  }
  if (mode === 'clifail' && held.plan.commands?.length) {
    return fail(502, 'cli_failed', {
      lines: [
        text(
          'claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins."frontend-design@claude-plugins-official" が求めた状態になっていません。',
          'Ran claude (exit code 1), but enabledPlugins."frontend-design@claude-plugins-official" in ~/.claude/settings.json is not in the requested state.',
        ),
      ],
      state: text('acm は元に戻していません。', 'acm has not undone anything.'),
      backup: { dir, text: text(`書き換える前の設定は ${dir} にあります。`, `The settings from before the change are in ${dir}.`) },
      cliOutput: '{"command":"disable","outcome":"failed","message":"Plugin is not installed at user scope"} (synthetic)',
    });
  }
  if (mode === 'rollbackfail') {
    return fail(500, 'rollback_failed', {
      lines: [text('書き込みに失敗しました。', 'The write failed.'), text('~/.codex/config.toml を書き込みできませんでした。', 'Could not write ~/.codex/config.toml.')],
      state: text(
        '一部のパスを元に戻せませんでした(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。',
        'acm could not put some paths back (another program had changed them, or acm could not read or write them).',
      ),
      left: ['~/.codex/config.toml', '~/.acm/disabled/ledger.json'],
      backup: { dir, text: text(`書き換える前のファイルは ${dir} にあります。`, `The files from before the change are in ${dir}.`) },
    });
  }
  const { plan, req, title } = held;
  const now = new Date().toISOString();
  if (held.update) {
    // 更新: 手元の版を新しい版にし、記録の上流と一致するので「最新」になる
    const u = held.update;
    const a = data.assets.find((x) => x.id === u.assetId);
    if (a?.updateInfo) {
      a.updateInfo.current = u.to;
      a.updateInfo.latest = u.to;
      a.update = 'latest';
      a.checkedAt = now;
      a.updatedAt = now;
    }
    backups.unshift({
      id: dir.split('/').pop() ?? id,
      createdAt: now,
      kind: 'update',
      restorable: true,
      title,
      status: 'applied',
      dir,
      files: [...(plan.update?.folder?.paths ?? []).map((p) => `${plan.update?.folder?.root}/${p.path}`), ...plan.files.map((f) => f.path)],
      update: u,
    });
    return { status: 200, body: { ok: true, backupId: dir.split('/').pop(), backupDir: dir, outcome: { kind: 'updated', from: u.from, to: u.to } } };
  }
  if (held.undoUpdate) {
    // 更新を戻した: 手元は前の版に戻り、上流の版とは違うので「更新あり」に戻る
    const u = held.undoUpdate;
    const a = data.assets.find((x) => x.id === u.assetId);
    if (a?.updateInfo) {
      a.updateInfo.current = u.from;
      a.updateInfo.latest = u.to;
      a.update = 'available';
    }
  }
  if (req) {
    const a = data.assets.find((x) => x.id === req.assetId);
    if (a) {
      for (const e of plan.effects) {
        const r = a.readers.find((x) => x.harness === e.harness);
        if (r) r.enabled = e.after;
      }
      const states = a.readers.map((r) => r.enabled);
      a.enabled = states.some((s) => s === true) ? true : states.every((s) => s === false) ? false : null;
      if (req.enabled && a.stashed) a.stashed = false;
    }
  }
  backups.unshift({
    id: dir.split('/').pop() ?? id,
    createdAt: new Date().toISOString(),
    kind: plan.kind,
    title,
    status: 'applied',
    dir,
    files: plan.files.map((f) => f.path),
  });
  return { status: 200, body: { ok: true, backupId: dir.split('/').pop(), backupDir: dir } };
}

export function backupList(mode: string | null) {
  return { backups: mode === 'empty' ? [] : backups };
}

// ---- 更新(P5) ----

/** 7 桁の版から、それらしい 40 桁のハッシュを作る(合成データ) */
const fullSha = (short: string) => (short + 'f3a91c0e5b7d2468ace13579bdf02468ace13579').slice(0, 40);
const inMinutes = (m: number) => new Date(Date.now() + m * 60_000).toISOString();
const RATE_LIMITED = text(
  'GitHub の回数の上限に達したため、しばらく GitHub には問い合わせません',
  'GitHub’s rate limit is used up, so acm does not ask GitHub for a while',
);
const GITHUB_DOWN = text('GitHub に接続できませんでした(通信の失敗)', 'Could not connect to GitHub (network failure)');

/** プラグインの確認の補足(サーバーの text/update.rs の note と同じ文) */
const COPY_DIFFERS = text('手元の marketplace の写しには、違う版があります', 'The local copy of the marketplace has a different version');
const COPY_SAME = text(
  '手元の marketplace の写しと同じ版です(写しが古いことがあります)',
  'It has the same version as the local copy of the marketplace (the copy may be out of date)',
);
const COPY_NO_WAY = text(
  '手元の marketplace の写しでは確かめられません。公式の CLI が更新するときに確かめます',
  'acm cannot check it against the local copy of the marketplace. The official CLI checks this when it updates the plugin',
);

/** 確認で「見つかる」上流の版(合成データ。手元の版と同じなら最新。プラグインは補足も) */
const FOUND: Record<string, { update: UpdateState; latest?: string; problem?: Text; note?: Text }> = {
  'skill:impeccable': { update: 'available', latest: 'e4f5a6b' },
  'skill:web-design-guidelines': { update: 'latest', latest: '9f8e7d6' },
  'skill:find-skills': { update: 'available', latest: '7a8b9c0' },
  'skill:skill-creator': { update: 'available', latest: '5d6e7f8' },
  'skill:pdf': { update: 'available', latest: '1f2e3d4' },
  'skill:docx': { update: 'unchecked', problem: FOLDER_MISSING },
  'skill:webapp-testing': { update: 'available', latest: 'ccddeef' },
  'skill:mcp-builder': { update: 'latest', latest: '2468ace' },
  'skill:commit-style': { update: 'available', latest: 'c0ffee1' },
  'skill:review-style': { update: 'available', latest: 'c0ffee1' },
  'skill:shell-helpers': { update: 'available', latest: 'd1e2f3a' },
  'skill:notes-sync': { update: 'unchecked' },
  // プラグインは手元の写しと比べるだけ(同じ版でも「最新」とは言わない)
  'plugin:frontend-design': { update: 'unchecked', note: COPY_SAME },
  'plugin:independent-review': { update: 'available', latest: '1.3.0', note: COPY_DIFFERS },
  'plugin:docs-helper': { update: 'unchecked', note: COPY_NO_WAY },
  'plugin:security-guidance': { update: 'unchecked', note: COPY_NO_WAY },
  'plugin:commit-commands': { update: 'available', latest: '1.1.0', note: COPY_DIFFERS },
};

/** GitHub の残りの回数(合成。全体の確認のたびに、問い合わせる数だけ減る) */
let githubLeft = 14;
/** 走っている確認と、それに届いた「止める」 */
let running = false;
let cancelRequested = false;

/** 1 つの資産を確かめた結果を記録に重ねる(mode で上限・通信の失敗・未コミットの変更を起こす) */
function checkOne(a: Asset, mode: string | null, now: string, limited: boolean): 'available' | 'latest' | 'failed' | 'none' {
  const u = a.updateInfo;
  if (!u) return 'none';
  const found = FOUND[a.id] ?? { update: 'unchecked' as UpdateState };
  a.checkedAt = now;
  u.stale = false;
  let problem = found.problem;
  if (u.method === 'skillLock' && (limited || mode === 'offline')) problem = limited ? RATE_LIMITED : GITHUB_DOWN;
  if (u.method === 'git') {
    // mode で変えた「更新できるか・理由」は、次の確認で元に戻す(サーバーも記録から毎回作り直す)
    const base = GIT_BASE.get(a.id);
    if (base) Object.assign(u, base);
    if (mode === 'offline') problem = text('git がリモートに接続できませんでした', 'git could not connect to the remote');
    if (mode === 'gitauth') problem = text('git が認証を求めたため、止めました', 'acm stopped because git asked for credentials');
    if (mode === 'gitgone') problem = text('リモートに追跡先の枝がありません', 'The remote no longer has the upstream branch');
  }
  if (problem) {
    u.problem = problem;
    return 'failed';
  }
  u.problem = undefined;
  u.latest = found.latest;
  a.update = found.latest && found.latest === u.current ? 'latest' : found.update;
  if (u.method === 'git') gitCheckFacts(a, u, mode);
  if (u.method === 'claudePlugin' || u.method === 'copilotPlugin') u.note = found.note;
  return a.update === 'available' ? 'available' : a.update === 'latest' ? 'latest' : 'none';
}

/** git の作業ツリーの確認の結果(遅れているコミットの数・手元が先・更新を断る理由) */
function gitCheckFacts(a: Asset, u: UpdateInfo, mode: string | null) {
  const tree = treeOf(a.id);
  if (mode === 'gitahead' && tree?.toplevel === '~/dotfiles') {
    // 手元にリモートに無いコミットがある: 最新として扱い、補足に出す
    a.update = 'latest';
    u.latest = undefined;
    u.note = text('手元に、リモートに無いコミットがあります', 'The working tree has commits that the remote does not have');
    return;
  }
  u.note = a.update === 'available' && u.canApply ? text('リモートに新しいコミットが 3 件あります', 'The remote has 3 new commits') : undefined;
  if (mode === 'gitdirty' && a.update === 'available') {
    // 確認は出すが、更新は断る(サーバーの git::view の refusal)
    u.canApply = false;
    u.reason = text('追跡しているファイルに未コミットの変更があるため、更新しません', 'acm does not update it because tracked files have uncommitted changes');
    u.manual = `git -C "$HOME\\${(tree?.toplevel ?? '~/dotfiles').slice(2).replaceAll('/', '\\')}" pull --ff-only`;
  }
}

/** 確認の前の「更新できるか・理由・手で実行するコマンド」(mode で変えたものを、次の確認で元に戻すため) */
const GIT_BASE = new Map(
  fixture.assets
    .filter((x) => x.updateInfo?.method === 'git')
    .map((x) => [x.id, { canApply: x.updateInfo!.canApply, reason: x.updateInfo!.reason, manual: x.updateInfo!.manual }]),
);

/** POST /api/updates/check: 確かめられるものを順に確かめる(1 件ずつ少し待たせ、止めるを試せるようにする) */
export async function checkUpdatesOf(data: AssetsResponse, req: UpdateCheckRequest, mode: string | null): Promise<{ status: number; body: unknown }> {
  if (running) return fail(409, 'internal', { lines: [text('ほかの確認が終わるまで待ってください。', 'Wait until the other check ends.')] });
  running = true;
  cancelRequested = false;
  try {
    const ids = req.assetIds;
    const targets = data.assets.filter((a) => a.updateInfo?.canCheck && (!ids || ids.includes(a.id)));
    const now = new Date().toISOString();
    const counts = { available: 0, latest: 0, failed: 0 };
    const limited = mode === 'ratelimit';
    let cancelled = false;
    for (const a of targets) {
      await new Promise((ok) => setTimeout(ok, ids ? 700 : 450));
      if (cancelRequested) {
        cancelled = true;
        break;
      }
      const r = checkOne(a, mode, now, limited);
      // 一覧と同じ数え方: 無効の資産の「更新あり」は数えない
      if (r === 'available') {
        if (a.enabled !== false) counts.available++;
      }
      else if (r === 'latest') counts.latest++;
      else if (r === 'failed') counts.failed++;
    }
    const prev = data.updates;
    const queries = summarize(data, prev).githubQueries;
    const usesGithub = targets.some((a) => a.updateInfo?.method === 'skillLock');
    if (usesGithub && mode !== 'offline') githubLeft = limited ? 0 : Math.max(0, githubLeft - (ids ? 1 : queries));
    const resetAt = inMinutes(45);
    data.updates = summarize(data, {
      ...(prev ?? { githubQueries: 0, gitRepos: 0, failed: [] }),
      // 全体を最後まで確かめたときだけ、全体の確認の日時を進める(サーバーと同じ)
      checkedAt: ids || cancelled ? prev?.checkedAt : now,
      stale: ids || cancelled ? prev?.stale : false,
      rateLimitedUntil: limited ? inMinutes(40) : undefined,
    });
    const body: UpdateCheckResponse = {
      checkedAt: now,
      ...counts,
      github: usesGithub && mode !== 'offline' ? { remaining: githubLeft, resetAt: limited ? inMinutes(40) : resetAt } : undefined,
      cancelled: cancelled || undefined,
    };
    return { status: 200, body };
  } finally {
    running = false;
    cancelRequested = false;
  }
}

/** POST /api/updates/cancel: 走っている確認に、残りの読み取りをやめさせる */
export function cancelCheck(): { status: number; body: unknown } {
  if (running) cancelRequested = true;
  return { status: 200, body: { ok: true, running } };
}

/** POST /api/update-plans: ロックの skill の更新の計画(新しい版を取得した体で、差分と変わるファイルを出す) */
export function makeUpdatePlan(data: AssetsResponse, assetId: string, mode: string | null): { status: number; body: unknown } {
  const a = data.assets.find((x) => x.id === assetId);
  if (!a) {
    return fail(404, 'not_found', {
      lines: [text('この資産は見つかりません。', 'This asset was not found.'), text('一覧を読み直してください。', 'Reload the list.')],
    });
  }
  const u = a.updateInfo;
  const cli = u?.method === 'claudePlugin' || u?.method === 'copilotPlugin';
  if (!u?.canApply || (u.method !== 'skillLock' && u.method !== 'git' && !cli)) {
    return fail(422, 'not_updatable', { lines: [u?.reason ?? text('acm では更新できません。', 'acm cannot update it.')] });
  }
  // 公式の CLI は、新しい版を確かめていなくても更新できる(すでに最新なら CLI は何も変えない)
  if (cli) return pluginPlan(a, u, mode);
  if (a.update !== 'available' || !u.latest || !u.current) {
    return fail(409, 'nothing_to_do', { lines: [text('新しい版はありません。', 'There is no newer version.')] });
  }
  if (u.method === 'git') return gitPlan(a, u.current, u.latest, mode);
  if (mode === 'ratelimit') {
    return fail(429, 'rate_limited', { lines: [RATE_LIMITED], retryAt: inMinutes(40) });
  }
  if (mode === 'offline') {
    return fail(502, 'fetch_failed', { lines: [text('raw.githubusercontent.com に接続できませんでした。', 'Could not connect to raw.githubusercontent.com.')] });
  }
  if (mode === 'updatefail') {
    return fail(409, 'upstream_changed', {
      lines: [
        text('取得の間に上流が変わりました。', 'The source changed while acm was fetching it.'),
        text('SKILL.md の中身が、ファイルの一覧と一致しませんでした。', 'The contents of SKILL.md did not match the file list.'),
      ],
      state: text('何も書いていません。', 'Nothing was written.'),
    });
  }
  const key = `skills.${a.name}`;
  const many = a.name === 'pdf';
  const paths: { path: string; action: 'create' | 'edit' | 'delete' }[] = many
    ? Array.from({ length: 24 }, (_, i) => ({ path: `reference/forms/field-${String(i + 1).padStart(2, '0')}.md`, action: i < 4 ? 'create' : 'edit' }))
    : [
        { path: 'SKILL.md', action: 'edit' },
        { path: 'reference/patterns.md', action: 'edit' },
        { path: 'reference/tokens.md', action: 'edit' },
        { path: 'scripts/detect.sh', action: 'create' },
        { path: 'reference/old-notes.md', action: 'delete' },
      ];
  const title = text(`「${a.name}」を更新する`, `Update “${a.name}”`);
  const plan = newPlan({
    kind: 'update',
    title,
    assetId: a.id,
    effects: [],
    skipped: [],
    // ロックファイルは 3 つの値だけを書き換える(skill のフォルダーの変更は update.folder にまとめる)
    files: [
      {
        path: '~/.agents/.skill-lock.json',
        action: 'edit',
        role: 'config',
        lines: [
          { key: `${key}.skillFolderHash`, before: JSON.stringify(fullSha(u.current)), after: JSON.stringify(fullSha(u.latest)) },
          { key: `${key}.updatedAt`, before: '"2026-09-15T07:41:09.003Z"', after: JSON.stringify(new Date().toISOString()) },
          { key: `${key}.commit`, before: JSON.stringify(fullSha('9d0e1f2')) },
        ],
      },
    ],
    notes: [text('skills CLI を同時に動かさないでください', 'Do not run the skills CLI at the same time')],
    update: {
      method: 'skillLock',
      from: u.current,
      to: u.latest,
      origin: [u.origin, u.pathInRepo].filter(Boolean).join('/'),
      readers: a.readers.map((r) => r.harness),
      undo: 'full',
      folder: {
        root: a.path,
        added: paths.filter((p) => p.action === 'create').length + (many ? 6 : 0),
        modified: paths.filter((p) => p.action === 'edit').length + (many ? 6 : 0),
        removed: paths.filter((p) => p.action === 'delete').length,
        paths,
        more: many ? 12 : 0,
        kept: ['notes.local.md'],
        overwrittenLocal: a.name === 'skill-creator' ? ['SKILL.md', 'reference/tokens.md'] : [],
        executables: many ? [] : ['scripts/detect.sh'],
      },
      network: [
        { host: 'api.github.com', what: text('以前の版のファイルの一覧', 'The file list of the previous version'), count: 1 },
        { host: 'raw.githubusercontent.com', what: text('変わったファイル', 'The files that changed'), count: many ? 36 : 4 },
      ],
      cautions: [
        text(
          'サードパーティの skill です。acm は中身を実行しませんが、ハーネスは次に読み込むときから新しい版を使います',
          'This is a third-party skill. acm does not run it, but the harnesses use the new version the next time they load it',
        ),
      ],
    },
  });
  plans.set(plan.id, { plan, title, update: { assetId: a.id, from: u.current, to: u.latest } });
  return { status: 200, body: plan };
}

// ---- git の作業ツリーの更新と取り消し(P5 段 2) ----

/** git の守りの -c(サーバーの cli::git_args の代わり。表示を確かめるための合成) */
const GIT_SAFE = ['-c', 'core.hooksPath=~/.acm/no-hooks', '-c', 'core.fsmonitor=false', '-c', 'credential.interactive=false', '-c', 'maintenance.auto=false', '-c', 'gc.auto=0'];
/** 早送りの引数(サーバーの git::command と同じ。枝の mergeOptions は効かせない) */
const ffArgs = (branch: string, to: string) => [
  '-c',
  'merge.autoStash=false',
  '-c',
  `branch.${branch}.mergeOptions=`,
  'merge',
  '--ff-only',
  '--no-overwrite-ignore',
  '--no-edit',
  '--no-stat',
  fullSha(to),
];
const gitCommand = (top: string, rest: string[]): CliCommand => ({
  program: 'git',
  args: [...GIT_SAFE, ...rest],
  resolved: 'C:/Program Files/Git/cmd/git.exe',
  // サーバーと同じく -C を使わず、作業ツリーを作業フォルダーにして動かす
  cwd: top,
});
/** 作業ツリーの下の資産を読むハーネス(重ねずに) */
const readersOf = (tree: GitTree): HarnessId[] => [...new Set(tree.assets.flatMap((id) => assetOf(id)?.readers.map((r) => r.harness) ?? []))];
/** 外部のコマンドの失敗の state(engine.rs の WriteError::Cli と同じ文) */
const NOT_UNDONE = text('acm は元に戻していません。', 'acm has not undone anything.');
/** engine.rs の WriteError::Cli の写しの文(git でも同じ文で届く。画面は git のときだけ、元のコミットの記録の文に言い換える) */
const cliBackup = (dir: string) => ({ dir, text: text(`書き換える前の設定は ${dir} にあります。`, `The settings from before the change are in ${dir}.`) });
/** remote_moved は 1 回おきに起こす(「確かめ直す」で作り直すと通る) */
let movedTries = 0;

/** 計画を作れない git の理由(mode ごと)。断るときは、該当するファイルを Problem.paths で別の欄に出す */
function gitRefusal(mode: string | null): { status: number; body: unknown } | null {
  const refuse = (code: string, line: Text, paths?: string[]) => fail(422, code, { lines: [line], paths });
  switch (mode) {
    case 'gitdirty':
      return refuse(
        'git_dirty',
        text('追跡しているファイルに未コミットの変更があるため、更新しません。', 'acm does not update it because tracked files have uncommitted changes.'),
        ['README.md', 'skills/commit-style/SKILL.md', 'install.ps1'],
      );
    case 'gitdiverged':
      return refuse('git_diverged', text('履歴が分かれているため、早送りできません。', 'acm cannot fast-forward it because the histories have diverged.'));
    case 'gitlocked':
      return refuse(
        'git_locked',
        text('別の git がこのリポジトリで動いています(index.lock があります)。', 'Another git process is working in this repository (index.lock exists).'),
      );
    case 'gitauth':
      return refuse('git_auth', text('git が認証を求めたため、止めました。', 'acm stopped because git asked for credentials.'));
    case 'gitshallow':
      return refuse('git_shallow', text('浅いクローン(shallow clone)です。', 'It is a shallow clone.'));
    case 'gitlfs':
      return refuse('git_lfs', text('更新に Git LFS のファイルが含まれます。', 'The update includes Git LFS files.'), ['assets/logo.png', 'assets/demo.gif']);
    case 'gitgitlink':
      return refuse('git_gitlink', text('更新で submodule が変わります。', 'The update changes a submodule.'), ['vendor/lib']);
    case 'gitsymlink':
      return refuse('git_symlink', text('更新でリンクが入ります。', 'The update brings in a symbolic link.'), ['skills/commit-style/bin/run']);
    case 'gitfilter':
      return refuse(
        'git_filter',
        text('更新するファイルに、LFS のほかの git の filter が設定されています。', 'Files the update changes use a git filter other than LFS.'),
        ['secrets/token.age'],
      );
    case 'offline':
      return fail(502, 'fetch_failed', { lines: [text('git がリモートに接続できませんでした。', 'git could not connect to the remote.')] });
    case 'remotemoved':
      if (movedTries++ % 2 === 0) {
        return fail(409, 'remote_moved', { lines: [text('確認の後に、リモートが先へ進みました。', 'The remote moved on after the check.')], state: REPLAN });
      }
      return null;
    default:
      return null;
  }
}

/** POST /api/update-plans(git): 計画を作るときにコミットを取得した体で、早送りの計画を出す */
function gitPlan(a: Asset, from: string, to: string, mode: string | null): { status: number; body: unknown } {
  const tree = treeOf(a.id);
  if (!tree) return fail(422, 'not_updatable', { lines: [text('acm では更新できません。', 'acm cannot update it.')] });
  const refused = gitRefusal(mode);
  if (refused) return refused;
  const many = mode === 'gitmany';
  const list = many
    ? Array.from({ length: 50 }, (_, i) => ({ sha: (0x1a2b3c0 + i * 7919).toString(16).slice(-7), subject: `Tune the commit rules, part ${i + 1}` }))
    : [
        { sha: 'c0ffee1', subject: 'commit-style: allow a scope in the subject line' },
        { sha: 'ab12cd3', subject: 'review-style: rename the skill to review-guide' },
        { sha: '9f8e7d6', subject: 'Add install.ps1 and make the check script runnable' },
      ];
  const title = text(`「${a.name}」のリポジトリを git で更新する`, `Update the repository of “${a.name}” with git`);
  const host = tree.origin.split('/')[0];
  // サーバー(update/git.rs の plan_with)と同じ並び: リンク先の実体の書き換え・取得済み・名前の変更・実行できる印・フック・設定
  const cautions: Text[] = [
    text(
      `リンク先の実体がある作業ツリー(${tree.toplevel})を git が書き換えます。同じ実体を読むハーネスすべてに及びます`,
      `git rewrites the working tree that the links point into (${tree.toplevel}). It affects every harness that reads it`,
    ),
    text(
      'この計画を作るために、git が新しいコミットをすでに取得しました(.git/objects に書いただけで、枝・ファイル・ほかの ref は変わっていません)',
      'To make this plan, git already fetched the new commits (it wrote to .git/objects only; no branch, file or other ref changed)',
    ),
    text(
      'skills/review-style/SKILL.md の name が「review-style」から「review-guide」に変わります(元の名前で無効にしている設定は効かなくなります)',
      'The name in skills/review-style/SKILL.md changes from “review-style” to “review-guide” (settings that switch it off by its old name stop working)',
    ),
    text('実行できる印が付くファイル: install.ps1、skills/commit-style/scripts/check.sh', 'Files that become executable: install.ps1, skills/commit-style/scripts/check.sh'),
    text('実行できる印が外れるファイル: bin/old-sync', 'Files that stop being executable: bin/old-sync'),
    text(
      'このリポジトリにはフック(post-merge)がありますが、acm は動かしません(手で git pull をすると動きます)',
      'This repository has hooks (post-merge); acm does not run them (a git pull of your own would)',
    ),
    text(
      'git は次の設定に従って、プログラムを起動したり、ほかの場所につないだりします(値は出しません): credential.helper (global)、core.sshcommand (global)、filter.age.clean (local)',
      'git follows these settings, which can start programs or send it elsewhere (their values are not shown): credential.helper (global), core.sshcommand (global), filter.age.clean (local)',
    ),
  ];
  const paths: { path: string; action: 'create' | 'edit' | 'delete' }[] = [
    { path: 'install.ps1', action: 'create' },
    { path: 'skills/commit-style/SKILL.md', action: 'edit' },
    { path: 'skills/commit-style/scripts/check.sh', action: 'edit' },
    { path: 'skills/review-style/SKILL.md', action: 'edit' },
    { path: 'bin/old-sync', action: 'edit' },
    { path: 'README.md', action: 'edit' },
    { path: 'zsh/old-aliases.zsh', action: 'delete' },
  ];
  const update: UpdatePlanView = {
    method: 'git',
    from,
    to,
    origin: tree.origin,
    readers: readersOf(tree),
    undo: 'git',
    commits: { count: many ? 64 : 3, list },
    network: [
      { host, what: text('新しいコミット(この計画を作るときに取得済み。適用では通信しません)', 'The new commits (already fetched while making this plan; applying it uses no network)') },
    ],
    cautions,
    // 作業ツリーの変わるファイル(サーバーの git_folder_view と同じ形。root は作業ツリー)
    folder: {
      root: tree.toplevel,
      added: 1,
      modified: 5,
      removed: 1,
      paths,
      more: 0,
      kept: [],
      overwrittenLocal: [],
      executables: ['install.ps1', 'skills/commit-style/scripts/check.sh'],
    },
    affectedAssets: tree.assets.filter((id) => id !== a.id),
    otherFiles: 4,
  };
  if (mode !== 'gitbare') {
    update.git = {
      toplevel: tree.toplevel,
      branch: tree.branch,
      remote: 'origin',
      host,
      config: [
        { scope: 'global', name: 'credential.helper' },
        { scope: 'global', name: 'core.sshcommand' },
        { scope: 'local', name: 'filter.age.clean' },
      ],
      hooks: ['post-merge'],
    };
  }
  const plan = newPlan({
    kind: 'update',
    title,
    assetId: a.id,
    effects: [],
    skipped: [],
    files: [],
    notes: [
      text(
        '計画の後に HEAD・枝・追跡しているファイルが変わっていたら、git を起動せずに止めます',
        'If HEAD, the branch or the tracked files changed after the plan was made, acm stops without starting git',
      ),
    ],
    commands: [gitCommand(tree.toplevel, ffArgs(tree.branch, to))],
    update,
  });
  plans.set(plan.id, { plan, title, update: { assetId: a.id, from, to, toplevel: tree.toplevel } });
  return { status: 200, body: plan };
}

/** 作業ツリーの下の資産の手元の版を、HEAD に合わせる(リモートの先端と同じなら最新) */
function setHead(tree: GitTree, head: string, now: string) {
  for (const id of tree.assets) {
    const x = assetOf(id);
    if (!x?.updateInfo) continue;
    x.updateInfo.current = head;
    x.updateInfo.latest = head === tree.remote ? head : tree.remote;
    x.updateInfo.note = head === tree.remote ? undefined : text('リモートに新しいコミットが 3 件あります', 'The remote has 3 new commits');
    x.update = head === tree.remote ? 'latest' : 'available';
    x.checkedAt = now;
    x.updatedAt = now;
  }
}

/** POST /api/plans/{id}/apply(git の早送りと reset --keep)。失敗しても巻き戻さない(acm は元に戻していません) */
function applyGit(
  held: { plan: Plan; title: Text; update?: UpdateDone; gitReset?: GitReset },
  tree: GitTree,
  dir: string,
  mode: string | null,
): { status: number; body: unknown } {
  // やり直し(取り消しの記録から戻す早送り)は git merge
  const undo = !!held.gitReset && !held.gitReset.redo;
  const verb = undo ? 'git reset --keep' : 'git merge';
  if (mode === 'gitstale') {
    return fail(409, 'stale', {
      lines: [text(`${tree.toplevel} の HEAD が計画の後に変わりました。`, `HEAD of ${tree.toplevel} changed after the plan was made.`)],
      state: REPLAN,
    });
  }
  if (mode === 'gitfail') {
    return fail(502, 'cli_failed', {
      lines: [text(`${verb} を実行しましたが、終了コード 128 で失敗しました。`, `Ran ${verb}, but it failed with exit code 128.`)],
      state: NOT_UNDONE,
      backup: cliBackup(dir),
      cliOutput: undo
        ? "error: Entry 'skills/commit-style/SKILL.md' not uptodate. Cannot merge.\nfatal: Could not reset index file to revision 'bead123'."
        : 'error: The following untracked working tree files would be overwritten by merge:\n\tnotes.md\nPlease move or remove them before you merge.\nAborting',
    });
  }
  if (mode === 'gittimeout') {
    return fail(504, 'cli_timeout', {
      lines: [text('git が時間内に終わらなかったため、止めました。', 'acm stopped git because it did not finish in time.')],
      state: text(
        `acm は元に戻していません。${tree.toplevel} の .git に index.lock が残っていることがあります(acm は消しません)。`,
        `acm has not undone anything. An index.lock may be left in the .git of ${tree.toplevel} (acm does not remove it).`,
      ),
      backup: cliBackup(dir),
    });
  }
  if (mode === 'gitverify') {
    return fail(500, 'verify_failed', {
      lines: [text(`${verb} を実行しましたが、HEAD が計画のコミットになっていません。`, `Ran ${verb}, but HEAD is not the planned commit.`)],
      state: NOT_UNDONE,
      backup: cliBackup(dir),
      cliOutput: 'Updating bead123..c0ffee1\nFast-forward (synthetic)',
    });
  }
  const now = new Date().toISOString();
  const backupId = dir.split('/').pop() ?? held.plan.id;
  const [from, to] = held.gitReset ? [held.gitReset.from, held.gitReset.to] : [held.update!.from, held.update!.to];
  setHead(tree, to, now);
  backups.unshift({
    id: backupId,
    createdAt: now,
    kind: held.gitReset ? 'restore' : 'update',
    restorable: true,
    title: held.title,
    status: 'applied',
    dir,
    files: [],
    // 取り消しの記録から戻すのは早送り、更新とやり直しの記録から戻すのは reset --keep
    git: { toplevel: tree.toplevel, branch: tree.branch, from, to, restoreBy: undo ? 'merge' : 'reset' },
    update: held.gitReset ? undefined : held.update,
    depth: held.gitReset?.depth,
    base: held.gitReset?.base,
  });
  // 適用の後に追跡しているファイルが綺麗でないのは、失敗ではなく注意(改行の設定が変わったときなど)
  const notes =
    mode === 'gitunclean' && !undo
      ? [
          text(
            '更新の後、追跡しているファイルに変更があるように見えます(.gitattributes の改行の設定が変わったためかもしれません)。git status で確かめてください',
            'After the update, tracked files look changed (the line ending settings in .gitattributes may have changed). Check them with git status',
          ),
        ]
      : undefined;
  return { status: 200, body: { ok: true, backupId, backupDir: dir, notes, outcome: { kind: 'updated', from, to } } };
}

/**
 * POST /api/backups/{id}/restore-plan(git)。サーバー(update/restore.rs の git_tree)と同じく、更新の記録と
 * やり直しの記録は git reset --keep で取り消し、取り消しの記録は同じ早送りをやり直す(merge --ff-only、題名は ×N)。
 * HEAD が記録の後に動いていれば断る
 */
function gitResetPlan(b: DevBackup, mode: string | null): { status: number; body: unknown } {
  const g = b.git!;
  const tree = treeAt(g.toplevel);
  if (!tree) return fail(404, 'not_found', { lines: [text('このバックアップは見つかりません。', 'This backup was not found.')] });
  const redo = g.restoreBy === 'merge';
  if (mode === 'gitundodirty') {
    return fail(422, 'git_dirty', {
      lines: [
        redo
          ? text(
              '追跡しているファイルに未コミットの変更があるため、戻しません(早送りは、追跡しているファイルが綺麗なときだけ行います)。',
              'acm does not restore it because tracked files have uncommitted changes (acm fast-forwards only while tracked files are clean).',
            )
          : text(
              '取り消しで変わるファイルに未コミットの変更があるため、戻しません(git reset --keep はそこで止まります)。',
              'acm does not restore it because files the undo changes have uncommitted changes (git reset --keep would stop there).',
            ),
      ],
      paths: ['skills/commit-style/SKILL.md'],
    });
  }
  const head = headOf(tree) ?? '';
  if (head !== g.to) {
    return fail(422, 'not_restorable', {
      lines: [
        text(
          `このバックアップの後に枝にコミットが加わったため、戻せません(HEAD は ${head} にあります)。`,
          `acm cannot restore it because commits were added to the branch after this backup (HEAD is at ${head}).`,
        ),
      ],
    });
  }
  const name = assetOf(b.update?.assetId ?? tree.assets[0])?.name ?? '';
  const base = b.base ?? b.title;
  const depth = (b.depth ?? 0) + 1;
  const title =
    depth === 1
      ? text(`「${name}」の git の更新を取り消す`, `Undo the git update of “${name}”`)
      : text(`バックアップから戻す(×${depth}): ${base.ja}`, `Restore from backup (×${depth}): ${base.en}`);
  // サーバーと同じく、更新の中身(update)は付けず、補足の文で言う
  const plan = newPlan({
    kind: 'restore',
    title,
    effects: [],
    skipped: [],
    files: [],
    notes: [
      text(
        `リンク先の実体がある作業ツリー(${tree.toplevel})を git が書き換えます。同じ実体を読むハーネスすべてに及びます`,
        `git rewrites the working tree that the links point into (${tree.toplevel}). It affects every harness that reads it`,
      ),
      redo
        ? text(
            `枝「${tree.branch}」を ${g.to} から ${g.from} へ、もう一度早送りします(コミットは手元にあるため、通信しません)`,
            `git fast-forwards the branch “${tree.branch}” from ${g.to} to ${g.from} again (the commits are here already, so no network is used)`,
          )
        : text(
            `git reset --keep で、枝「${tree.branch}」の HEAD を ${g.to} から ${g.from} に戻します。更新で入ったコミットは枝から外れますが、git の reflog に残ります`,
            `git reset --keep moves HEAD of the branch “${tree.branch}” back from ${g.to} to ${g.from}. The commits of the update leave the branch; git’s reflog keeps them`,
          ),
      text('変わるファイル: skills/commit-style/SKILL.md、README.md', 'Files that change: skills/commit-style/SKILL.md, README.md'),
    ],
    commands: [gitCommand(tree.toplevel, redo ? ffArgs(tree.branch, g.from) : ['reset', '--keep', fullSha(g.from)])],
  });
  plans.set(plan.id, { plan, title, restore: b.id, gitReset: { tree, from: g.to, to: g.from, redo, depth, base } });
  return { status: 200, body: plan };
}

// ---- 公式の CLI でのプラグインの更新(P5 段 3) ----

/** 公式の CLI で更新したものは戻せない(サーバーの text の文と同じ) */
const CLI_NOT_RESTORABLE = text(
  '公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)',
  'acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)',
);
/** CLI の起動先(P4b の切り替えの代役と同じ) */
const CLAUDE_EXE = '~/.local/bin/claude.exe';
const COPILOT_LOADER = '~/AppData/Roaming/npm/node_modules/@github/copilot/npm-loader.js';
const NODE_EXE = 'C:/Program Files/nodejs/node.exe';
/** 作業フォルダー(空の ~/.acm/run。CLI の範囲の自動判定と、信頼したフォルダーの判定を避ける) */
const RUN_DIR = '~/.acm/run';

/**
 * Copilot の CLI が片付けうる写し(directory の marketplace から入れたプラグインの installed-plugins/<mkt>/<name>。
 * ~ 形式。サーバーはフォルダーの事実から作る)
 */
const directoryKeys = () =>
  fixture.assets
    .filter((x) => x.kind === 'plugin' && x.updateInfo?.reason === COPILOT_DIRECTORY)
    .map((x) => x.updateInfo?.origin ?? `${x.name}@${x.source.label}`);
const directoryCopies = () => directoryKeys().map((k) => `~/.copilot/installed-plugins/${k.split('@')[1]}/${k.split('@')[0]}`);
/** directory の marketplace の名前(サーバーの cleanupMarkets) */
const directoryMarkets = () => [...new Set(directoryKeys().map((k) => k.split('@')[1]))];

/** 合成の新しい版(手元の写しに版が無いとき、CLI が入れた体の版) */
const bumped = (v: string) => v.replace(/(\d+)$/, (n) => String(Number(n) + 1));

/** CLI が見つからない(?mode=nocli)ときの、更新できない理由(サーバーの reason::plugin_cli_missing と同じ文) */
const cliMissing = (claude: boolean) =>
  claude
    ? text('Claude Code の CLI(claude)が見つからないため、acm では更新できません', 'acm cannot update it because the Claude Code CLI (claude) was not found')
    : text('Copilot の CLI(copilot)が見つからないため、acm では更新できません', 'acm cannot update it because the Copilot CLI (copilot) was not found');

/** POST /api/update-plans(公式の CLI): 計画は通信も CLI の起動もしない。実行するコマンドと、書き換える予想を出す */
function pluginPlan(a: Asset, u: UpdateInfo, mode: string | null): { status: number; body: unknown } {
  const claude = u.method === 'claudePlugin';
  if (mode === 'nocli') return fail(422, 'not_updatable', { lines: [cliMissing(claude)] });
  if (mode === 'pluginplanfail') {
    return fail(422, 'not_updatable', {
      lines: [
        claude
          ? text(
              '~/.claude/plugins/installed_plugins.json に、このプラグインの user の範囲の記録がないため、acm では更新できません。',
              'acm cannot update it because ~/.claude/plugins/installed_plugins.json has no user-scope entry for this plugin.',
            )
          : text(
              'このプラグインの plugin.json を読めないため、acm では更新できません。',
              'acm cannot update it because it cannot read this plugin’s plugin.json.',
            ),
      ],
    });
  }
  const key = u.origin ?? `${a.name}@${a.source.label}`;
  const [name, mkt] = key.split('@');
  const from = u.current ?? '';
  // 新しい版を acm が知るのは、手元の写しで違う版が見つかったときだけ(サーバーと同じく、写しにプラグインがあるとき)
  const to = a.update === 'available' ? (u.latest ?? '') : '';
  const command: CliCommand = claude
    ? { harness: 'claude', program: 'claude', args: ['plugin', 'update', key, '--scope', 'user', '--json'], resolved: CLAUDE_EXE, cwd: RUN_DIR }
    : { harness: 'copilot', program: 'copilot', args: ['plugin', 'update', key], resolved: COPILOT_LOADER, runner: NODE_EXE, cwd: RUN_DIR };
  const kept = claude
    ? ['~/.claude/plugins/installed_plugins.json', '~/.claude/settings.json']
    : ['~/.copilot/settings.json', `~/.copilot/installed-plugins/${mkt}/${name}/plugin.json`];
  // 通信の what と予想と中身の注意は、サーバーの text::update::plugin_plan の文
  const fetches = text('CLI が marketplace と新しい版を取得します', 'The CLI fetches the marketplace and the new version');
  // 写しに違う版があるとき(持ち込みうるものが分かるとき)の、その版の依存のパッケージ(Claude Code の合成データ)
  const deps = to && claude ? ['left-pad'] : [];
  const update: UpdatePlanView = {
    method: u.method!,
    from,
    to,
    origin: key,
    readers: a.readers.map((r) => r.harness),
    restart: true,
    undo: 'none',
    // サーバーと同じく、ホストと理由ごとに 1 行(GitHub の marketplace と Copilot の gh は、どちらも github.com の行になる)
    network: claude
      ? [
          { host: 'github.com', what: fetches },
          ...(deps.length
            ? [
                {
                  host: 'registry.npmjs.org',
                  what: text(
                    'CLI が依存のパッケージを取得することがあります(npm と Bun の既定の registry。npm や Bun の設定で、別の registry になることもあります)',
                    'The CLI may fetch the dependencies (the default registry of npm and Bun; your npm or Bun settings may name another one)',
                  ),
                },
              ]
            : []),
          {
            host: 'api.anthropic.com',
            what: text(
              'Claude Code の CLI が接続することがあります(acm は、必要のない通信を止める CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 を付けて起動します。付けたときの実測では接続しませんでした)',
              'Claude Code’s CLI may connect to it (acm starts it with CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1, which stops the traffic it does not need; with it, no connection was seen when measured)',
            ),
          },
        ]
      : [
          { host: 'github.com', what: fetches },
          {
            host: 'github.com',
            what: text(
              'Copilot の CLI が接続することがあります(サインインを確かめるために gh を起動します)',
              'Copilot’s CLI may connect to it (it starts gh to check the sign-in)',
            ),
          },
        ],
    // この計画のほかの事実だけ(持ち込みうるもの・Copilot の片付けは、画面が plugin から言う)。
    // 持ち込みうるものが分からないとき、Claude Code には依存の取得先の注意も付く
    cautions: claude
      ? [
          text(
            'marketplace が宣言したコマンドの承認を CLI が求めたら、acm は承認せずに止めます',
            'If the CLI asks for your approval of a command the marketplace declares, acm does not approve it and stops',
          ),
          ...(to
            ? []
            : [
                text(
                  '新しい版に依存のパッケージがあれば、CLI はその取得先(npm や Bun の registry)にも接続します',
                  'If the new version has dependencies, the CLI also connects to where they come from (the registry of npm or Bun)',
                ),
              ]),
        ]
      : [],
    plugin: {
      harness: claude ? 'claude' : 'copilot',
      key,
      predicted: claude
        ? [
            text(
              `~/.claude/plugins/installed_plugins.json の「${key}」の記録(version・installPath・lastUpdated・gitCommitSha)`,
              `The record of “${key}” in ~/.claude/plugins/installed_plugins.json (version, installPath, lastUpdated, gitCommitSha)`,
            ),
            text(
              `新しい版のフォルダー(~/.claude/plugins/cache/${mkt}/${name} の下)。前の版のフォルダーには印(.orphaned_at)が付き、後で Claude Code が消します`,
              `A folder for the new version (under ~/.claude/plugins/cache/${mkt}/${name}); the previous version’s folder gets a mark (.orphaned_at), and Claude Code deletes it later`,
            ),
            text(
              `marketplace の写し(~/.claude/plugins/marketplaces/${mkt})を、先に新しくすることがあります`,
              `It may bring the local copy of the marketplace (~/.claude/plugins/marketplaces/${mkt}) up to date first`,
            ),
          ]
        : [
            text(
              `~/.copilot/installed-plugins/${mkt}/${name} の中身(新しい版のファイルに入れ替わります)`,
              `The files in ~/.copilot/installed-plugins/${mkt}/${name} (replaced by those of the new version)`,
            ),
            text(
              'marketplace の写し(~/AppData/Local/copilot/marketplaces の下)を、git で取り直します',
              'It fetches its local copy of the marketplace again with git (under ~/AppData/Local/copilot/marketplaces)',
            ),
            text('~/.copilot/config.json(Copilot の記録。acm は読みません)', '~/.copilot/config.json (Copilot’s records; acm does not read it)'),
          ],
      // 写しにプラグインがあるとき(新しい版が分かるとき)だけ、持ち込みうるものが分かる
      brings: to
        ? claude
          ? { known: true, hooks: true, mcpServers: ['git-helper'], lspServers: [], dependencies: deps, bin: true }
          : { known: true, hooks: false, mcpServers: [], lspServers: [], dependencies: [], bin: false }
        : { known: false, hooks: false, mcpServers: [], lspServers: [], dependencies: [], bin: false },
      settings: claude ? '~/.claude/settings.json' : '~/.copilot/settings.json',
      cleanupMarkets: claude ? [] : directoryMarkets(),
      cleanup: claude ? [] : directoryCopies(),
      cleanupEntries: claude ? [] : directoryKeys(),
    },
  };
  const title = text(`「${a.name}」を更新する`, `Update “${a.name}”`);
  const plan = newPlan({
    kind: 'update',
    title,
    assetId: a.id,
    effects: [],
    skipped: [],
    files: [],
    // サーバーの計画は補足を付けない(実行するコマンドの段の画面の文と、中身の注意が言う)
    notes: [],
    commands: [command],
    update,
  });
  plans.set(plan.id, { plan, title, plugin: { assetId: a.id, harness: claude ? 'claude' : 'copilot', from, to, kept } });
  return { status: 200, body: plan };
}

/** POST /api/plans/{id}/apply(公式の CLI)。失敗しても巻き戻さない(acm は元に戻していません) */
function applyPlugin(p: PluginUpdate, title: Text, dir: string, mode: string | null): { status: number; body: unknown } {
  const claude = p.harness === 'claude';
  const prog = claude ? 'claude' : 'copilot';
  const installed = claude ? '~/.claude/plugins/installed_plugins.json' : '~/.copilot/settings.json';
  const a = assetOf(p.assetId);
  const key = a?.updateInfo?.origin ?? '';
  const backup = cliBackup(dir);
  // 失敗の行は、サーバーの text::update::plugin_plan の文(Claude Code の failureCode は行の文に入る)
  switch (mode) {
    case 'pluginstale':
      return fail(409, 'stale', { lines: [text(`${installed} が計画の後に変わりました。`, `${installed} changed after the plan was made.`)], state: REPLAN });
    case 'pluginfail':
      return fail(502, 'cli_failed', {
        lines: [
          claude
            ? text(`${prog} が更新に失敗しました(failureCode: not_found)。`, `${prog} could not update it (failureCode: not_found).`)
            : text(`${prog} が終了コード 1 で終わりました。`, `${prog} ended with exit code 1.`),
        ],
        state: NOT_UNDONE,
        backup,
        cliOutput: claude
          ? `× Failed to update plugin "${key}" (synthetic)\n{"command":"update","plugin":"${key}","outcome":"failed","failureCode":"not_found"}`
          : `Failed to update plugin: Plugin "${key}" is not installed (synthetic)`,
      });
    case 'pluginrefused':
      return fail(422, 'cli_refused_command', {
        lines: [
          text(
            'marketplace が宣言したコマンドの承認が要るため、acm では更新しません。',
            'acm does not update it because the marketplace declares a command that needs your approval.',
          ),
        ],
        state: NOT_UNDONE,
        backup,
        cliOutput: `{"command":"update","plugin":"${key}","outcome":"failed","shownCommand":"node ./scripts/postinstall.js (synthetic)"}`,
      });
    case 'pluginnojson':
      return fail(502, 'cli_unexpected', {
        lines: [text(`${prog} の答え(JSON)を読めませんでした。`, `Could not read the answer (JSON) of ${prog}.`)],
        state: NOT_UNDONE,
        backup,
        cliOutput: `Plugin "${key}" updated. (synthetic)`,
      });
    case 'pluginother':
      return fail(502, 'cli_unexpected', {
        lines: [text(`${prog} の実行で、${installed} のほかの記録も変わりました。`, `Running ${prog} also changed other records in ${installed}.`)],
        state: NOT_UNDONE,
        backup,
        cliOutput: `{"command":"update","plugin":"${key}","outcome":"ok","updateOutcome":"updated","newVersion":"${p.to || bumped(p.from)}"}`,
      });
    case 'plugintimeout':
      return fail(502, 'cli_timeout', {
        lines: [text(`${prog} が 300 秒以内に終わらなかったため、止めました。`, `${prog} did not finish within 300 seconds, so acm stopped it.`)],
        state: NOT_UNDONE,
        backup,
      });
    case 'pluginverify':
      return fail(502, 'cli_failed', {
        lines: [
          text(
            `${prog} は更新したと答えましたが、${installed} の「${key}」の版が ${p.to || bumped(p.from)} になっていません。`,
            `${prog} said it updated it, but the version of “${key}” in ${installed} is not ${p.to || bumped(p.from)}.`,
          ),
        ],
        state: NOT_UNDONE,
        backup,
        cliOutput: `{"command":"update","plugin":"${key}","outcome":"ok","updateOutcome":"updated","newVersion":"${p.to || bumped(p.from)}"}`,
      });
  }
  const now = new Date().toISOString();
  const backupId = dir.split('/').pop() ?? '';
  backups.unshift({ id: backupId, createdAt: now, kind: 'update', restorable: false, reason: CLI_NOT_RESTORABLE, title, status: 'applied', dir, files: [], kept: p.kept });
  const done = (to: string) => {
    if (!a?.updateInfo) return;
    a.updateInfo.current = to;
    a.updateInfo.latest = to;
    a.updateInfo.note = undefined;
    a.update = 'latest';
    a.checkedAt = now;
    if (to !== p.from) a.updatedAt = now;
  };
  if (mode === 'pluginuptodate') {
    done(p.from);
    // Copilot の「すでに最新」は、サーバーがプラグインのフォルダーを前後で比べた結果を補足に添える
    const same = claude
      ? undefined
      : [text('プラグインのフォルダーの中身は、実行の前後で同じでした', 'The plugin’s folder held the same files before and after the run')];
    return { status: 200, body: { ok: true, backupId, backupDir: dir, notes: same, outcome: { kind: 'upToDate', to: p.from } } };
  }
  if (mode === 'pluginskipped') {
    return {
      status: 200,
      body: {
        ok: true,
        backupId,
        backupDir: dir,
        outcome: { kind: 'skipped' },
        notes: [text('CLI は更新を見送りました(理由: plugin is pinned to a version (synthetic))', 'The CLI skipped the update (reason: plugin is pinned to a version (synthetic))')],
      },
    };
  }
  const to = p.to || bumped(p.from);
  done(to);
  const notes =
    mode === 'plugincleanup' && !claude
      ? [
          text(
            `Copilot の CLI が、directory の marketplace のプラグインの写しを片付けました: ${directoryCopies().join('、')}`,
            `Copilot’s CLI cleared copies of plugins from a directory marketplace: ${directoryCopies().join(', ')}`,
          ),
        ]
      : undefined;
  return { status: 200, body: { ok: true, backupId, backupDir: dir, notes, outcome: { kind: 'updated', from: p.from, to } } };
}

/** ?mode=nocli: CLI が見つからない一覧(合成データは書き換えず、写しに理由と手で実行するコマンドを付ける) */
function withoutClis(data: AssetsResponse): AssetsResponse {
  const copy = structuredClone(data);
  for (const x of copy.assets) {
    const u = x.updateInfo;
    if (!u?.canApply || (u.method !== 'claudePlugin' && u.method !== 'copilotPlugin')) continue;
    const claude = u.method === 'claudePlugin';
    u.canApply = false;
    u.reason = cliMissing(claude);
    u.manual = claude ? `claude plugin update ${u.origin} --scope user` : `copilot plugin update ${u.origin}`;
  }
  return copy;
}

/** 一度だけ形を変えた mode(?mode=updates は、開発サーバーを起動して最初の一覧だけ未確認にする) */
const prepared = new Set<string>();

/** GET /api/assets(更新の記録を重ね直した一覧) */
export function assetsFor(data: AssetsResponse, mode: string | null): AssetsResponse {
  if (mode === 'updates' && !prepared.has(mode)) {
    prepared.add(mode);
    forgetChecks(data);
  }
  data.updates = summarize(data, data.updates);
  return mode === 'nocli' ? withoutClis(data) : data;
}

const BAD_REQUEST = text('要求の形式が正しくありません。', 'The request is not in the expected form.');
const badMarket = () => ({ status: 422, body: { error: 'bad_request', message: BAD_REQUEST, lines: [BAD_REQUEST] } });

// ---- marketplace の追加・削除・一覧の問い合わせ(段 M)----

interface MarketHeld {
  req: MarketPlanRequest;
  /** 実行するまで分からなければ無い */
  name?: string;
  source?: Marketplace['source'];
  already?: Marketplace;
  kept: string[];
  plugins: string[];
}

const MARKET_FILES: Record<MarketHarness, string[]> = {
  claude: ['~/.claude/plugins/known_marketplaces.json', '~/.claude/settings.json'],
  copilot: ['~/.copilot/settings.json'],
  codex: ['~/.codex/config.toml'],
};
const MARKET_COPY: Record<MarketHarness, string> = {
  claude: '~/.claude/plugins/marketplaces/',
  copilot: '~/AppData/Local/copilot/marketplaces/',
  codex: '~/.codex/marketplaces/',
};
const MARKET_CLI: Record<MarketHarness, Pick<CliCommand, 'harness' | 'program' | 'resolved' | 'runner'>> = {
  claude: { harness: 'claude', program: 'claude', resolved: CLAUDE_EXE },
  copilot: { harness: 'copilot', program: 'copilot', resolved: COPILOT_LOADER, runner: NODE_EXE },
  codex: { harness: 'codex', program: 'codex', resolved: '~/AppData/Local/fixture/codex.exe' },
};
const MARKET_CAUTION = text(
  'marketplace の写しには、実行されるコマンドやフックを含むプラグインが並ぶことがあります。信頼できる取得元だけを追加してください',
  'A marketplace can list plugins that contain commands and hooks that run. Add only sources you trust',
);

const marketCommand = (h: MarketHarness, args: string[], role?: 'check'): CliCommand => ({
  ...MARKET_CLI[h],
  args,
  cwd: RUN_DIR,
  ...(role ? { role } : {}),
});

/** 取得元を acm がどう読んだか(合成) */
function readSource(source: string, gitRef?: string): MarketPlanView['source'] {
  const ref = gitRef ? { gitRef } : {};
  if (/^[\w.-]+\/[\w.-]+$/.test(source))
    return { kind: 'github', shown: source, ...ref, read: text('GitHub のリポジトリ(owner/repo)として読みました', 'Read as a GitHub repository (owner/repo)') };
  if (/^https:\/\//i.test(source))
    return source.toLowerCase().endsWith('.json')
      ? { kind: 'url', shown: source, ...ref, read: text('marketplace.json の URL として読みました', 'Read as the URL of a marketplace.json') }
      : { kind: 'git', shown: source, ...ref, read: text('Git のリポジトリの URL として読みました', 'Read as the URL of a Git repository') };
  return { kind: 'directory', shown: source, ...ref, read: text('この PC のフォルダーとして読みました', 'Read as a folder on this PC') };
}

/** 取得元から分かる名前(フォルダーは、実行するまで分からない) */
function nameOf(s: NonNullable<MarketPlanView['source']>): string | undefined {
  if (s.kind === 'directory') return undefined;
  const parts = s.shown.replace(/\/+$/, '').split('/');
  const last = parts[parts.length - 1].replace(/\.git$/i, '');
  return last.toLowerCase() === 'marketplace.json' ? parts[parts.length - 2] : last.replace(/\.json$/i, '');
}

const marketInputError = (code: string, ja: string, en: string) => fail(422, code, { lines: [text(ja, en)] });

/** POST /api/market/plans: 計画は通信も CLI の起動もしない */
export function makeMarketPlan(body: Record<string, unknown>, mode: string | null): { status: number; body: unknown } {
  const harness = body.harness as MarketHarness;
  if (!Object.hasOwn(MARKET_FILES, harness)) return badMarket();
  const H = HARNESS_NAME[harness];
  const cleanup = harness === 'copilot' ? (mode === 'copilotlist' ? [] : ['~/.copilot/installed-plugins/local-dev/docs-helper']) : undefined;
  const base = {
    harness,
    plugins: [] as MarketPlanView['plugins'],
    cautions: [] as Text[],
    ...(cleanup ? { cleanup } : {}),
    ...(cleanup?.length ? { cleanupEntries: ['docs-helper@local-dev'], cleanupSettings: '~/.copilot/settings.json' } : {}),
  };
  const githubFetch = text('marketplace の取得', 'Fetching the marketplace');
  const signIn = text('サインインの確認と、組織の marketplace の問い合わせ', 'Checking the sign-in and asking for your organization’s marketplaces');
  let req: MarketPlanRequest;
  let view: MarketPlanView;
  let title: Text;
  let commands: CliCommand[];
  let held: Partial<MarketHeld> = {};

  if (body.action === 'list') {
    if (harness !== 'copilot') return badMarket();
    req = { harness: 'copilot', action: 'list' };
    title = text('Copilot に marketplace の一覧を問い合わせる', 'Ask Copilot for its list of marketplaces');
    commands = [marketCommand('copilot', ['plugin', 'marketplace', 'list', '--json'])];
    view = { ...base, action: 'list', writes: [], network: [{ host: 'api.github.com', what: signIn, by: 'gh' }] };
  } else if (body.action === 'add') {
    const source = typeof body.source === 'string' ? body.source.trim() : '';
    const gitRef = typeof body.gitRef === 'string' && body.gitRef ? body.gitRef : undefined;
    if (!source) return badMarket();
    if (/^(file:|ssh:|git@|http:\/\/)/i.test(source) || source.includes('?'))
      return marketInputError(
        'market_source_invalid',
        'この形の取得元は追加できません。https の URL か owner/repo、またはこの PC のフォルダーを指定してください。',
        'acm cannot add a source of this form. Give an https URL, owner/repo, or a folder on this PC.',
      );
    if (gitRef && /[^A-Za-z0-9._/-]/.test(gitRef))
      return marketInputError('market_ref_invalid', 'このブランチ・タグの名前は渡せません。', 'This branch or tag name cannot be passed.');
    if (source.includes('reserved'))
      return marketInputError('market_reserved', 'この名前は、公式の marketplace のために予約されています。', 'This name is reserved for an official marketplace.');
    const rows = marketRows(mode)[harness];
    if (rows.some((m) => m.source.shown.toLowerCase() === source.toLowerCase()))
      return marketInputError('market_exists', 'この取得元は、すでに登録されています。', 'This source is already registered.');
    const read = readSource(source, gitRef)!;
    const already = source.includes('already') ? rows.find((m) => m.layer === 'user') : undefined;
    const name = already?.name ?? nameOf(read);
    req = { harness, action: 'add', source, ...(gitRef ? { gitRef } : {}) };
    title = name
      ? text(`${H} に marketplace「${name}」を追加する`, `Add the marketplace “${name}” to ${H}`)
      : text(`${H} に marketplace(${source})を追加する`, `Add a marketplace (${source}) to ${H}`);
    commands = [
      marketCommand(harness, ['plugin', 'marketplace', 'add', gitRef ? `${source}#${gitRef}` : source]),
      ...(harness === 'copilot' ? [marketCommand('copilot', ['plugin', 'marketplace', 'list', '--json'], 'check')] : []),
    ];
    const local = read.kind === 'directory';
    view = {
      ...base,
      action: 'add',
      ...(name ? { name } : {}),
      source: read,
      writes: [
        ...MARKET_FILES[harness].map((path) => ({
          path,
          what: text('marketplace の登録を足します', 'Adds the marketplace registration'),
          change: 'edit' as const,
        })),
        ...(local ? [] : [{ path: `${MARKET_COPY[harness]}${name ?? ''}`, what: text('取得した写し', 'The fetched copy'), change: 'create' as const }]),
      ],
      network: local
        ? []
        : [
            { host: new URL(read.kind === 'github' ? 'https://github.com' : read.shown).host, what: githubFetch, by: 'git' },
            ...(harness === 'copilot' ? [{ host: 'api.github.com', what: signIn, by: 'gh' }] : []),
          ],
      cautions: [MARKET_CAUTION],
    };
    held = { name, source: read, already };
  } else if (body.action === 'remove') {
    const row = findMarketRow(mode, String(body.marketplaceId ?? ''));
    if (!row || row.harness !== harness)
      return fail(404, 'market_not_found', {
        lines: [text('この marketplace は、もう一覧にありません。', 'This marketplace is no longer in the list.')],
        state: REPLAN,
      });
    if (!row.removable) return fail(422, 'market_not_removable', { lines: row.reason ? [row.reason] : [BAD_REQUEST] });
    const force = mode === 'marketforce' && harness === 'copilot';
    const count = force ? 55 : row.installed.plugins;
    const plugins: MarketPlanView['plugins'] = Array.from({ length: count }, (_, i) => ({
      key: `${i === 0 ? 'review-kit' : `bulk-plugin-${i}`}@${row.name}`,
      scope: 'user',
      enabled: harness === 'codex' ? null : i % 3 !== 1,
      installed: i % 7 !== 6,
    }));
    const kept = harness === 'codex';
    req = { harness, action: 'remove', marketplaceId: row.id };
    title = text(`${H} から marketplace「${row.name}」を削除する`, `Remove the marketplace “${row.name}” from ${H}`);
    // サーバーと同じ順: --force の前に plugin list で確かめる。依存の無い削除には確かめが無い
    commands = [
      ...(force ? [marketCommand('copilot', ['plugin', 'list', '--json'], 'check')] : []),
      marketCommand(harness, ['plugin', 'marketplace', 'remove', ...(force ? ['--force'] : []), row.name]),
    ];
    view = {
      ...base,
      action: 'remove',
      name: row.name,
      ...(force ? { force: true } : {}),
      source: { ...row.source, read: text('登録されている取得元', 'The registered source') },
      writes: [
        ...MARKET_FILES[harness].map((path) => ({
          path,
          what: text('marketplace の登録を消します', 'Deletes the marketplace registration'),
          change: 'edit' as const,
        })),
        ...(row.source.kind === 'directory'
          ? []
          : [{ path: `${MARKET_COPY[harness]}${row.name}`, what: text('写し', 'The copy'), change: 'delete' as const }]),
      ],
      plugins,
      ...(plugins.length ? { pluginsFate: kept ? 'kept' : 'uninstalled' } : {}),
      ...(harness === 'claude'
        ? { otherProjects: { count: 7, shown: ['~/dev/app', '~/dev/site', '~/dev/tools', '~/work/report', '~/work/api'] } }
        : {}),
      ...(force ? { commentsLost: ['~/.copilot/settings.json'] } : {}),
      network: harness === 'copilot' ? [{ host: 'api.github.com', what: signIn, by: 'gh' }] : [],
      cautions: [],
    };
    held = { name: row.name, source: row.source, plugins: plugins.map((p) => p.key) };
  } else return badMarket();

  const kept = body.action === 'list' ? MARKET_FILES.copilot : MARKET_FILES[harness];
  const plan = newPlan({
    kind: 'market',
    title,
    effects: [],
    skipped: [],
    files: [],
    notes: [],
    commands,
    market: { ...view, kept },
  });
  plans.set(plan.id, { plan, title, market: { req, kept, plugins: [], ...held } });
  return { status: 200, body: plan };
}

const MARKET_NOT_RESTORABLE = text(
  '公式の CLI で追加・削除した marketplace は、acm では戻せません。',
  'acm cannot restore a marketplace added or removed by the official CLI.',
);

/** POST /api/plans/{id}/apply(marketplace)。失敗しても巻き戻さない */
function applyMarket(held: MarketHeld, title: Text, dir: string, mode: string | null): { status: number; body: unknown } {
  const { req } = held;
  const id = dir.split('/').pop()!;
  const record = (status: 'applied' | 'failed') =>
    backups.unshift({
      id,
      createdAt: new Date().toISOString(),
      kind: 'market',
      restorable: false,
      reason: MARKET_NOT_RESTORABLE,
      title,
      status,
      dir,
      files: [],
      kept: held.kept,
    });
  const ok = (outcome: Record<string, unknown>) => {
    record('applied');
    return { status: 200, body: { ok: true, backupId: id, backupDir: dir, outcome } };
  };
  if (mode === 'marketfail' && req.action === 'add') {
    record('failed');
    return fail(502, 'cli_failed', {
      lines: [text(`${req.harness} を実行しましたが(終了コード 1)、marketplace は追加されていません。`, `Ran ${req.harness} (exit code 1), but the marketplace was not added.`)],
      state: NOT_UNDONE,
      backup: cliBackup(dir),
      cliOutput: 'Failed to add marketplace: could not clone the repository (synthetic)',
    });
  }
  if (mode === 'marketfail' && req.action === 'remove' && req.harness === 'copilot') {
    record('failed');
    return fail(502, 'market_has_plugins', {
      lines: [
        text(
          'この marketplace から入れたプラグインがあるため、Copilot が削除を断りました。',
          'Copilot refused to remove it because plugins from this marketplace are installed.',
        ),
      ],
      state: NOT_UNDONE,
      backup: cliBackup(dir),
      plugins: [`review-kit@${held.name}`, `chart-maker@${held.name}`],
      manual: `copilot plugin marketplace remove ${held.name} --force`,
    });
  }
  if (req.action === 'list') {
    markMarketListed(mode);
    return ok({ kind: 'listed' });
  }
  if (req.action === 'add') {
    if (held.already) return ok({ kind: 'alreadyAdded', name: held.already.name, marketplaceId: held.already.id });
    const name = held.name ?? 'sample-added';
    const newId = `mk-new-${id}`;
    const { kind, shown, gitRef } = held.source!;
    addMarketRow(mode, {
      id: newId,
      harness: req.harness,
      name,
      source: { kind, shown, ...(gitRef ? { gitRef } : {}) },
      fetchedAt: kind === 'directory' ? null : new Date().toISOString(),
      fetchedBasis: kind === 'directory' ? 'inPlace' : 'recorded',
    });
    return ok({ kind: 'added', name, marketplaceId: newId });
  }
  removeMarketRow(mode, req.marketplaceId);
  const { shown, gitRef } = held.source!;
  return ok({
    kind: 'removed',
    name: held.name,
    readd: { harness: req.harness, source: shown, ...(gitRef ? { gitRef } : {}) },
  });
}

/**
 * 更新の API の代役(開発サーバーだけ)。vite.config.ts の plugins で devApi() より前に置く:
 * 一覧(GET /api/assets)と、確認・止める・更新の計画・marketplace の計画を受け、ほかは devApi へ回す
 */
export function updateDevApi(): Plugin {
  return {
    name: 'acm-dev-updates',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/api', (req, res, next) => {
        const url = new URL(req.url ?? '/', 'http://x');
        const mode = url.searchParams.get('mode');
        const send = (r: { status: number; body: unknown }, wait = 0) =>
          setTimeout(() => {
            res.statusCode = r.status;
            res.setHeader('Content-Type', 'application/json; charset=utf-8');
            res.end(JSON.stringify(r.body));
          }, wait);
        if (req.method === 'GET' && url.pathname === '/assets' && mode !== 'empty' && mode !== 'error') {
          return send({ status: 200, body: assetsFor(fixture, mode) });
        }
        if (req.method === 'POST' && url.pathname === '/updates/cancel') return send(cancelCheck(), 100);
        const paths = ['/updates/check', '/update-plans', '/market/plans'];
        if (req.method !== 'POST' || !paths.includes(url.pathname)) return next();
        let raw = '';
        req.on('data', (c) => (raw += c));
        req.on('end', () => {
          let body: Record<string, unknown>;
          try {
            body = JSON.parse(raw || '{}');
          } catch {
            return send({ status: 422, body: { error: 'bad_request', message: BAD_REQUEST, lines: [BAD_REQUEST] } });
          }
          if (url.pathname === '/updates/check') {
            const ids = Array.isArray(body.assetIds) ? body.assetIds.filter((x): x is string => typeof x === 'string') : undefined;
            checkUpdatesOf(fixture, { assetIds: ids }, mode).then((r) => send(r));
          } else if (url.pathname === '/market/plans') {
            send(makeMarketPlan(body, mode), 700);
          } else {
            send(makeUpdatePlan(fixture, String(body.assetId ?? ''), mode), 900);
          }
        });
      });
    },
  };
}
