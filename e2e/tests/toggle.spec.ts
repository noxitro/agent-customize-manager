// 偽 HOME の acm.exe で、無効化の差分確認 → 適用 → バックアップから戻す、を画面で行う。
// 実 HOME には触れない(ACM_HOME を一時フォルダーにする)。
// プラグインの切り替えは、既定では代役の CLI(tests/cli_stub/stub.js)で行い、本物の CLI は起動しない
// (acm.exe の PATH を代役と node のフォルダーだけにする)。本物の claude で確かめるときは
// ACM_TEST_REAL_CLI=1 を付ける(偽 HOME に向けるが、ネットワークには出うる)。
import { expect, test, type Page } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.env.ACM_BIN ?? resolve(here, '../../target/debug/acm.exe');
const SECRET = 'E2E-SECRET-VALUE';
/** 本物の claude を使うのは、ACM_TEST_REAL_CLI=1 で選んだときだけ(既定は代役) */
const REAL_CLI = process.env.ACM_TEST_REAL_CLI === '1';
const STUB_JS = resolve(here, '../../crates/core/tests/cli_stub/stub.js');

function write(path: string, text: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

function makeHome(): string {
  const home = mkdtempSync(join(tmpdir(), 'acm-e2e-'));
  write(join(home, '.claude/skills/e2e-skill/SKILL.md'), '---\nname: e2e-skill\ndescription: E2E の skill\n---\nbody\n');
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
  return home;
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
 * 代役の claude と copilot(tests/cli_stub/stub.js)を偽 HOME の中に置き、acm.exe の PATH を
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

/** acm.exe を偽 HOME で起動し、起動用の URL を受け取る */
async function startAcm(home: string): Promise<{ proc: ChildProcess; url: string }> {
  const env: NodeJS.ProcessEnv = { ...process.env, ACM_HOME: home };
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

async function stopAcm(page: Page, proc: ChildProcess) {
  await page.getByRole('button', { name: '終了' }).click();
  await expect(page.getByRole('heading', { name: 'acm.exe を終了しました' })).toBeVisible();
  await new Promise<void>((ok) => (proc.exitCode !== null ? ok() : proc.on('exit', () => ok())));
}

let home = '';
let acm: { proc: ChildProcess; url: string } | null = null;

test.beforeEach(async () => {
  home = makeHome();
  acm = await startAcm(home);
});

test.afterEach(async () => {
  if (acm && acm.proc.exitCode === null) acm.proc.kill();
  acm = null;
  rmSync(home, { recursive: true, force: true });
});

test('skill: 差分を確かめて無効にし、バックアップから戻す', async ({ page }) => {
  const settings = join(home, '.claude/settings.json');
  const original = readFileSync(settings);
  await page.goto(acm!.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await expect(row).toBeVisible();

  // 一覧のスイッチ → 確認の画面
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「e2e-skill」を無効にする' })).toBeVisible();
  await expect(dialog.locator('.fhead .path')).toHaveText('~/.claude/settings.json');
  await expect(dialog.getByRole('rowheader', { name: 'skillOverrides.e2e-skill' })).toBeVisible();
  await expect(dialog.getByRole('cell', { name: '"off"' })).toBeVisible();
  await expect(dialog.getByText(/~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6}/)).toBeVisible();
  // まだ何も書いていない
  expect(readFileSync(settings)).toEqual(original);

  // 主ボタンの名前は操作の結論(「適用」は手順の名詞として見出しに残る)
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  await expect(row.getByText('無効', { exact: true })).toBeVisible();
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ model: 'sonnet', skillOverrides: { 'e2e-skill': 'off' } });

  // バックアップの一覧 → この変更の前に戻す → 確認 → 適用
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog');
  await expect(list.getByText('「e2e-skill」を Claude Code で無効にする')).toBeVisible();
  await list.getByRole('button', { name: 'この変更の前に戻す' }).first().click();
  await expect(page.getByRole('dialog').getByRole('heading', { name: 'バックアップから戻す' })).toBeVisible();
  await expect(page.getByRole('dialog').getByRole('rowheader', { name: 'skillOverrides.e2e-skill' })).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: '戻す', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('heading', { name: '適用しました' })).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: '閉じる' }).click();
  expect(readFileSync(settings)).toEqual(original);
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'true');

  await stopAcm(page, acm!.proc);
});

