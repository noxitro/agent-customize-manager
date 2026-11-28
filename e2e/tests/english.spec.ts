// 英語の画面(prefs.json の lang が en、ブラウザも en-US)で、切り替え・元に戻す・バックアップから戻す・
// 計画の後の書き換え・代役の CLI のプラグイン(成功と失敗)を通し、どの段階でも日本語が出ないことを確かめる。
// サーバーの文(切り替えられない理由・補足・失敗の詳細・ハーネスの読み取りエラー・バックアップの題名)も
// 英語で出ること。
// 偽 HOME の文は ASCII だけで書く。例外は、形の分からない古いバックアップの題名(保存された文のまま出る)と、
// 言語の切り替えの「日本語」(lang="ja" の自称)と、translate="no" の識別子・パスだけ。
import { expect, test, type Locator, type Page } from '@playwright/test';
import { readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REAL_CLI, addOldBackup, addPlugin, makeHome, startAcm, stopAcm, write, type Acm } from './support';

test.use({ locale: 'en-US' });

/** 形の分からない古い題名(英語の画面でも保存された文のまま出る) */
const HAND_TITLE = '手で書いた題名';
const JAPANESE = /[　-ヿ㐀-䶿一-鿿＀-￯]|\[object Object\]/;

/**
 * 画面の文(body の下の文字すべてと、title・aria-label・placeholder・alt の値)に、日本語と
 * [object Object] が無いことを確かめる。translate="no" と lang="ja" の中、古い題名は除く。
 * 文字は hidden の中(たたんだ通知の箇条など)もたどる。
 */
async function noJapanese(page: Page, stage: string) {
  const found = await page.evaluate((hand) => {
    const skip = (el: Element | null) => !!el?.closest('[translate="no"], [lang="ja"]');
    const out: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if (skip(n.parentElement) || n.parentElement?.closest('script, style')) continue;
      const s = (n.textContent ?? '').replaceAll(hand, '').trim();
      if (s) out.push(s);
    }
    const attrs = ['title', 'aria-label', 'placeholder', 'alt'];
    for (const el of document.querySelectorAll(attrs.map((a) => `[${a}]`).join(', '))) {
      if (skip(el)) continue;
      for (const a of attrs) {
        const v = el.getAttribute(a)?.replaceAll(hand, '').trim();
        if (v) out.push(`[${a}] ${v}`);
      }
    }
    return out;
  }, HAND_TITLE);
  const bad = found.filter((s) => JAPANESE.test(s));
  expect(bad, `${stage}: Japanese on the screen`).toEqual([]);
  // 何も拾えていない検査は通さない
  expect(found.length, `${stage}: nothing read`).toBeGreaterThan(5);
}

/** バックアップの一覧で、題名が title の記録の「この変更の前に戻す」(同じ題名が複数あれば先頭) */
function restoreButton(list: Locator, title: string): Locator {
  return list
    .locator('ol.list > li')
    .filter({ has: list.page().getByText(title, { exact: true }) })
    .first()
    .getByRole('button', { name: 'Restore to before this change' });
}

let home = '';
let acm: Acm | null = null;
let settings = '';

test.beforeEach(async () => {
  home = makeHome({ ascii: true, lang: 'en' });
  // Strata の skill(acm はまだ切り替えない。理由はサーバーの文)
  write(join(home, '.dsh/skills/dsh-skill/SKILL.md'), '---\nname: dsh-skill\ndescription: Strata skill\n---\nbody\n');
  // 以前の版の acm が書いたバックアップ: 切り替えの題名、戻す操作の題名、どちらでもない題名
  const old = join(home, 'old-notes/x.txt');
  addOldBackup(home, '20260101-000000-000001', '「old-skill」を Claude Code で無効にする', old);
  addOldBackup(home, '20260101-000000-000002', 'バックアップから戻す: 「old-srv」を Claude Code・Codex で有効にする', old);
  addOldBackup(home, '20260101-000000-000003', HAND_TITLE, old);
  settings = addPlugin(home, 'E2E plugin');
  // 読めない Codex の設定: 一覧の上に読み取りエラーの通知(サーバーの文)が出る。Codex は ~/.claude/skills を
  // 読まないので、Claude Code の流れ(計画・バックアップの題名)には触れない(~/.copilot を作ると Copilot が
  // ~/.claude/skills を共有して読み、題名が変わる)
  write(join(home, '.codex/config.toml'), 'model = [\n');
  acm = await startAcm(home);
});

