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
// ?mode=gitdirty: git の作業ツリーに未コミットの変更がある(確認の理由に出る)/
// ?mode=updatefail: 更新の計画を作れない(取得の間に上流が変わった)
import type { Plugin } from 'vite';
import type { Text } from '../src/lib/text';
import {
  HARNESS_NAME,
  type Asset,
  type AssetsResponse,
  type Backup,
  type CliCommand,
  type HarnessId,
  type Plan,
  type PlanFile,
  type PlanRequest,
  type UpdateCheckRequest,
  type UpdateCheckResponse,
  type UpdateState,
} from '../src/lib/types';
import { FOLDER_MISSING, fixture, forgetChecks, summarize, text } from './fixtures';

/** 更新の記録(どの資産をどの版からどの版にしたか。戻すときに使う) */
interface UpdateDone {
  assetId: string;
  from: string;
  to: string;
}
type DevBackup = Backup & { title: Text; update?: UpdateDone };

const plans = new Map<string, { plan: Plan; title: Text; req?: PlanRequest; restore?: string; update?: UpdateDone; undoUpdate?: UpdateDone }>();
const backups: DevBackup[] = [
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
    files: ['~/.claude/plugins/installed_plugins.json', '~/.claude/settings.json'],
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

export function restorePlanOf(id: string): { status: number; body: unknown } {
  const b = backups.find((x) => x.id === id);
  if (!b) return fail(404, 'not_found', { lines: [text('このバックアップは見つかりません。', 'This backup was not found.')] });
  if (b.restorable === false) return fail(422, 'not_restorable', { lines: [b.reason ?? text('acm では戻せません。', 'acm cannot restore it.')] });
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

/** 確認で「見つかる」上流の版(合成データ。手元の版と同じなら最新) */
const FOUND: Record<string, { update: UpdateState; latest?: string; problem?: Text }> = {
  'skill:impeccable': { update: 'available', latest: 'e4f5a6b' },
  'skill:web-design-guidelines': { update: 'latest', latest: '9f8e7d6' },
  'skill:find-skills': { update: 'available', latest: '7a8b9c0' },
  'skill:skill-creator': { update: 'available', latest: '5d6e7f8' },
  'skill:pdf': { update: 'available', latest: '1f2e3d4' },
  'skill:docx': { update: 'unchecked', problem: FOLDER_MISSING },
  'skill:webapp-testing': { update: 'available', latest: 'ccddeef' },
  'skill:mcp-builder': { update: 'latest', latest: '2468ace' },
  'skill:commit-style': { update: 'available', latest: 'c0ffee1' },
  'plugin:frontend-design': { update: 'unchecked' },
  'plugin:independent-review': { update: 'available', latest: '1.3.0' },
  'plugin:docs-helper': { update: 'unchecked' },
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
  if (u.method === 'git' && mode === 'offline') problem = text('git が github.com に接続できませんでした', 'git could not connect to github.com');
  if (u.method === 'git' && mode === 'gitdirty') {
    u.reason = text(
      '追跡しているファイルに未コミットの変更があるため、更新しません(~/dotfiles/README.md ほか 2 件)',
      'acm does not update it because tracked files have uncommitted changes (~/dotfiles/README.md and 2 more)',
    );
  }
  if (problem) {
    u.problem = problem;
    return 'failed';
  }
  u.problem = undefined;
  u.latest = found.latest;
  a.update = found.latest && found.latest === u.current ? 'latest' : found.update;
  return a.update === 'available' ? 'available' : a.update === 'latest' ? 'latest' : 'none';
}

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
  if (!u?.canApply || u.method !== 'skillLock') {
    return fail(422, 'not_updatable', { lines: [u?.reason ?? text('acm では更新できません。', 'acm cannot update it.')] });
  }
  if (a.update !== 'available' || !u.latest || !u.current) {
    return fail(409, 'nothing_to_do', { lines: [text('新しい版はありません。', 'There is no newer version.')] });
  }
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

/** 一度だけ形を変えた mode(?mode=updates は、開発サーバーを起動して最初の一覧だけ未確認にする) */
const prepared = new Set<string>();

/** GET /api/assets(更新の記録を重ね直した一覧) */
export function assetsFor(data: AssetsResponse, mode: string | null): AssetsResponse {
  if (mode === 'updates' && !prepared.has(mode)) {
    prepared.add(mode);
    forgetChecks(data);
  }
  data.updates = summarize(data, data.updates);
  return data;
}

const BAD_REQUEST = text('要求の形式が正しくありません。', 'The request is not in the expected form.');

/**
 * 更新の API の代役(開発サーバーだけ)。vite.config.ts の plugins で devApi() より前に置く:
 * 一覧(GET /api/assets)と、確認・止める・更新の計画を受け、ほかは devApi へ回す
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
        if (req.method !== 'POST' || (url.pathname !== '/updates/check' && url.pathname !== '/update-plans')) return next();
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
          } else {
            send(makeUpdatePlan(fixture, String(body.assetId ?? ''), mode), 900);
          }
        });
      });
    },
  };
}