test('MCP: 値を伏せた差分で台帳へ退避し、詳細から有効に戻す', async ({ page }) => {
  const file = join(home, '.claude.json');
  const original = readFileSync(file);
  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /MCP/ }).click();
  const row = page.getByRole('row', { name: /e2e-srv/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('rowheader', { name: 'mcpServers.e2e-srv' })).toBeVisible();
  await expect(dialog.getByText('~/.acm/disabled/ledger.json', { exact: true })).toBeVisible();
  expect(await dialog.innerText()).not.toContain(SECRET);
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(row.getByText('無効(acm が退避)')).toBeVisible();
  expect(readFileSync(file, 'utf8')).not.toContain('e2e-srv');
  expect(await page.locator('body').innerText()).not.toContain(SECRET);

  // 詳細のハーネスの行のスイッチで戻す(キーボードで)
  await row.click();
  const sw = page.getByRole('complementary').getByRole('switch', { name: 'e2e-srv(Claude Code)' });
  await sw.focus();
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '「e2e-srv」を有効にする' })).toBeVisible();
  // 差分ができてから(確かめている間は「閉じる」だけ)
  await expect(dialog.getByRole('button', { name: '有効にする', exact: true })).toBeVisible();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  expect(readFileSync(file)).toEqual(original);

  await stopAcm(page, acm!.proc);
});

