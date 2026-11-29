// 偽 HOME の acm.exe で、無効化の差分確認 → 適用 → バックアップから戻す、を画面で行う(日本語の画面)。
// 代役の CLI が失敗したときの表示(サーバーが分けて返した行・state・写しの場所・CLI の出力)も確かめる。
// 広い幅の一覧で、長い名前が 1 行で省かれ、行の高さが 1 種類であることも確かめる。
// 偽 HOME と acm.exe の起動・終了は support.ts(実 HOME には触れない。CLI は既定で代役)。
import { expect, test } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REAL_CLI, SECRET, addPlugin, cleanUp, makeHome, onPath, startAcm, stopAcm, write, type Acm } from './support';

let home = '';
let acm: Acm | null = null;

test.beforeEach(async () => {
  home = makeHome();
  acm = await startAcm(home);
});

test.afterEach(async () => {
  const proc = acm?.proc;
  acm = null;
  await cleanUp([proc], [home]);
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
  const apply = dialog.getByRole('button', { name: '有効にする', exact: true });
  await expect(apply).toBeVisible();
  const before = lists;
  await page.keyboard.press('2');
  await page.keyboard.press('r');
  await page.waitForTimeout(300);
  expect(lists).toBe(before);
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  // 見出しから Shift+Tab: 最後の操作(やめる)へ回り、Tab で最初の操作へ戻る(箱の外へ抜けない)
  await expect(dialog.locator('#cf-title')).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(dialog.getByRole('button', { name: 'やめる' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(apply).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(row.getByRole('switch')).toBeFocused();

  // 「見方」: 開くと見出しに焦点、焦点は箱の中を回り、数字は効かず、Esc で閉じて「見方」へ戻る
  const help = page.getByRole('button', { name: '見方' });
  await help.click();
  const sheet = page.getByRole('dialog', { name: '画面の見方' });
  await expect(sheet.getByRole('heading', { name: '画面の見方' })).toBeFocused();
  await expect(sheet.getByRole('rowheader', { name: 'R', exact: true })).toBeVisible();
  // 操作は近道のスイッチと「閉じる」の 2 つ。Tab は 2 つの間を回る
  const keysSwitch = sheet.getByRole('switch', { name: '1 文字キーの近道を使う' });
  await page.keyboard.press('Tab');
  await expect(keysSwitch).toBeFocused();
  await expect(keysSwitch).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('Tab');
  await expect(sheet.getByRole('button', { name: '閉じる' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(keysSwitch).toBeFocused();
  await page.keyboard.press('2');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await expect(help).toBeFocused();
  // 見出しから Shift+Tab: body へ抜けず、最後の操作(閉じる)へ回る
  await help.click();
  await expect(sheet.getByRole('heading', { name: '画面の見方' })).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(sheet.getByRole('button', { name: '閉じる' })).toBeFocused();
  // 背景(箱の外の覆い)を押しても、焦点は箱の中に戻り、Esc で閉じて「見方」へ戻る
  await page.mouse.click(8, 8);
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'))).toBe(true);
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

test('広い幅(1100px・1280px)の一覧: 長い名前は 1 行で「…」で省き、全文は title に出す。行の高さは 1 種類', async ({ page }) => {
  // 名前の列が最も狭くなる幅(130px)で、1 行に入らない名前の skill を足す
  const long = 'a-skill-with-a-rather-long-name-for-the-list';
  const skill = (name: string, description: string) =>
    write(join(home, `.claude/skills/${name}/SKILL.md`), `---\nname: ${name}\ndescription: ${description}\n---\nbody\n`);
  skill(long, 'Long name');
  skill('tiny', 'Short name');
  await page.setViewportSize({ width: 1100, height: 900 });
  await page.goto(acm!.url);
  for (const width of [1100, 1280]) {
    await page.setViewportSize({ width, height: 900 });
    const cell = page.getByRole('row', { name: new RegExp(long) }).getByRole('gridcell').first();
    await expect(cell).toHaveText(long);
    await expect(cell).toHaveAttribute('title', long);
    const heights = await page
      .locator('[role="row"]:not(.head)')
      .evaluateAll((rows) => rows.map((r) => Math.round(r.getBoundingClientRect().height * 10) / 10));
    expect(heights.length, `${width}px`).toBe(3);
    expect(new Set(heights).size, `${width}px: ${heights.join(', ')}`).toBe(1);
    // 名前は本当に列に入りきらず、省いている(比べた高さに意味がある)
    expect(await cell.evaluate((el) => el.scrollWidth > el.clientWidth), `${width}px`).toBe(true);
  }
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
  await expect(dialog.getByText(/計画の後に変わりました/)).toBeVisible();
  expect(readFileSync(settings, 'utf8')).toBe(changed);
  // 確かめ直すと、新しい内容で差分が出る
  await dialog.getByRole('button', { name: '確かめ直す' }).click();
  await dialog.getByRole('button', { name: '無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ model: 'opus', skillOverrides: { 'e2e-skill': 'off' } });
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await stopAcm(page, acm!.proc);
});

test(`プラグイン: ${REAL_CLI ? '本物の' : '代役の'} claude を偽 HOME に向けて実行し、バックアップから戻す`, async ({ page }) => {
  test.skip(REAL_CLI && !onPath('claude'), 'claude が PATH にありません');
  test.setTimeout(180_000);
  // ディレクトリの marketplace から入れた user のプラグイン(偽 HOME の中だけ)
  const settings = addPlugin(home, 'E2E のプラグイン');

  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const row = page.getByRole('row', { name: /demo/ });
  await row.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('.cmds code')).toHaveText('claude plugin disable demo@market --scope user --json');
  // 実際に起動するファイル(~ 表記)と、それを動かすプログラム。サーバーが runner を分けて返しても、
  // 1 つの文字列で返しても、同じ見た目になること
  if (REAL_CLI) await expect(dialog.locator('.cmds .resolved .path').first()).toContainText('claude');
  else await expect(dialog.locator('.cmds .resolved').first()).toHaveText(/~\/stub-bin\/node_modules\/stub\/claude\.js\(.+node\.exe で実行\)$/);
  // 切り替えも、更新と同じく acm の空のフォルダー(~/.acm/run)で CLI を動かす
  await expect(dialog.locator('.cmds .resolved').filter({ hasText: '作業フォルダー' }).locator('.path')).toHaveText('~/.acm/run');
  await expect(
    dialog.getByText('作業フォルダーは、acm が用意した空のフォルダーです(どのプロジェクトのフォルダーでも CLI を動かさないため)。', { exact: true }),
  ).toBeVisible();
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

test('プラグイン: 代役の CLI が失敗したら、サーバーの文・写しの場所・CLI の出力を分けて出し、設定は変えない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI の失敗で確かめる');
  test.setTimeout(120_000);
  // 名前が fail で始まるプラグインでは、代役の CLI はユーザーフォルダーを含む出力を出して 1 で終わる
  const settings = addPlugin(home, 'E2E のプラグイン', 'fail-demo');
  const before = readFileSync(settings);
  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  await page.getByRole('row', { name: /fail-demo/ }).getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'CLI で無効にする', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible({ timeout: 60_000 });
  const alert = dialog.getByRole('alert');
  await expect(alert.locator('p').first()).toHaveText(
    'claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins.fail-demo@market が求めた状態になっていません。',
  );
  await expect(alert.getByText('acm は元に戻していません。', { exact: true })).toBeVisible();
  await expect(alert.getByText(/^書き換える前の設定は ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6} にあります。$/)).toBeVisible();
  await expect(alert.getByText('CLI の出力', { exact: true })).toBeVisible();
  const out = alert.locator('code.out');
  await expect(out).toHaveText('error: could not change "fail-demo@market" (see C:\\Users\\<user>\\AppData\\log.txt)');
  expect(await out.innerText()).not.toContain('someone');
  await expect(dialog.getByRole('button', { name: '確かめ直す' })).toHaveCount(0);
  expect(readFileSync(settings)).toEqual(before);

  // 「バックアップを開く」: 一覧が開き、いまの切り替えの記録が並ぶ
  await dialog.getByRole('button', { name: 'バックアップを開く' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  await expect(list.getByText('「fail-demo」を Claude Code で無効にする', { exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();
  await stopAcm(page, acm!.proc);
});
