// e2e の共通の部品: 偽 HOME を作り、その HOME で acm.exe を起動して止める。
// 実 HOME には触れない(ACM_HOME を一時フォルダーにする)。
// プラグインの切り替えは、既定では代役の CLI(crates/core/tests/cli_stub/stub.js)で行い、本物の CLI は起動しない
// (acm.exe の PATH を代役と node のフォルダーだけにする)。本物の claude で確かめるときは
// ACM_TEST_REAL_CLI=1 を付ける(偽 HOME に向けるが、ネットワークには出うる)。
import { expect, type Page } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.env.ACM_BIN ?? resolve(here, '../../target/debug/acm.exe');
export const SECRET = 'E2E-SECRET-VALUE';
/** 本物の claude を使うのは、ACM_TEST_REAL_CLI=1 で選んだときだけ(既定は代役) */
export const REAL_CLI = process.env.ACM_TEST_REAL_CLI === '1';
const STUB_JS = resolve(here, '../../crates/core/tests/cli_stub/stub.js');

export type Lang = 'ja' | 'en';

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
  const home = mkdtempSync(join(tmpdir(), 'acm-e2e-'));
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

/**
 * 代役の claude と copilot(crates/core/tests/cli_stub/stub.js)を偽 HOME の中に置き、acm.exe の PATH を
 * 「代役のフォルダー; node のフォルダー」だけにする。本物の CLI は見つからない。
 */
function stubPath(home: string): string {
  const bin = join(home, 'stub-bin');
  for (const name of ['claude', 'copilot']) {
    write(join(bin, 'node_modules/stub', `${name}.js`), readFileSync(STUB_JS, 'utf8'));
    write(join(bin, `${name}.cmd`), npmShim(`node_modules\\stub\\${name}.js`));
  }
  return [bin, dirname(process.execPath)].join(';');
}

export interface Acm {
  proc: ChildProcess;
  url: string;
}

/** acm.exe を偽 HOME で起動し、起動用の URL を受け取る */
export async function startAcm(home: string): Promise<Acm> {
  const env: NodeJS.ProcessEnv = { ...process.env, ACM_HOME: home };
  // 起動の失敗の文などを、テストを動かす人の環境に左右されないようにする(画面の言語は prefs.json とブラウザで決まる)
  delete env.ACM_LANG;
  if (!REAL_CLI) {
    // 大文字小文字の違う Path が残らないように、PATH は 1 つにする
    for (const k of Object.keys(env)) if (k.toUpperCase() === 'PATH') delete env[k];
    env.PATH = stubPath(home);
  }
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

/** プロセスが終わるまで待つ */
export function waitExit(proc: ChildProcess): Promise<void> {
  return new Promise<void>((ok) => (proc.exitCode !== null ? ok() : proc.on('exit', () => ok())));
}

/** 実物の CLI が PATH にあるか(無ければその e2e は飛ばす) */
export function onPath(name: string): boolean {
  return (process.env.PATH ?? '')
    .split(';')
    .some((d) => d && ['.exe', '.cmd'].some((ext) => existsSync(join(d, name + ext))));
}
