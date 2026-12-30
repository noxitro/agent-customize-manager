// e2e の共通の部品: 偽 HOME を作り、その HOME で acm.exe を起動して止める。
// 実 HOME には触れない(ACM_HOME を一時フォルダーにする)。
// プラグインの切り替えは、既定では代役の CLI(crates/core/tests/cli_stub/stub.js)で行い、本物の CLI は起動しない
// (acm.exe の PATH を「代役のフォルダー; node のフォルダー; Git の cmd フォルダー」だけにする)。本物の claude で
// 確かめるときは ACM_TEST_REAL_CLI=1 を付ける(偽 HOME に向けるが、ネットワークには出うる)。
// 更新(P5)の e2e のために、GitHub の代役(GithubStandIn。acm には debug ビルドの ACM_TEST_GITHUB_BASE で
// 向ける)と、隔離した環境で動かす git(GitSetup)も置く。段 3 の公式の CLI でのプラグインの更新は、代役の CLI が
// 偽 HOME の記録を書き換える(addClaudeUpdatable・addCopilotUpdatable で置き、cliCalls・cliRuns で起動を数える)。
// 段 M の marketplace の追加と削除は、代役の claude・copilot・codex が偽 HOME の記録を書き換える
// (addMarketFolder・addClaudeMarket・addCopilotMarket・addCopilotConfigMarket で置く)。
import { expect, type Page } from '@playwright/test';
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import type { Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.env.ACM_BIN ?? resolve(here, '../../target/debug/acm.exe');
export const SECRET = 'E2E-SECRET-VALUE';
/** 本物の claude を使うのは、ACM_TEST_REAL_CLI=1 で選んだときだけ(既定は代役) */
export const REAL_CLI = process.env.ACM_TEST_REAL_CLI === '1';
const STUB_JS = resolve(here, '../../crates/core/tests/cli_stub/stub.js');

export type Lang = 'ja' | 'en';

/**
 * 一時フォルダーを作り、正式なパスで返す。TEMP は 8.3 形式の短い名前(RUNNER~1 など)のことがあり、
 * そのままだと acm が答える実際のパスと一致しない
 */
function makeTemp(prefix: string): string {
  return realpathSync.native(mkdtempSync(join(tmpdir(), prefix)));
}

export function write(path: string, text: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

export interface HomeOptions {
  /** 説明などの文を ASCII だけで書く(英語の画面に日本語が出ないことを確かめるため) */
  ascii?: boolean;
  /** ~/.acm/prefs.json に保存しておく画面の言語 */
  lang?: Lang;
}

/** 偽 HOME: Claude Code の skill 1 つと MCP サーバー 2 つ(値には SECRET を入れる) */
export function makeHome(opts: HomeOptions = {}): string {
  const home = makeTemp('acm-e2e-');
  const desc = opts.ascii ? 'E2E skill' : 'E2E の skill';
  write(join(home, '.claude/skills/e2e-skill/SKILL.md'), `---\nname: e2e-skill\ndescription: ${desc}\n---\nbody\n`);
  write(join(home, '.claude/settings.json'), '{\n  "model": "sonnet"\n}\n');
  write(
    join(home, '.claude.json'),
    JSON.stringify(
      {
        numStartups: 1,
        mcpServers: {
          'e2e-srv': { type: 'stdio', command: 'node', args: ['--token', SECRET], env: { API_KEY: SECRET } },
          'e2e-keep': { type: 'http', url: `https://mcp.example.com/x?key=${SECRET}` },
        },
      },
      null,
      2,
    ) + '\n',
  );
  if (opts.lang) write(join(home, '.acm/prefs.json'), JSON.stringify({ version: 1, lang: opts.lang }) + '\n');
  return home;
}

/** 読めれば JSON の中身、無ければ fallback */
function readJson<T>(path: string, fallback: T): T {
  return existsSync(path) ? (JSON.parse(readFileSync(path, 'utf8')) as T) : fallback;
}

/**
 * ディレクトリの marketplace から入れた user のプラグイン name(既定は demo)を偽 HOME に置く(有効の状態)。
 * 何度呼んでも、前に置いたプラグインは残る。代役の CLI は、名前が fail で始まるプラグインで失敗する
 * (例: fail-demo。cli_stub/stub.js)。返り値は Claude Code の settings.json のパス。
 */
export function addPlugin(home: string, description: string, name = 'demo'): string {
  const c = join(home, '.claude');
  const market = join(c, 'plugins/marketplaces/market');
  const install = join(c, 'plugins/cache/market', name, '1.0.0');
  const key = `${name}@market`;
  write(join(install, '.claude-plugin/plugin.json'), JSON.stringify({ name, version: '1.0.0', description }));
  type Listing = { name: string; owner: { name: string }; plugins: { name: string; source: string; description: string }[] };
  const listing = join(market, '.claude-plugin/marketplace.json');
  const ml = readJson<Listing>(listing, { name: 'market', owner: { name: 'x' }, plugins: [] });
  ml.plugins = [...ml.plugins.filter((p) => p.name !== name), { name, source: `./plugins/${name}`, description: 'E2E' }];
  write(listing, JSON.stringify(ml));
  const installed = join(c, 'plugins/installed_plugins.json');
  const ip = readJson<{ version: number; plugins: Record<string, unknown> }>(installed, { version: 2, plugins: {} });
  ip.plugins[key] = [{ scope: 'user', installPath: install, version: '1.0.0', installedAt: '2026-01-01T00:00:00.000Z', lastUpdated: '2026-01-01T00:00:00.000Z' }];
  write(installed, JSON.stringify(ip));
  write(
    join(c, 'plugins/known_marketplaces.json'),
    JSON.stringify({ market: { source: { source: 'directory', path: market }, installLocation: market, lastUpdated: '2026-01-01T00:00:00.000Z' } }),
  );
  // makeHome の settings.json に足す(書き方は 2 字下げと末尾の改行。前と同じバイト列になる)
  const settings = join(c, 'settings.json');
  const s = readJson<{ enabledPlugins?: Record<string, boolean> }>(settings, {});
  s.enabledPlugins = { ...s.enabledPlugins, [key]: true };
  write(settings, JSON.stringify(s, null, 2) + '\n');
  return settings;
}

// ---- 更新(P5 段 3): 公式の CLI で更新するプラグイン ------------------------------------------------

/** 公式の CLI で更新する Claude Code のプラグインの marketplace(取得元は GitHub の owner/upmkt) */
export const UP_MARKET = 'upmkt';
/** 公式の CLI で更新する Copilot のプラグインの marketplace(取得元は GitHub の owner/cmarket) */
export const COPILOT_MARKET = 'cmarket';

/** JSON を 2 字下げと末尾の改行で書く */
function writeJson(path: string, v: unknown) {
  write(path, JSON.stringify(v, null, 2) + '\n');
}

/**
 * 公式の CLI で更新する Claude Code の user のプラグイン name@upmkt(1.0.0)を偽 HOME に置く(有効の状態)。
 * marketplace の手元の写しは ~/.claude/plugins/marketplaces/upmkt(取得元は GitHub の owner/upmkt。acm は通信しない)。
 * offered を渡すと、写しの中のプラグインのフォルダーにその版を置き、フック・MCP サーバー(demo-server)・依存(left-pad)・
 * bin も置く(更新を確認すると「更新あり」になり、確認の画面に持ち込みうるものが出る)。渡さなければ、写しの一覧に
 * 項目があるだけで、フォルダーは無い(新しい版も持ち込みうるものも、acm には前もって分からない)。
 * 代役の CLI は名前の頭で答えを変える(uptodate・shown・failed など。crates/core/tests/cli_stub/stub.js)。
 * 何度呼んでも、前に置いたプラグインは残る。
 */
export function addClaudeUpdatable(home: string, name: string, offered?: string) {
  const c = join(home, '.claude');
  const key = `${name}@${UP_MARKET}`;
  const install = join(c, 'plugins/cache', UP_MARKET, name, '1.0.0');
  write(join(install, '.claude-plugin/plugin.json'), JSON.stringify({ name, version: '1.0.0', description: `The ${name} plugin` }));
  const installed = join(c, 'plugins/installed_plugins.json');
  const ip = readJson<{ version: number; plugins: Record<string, unknown> }>(installed, { version: 2, plugins: {} });
  ip.plugins[key] = [
    {
      scope: 'user',
      installPath: install,
      version: '1.0.0',
      installedAt: '2026-01-01T00:00:00.000Z',
      lastUpdated: '2026-01-01T00:00:00.000Z',
      gitCommitSha: '0123456789abcdef0123456789abcdef01234567',
    },
  ];
  writeJson(installed, ip);
  const copy = join(c, 'plugins/marketplaces', UP_MARKET);
  type Listing = { name: string; owner: { name: string }; plugins: { name: string; source: string; description: string }[] };
  const listing = join(copy, '.claude-plugin/marketplace.json');
  const ml = readJson<Listing>(listing, { name: UP_MARKET, owner: { name: 'owner' }, plugins: [] });
  ml.plugins = [...ml.plugins.filter((p) => p.name !== name), { name, source: `./plugins/${name}`, description: `The ${name} plugin` }];
  writeJson(listing, ml);
  if (offered) {
    const dir = join(copy, 'plugins', name);
    writeJson(join(dir, '.claude-plugin/plugin.json'), { name, version: offered, dependencies: ['left-pad'] });
    writeJson(join(dir, 'hooks/hooks.json'), { hooks: {} });
    writeJson(join(dir, '.mcp.json'), { mcpServers: { 'demo-server': { command: 'node' } } });
    write(join(dir, 'bin', `${name}-tool`), '#!/bin/sh\n');
  }
  const known = join(c, 'plugins/known_marketplaces.json');
  const km = readJson<Record<string, unknown>>(known, {});
  km[UP_MARKET] = { source: { source: 'github', repo: `owner/${UP_MARKET}` }, installLocation: copy, lastUpdated: '2026-11-20T10:00:00.000Z' };
  writeJson(known, km);
  const settings = join(c, 'settings.json');
  const s = readJson<{ enabledPlugins?: Record<string, boolean> }>(settings, {});
  s.enabledPlugins = { ...s.enabledPlugins, [key]: true };
  writeJson(settings, s);
}

/** 偽 HOME の Claude Code の installed_plugins.json の、key の user の記録の版 */
export function claudeVersion(home: string, key: string): string | undefined {
  const ip = readJson<{ plugins: Record<string, { scope?: string; version?: string }[]> }>(join(home, '.claude/plugins/installed_plugins.json'), {
    plugins: {},
  });
  return ip.plugins[key]?.find((e) => (e.scope ?? 'user') === 'user')?.version;
}

/**
 * 公式の CLI で更新する Copilot のプラグイン name@cmarket(0.1.0)を偽 HOME に置く(有効の状態)。あわせて、
 * directory の marketplace dirmkt から入れた dplug の写し(~/.copilot/installed-plugins/dirmkt/dplug)も置く
 * (Copilot の CLI が片付けうる写しとして、確認の画面に出る。名前が purge で始まるプラグインの更新で、代役の CLI が片付ける)。
 * 何度呼んでも、前に置いたプラグインは残る。
 */
export function addCopilotUpdatable(home: string, name: string) {
  const cp = join(home, '.copilot');
  writeJson(join(cp, 'installed-plugins', COPILOT_MARKET, name, 'plugin.json'), { name, version: '0.1.0', description: `The ${name} plugin` });
  writeJson(join(cp, 'installed-plugins/dirmkt/dplug/plugin.json'), { name: 'dplug', version: '0.1.0' });
  const settings = join(cp, 'settings.json');
  const s = readJson<{ enabledPlugins?: Record<string, boolean>; extraKnownMarketplaces?: Record<string, unknown> }>(settings, {});
  s.enabledPlugins = { ...s.enabledPlugins, [`${name}@${COPILOT_MARKET}`]: true, 'dplug@dirmkt': true };
  s.extraKnownMarketplaces = {
    ...s.extraKnownMarketplaces,
    [COPILOT_MARKET]: { source: { source: 'github', repo: `owner/${COPILOT_MARKET}` } },
    dirmkt: { source: { source: 'directory', path: join(home, 'dirmkt') } },
  };
  writeJson(settings, s);
}

/** 偽 HOME の Copilot の、name@cmarket の plugin.json の版 */
export function copilotVersion(home: string, name: string): string | undefined {
  return readJson<{ version?: string }>(join(home, '.copilot/installed-plugins', COPILOT_MARKET, name, 'plugin.json'), {}).version;
}

// ---- marketplace(段 M) -------------------------------------------------------------------------

/** 手元の marketplace の manifest の場所(ハーネスごと。代役の CLI と acm が読む場所) */
const MANIFEST: Record<'claude' | 'copilot' | 'codex', string> = {
  claude: '.claude-plugin/marketplace.json',
  copilot: '.github/plugin/marketplace.json',
  codex: '.agents/plugins/marketplace.json',
};

/**
 * 偽 HOME の sources/<name> に、プラグイン plugins を載せた手元の marketplace のフォルダーを置き、
 * その絶対パスを返す(追加のフォームに入れる取得元)
 */
export function addMarketFolder(home: string, name: string, plugins: string[], harness: 'claude' | 'copilot' | 'codex' = 'claude'): string {
  const dir = join(home, 'sources', name);
  writeJson(join(dir, MANIFEST[harness]), {
    name,
    owner: { name: 'e2e-owner' },
    plugins: plugins.map((p) => ({ name: p, source: `./plugins/${p}`, description: `The ${p} plugin` })),
  });
  return dir;
}

/**
 * Claude Code に directory の marketplace name を登録しておく(known_marketplaces.json と settings.json の宣言)。
 * installed の各プラグインは user の範囲で入れて有効にする(削除で外れるプラグイン)
 */
export function addClaudeMarket(home: string, name: string, plugins: string[], installed: string[] = []) {
  const dir = addMarketFolder(home, name, plugins);
  const c = join(home, '.claude');
  const source = { source: 'directory', path: dir };
  const known = join(c, 'plugins/known_marketplaces.json');
  const km = readJson<Record<string, unknown>>(known, {});
  km[name] = { source, installLocation: dir, lastUpdated: '2026-11-20T10:00:00.000Z' };
  writeJson(known, km);
  const settings = join(c, 'settings.json');
  const s = readJson<{ enabledPlugins?: Record<string, boolean>; extraKnownMarketplaces?: Record<string, unknown> }>(settings, {});
  s.extraKnownMarketplaces = { ...s.extraKnownMarketplaces, [name]: { source } };
  const file = join(c, 'plugins/installed_plugins.json');
  const ip = readJson<{ version: number; plugins: Record<string, unknown> }>(file, { version: 2, plugins: {} });
  for (const p of installed) {
    const key = `${p}@${name}`;
    const at = join(c, 'plugins/cache', name, p, '1.0.0');
    writeJson(join(at, '.claude-plugin/plugin.json'), { name: p, version: '1.0.0', description: `The ${p} plugin` });
    ip.plugins[key] = [{ scope: 'user', installPath: at, version: '1.0.0' }];
    s.enabledPlugins = { ...s.enabledPlugins, [key]: true };
  }
  writeJson(file, ip);
  writeJson(settings, s);
}

/** Copilot の settings.json に directory の marketplace name を登録しておく */
export function addCopilotMarket(home: string, name: string, plugins: string[] = []) {
  const dir = addMarketFolder(home, name, plugins, 'copilot');
  const settings = join(home, '.copilot/settings.json');
  const s = readJson<{ extraKnownMarketplaces?: Record<string, unknown> }>(settings, {});
  s.extraKnownMarketplaces = { ...s.extraKnownMarketplaces, [name]: { source: { source: 'directory', path: dir } } };
  writeJson(settings, s);
}

/**
 * 代役の Copilot の「config.json にだけある古い登録」name を置く(acm は config.json を読まない。一覧を
 * 問い合わせると出る)。偽 HOME の中の値だけで、テストはこのファイルの中身を出力しない
 */
export function addCopilotConfigMarket(home: string, name: string) {
  writeJson(join(home, '.copilot/config.json'), { marketplaces: { [name]: { source: 'github', repo: `owner/${name}` } } });
}

/** acm の Snap::digest と同じ値(sha256 の 16 進) */
function digest(kind: 'absent' | 'file', bytes = ''): string {
  const h = createHash('sha256');
  if (kind === 'absent') h.update('absent');
  else h.update(Buffer.concat([Buffer.from('file\0'), Buffer.from(bytes)]));
  return h.digest('hex');
}

/**
 * subject の無い(以前の版の acm が書いた)バックアップを置く。中身は「file が無かった状態」だけ。
 * file はその HOME の中のファイル(内容は x にしておく)。
 */
export function addOldBackup(home: string, id: string, title: string, file: string) {
  write(file, 'x');
  const manifest = {
    version: 1,
    id,
    createdAt: '2026-01-01T00:00:00Z',
    kind: 'toggle',
    title,
    status: 'applied',
    entries: [{ path: file, role: 'file', before: 'absent', beforeDigest: digest('absent'), afterDigest: digest('file', 'x') }],
  };
  write(join(home, '.acm/backups', id, 'manifest.json'), JSON.stringify(manifest, null, 2));
}

/** npm の cmd シムと同じ形(acm はこれを解釈して node.exe で直接起動する) */
function npmShim(entry: string): string {
  return [
    '@ECHO off',
    'GOTO start',
    ':find_dp0',
    'SET dp0=%~dp0',
    'EXIT /b',
    ':start',
    'SETLOCAL',
    'CALL :find_dp0',
    '',
    'IF EXIST "%dp0%\\node.exe" (',
    '  SET "_prog=%dp0%\\node.exe"',
    ') ELSE (',
    '  SET "_prog=node"',
    '  SET PATHEXT=%PATHEXT:;.JS;=;%',
    ')',
    '',
    `endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\\${entry}" %*`,
    '',
  ].join('\r\n');
}

/** PATH と PATHEXT から、cmd.exe と同じ順(フォルダーの順、その中では PATHEXT の順)で name を探す */
function findOnPath(name: string, path: string, pathext = process.env.PATHEXT ?? ''): string | null {
  const exts = pathext
    .split(';')
    .map((e) => e.trim().toLowerCase())
    .filter((e) => e.startsWith('.') && e.length > 1);
  for (const d of path.split(';').filter(Boolean)) {
    for (const e of exts.length ? exts : ['.com', '.exe', '.bat', '.cmd']) {
      const p = join(d, name + e);
      if (isFile(p)) return p;
    }
  }
  return null;
}

function isFile(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

let gitCmd: string | null | undefined;

/**
 * テストを動かす人の PATH で見つかる git の、Git for Windows の cmd フォルダー(git.exe のある所)。
 * mingw64\bin や bin で見つかったときも、同じ Git の cmd フォルダーがあればそちらにする。無ければ null
 * (git の e2e は飛ばす)。
 */
export function gitCmdDir(): string | null {
  if (gitCmd !== undefined) return gitCmd;
  const found = findOnPath('git', process.env.PATH ?? '');
  gitCmd = null;
  if (found && found.toLowerCase().endsWith('.exe')) {
    let dir = dirname(found);
    if (basename(dir).toLowerCase() !== 'cmd') {
      const cmd = [join(dir, '..', 'cmd'), join(dir, '..', '..', 'cmd')].find((d) => isFile(join(d, 'git.exe')));
      if (cmd) dir = resolve(cmd);
    }
    gitCmd = dir;
  }
  return gitCmd;
}

/**
 * 代役が起動されるたびに、子の環境(PATH)と、その PATH で見つかる claude・copilot・git をすべて
 * child-env.json に書く部品。代役(stub.js)の先頭で読み込む。acm が子に渡す環境そのものを確かめるため
 */
const PROBE = `'use strict';
const fs = require('fs');
const path = require('path');
const exts = (process.env.PATHEXT || '.COM;.EXE;.BAT;.CMD').split(';').filter(Boolean).map((e) => e.toLowerCase());
const found = {};
for (const name of ['claude', 'copilot', 'codex', 'git']) {
  found[name] = [];
  for (const d of (process.env.PATH || '').split(';').filter(Boolean)) {
    for (const e of [...exts, '.ps1', '']) {
      const p = path.join(d, name + e);
      try {
        if (fs.statSync(p).isFile()) found[name].push(p);
      } catch {}
    }
  }
}
fs.writeFileSync(path.join(__dirname, 'child-env.json'), JSON.stringify({ path: process.env.PATH || '', found }));
`;

/**
 * 代役の claude・copilot・codex(crates/core/tests/cli_stub/stub.js)を偽 HOME の中に置き、acm.exe の PATH を
 * 「代役のフォルダー; node のフォルダー; Git の cmd フォルダー」だけにする。本物の CLI は見つからない
 * (update.spec.ts が、acm の子の環境で確かめる)。codex: false なら codex の代役を置かない(CLI が無い表示)。
 */
function stubPath(home: string, codex = true): string {
  const bin = join(home, 'stub-bin');
  // 'use strict' の行の直後で probe.js を読み込む(代役の振る舞いはそのまま)
  const stub = readFileSync(STUB_JS, 'utf8');
  const strict = /^'use strict';\r?\n/m;
  if (!strict.test(stub)) throw new Error("stub.js has no 'use strict' line");
  const probed = stub.replace(strict, (m) => `${m}require('./probe.js');\n`);
  write(join(bin, 'node_modules/stub/probe.js'), PROBE);
  for (const name of codex ? ['claude', 'copilot', 'codex'] : ['claude', 'copilot']) {
    write(join(bin, 'node_modules/stub', `${name}.js`), probed);
    write(join(bin, `${name}.cmd`), npmShim(`node_modules\\stub\\${name}.js`));
  }
  const git = gitCmdDir();
  return [bin, dirname(process.execPath), ...(git ? [git] : [])].join(';');
}

/** 偽 HOME の代役が起動された記録(1 行が 1 回の起動の引数) */
export function cliCalls(home: string): string[][] {
  const log = join(home, 'stub-bin/node_modules/stub/calls.log');
  if (!existsSync(log)) return [];
  return readFileSync(log, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((l) => JSON.parse(l) as string[]);
}

/** 代役が起動された記録の詳細(起動したフォルダーと、acm が付ける環境変数。null は無かったもの) */
export interface CliRun {
  cli: string;
  args: string[];
  cwd: string;
  env: Record<string, string | null>;
}

/** 偽 HOME の代役の、起動した場所と環境の記録(stub.js の runs.log) */
export function cliRuns(home: string): CliRun[] {
  const log = join(home, 'stub-bin/node_modules/stub/runs.log');
  if (!existsSync(log)) return [];
  return readFileSync(log, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((l) => JSON.parse(l) as CliRun);
}

/** 代役が最後に書いた、子の環境の記録(PROBE) */
export function childEnv(home: string): { path: string; found: Record<'claude' | 'copilot' | 'codex' | 'git', string[]> } | null {
  const p = join(home, 'stub-bin/node_modules/stub/child-env.json');
  return existsSync(p) ? JSON.parse(readFileSync(p, 'utf8')) : null;
}

/** 大文字小文字を区別せずに、環境変数を消す(Windows の環境変数の名前は大文字小文字を区別しない) */
function unset(env: NodeJS.ProcessEnv, name: string) {
  for (const k of Object.keys(env)) if (k.toUpperCase() === name.toUpperCase()) delete env[k];
}

export interface Acm {
  proc: ChildProcess;
  url: string;
}

export interface AcmOptions {
  /**
   * 更新の確認と計画で、GitHub の代わりに問い合わせる代役(http://127.0.0.1:<ポート>)。渡すと、debug の
   * acm.exe の探索(marketplace の一覧)も外へ問い合わせない
   */
  github?: string;
  /** false なら codex の代役を置かない(「codex の CLI が見つからない」の表示) */
  codex?: boolean;
}

/** acm.exe に渡す環境(偽 HOME・代役の PATH・GitHub の代役) */
export function acmEnv(home: string, opts: AcmOptions = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env, ACM_HOME: home };
  // 起動の失敗の文などを、テストを動かす人の環境に左右されないようにする(画面の言語は prefs.json とブラウザで決まる)
  unset(env, 'ACM_LANG');
  // GitHub の代役は、テストが選んだときだけ(テストを動かす人の環境から持ち込まない)
  unset(env, 'ACM_TEST_GITHUB_BASE');
  if (opts.github) env.ACM_TEST_GITHUB_BASE = opts.github;
  if (!REAL_CLI) {
    // 大文字小文字の違う Path が残らないように、PATH は 1 つにする
    unset(env, 'PATH');
    env.PATH = stubPath(home, opts.codex !== false);
  }
  return env;
}

/** acm.exe を偽 HOME で起動し、起動用の URL を受け取る */
export async function startAcm(home: string, opts: AcmOptions = {}): Promise<Acm> {
  const env = acmEnv(home, opts);
  const proc = spawn(exe, ['--no-browser', '--idle-timeout-secs', '600'], {
    env,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const url = await new Promise<string>((ok, ng) => {
    let buf = '';
    const timer = setTimeout(() => ng(new Error(`acm.exe did not print a URL: ${buf}`)), 20_000);
    const onData = (d: Buffer) => {
      buf += d.toString();
      const m = buf.match(/URL: (http:\/\/127\.0\.0\.1:\d+\/\?code=[0-9a-f]+)/);
      if (m) {
        clearTimeout(timer);
        ok(m[1]);
      }
    };
    proc.stderr?.on('data', onData);
    proc.stdout?.on('data', onData);
    proc.on('exit', (c) => ng(new Error(`acm.exe exited (${c}): ${buf}`)));
  });
  return { proc, url };
}

const QUIT: Record<Lang, { button: string; heading: string }> = {
  ja: { button: '終了', heading: 'acm.exe を終了しました' },
  en: { button: 'Quit', heading: 'acm.exe has stopped' },
};

/** 画面の「終了」で止め、プロセスが終わるまで待つ */
export async function stopAcm(page: Page, proc: ChildProcess, lang: Lang = 'ja') {
  await page.getByRole('button', { name: QUIT[lang].button }).click();
  await expect(page.getByRole('heading', { name: QUIT[lang].heading })).toBeVisible();
  await waitExit(proc);
}

/** プロセスが終わるまで待つ(止められて終わったもの、exitCode が null で signalCode のあるものも終わりとみなす) */
export function waitExit(proc: ChildProcess): Promise<void> {
  return new Promise<void>((ok) => (proc.exitCode !== null || proc.signalCode !== null ? ok() : proc.on('exit', () => ok())));
}

/**
 * テストの後片付け: まだ動いている acm.exe を止め、終わるまで待ってから(最大 10 秒)、一時のフォルダーを消す。
 * kill の直後はまだ server.lock などを開いているので、待たずに消すと EBUSY で途中まで残る(%TEMP% に
 * acm-e2e-* が溜まっていた原因)。消すときも、開いたままのファイルが閉じるまで少し待ってやり直す。
 * テストの中の失敗を隠さないよう、ここでの失敗は投げずに残ったフォルダーを知らせる
 */
export async function cleanUp(procs: (ChildProcess | null | undefined)[], dirs: (string | null | undefined)[]) {
  for (const p of procs) {
    if (!p || p.exitCode !== null || p.signalCode !== null) continue;
    p.kill();
    await Promise.race([waitExit(p), new Promise((ok) => setTimeout(ok, 10_000))]);
  }
  for (const d of dirs) {
    if (!d) continue;
    try {
      rmSync(d, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
    } catch (e) {
      console.warn(`一時のフォルダーを消せませんでした: ${d}: ${e}`);
    }
  }
}

/** 実物の CLI が PATH にあるか(無ければその e2e は飛ばす) */
export function onPath(name: string): boolean {
  return (process.env.PATH ?? '')
    .split(';')
    .some((d) => d && ['.exe', '.cmd'].some((ext) => existsSync(join(d, name + ext))));
}

/** p が dir の下(dir 自身を含む)にあるか。区切りの単位で、大文字小文字を区別せずに比べる */
export function isUnder(p: string, dir: string): boolean {
  const rel = relative(resolve(dir).toLowerCase(), resolve(p).toLowerCase());
  return rel === '' || (!rel.startsWith('..') && !rel.startsWith(sep) && !/^[a-z]:/i.test(rel));
}

// ---- 更新(P5): GitHub の代役 ----------------------------------------------------------------

/** 代役の 1 つの答え */
export interface Answer {
  status: number;
  headers?: Record<string, string>;
  body?: Buffer | string;
  /** 答える前に待つ時間(ミリ秒) */
  delay?: number;
  /** If-None-Match でこの値を送ってきたら 304 を返す */
  etag?: string;
}

/**
 * api.github.com と raw.githubusercontent.com の代わりに答える、127.0.0.1 の HTTP の代役。
 * パス(クエリを含む)が完全に一致するものだけに答え、ほかは 404。問い合わせられたパスをすべて覚える。
 * offline にすると、つながった直後に切る(acm からは接続の失敗に見える)。
 * crates/app/tests/common/mod.rs の GithubStandIn と同じ形。
 */
export class GithubStandIn {
  port = 0;
  offline = false;
  private routes = new Map<string, Answer>();
  private asks: string[] = [];
  private sockets = new Set<Socket>();
  private constructor(private server: Server) {}

  static async start(): Promise<GithubStandIn> {
    const server = createServer();
    const gh = new GithubStandIn(server);
    server.on('connection', (s) => {
      if (gh.offline) {
        s.destroy();
        return;
      }
      gh.sockets.add(s);
      s.on('close', () => gh.sockets.delete(s));
    });
    server.on('request', (req, res) => {
      const path = req.url ?? '/';
      gh.asks.push(path);
      const a = gh.routes.get(path) ?? { status: 404 };
      const answer = () => {
        const notModified = a.etag != null && req.headers['if-none-match'] === a.etag;
        const headers: Record<string, string> = { ...a.headers, Connection: 'close' };
        if (a.etag) headers.ETag = a.etag;
        res.writeHead(notModified ? 304 : a.status, headers);
        res.end(notModified ? undefined : a.body);
      };
      if (a.delay) setTimeout(answer, a.delay);
      else answer();
    });
    await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
    const addr = server.address();
    gh.port = typeof addr === 'object' && addr ? addr.port : 0;
    return gh;
  }

  get base(): string {
    return `http://127.0.0.1:${this.port}`;
  }

  set(path: string, a: Answer) {
    this.routes.set(path, a);
  }

  /** これまでに問い合わせられたパス */
  seen(): string[] {
    return [...this.asks];
  }

  /** part を含むパスへの問い合わせの数 */
  asked(part: string): number {
    return this.asks.filter((p) => p.includes(part)).length;
  }

  /**
   * repo を slug(owner/repo)の既定の枝として、commit の時点で公開する: 一覧(ETag 付き)、
   * フォルダーごとの sha での一覧、commit の時点の各ファイル
   */
  publish(slug: string, repo: Repo, commit: string) {
    this.set(treePath(slug, 'HEAD'), { status: 200, body: repo.headJson(commit), etag: `"${commit}"` });
    for (const [d, sha] of repo.trees()) if (d) this.set(treePath(slug, sha), { status: 200, body: repo.folderJson(d) });
    for (const [p, body] of repo.files) this.set(`/${slug}/${commit}/${p}`, { status: 200, body });
  }

  async stop() {
    for (const s of this.sockets) s.destroy();
    await new Promise<void>((ok) => this.server.close(() => ok()));
  }
}

/** GitHub の、slug の tree(ref か sha)のファイル一覧のパス */
export function treePath(slug: string, tree: string): string {
  return `/repos/${slug}/git/trees/${tree}?recursive=1`;
}

/** 回数の上限に達した答え(戻る時刻は今から minutes 分後) */
export function rateLimited(minutes = 10): Answer {
  const reset = Math.floor(Date.now() / 1000) + minutes * 60;
  return { status: 403, headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': String(reset) } };
}

const sha1 = (...parts: (Buffer | string)[]) => createHash('sha1').update(Buffer.concat(parts.map((p) => Buffer.from(p)))).digest();

/** git の blob の id */
export function blobId(bytes: Buffer): Buffer {
  return sha1(`blob ${bytes.length}\0`, bytes);
}

interface TreeEntry {
  mode: '100644' | '40000';
  name: string;
  id: Buffer;
}

/** git の tree の id(フォルダーは名前の後ろに / があるものとして並べる) */
function treeId(entries: TreeEntry[]): Buffer {
  const key = (e: TreeEntry) => Buffer.from(e.mode === '40000' ? `${e.name}/` : e.name);
  const sorted = [...entries].sort((a, b) => Buffer.compare(key(a), key(b)));
  const body = Buffer.concat(sorted.map((e) => Buffer.concat([Buffer.from(`${e.mode} ${e.name}\0`), e.id])));
  return sha1(`tree ${body.length}\0`, body);
}

/** メモリの中のリポジトリ(パス → 中身。mode は 100644)。with と without は写しを返す */
export class Repo {
  constructor(readonly files: ReadonlyMap<string, Buffer> = new Map()) {}

  with(path: string, body: string | Buffer): Repo {
    return new Repo(new Map(this.files).set(path, Buffer.from(body)));
  }

  without(path: string): Repo {
    const m = new Map(this.files);
    m.delete(path);
    return new Repo(m);
  }

  /** すべてのフォルダー(一番上は '')と、その tree の sha */
  trees(): Map<string, string> {
    const parent = (p: string) => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');
    const leaf = (p: string) => p.slice(p.lastIndexOf('/') + 1);
    const dirs = new Set<string>(['']);
    for (const p of this.files.keys()) for (let i = p.indexOf('/'); i >= 0; i = p.indexOf('/', i + 1)) dirs.add(p.slice(0, i));
    const depth = (d: string) => (d ? d.split('/').length : 0);
    const ids = new Map<string, Buffer>();
    for (const d of [...dirs].sort((a, b) => depth(b) - depth(a))) {
      const entries: TreeEntry[] = [];
      for (const [p, body] of this.files) if (parent(p) === d) entries.push({ mode: '100644', name: leaf(p), id: blobId(body) });
      for (const [sub, id] of ids) if (sub && parent(sub) === d) entries.push({ mode: '40000', name: leaf(sub), id });
      ids.set(d, treeId(entries));
    }
    return new Map([...ids].map(([d, id]) => [d, id.toString('hex')]));
  }

  /** GitHub が under の下として並べる項目(パスは under からの相対。'' はすべて) */
  private items(under: string): object[] {
    const cut = (p: string) => (under === '' ? p : p.startsWith(`${under}/`) ? p.slice(under.length + 1) : null);
    const out: [string, object][] = [];
    for (const [d, sha] of this.trees()) {
      const rel = d ? cut(d) : null;
      if (rel != null) out.push([rel, { path: rel, mode: '040000', type: 'tree', sha }]);
    }
    for (const [p, body] of this.files) {
      const rel = cut(p);
      if (rel != null) out.push([rel, { path: rel, mode: '100644', type: 'blob', sha: blobId(body).toString('hex'), size: body.length }]);
    }
    out.sort((a, b) => Buffer.compare(Buffer.from(a[0]), Buffer.from(b[0])));
    return out.map(([, v]) => v);
  }

  folderSha(folder: string): string {
    const sha = this.trees().get(folder);
    if (!sha) throw new Error(`no folder ${folder}`);
    return sha;
  }

  /** 既定の枝(commit の時点)の一覧 */
  headJson(commit: string): string {
    return JSON.stringify({ sha: commit, url: 'x', tree: this.items(''), truncated: false });
  }

  /** フォルダーの tree の sha で問い合わせたときの一覧 */
  folderJson(folder: string): string {
    return JSON.stringify({ sha: this.folderSha(folder), url: 'x', tree: this.items(folder), truncated: false });
  }
}

/** skill name の、版 version の SKILL.md */
export function skillMd(name: string, version: string): string {
  return `---\nname: ${name}\ndescription: The ${name} skill\n---\n# ${version}\n`;
}

/** skills ツールが slug の既定の枝から入れた skill のロックの項目(フォルダーの tree の sha は hash) */
export function lockEntry(slug: string, folder: string, hash: string): Record<string, unknown> {
  return {
    source: slug,
    sourceType: 'github',
    sourceUrl: `https://github.com/${slug}.git`,
    skillPath: `${folder}/SKILL.md`,
    commit: '1111111111111111111111111111111111111111',
    skillFolderHash: hash,
    installedAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-02T00:00:00.000Z',
  };
}

/** 偽 HOME のロックファイル(~/.agents/.skill-lock.json) */
export const lockFile = (home: string) => join(home, '.agents/.skill-lock.json');

/** skills ツールと同じ書き方(2 字下げ、末尾の改行なし)でロックファイルを書く */
export function writeLock(home: string, skills: Record<string, Record<string, unknown>>) {
  write(lockFile(home), JSON.stringify({ version: 3, skills, dismissed: { findSkillsPrompt: true } }, null, 2));
}

/** repo の folder を ~/.agents/skills/<name> として置く(skills ツールが置いたものと同じ形) */
export function installSkill(home: string, name: string, repo: Repo, folder: string) {
  for (const [p, body] of repo.files) {
    if (p.startsWith(`${folder}/`)) write(join(home, '.agents/skills', name, p.slice(folder.length + 1)), body.toString());
  }
}

/** dir の下のすべてのファイル(/ 区切りの相対パス → 中身。フォルダーそのものは含めない) */
export function treeOf(dir: string): Record<string, string> {
  const out: Record<string, string> = {};
  const walk = (d: string) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else out[relative(dir, p).split(sep).join('/')] = readFileSync(p).toString('hex');
    }
  };
  walk(dir);
  return Object.fromEntries(Object.entries(out).sort(([a], [b]) => (a < b ? -1 : 1)));
}

// ---- 更新(P5): 隔離した環境の git --------------------------------------------------------

/** acm の KEPT_VARS(crates/core/src/cli.rs)と同じ: Windows のプログラムが起動するのに要るものだけ */
const KEPT_VARS = [
  'SystemRoot',
  'SystemDrive',
  'windir',
  'ComSpec',
  'PATHEXT',
  'TEMP',
  'TMP',
  'OS',
  'NUMBER_OF_PROCESSORS',
  'PROCESSOR_ARCHITECTURE',
  'PROCESSOR_IDENTIFIER',
  'ProgramData',
  'ProgramFiles',
  'ProgramFiles(x86)',
  'ProgramW6432',
  'CommonProgramFiles',
  'CommonProgramFiles(x86)',
  'CommonProgramW6432',
];

/**
 * テストの準備で動かす git(bare リポジトリの init・commit・push など)。環境は空にし、KEPT_VARS と、
 * PATH(Git の cmd フォルダーだけ)、一時の HOME、GIT_CONFIG_NOSYSTEM=1、一時の GIT_CONFIG_GLOBAL だけを渡す。
 * GIT_CEILING_DIRECTORIES で、偽 HOME と一時の HOME より上の .git を探さない。
 * 本物の ~/.gitconfig と system の設定(認証ヘルパーなど)は読まない。
 */
export class GitSetup {
  readonly home: string;
  private constructor(
    readonly exe: string,
    private ceiling: string,
  ) {
    this.home = makeTemp('acm-e2e-git-');
    write(
      join(this.home, '.gitconfig'),
      '[user]\n\tname = acm e2e\n\temail = acm-e2e\n[init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n',
    );
  }

  /** git が無ければ null。ceiling(偽 HOME)より上の .git は探さない */
  static create(ceiling: string): GitSetup | null {
    const dir = gitCmdDir();
    return dir ? new GitSetup(join(dir, 'git.exe'), ceiling) : null;
  }

  /** dir で git を動かし、標準出力を返す(失敗したら例外) */
  run(dir: string, args: string[]): string {
    const env: NodeJS.ProcessEnv = {};
    for (const k of KEPT_VARS) if (process.env[k] != null) env[k] = process.env[k];
    Object.assign(env, {
      PATH: dirname(this.exe),
      HOME: this.home,
      USERPROFILE: this.home,
      XDG_CONFIG_HOME: join(this.home, '.config'),
      GIT_CONFIG_NOSYSTEM: '1',
      GIT_CONFIG_GLOBAL: join(this.home, '.gitconfig'),
      // 偽 HOME と、この一時の HOME より上へは .git を探しに行かない(本物のプロフィールの .git を見ない)
      GIT_CEILING_DIRECTORIES: [this.ceiling, this.home].join(';'),
      GIT_TERMINAL_PROMPT: '0',
      LC_ALL: 'C',
    });
    const r = spawnSync(this.exe, ['-C', dir, ...args], { env, encoding: 'utf8' });
    if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${r.stderr || r.error}`);
    return r.stdout.trim();
  }

  /** dir の file を text にしてコミットする */
  commit(dir: string, file: string, text: string) {
    write(join(dir, file), text);
    this.run(dir, ['add', '-A']);
    this.run(dir, ['commit', '-q', '-m', `change ${file}`]);
  }

  dispose() {
    rmSync(this.home, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  }
}

export interface GitSkill {
  /** 作業ツリー(~/repos/tools) */
  work: string;
  /** その作業ツリーの HEAD */
  head: string;
}

/**
 * git の作業ツリーにある skill name を、Claude Code の ~/.claude/skills/<name> からジャンクションで読ませる。
 * リモートは偽 HOME の中の bare リポジトリ(file://)。別の写し(git.home の中)から 1 件コミットを足して
 * push してあるので、作業ツリーは 1 件遅れていて、そのコミットは手元にまだ無い。
 */
export function addGitSkill(home: string, git: GitSetup, name = 'gs'): GitSkill {
  const up = join(home, 'remotes/tools.git');
  const work = join(home, 'repos/tools');
  mkdirSync(up, { recursive: true });
  mkdirSync(work, { recursive: true });
  git.run(up, ['init', '-q', '--bare', '-b', 'main']);
  git.run(work, ['init', '-q', '-b', 'main']);
  git.commit(work, `skills/${name}/SKILL.md`, skillMd(name, 'v1'));
  const url = pathToFileURL(up).href;
  git.run(work, ['remote', 'add', 'origin', url]);
  git.run(work, ['push', '-q', '-u', 'origin', 'main']);
  git.run(git.home, ['clone', '-q', url, 'other']);
  git.commit(join(git.home, 'other'), `skills/${name}/SKILL.md`, skillMd(name, 'v2'));
  git.run(join(git.home, 'other'), ['push', '-q', 'origin', 'main']);
  mkdirSync(join(home, '.claude/skills'), { recursive: true });
  symlinkSync(join(work, 'skills', name), join(home, '.claude/skills', name), 'junction');
  return { work, head: git.run(work, ['rev-parse', 'HEAD']) };
}

/**
 * git の作業ツリー(偽 HOME の repos/tree)にある skill を、それぞれ Claude Code の ~/.claude/skills/<name> から
 * ジャンクションで読ませる(段 2 の git の更新の e2e)。作業ツリーには README.md もある(skill の外のファイル)。
 * リモートは偽 HOME の中の bare リポジトリ(file://)。上流のコミットは upstream で、別の写し(git.home の中)から
 * 足して push する(作業ツリーにはまだ無い)。準備の git はすべて GitSetup(隔離した環境)で動かす。
 */
export class GitTree {
  private constructor(
    readonly git: GitSetup,
    /** 作業ツリー(~/repos/tree) */
    readonly work: string,
    /** push する別の写し */
    readonly other: string,
  ) {}

  static create(home: string, git: GitSetup, names: string[]): GitTree {
    const up = join(home, 'remotes/tree.git');
    const work = join(home, 'repos/tree');
    const other = join(git.home, 'tree-other');
    mkdirSync(up, { recursive: true });
    mkdirSync(work, { recursive: true });
    git.run(up, ['init', '-q', '--bare', '-b', 'main']);
    git.run(work, ['init', '-q', '-b', 'main']);
    write(join(work, 'README.md'), 'the tree\n');
    for (const n of names) write(join(work, 'skills', n, 'SKILL.md'), skillMd(n, 'v1'));
    git.run(work, ['add', '-A']);
    git.run(work, ['commit', '-q', '-m', 'first']);
    const url = pathToFileURL(up).href;
    git.run(work, ['remote', 'add', 'origin', url]);
    git.run(work, ['push', '-q', '-u', 'origin', 'main']);
    git.run(git.home, ['clone', '-q', url, 'tree-other']);
    mkdirSync(join(home, '.claude/skills'), { recursive: true });
    for (const n of names) symlinkSync(join(work, 'skills', n), join(home, '.claude/skills', n), 'junction');
    return new GitTree(git, work, other);
  }

  /** 作業ツリーの HEAD */
  head(): string {
    return this.git.run(this.work, ['rev-parse', 'HEAD']);
  }

  /** 別の写しで files(パス → 中身)を書いて 1 件のコミットにし、リモートへ push する。新しい先端を返す */
  upstream(files: Record<string, string>, message: string): string {
    for (const [p, body] of Object.entries(files)) write(join(this.other, p), body);
    this.git.run(this.other, ['add', '-A']);
    this.git.run(this.other, ['commit', '-q', '-m', message]);
    this.git.run(this.other, ['push', '-q', 'origin', 'main']);
    return this.git.run(this.other, ['rev-parse', 'HEAD']);
  }

  /**
   * 作業ツリーのフック(hooks)と、作業ツリーの設定の core.fsmonitor に、動いたら marker に 1 行を書く
   * スクリプトを置く(acm は止めるので、acm の更新と取り消しでは書かれない。手で git を使うと書かれる)
   */
  plantPrograms(hookMarker: string, fsmonitorMarker: string, hooks: string[]) {
    const script = (marker: string, then: string) => `#!/bin/sh\necho ran >> '${marker.split(sep).join('/')}'\n${then}\n`;
    for (const h of hooks) write(join(this.work, '.git/hooks', h), script(hookMarker, 'exit 0'));
    const fsmon = join(this.git.home, 'fsmonitor.sh');
    write(fsmon, script(fsmonitorMarker, 'exit 1'));
    this.git.run(this.work, ['config', 'core.fsmonitor', fsmon.split(sep).join('/')]);
  }
}

/** .git の下のファイルの一覧のうち、objects の外のもの(計画の fetch がオブジェクトのほかに書かないことを比べる) */
export function outsideObjects(dotGit: string): string[] {
  return listing(dotGit).filter((l) => !l.startsWith(`objects${sep}`));
}

/**
 * acm が偽 HOME で起動する git の記録を取る。acm は偽 HOME では GIT_CONFIG_GLOBAL=<偽 HOME>/.gitconfig を
 * 渡すので、そこに trace2 の行き先を書く(trace2 は global の設定から読まれる)。返す関数は、これまでに
 * acm が起動した git のコマンド(start の行)を返す。
 */
export function traceGit(home: string): () => string[] {
  const log = join(home, 'git-trace.log');
  write(join(home, '.gitconfig'), `[trace2]\n\tnormalTarget = ${log.split(sep).join('/')}\n`);
  return () =>
    existsSync(log)
      ? readFileSync(log, 'utf8')
          .split('\n')
          .filter((l) => / start /.test(l))
          .map((l) => l.replace(/^.*? start /, ''))
      : [];
}

/** dir の下のファイルの一覧(パス・大きさ・更新日時)。確認の前後で .git が変わらないことを比べる */
export function listing(dir: string): string[] {
  const out: string[] = [];
  const walk = (d: string) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else out.push(`${relative(dir, p)} ${statSync(p).size} ${statSync(p).mtimeMs}`);
    }
  };
  walk(dir);
  return out.sort();
}