test('適用の直後に「元に戻す」で取り消し、検索で種類を移り、外からの変更は再読み込みで映る', async ({ page }) => {
  const settings = join(home, '.claude/settings.json');
  const original = readFileSync(settings);
  await page.goto(acm!.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  // 適用した後も、何が変わったかが残る
  await expect(dialog.locator('.effects')).toContainText('Claude Code');

  // 元に戻す → 戻す確認(差分)→ 適用(主ボタンも「元に戻す」)
  await dialog.getByRole('button', { name: '元に戻す' }).click();
  await expect(dialog.getByRole('heading', { name: '直前の変更を元に戻す' })).toBeVisible();
  await expect(dialog.getByRole('rowheader', { name: 'skillOverrides.e2e-skill' })).toBeVisible();
  await dialog.getByRole('button', { name: '元に戻す', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  // 戻す操作そのものには「元に戻す」を出さない
  await expect(dialog.getByRole('button', { name: '元に戻す' })).toHaveCount(0);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(readFileSync(settings)).toEqual(original);
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'true');

  // 検索は種類をまたいで件数を出し、ほかの種類へ移れる(移った先の行に焦点が移る)
  await page.getByRole('searchbox').fill('e2e-srv');
  await expect(page.getByRole('tab', { name: /MCP 1/ })).toBeVisible();
  await page.getByRole('button', { name: 'MCP の 1 件を見る' }).click();
  await expect(page.getByRole('row', { name: /e2e-srv/ })).toBeFocused();
  await page.getByRole('searchbox').fill('');
  await page.getByRole('tab', { name: /Skills/ }).click();

  // ほかのプログラムが無効にした → 再読み込みで一覧に映る
  writeFileSync(settings, JSON.stringify({ model: 'sonnet', skillOverrides: { 'e2e-skill': 'off' } }));
  await page.getByRole('button', { name: '再読み込み' }).click();
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'false');

  await stopAcm(page, acm!.proc);
});

test('キー操作: 数字で種類を開き、R で読み直す。検索欄と確認の画面では効かない。「見方」を開いて Esc で閉じる', async ({ page }) => {
  const settings = join(home, '.claude/settings.json');
  // 一覧の読み直し(GET /api/assets)の回数。R が効いたか・効かなかったかを確かめる
  const isList = (url: string) => new URL(url).pathname === '/api/assets';
  let lists = 0;
  page.on('request', (r) => {
    if (isList(r.url())) lists++;
  });
  await page.goto(acm!.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await expect(row).toBeVisible();
  const tab = (name: RegExp) => page.getByRole('tab', { name });
  await expect(tab(/MCP/)).toHaveAttribute('aria-keyshortcuts', '2');

  // 行の上で 2: MCP を開き、焦点は移った先の先頭の行へ
  await row.click();
  await page.keyboard.press('2');
  await expect(tab(/MCP/)).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[role="row"]:focus')).toContainText('e2e-');

  // タブの上で 4 と 1: 種類が替わり、焦点はタブのまま(矢印キーと同じ)
  await tab(/MCP/).focus();
  await page.keyboard.press('4');
  await expect(tab(/Commands/)).toHaveAttribute('aria-selected', 'true');
  await expect(tab(/Commands/)).toBeFocused();
  await page.keyboard.press('1');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await expect(tab(/Skills/)).toBeFocused();

  // 検索欄では数字は文字として入り、種類は替わらない
  const search = page.getByRole('searchbox');
  await search.focus();
  await page.keyboard.press('2');
  await expect(search).toHaveValue('2');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await search.fill('');

  // 行の上で R: 外からの変更が読み直しで映り、選んだ行は保たれる
  writeFileSync(settings, JSON.stringify({ model: 'sonnet', skillOverrides: { 'e2e-skill': 'off' } }));
  await row.click();
  const reread = page.waitForRequest((r) => isList(r.url()));
  await page.keyboard.press('r');
  await reread;
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'false');
  await expect(row).toHaveAttribute('aria-selected', 'true');

  // 確認の画面の上では効かない(背面は inert。Esc で閉じて開いた元のスイッチへ戻る)
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: '有効にする', exact: true })).toBeVisible();
  const before = lists;
  await page.keyboard.press('2');
  await page.keyboard.press('r');
  await page.waitForTimeout(300);
  expect(lists).toBe(before);
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(row.getByRole('switch')).toBeFocused();

  // 「見方」: 開くと見出しに焦点、焦点は箱の中を回り、数字は効かず、Esc で閉じて「見方」へ戻る
  const help = page.getByRole('button', { name: '見方' });
  await help.click();
  const sheet = page.getByRole('dialog', { name: '画面の見方' });
  await expect(sheet.getByRole('heading', { name: '画面の見方' })).toBeFocused();
  await expect(sheet.getByRole('rowheader', { name: 'R', exact: true })).toBeVisible();
  await page.keyboard.press('Tab');
  await expect(sheet.getByRole('button', { name: '閉じる' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(sheet.getByRole('button', { name: '閉じる' })).toBeFocused();
  await page.keyboard.press('2');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await expect(help).toBeFocused();
  // 「閉じる」でも同じく戻る
  await help.click();
  await sheet.getByRole('button', { name: '閉じる' }).click();
  await expect(sheet).toBeHidden();
  await expect(help).toBeFocused();

  await stopAcm(page, acm!.proc);
});

test('計画の後にファイルが変わったら、適用せずに作り直しを求める', async ({ page }) => {
  const settings = join(home, '.claude/settings.json');
  await page.goto(acm!.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: '無効にする', exact: true })).toBeVisible();
  // ほかのプログラムが書き換えた
  const changed = '{\n  "model": "opus"\n}\n';
  writeFileSync(settings, changed);
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible();
  await expect(dialog.getByText(/ほかのプログラムがファイルを書き換えました/)).toBeVisible();
  expect(readFileSync(settings, 'utf8')).toBe(changed);
  // 確かめ直すと、新しい内容で差分が出る
  await dialog.getByRole('button', { name: '確かめ直す' }).click();
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ model: 'opus', skillOverrides: { 'e2e-skill': 'off' } });
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await stopAcm(page, acm!.proc);
});

