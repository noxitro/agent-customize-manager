// 偽 HOME の acm.exe で、無効化の差分確認 → 適用 → バックアップから戻す、を画面で行う。
// 実 HOME には触れない(ACM_HOME を一時フォルダーにする)。
import { expect, test, type Page } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.env.ACM_BIN ?? resolve(here, '../../target/debug/acm.exe');
const SECRET = 'E2E-SECRET-VALUE';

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

/** acm.exe を偽 HOME で起動し、起動用の URL を受け取る */
async function startAcm(home: string): Promise<{ proc: ChildProcess; url: string }> {
  const proc = spawn(exe, ['--no-browser', '--idle-timeout-secs', '600'], {
    env: { ...process.env, ACM_HOME: home },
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

  await dialog.getByRole('button', { name: '適用', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  await expect(row.getByText('無効', { exact: true })).toBeVisible();
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ model: 'sonnet', skillOverrides: { 'e2e-skill': 'off' } });

  // バックアップの一覧 → この時点に戻す → 確認 → 適用
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog');
  await expect(list.getByText('「e2e-skill」を Claude Code で無効にする')).toBeVisible();
  await list.getByRole('button', { name: 'この時点に戻す' }).first().click();
  await expect(page.getByRole('dialog').getByRole('heading', { name: 'バックアップから戻す' })).toBeVisible();
  await expect(page.getByRole('dialog').getByRole('rowheader', { name: 'skillOverrides.e2e-skill' })).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: '適用', exact: true }).click();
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
  await dialog.getByRole('button', { name: '適用', exact: true }).click();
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
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  expect(readFileSync(file)).toEqual(original);

  await stopAcm(page, acm!.proc);
});

test('計画の後にファイルが変わったら、適用せずに作り直しを求める', async ({ page }) => {
  const settings = join(home, '.claude/settings.json');
  await page.goto(acm!.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: '適用', exact: true })).toBeVisible();
  // ほかのプログラムが書き換えた
  const changed = '{\n  "model": "opus"\n}\n';
  writeFileSync(settings, changed);
  await dialog.getByRole('button', { name: '適用', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible();
  await expect(dialog.getByText(/ほかのプログラムがファイルを書き換えました/)).toBeVisible();
  expect(readFileSync(settings, 'utf8')).toBe(changed);
  // 作り直すと、新しい内容で差分が出る
  await dialog.getByRole('button', { name: '作り直す' }).click();
  await dialog.getByRole('button', { name: '適用', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ model: 'opus', skillOverrides: { 'e2e-skill': 'off' } });
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await stopAcm(page, acm!.proc);
});
