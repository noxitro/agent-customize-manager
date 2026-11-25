// 開発サーバーだけで使う書き込み API の代役(合成データ。実際のファイルには何も書かない)。
// ?mode=planfail: 計画を作れない / ?mode=stale: 適用の直前にファイルが変わった /
// ?mode=applyfail: 書いた後の確認で違った / ?mode=clifail: CLI が狙った状態にしなかった /
// ?mode=empty: バックアップなし
import type { Asset, AssetsResponse, Backup, CliCommand, HarnessId, Plan, PlanFile, PlanRequest } from '../src/lib/types';

const plans = new Map<string, { plan: Plan; req?: PlanRequest; restore?: string }>();
const backups: Backup[] = [
  {
    id: '20261114-091500-a1b2c3',
    createdAt: '2026-11-14T09:15:00Z',
    kind: 'toggle',
    title: '「pdf」を Claude Code で無効にする',
    status: 'applied',
    dir: '~/.acm/backups/20261114-091500-a1b2c3',
    files: ['~/.claude/settings.json'],
  },
];
let seq = 0;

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
        resolved: '~/AppData/Roaming/npm/node_modules/@github/copilot/npm-loader.js(C:/Program Files/nodejs/node.exe で実行)',
      };
}

function fileFor(a: Asset, h: HarnessId, on: boolean): PlanFile[] {
  const q = JSON.stringify(a.name);
  if (commandFor(a, h, on)) {
    const path = h === 'claude' ? '~/.claude/settings.json' : '~/.copilot/settings.json';
    return [{ path, action: 'edit', role: 'config', predicted: true, lines: [{ key: `enabledPlugins."${pluginKey(a)}"`, before: String(!on), after: String(on) }] }];
  }
  if (a.stashed) {
    return [
      { path: a.path ?? CONFIG[h], action: 'edit', role: 'config', lines: [{ key: `mcpServers.${a.name}`, after: '{"command": "uvx", "args": ["••••", "••••"], "env": {"DB_PATH": "••••"}}' }] },
      { path: '~/.acm/disabled/ledger.json', action: 'edit', role: 'ledger', lines: [], summary: '台帳を更新します(0 件を記録)' },
    ];
  }
  if (a.kind === 'mcp' && h === 'claude' && a.scope === 'user') {
    return [
      { path: '~/.claude.json', action: 'edit', role: 'config', lines: [{ key: `mcpServers.${a.name}`, before: '{"type": "stdio", "command": "node.exe", "args": ["••••"], "env": {"API_KEY": "••••"}}' }] },
      { path: '~/.acm/disabled/ledger.json', action: 'create', role: 'ledger', lines: [], summary: '台帳を更新します(1 件を記録)' },
    ];
  }
  if (a.kind === 'agent' && h === 'copilot') {
    return [
      { path: `~/.acm/disabled/0f1e2d3c4b5a6978/${a.name}.agent.md`, action: 'create', role: 'stash', lines: [], summary: '退避したファイルの置き場所(acm が管理)' },
      { path: `~/.copilot/agents/${a.name}.agent.md`, action: 'delete', role: 'file', lines: [], summary: '1,204 バイトのファイルを消します' },
      { path: '~/.acm/disabled/ledger.json', action: 'create', role: 'ledger', lines: [], summary: '台帳を更新します(1 件を記録)' },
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

function newPlan(p: Omit<Plan, 'id' | 'digest' | 'createdAt' | 'backupDir'>): Plan {
  const id = `dev${++seq}`;
  const stamp = `20261115-1${String(seq).padStart(5, '0')}-dev${seq}`;
  return { ...p, id, digest: `digest-${id}`, createdAt: new Date().toISOString(), backupDir: `~/.acm/backups/${stamp}` };
}

export function makePlan(data: AssetsResponse, req: PlanRequest, mode: string | null): { status: number; body: unknown } {
  const a = data.assets.find((x) => x.id === req.assetId);
  if (!a) return { status: 404, body: { error: 'not_found', message: 'この資産は見つかりません。一覧を読み直してください' } };
  if (mode === 'planfail') {
    return { status: 422, body: { error: 'parse', message: '~/.copilot/settings.json を読めませんでした(形式が正しくありません)' } };
  }
  const want = (h: HarnessId) => !req.harnesses || req.harnesses.includes(h);
  const rs = a.readers.filter((r) => want(r.harness) && r.enabled !== req.enabled);
  const go = rs.filter((r) => r.switchable);
  const skipped = rs.filter((r) => !r.switchable).map((r) => ({ harness: r.harness, reason: r.reason ?? '' }));
  if (!go.length) {
    return skipped.length
      ? { status: 422, body: { error: 'not_switchable', message: skipped[0].reason } }
      : { status: 409, body: { error: 'nothing_to_do', message: req.enabled ? 'すでに有効です' : 'すでに無効です' } };
  }
  const notes: string[] = [];
  if (a.kind === 'mcp' && a.scope === 'user' && go.some((r) => r.harness === 'claude') && !req.enabled) {
    notes.push('Claude Code には、この MCP サーバーを全体で無効にする印がありません。設定から項目を外して ~/.acm/disabled/ledger.json に記録し、有効にするときに同じ場所へ戻します');
  }
  const commands = go.map((r) => commandFor(a, r.harness, req.enabled)).filter((c): c is CliCommand => c !== null);
  if (commands.length) notes.push(`${commands[0].harness === 'claude' ? 'Claude Code' : 'Copilot'} の公式の CLI で切り替えます。acm は設定ファイルを書かず、実行の後に結果を確かめます`);
  const plan = newPlan({
    kind: 'toggle',
    title: '',
    assetId: a.id,
    enabled: req.enabled,
    effects: go.map((r) => ({ harness: r.harness, before: r.enabled, after: req.enabled })),
    skipped,
    files: go.flatMap((r) => fileFor(a, r.harness, req.enabled)),
    notes,
    commands,
  });
  plans.set(plan.id, { plan, req });
  return { status: 200, body: plan };
}

export function restorePlanOf(id: string): { status: number; body: unknown } {
  const b = backups.find((x) => x.id === id);
  if (!b) return { status: 404, body: { error: 'not_found', message: 'このバックアップは見つかりません' } };
  const plan = newPlan({
    kind: 'restore',
    title: `バックアップから戻す: ${b.title}`,
    effects: [{ harness: 'claude', before: false, after: true, asset: { id: 'skill:pdf', kind: 'skill', name: 'pdf' } }],
    skipped: [],
    files: b.files.map((path) => ({
      path,
      action: 'edit',
      role: 'config',
      lines: [{ key: 'skillOverrides.pdf', before: '"off"' }],
      warning: path.endsWith('.claude.json') ? 'acm が書いた後にも変わっています。戻すと、その後の変更も消えます' : undefined,
    })),
    notes: [],
  });
  plans.set(plan.id, { plan, restore: id });
  return { status: 200, body: plan };
}

/** 適用: 合成データの状態を変え、バックアップを 1 件足す */
export function applyPlanOf(data: AssetsResponse, id: string, digest: string, mode: string | null): { status: number; body: unknown } {
  const held = plans.get(id);
  if (!held) return { status: 404, body: { error: 'plan_not_found', message: '計画の期限が切れたか、すでに使われました。作り直してください' } };
  if (digest !== held.plan.digest) return { status: 409, body: { error: 'digest_mismatch', message: '確認した内容と計画が一致しません。作り直してください' } };
  plans.delete(id);
  if (mode === 'stale') return { status: 409, body: { error: 'stale', message: '~/.claude.json が計画の後に変わりました。計画を作り直してください' } };
  if (mode === 'applyfail') return { status: 500, body: { error: 'verify_failed', message: '書いた後の確認で ~/.claude/settings.json が計画と違いました。元に戻しました' } };
  if (mode === 'clifail' && held.plan.commands?.length) {
    return { status: 502, body: { error: 'cli_failed', message: 'claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins."frontend-design@claude-plugins-official" が求めた状態になっていません。acm は元に戻していません。書き換える前の設定は ~/.acm/backups/20261116-100000-dev1 にあります。CLI の出力: {"command":"disable","outcome":"failed","message":"Plugin is not installed at user scope"}(合成データ)' } };
  }
  const { plan, req } = held;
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
  const dir = plan.backupDir;
  backups.unshift({
    id: dir.split('/').pop() ?? id,
    createdAt: new Date().toISOString(),
    kind: plan.kind,
    title: plan.title || `${plan.enabled ? '有効' : '無効'}にする(開発用)`,
    status: 'applied',
    dir,
    files: plan.files.map((f) => f.path),
  });
  return { status: 200, body: { ok: true, backupId: dir.split('/').pop(), backupDir: dir } };
}

export function backupList(mode: string | null) {
  return { backups: mode === 'empty' ? [] : backups };
}