test.afterEach(async () => {
  if (acm && acm.proc.exitCode === null) acm.proc.kill();
  acm = null;
  rmSync(home, { recursive: true, force: true });
});

test('英語の画面: 切り替え・元に戻す・バックアップ・計画の後の変更・CLI のプラグインで日本語が出ない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI の出力で確かめる');
  test.setTimeout(120_000);
  await page.goto(acm!.url);
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await expect(row).toBeVisible();
  // 読み取りエラーの通知(たたんだ箇条にサーバーの文。hidden の中も確かめる)と、検索欄の placeholder
  await expect(page.locator('.notice')).toBeVisible();
  await expect(page.locator('#harness-errors li')).toContainText(/config\.toml/);
  await expect(page.getByRole('searchbox')).toHaveAttribute('placeholder', /\S/);
  await noJapanese(page, 'list');

  // 「How to read」(見方)も英語で出る。Esc で閉じる
  await page.getByRole('button', { name: 'How to read' }).click();
  const sheet = page.getByRole('dialog', { name: 'How to read this screen' });
  await expect(sheet.getByRole('heading', { name: 'How to read this screen' })).toBeFocused();
  await expect(sheet.getByRole('switch', { name: 'Use single-key shortcuts' })).toHaveAttribute('aria-checked', 'true');
  await noJapanese(page, 'how to read');
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();

  // 切り替えられない理由(サーバーの文)は、スイッチの title で英語に
  await expect(page.getByRole('row', { name: /dsh-skill/ }).getByRole('switch')).toHaveAttribute('title', /acm cannot switch Strata yet/);

  // 無効にする(主ボタンは Disable)
  const dialog = page.getByRole('dialog');
  await row.getByRole('switch').click();
  await expect(dialog.getByRole('heading', { name: 'Disable “e2e-skill”' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Disable', exact: true })).toBeVisible();
  await noJapanese(page, 'disable plan');
  await dialog.getByRole('button', { name: 'Disable', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await noJapanese(page, 'disabled');

  // 直後の Undo → 戻す確認 → Undo
  await dialog.getByRole('button', { name: 'Undo' }).click();
  await expect(dialog.getByRole('heading', { name: 'Undo the last change' })).toBeVisible();
  await expect(dialog.getByRole('rowheader', { name: 'skillOverrides.e2e-skill' })).toBeVisible();
  await noJapanese(page, 'undo plan');
  await dialog.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'true');

  // もう一度無効にして、バックアップの一覧から戻す
  await row.getByRole('switch').click();
  await dialog.getByRole('button', { name: 'Disable', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await page.getByRole('button', { name: 'Backups' }).click();
  const list = page.getByRole('dialog');
  await expect(list.getByText('Disable “e2e-skill” in Claude Code').first()).toBeVisible();
  // 以前の版の題名: 形の分かるものは英語に、分からないものは保存された文のまま
  await expect(list.getByText('Disable “old-skill” in Claude Code', { exact: true })).toBeVisible();
  await expect(list.getByText('Restore from backup: Enable “old-srv” in Claude Code, Codex', { exact: true })).toBeVisible();
  await expect(list.getByText(HAND_TITLE, { exact: true })).toBeVisible();
  await noJapanese(page, 'backups');
  // 同じ秒のバックアップは並びが決まらないので、題名で選ぶ
  await restoreButton(list, 'Disable “e2e-skill” in Claude Code').click();
  await expect(dialog.getByRole('heading', { name: 'Restore from backup' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Restore', exact: true })).toBeVisible();
  await noJapanese(page, 'restore plan');
  await dialog.getByRole('button', { name: 'Restore', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'true');

  // 計画の後にほかのプログラムが書き換えた: サーバーの英語の行(見出し)と、UI の「何も書いていない」
  const claudeSettings = join(home, '.claude/settings.json');
  await row.getByRole('switch').click();
  await expect(dialog.getByRole('button', { name: 'Disable', exact: true })).toBeVisible();
  const changed = JSON.parse(readFileSync(claudeSettings, 'utf8'));
  changed.model = 'opus';
  writeFileSync(claudeSettings, JSON.stringify(changed, null, 2) + '\n');
  await dialog.getByRole('button', { name: 'Disable', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Could not apply' })).toBeVisible();
  await expect(dialog.getByText('~/.claude/settings.json changed after the plan was made.', { exact: true })).toBeVisible();
  await expect(dialog.getByText('Nothing was written.', { exact: true })).toBeVisible();
  await noJapanese(page, 'stale');
  await dialog.getByRole('button', { name: 'Check again' }).click();
  await dialog.getByRole('button', { name: 'Disable', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();

  // 有効に戻す(主ボタンは Enable)
  await row.getByRole('switch').click();
  await expect(dialog.getByRole('heading', { name: 'Enable “e2e-skill”' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Enable', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.getByRole('switch')).toHaveAttribute('aria-checked', 'true');

  // 代役の CLI のプラグイン: 実行するファイルと、それを動かすプログラム(run by …)
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const plugin = page.getByRole('row', { name: /demo/ });
  await plugin.getByRole('switch').click();
  await expect(dialog.locator('.cmds code')).toHaveText('claude plugin disable demo@market --scope user --json');
  await expect(dialog.locator('.cmds .resolved')).toHaveText(/~\/stub-bin\/node_modules\/stub\/claude\.js \(run by .+node\.exe\)$/);
  await noJapanese(page, 'cli plan');
  await dialog.getByRole('button', { name: 'Disable with the CLI', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible({ timeout: 60_000 });
  await noJapanese(page, 'cli applied');
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(JSON.parse(readFileSync(settings, 'utf8')).enabledPlugins['demo@market']).toBe(false);

  // CLI の切り替えを戻す計画には、CLI を使わずに書き戻すという英語の注意
  await page.getByRole('button', { name: 'Backups' }).click();
  await restoreButton(list, 'Disable “demo” in Claude Code').click();
  await expect(dialog.getByRole('heading', { name: 'Restore from backup' })).toBeVisible();
  await expect(dialog.getByText(/it writes the settings files back directly/)).toBeVisible();
  await noJapanese(page, 'cli restore plan');
  await dialog.getByRole('button', { name: 'Restore', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(JSON.parse(readFileSync(settings, 'utf8')).enabledPlugins['demo@market']).toBe(true);

  await stopAcm(page, acm!.proc, 'en');
});

test('英語の画面: 代役の CLI が失敗したら、何が起きたか・acm がどうしたか・写しの場所・CLI の出力を分けて出す', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI の失敗で確かめる');
  test.setTimeout(120_000);
  // 名前が fail で始まるプラグインでは、代役の CLI はユーザーフォルダーを含む出力を出して 1 で終わる
  addPlugin(home, 'E2E plugin', 'fail-demo');
  const before = readFileSync(settings);
  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  await page.getByRole('row', { name: /fail-demo/ }).getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Disable with the CLI', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Could not apply' })).toBeVisible({ timeout: 60_000 });
  const alert = dialog.getByRole('alert');
  // 何が起きたか(サーバーの行)→ acm がどうしたか(state)→ 書き換える前の写しの場所(backup)→ CLI の出力
  await expect(alert.locator('p').first()).toHaveText(
    'Ran claude (exit code 1), but enabledPlugins.fail-demo@market in ~/.claude/settings.json is not in the requested state.',
  );
  await expect(alert.getByText('acm has not undone anything.', { exact: true })).toBeVisible();
  await expect(alert.getByText(/^The settings from before the change are in ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6}\.$/)).toBeVisible();
  await expect(alert.getByText('CLI output', { exact: true })).toBeVisible();
  // CLI の出力はそのまま(訳さない)。ユーザーフォルダーの名前は伏せてある
  const out = alert.locator('code.out');
  await expect(out).toHaveText('error: could not change "fail-demo@market" (see C:\\Users\\<user>\\AppData\\log.txt)');
  expect(await out.innerText()).not.toContain('someone');
  // 作り直せば通る失敗ではないので「Check again」は無く、写しがあるので「Open Backups」がある
  await expect(dialog.getByRole('button', { name: 'Check again' })).toHaveCount(0);
  await noJapanese(page, 'cli failed');
  // 設定ファイルは変わっていない(CLI が失敗し、acm も書いていない)
  expect(readFileSync(settings)).toEqual(before);

  // 「Open Backups」: 一覧が開き、いまの切り替えの記録が並ぶ
  await dialog.getByRole('button', { name: 'Open Backups' }).click();
  const list = page.getByRole('dialog', { name: 'Backups' });
  await expect(list.getByRole('heading', { name: 'Backups' })).toBeVisible();
  await expect(list.getByText('Disable “fail-demo” in Claude Code', { exact: true })).toBeVisible();
  await noJapanese(page, 'backups after the cli failed');
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();

  await stopAcm(page, acm!.proc, 'en');
});