/** 実物の CLI が PATH にあるか(無ければその e2e は飛ばす) */
function onPath(name: string): boolean {
  return (process.env.PATH ?? '')
    .split(';')
    .some((d) => d && ['.exe', '.cmd'].some((ext) => existsSync(join(d, name + ext))));
}

test(`プラグイン: ${REAL_CLI ? '本物の' : '代役の'} claude を偽 HOME に向けて実行し、バックアップから戻す`, async ({ page }) => {
  test.skip(REAL_CLI && !onPath('claude'), 'claude が PATH にありません');
  test.setTimeout(180_000);
  // ディレクトリの marketplace から入れた user のプラグイン(偽 HOME の中だけ)
  const c = join(home, '.claude');
  const market = join(c, 'plugins/marketplaces/market');
  const install = join(c, 'plugins/cache/market/demo/1.0.0');
  write(join(install, '.claude-plugin/plugin.json'), '{"name":"demo","version":"1.0.0","description":"E2E のプラグイン"}');
  write(
    join(market, '.claude-plugin/marketplace.json'),
    JSON.stringify({ name: 'market', owner: { name: 'x' }, plugins: [{ name: 'demo', source: './plugins/demo', description: 'E2E' }] }),
  );
  write(
    join(c, 'plugins/installed_plugins.json'),
    JSON.stringify({ version: 2, plugins: { 'demo@market': [{ scope: 'user', installPath: install, version: '1.0.0', installedAt: '2026-01-01T00:00:00.000Z', lastUpdated: '2026-01-01T00:00:00.000Z' }] } }),
  );
  write(
    join(c, 'plugins/known_marketplaces.json'),
    JSON.stringify({ market: { source: { source: 'directory', path: market }, installLocation: market, lastUpdated: '2026-01-01T00:00:00.000Z' } }),
  );
  const settings = join(c, 'settings.json');
  write(settings, '{\n  "model": "sonnet",\n  "enabledPlugins": {\n    "demo@market": true\n  }\n}\n');

  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const row = page.getByRole('row', { name: /demo/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('.cmds code')).toHaveText('claude plugin disable demo@market --scope user --json');
  // 実際に起動するファイル(~ 表記)と、それを動かすプログラム。サーバーが runner を分けて返しても、
  // 1 つの文字列で返しても、同じ見た目になること
  if (REAL_CLI) await expect(dialog.locator('.cmds .resolved .path')).toContainText('claude');
  else await expect(dialog.locator('.cmds .resolved')).toHaveText(/~\/stub-bin\/node_modules\/stub\/claude\.js\(.+node\.exe で実行\)$/);
  await expect(dialog.getByText('予想(CLI が書き換えます)')).toBeVisible();
  // CLI の計画は、外部のプログラムを動かすことを主ボタンの名前で言う
  await dialog.getByRole('button', { name: 'CLI で無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 120_000 });
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(JSON.parse(readFileSync(settings, 'utf8')).enabledPlugins['demo@market']).toBe(false);
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'false');

  // 戻す計画には、どの資産がどう戻るかが出る
  await page.getByRole('button', { name: 'バックアップ' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'この変更の前に戻す' }).first().click();
  const restore = page.getByRole('dialog');
  await expect(restore.getByRole('heading', { name: 'バックアップから戻す' })).toBeVisible();
  await expect(restore.locator('.effects .an')).toContainText('demo');
  // CLI を使わずに設定ファイルを書き戻す、という注意
  await expect(restore.getByText(/設定ファイルを直接書き戻します/)).toBeVisible();
  await restore.getByRole('button', { name: '戻す', exact: true }).click();
  await expect(restore.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await restore.getByRole('button', { name: '閉じる' }).click();
  expect(JSON.parse(readFileSync(settings, 'utf8')).enabledPlugins['demo@market']).toBe(true);
  await stopAcm(page, acm!.proc);
});
