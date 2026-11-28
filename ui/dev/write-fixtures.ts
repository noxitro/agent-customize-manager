// 開発サーバーだけで使う書き込み API の代役(合成データ。実際のファイルには何も書かない)。
// サーバーの文は {ja, en}、失敗はサーバーと同じ構造(lines・state・left・backup・backupDir・cliOutput)で返す。
// ?mode=planfail: 計画を作れない / ?mode=stale: 適用の直前にファイルが変わった /
// ?mode=stalecli: 適用の直前に CLI の起動先が変わった / ?mode=applyfail: 書いた後の確認で違った /
// ?mode=clifail: CLI が狙った状態にしなかった(CLI の計画のとき)/ ?mode=rollbackfail: 失敗して戻し切れなかった /
// ?mode=empty: バックアップなし
import type { Text } from '../src/lib/text';
import { HARNESS_NAME, type Asset, type AssetsResponse, type Backup, type CliCommand, type HarnessId, type Plan, type PlanFile, type PlanRequest } from '../src/lib/types';
import { text } from './fixtures';

type DevBackup = Backup & { title: Text };

const plans = new Map<string, { plan: Plan; title: Text; req?: PlanRequest; restore?: string }>();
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
];
let seq = 0;

/** 失敗の構造(サーバーの Problem と同じ) */
interface Fail {
  lines: Text[];
  state?: Text;
  left?: string[];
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
  const title = text(`バックアップから戻す: ${b.title.ja}`, `Restore from backup: ${b.title.en}`);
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
