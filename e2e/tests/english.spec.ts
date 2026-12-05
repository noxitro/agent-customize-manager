// 英語の画面(prefs.json の lang が en、ブラウザも en-US)で、切り替え・元に戻す・バックアップから戻す・
// 計画の後の書き換え・代役の CLI のプラグイン(成功と失敗)を通し、どの段階でも日本語が出ないことを確かめる。
// サーバーの文(切り替えられない理由・補足・失敗の詳細・ハーネスの読み取りエラー・バックアップの題名)も
// 英語で出ること。
// 偽 HOME の文は ASCII だけで書く。例外は、形の分からない古いバックアップの題名(保存された文のまま出る)と、
// 言語の切り替えの「日本語」(lang="ja" の自称)と、translate="no" の識別子・パスだけ。
// 更新(P5 の段 1)の画面も通す: 確認・札・詳細・確認の画面・適用・バックアップから戻す・回数の上限・接続の失敗。
// 段 2 の git の更新(断る理由・確認の画面・早送り・git が止めた失敗・reset --keep の取り消し)も通す。
// 段 3 の公式の CLI でのプラグインの更新(確認の画面・更新した・すでに最新・承認の要るコマンド・Copilot の片付け・
// 戻せない記録)も、代役の CLI で通す。
// marketplace の管理(段 M。パネル・追加のフォーム・入力の誤り・確認の画面・適用・削除・Copilot への問い合わせ・
// Copilot の依存の拒否・戻せない記録・掲載の絞り込み)も、代役の CLI で通す。
// GitHub は 127.0.0.1 の代役(どのテストの acm.exe も ACM_TEST_GITHUB_BASE でそこへ向ける)。git の作業ツリーは
// 偽 HOME の中で、リモートは偽 HOME の中の bare リポジトリ(準備の git は隔離した環境で動かす)。
import { expect, test, type Locator, type Page } from '@playwright/test';
import { readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  GitSetup,
  GitTree,
  GithubStandIn,
  REAL_CLI,
  Repo,
  addClaudeUpdatable,
  addClaudeMarket,
  addCopilotConfigMarket,
  addCopilotMarket,
  addCopilotUpdatable,
  addGitSkill,
  addMarketFolder,
  addOldBackup,
  addPlugin,
  cleanUp,
  cliCalls,
  installSkill,
  lockEntry,
  lockFile,
  makeHome,
  rateLimited,
  skillMd,
  startAcm,
  stopAcm,
  treePath,
  write,
  writeLock,
  type Acm,
} from './support';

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
let gh: GithubStandIn;
let git: GitSetup | null = null;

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
  gh = await GithubStandIn.start();
  git = GitSetup.create(home);
  acm = await startAcm(home, { github: gh.base });
});

test.afterEach(async () => {
  const proc = acm?.proc;
  acm = null;
  await gh.stop();
  git?.dispose();
  git = null;
  await cleanUp([proc], [home]);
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
  await expect(dialog.locator('.cmds .resolved').first()).toHaveText(/~\/stub-bin\/node_modules\/stub\/claude\.js \(run by .+node\.exe\)$/);
  await expect(dialog.locator('.cmds .resolved').filter({ hasText: 'Working folder' }).locator('.path')).toHaveText('~/.acm/run');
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

// ---- 更新(P5 の段 1) ------------------------------------------------------------------------

const SLUG = 'o/r';
const OLD = 'a1'.repeat(20);
const NEW = 'b2'.repeat(20);

/** skills ツールが o/r から入れた pdf(old の版)。代役は now を既定の枝として公開する */
function lockSkill(): { old: Repo; now: Repo } {
  const old = new Repo().with('skills/pdf/SKILL.md', skillMd('pdf', 'v1')).with('skills/pdf/run.py', 'print(1)\n');
  const now = old.with('skills/pdf/SKILL.md', skillMd('pdf', 'v2')).with('skills/pdf/run.py', 'print(2)\n').with('skills/pdf/extra.md', 'new\n');
  gh.publish(SLUG, old, OLD);
  gh.publish(SLUG, now, NEW);
  installSkill(home, 'pdf', old, 'skills/pdf');
  writeLock(home, { pdf: lockEntry(SLUG, 'skills/pdf', old.folderSha('skills/pdf')) });
  return { old, now };
}

const said = (page: Page) => page.locator('p.vh[role="status"]');
const short = (sha: string) => sha.slice(0, 7);
const checkAll = (page: Page) => page.getByRole('banner').getByRole('button', { name: /^(Check for updates|Checking…)$/ });
const updRow = (detail: Locator, name: string) => detail.locator('dl.sub.upd > dt', { hasText: name }).locator('+ dd');

test('英語の画面: 更新の確認・札・詳細・確認の画面・適用・バックアップから戻す・回数の上限で日本語が出ない', async ({ page }) => {
  test.setTimeout(120_000);
  lockSkill();
  // 手元で書き換えたファイル(上書きの注意が出る)
  writeFileSync(join(home, '.agents/skills/pdf/run.py'), 'print(1)  # mine\n');
  const gs = git ? addGitSkill(home, git) : null;
  if (!gs) test.info().annotations.push({ type: 'note', description: 'git が見つからないため、git の作業ツリーの部分は飛ばした' });
  await page.goto(acm!.url);
  const pdf = page.getByRole('row', { name: /^pdf\b/ });
  await expect(pdf).toBeVisible();
  await expect(page.getByText('Updates not checked', { exact: true })).toBeVisible();
  await noJapanese(page, 'list before a check');

  // 全体の確認: 知らせ・札・確認の日時
  await checkAll(page).click();
  await expect(said(page)).toHaveText(gs ? 'Checked: 2 outdated.' : 'Checked: 1 outdated.');
  await expect(pdf.getByText('Outdated', { exact: true })).toBeVisible();
  await expect(page.getByText(/^Updates checked: /)).toBeVisible();
  await noJapanese(page, 'list after a check');

  // 詳細の「Updates」の表(ロックの skill と、git の作業ツリーの skill)
  const detail = page.getByRole('complementary');
  await pdf.click();
  await expect(detail.getByText('A newer version is available', { exact: true })).toBeVisible();
  await expect(updRow(detail, 'Method')).toContainText('Lock file of the skills tool (GitHub)');
  await expect(detail.getByRole('button', { name: 'Update', exact: true })).toBeVisible();
  await noJapanese(page, 'detail of a lock skill');
  if (gs) {
    // 段 2 からは acm が git で更新する(理由は出ない)。英語の git の流れは下の git のテストで通す
    await page.getByRole('row', { name: /^gs\b/ }).click();
    await expect(updRow(detail, 'Method')).toContainText('git working tree');
    await expect(updRow(detail, 'Reason')).toHaveCount(0);
    await expect(detail.getByRole('button', { name: 'Update with git', exact: true })).toBeVisible();
    await noJapanese(page, 'detail of a git skill');
    await pdf.click();
  }

  // 確認の画面(手元で変えたファイルの上書きの注意)→ 適用
  await detail.getByRole('button', { name: 'Update', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Update “pdf”' })).toBeVisible();
  const apply = dialog.getByRole('button', { name: 'Update', exact: true });
  await expect(apply).toBeVisible();
  await expect(dialog.locator('.folder .warn li')).toHaveText(['run.py']);
  await noJapanese(page, 'update plan');
  await apply.click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await noJapanese(page, 'updated');
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(readFileSync(join(home, '.agents/skills/pdf/run.py'), 'utf8')).toBe('print(2)\n');

  // バックアップの一覧(種類は Update)→ この変更の前に戻す
  await page.getByRole('button', { name: 'Backups' }).click();
  const list = page.getByRole('dialog', { name: 'Backups' });
  const entry = list.locator('ol.list > li').filter({ has: page.getByText('Update “pdf”', { exact: true }) });
  await expect(entry.locator('.kind')).toHaveText('Update');
  await noJapanese(page, 'backups with an update');
  await entry.getByRole('button', { name: 'Restore to before this change' }).click();
  await expect(dialog.getByRole('heading', { name: 'Restore from backup' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Restore', exact: true })).toBeVisible();
  await noJapanese(page, 'restore plan of an update');
  await dialog.getByRole('button', { name: 'Restore', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(readFileSync(join(home, '.agents/skills/pdf/run.py'), 'utf8')).toBe('print(1)  # mine\n');

  // 回数の上限: 初めて問い合わせる取得元が上限で答えた(o/r は 5 分のあいだ使い回すので問い合わせない)
  const zed = new Repo().with('skills/zed/SKILL.md', skillMd('zed', 'v1'));
  installSkill(home, 'zed', zed, 'skills/zed');
  const lock = JSON.parse(readFileSync(lockFile(home), 'utf8'));
  writeLock(home, { ...lock.skills, zed: lockEntry('z/limited', 'skills/zed', zed.folderSha('skills/zed')) });
  gh.set(treePath('z/limited', 'HEAD'), rateLimited(30));
  await checkAll(page).click();
  const notice = page.locator('.notice').filter({ hasText: 'Could not check for updates' });
  await expect(notice.locator('.notice-title')).toHaveText('Could not check for updates: zed');
  await expect(notice.locator('.notice-rate')).toHaveText(/^GitHub requests left: 0 \(resets at .*\d{2}:\d{2}\)$/);
  await page.getByRole('row', { name: /^zed\b/ }).click();
  await expect(updRow(detail, 'Checked').locator('.failed')).toHaveText('Could not check');
  await expect(updRow(detail, 'Checked').locator('.why')).toHaveText('GitHub’s rate limit is used up');
  await noJapanese(page, 'rate limited check');
  expect(gh.asked(treePath(SLUG, 'HEAD'))).toBe(1);

  await stopAcm(page, acm!.proc, 'en');
});

test('英語の画面: git の更新(断る理由・確認の画面・早送り・git が止めた失敗・バックアップから取り消す)で日本語が出ない', async ({ page }) => {
  test.skip(!git, 'git が見つからない');
  test.setTimeout(120_000);
  const tree = GitTree.create(home, git!, ['gs', 'gs2']);
  const from = tree.head();
  tree.upstream({ 'skills/gs/SKILL.md': skillMd('gs', 'v2'), 'skills/gs/notes.log': 'theirs\n' }, 'gs: v2 with notes');
  const to = tree.upstream({ 'skills/gs2/SKILL.md': skillMd('gs2', 'v2'), 'README.md': 'the tree, v2\n' }, 'gs2: v2, and the readme');
  const skillFile = join(tree.work, 'skills/gs/SKILL.md');
  await page.goto(acm!.url);
  const gs = page.getByRole('row', { name: /^gs\b/ });
  await gs.click();
  const detail = page.getByRole('complementary');
  await detail.getByRole('button', { name: 'Check for updates' }).click();
  await expect(said(page)).toHaveText('“gs” has a newer version.');
  const update = detail.getByRole('button', { name: 'Update with git', exact: true });
  await expect(update).toBeFocused();
  await noJapanese(page, 'detail of an outdated git skill');

  // 未コミットの変更: 計画は断り、そのファイルを別の欄に並べる
  writeFileSync(skillFile, 'changed here\n');
  await update.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'This update cannot be made' })).toBeVisible();
  const alert = dialog.getByRole('alert');
  await expect(alert.locator('p').first()).toHaveText('acm does not update it because tracked files have uncommitted changes.');
  await expect(alert.getByText('Files with uncommitted changes:', { exact: true })).toBeVisible();
  await noJapanese(page, 'git plan refused');
  await dialog.getByRole('button', { name: 'Close' }).click();
  git!.run(tree.work, ['checkout', '-q', '--', 'skills/gs/SKILL.md']);

  // 無視したファイルが、上流が足すファイルの場所にある: git は早送りせずに止まる
  write(join(tree.work, '.git/info/exclude'), 'notes.log\n');
  const mine = join(tree.work, 'skills/gs/notes.log');
  writeFileSync(mine, 'mine\n');
  await update.click();
  await expect(dialog.getByRole('heading', { name: 'Update the repository of “gs” with git' })).toBeVisible();
  await dialog.getByRole('button', { name: 'List of files' }).click();
  await noJapanese(page, 'git update plan');
  await dialog.getByRole('button', { name: 'Update with git', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Could not apply' })).toBeVisible();
  await expect(alert.locator('p').first()).toHaveText(
    'git stopped without fast-forwarding because it would overwrite files that are not tracked (ignored ones included). Nothing changed.',
  );
  await expect(alert.getByText(/^The record of the previous commit is in ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6}\.$/)).toBeVisible();
  await expect(alert.getByText('git output', { exact: true })).toBeVisible();
  await noJapanese(page, 'fast-forward that git stopped');
  await dialog.getByRole('button', { name: 'Close' }).click();
  rmSync(mine);

  // 早送り → バックアップの一覧 → reset --keep で取り消す
  await update.click();
  await expect(dialog.getByRole('heading', { name: 'Update the repository of “gs” with git' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Update with git', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await expect(dialog.locator('.msg.ok')).toHaveText(/^The record of the previous commit is in ~\/\.acm\/backups\/.+\.$/);
  await noJapanese(page, 'git update applied');
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(tree.head()).toBe(to);
  await page.getByRole('button', { name: 'Backups' }).click();
  const list = page.getByRole('dialog', { name: 'Backups' });
  // 新しい順: 先頭が適用した記録(その次が、git が止めた失敗の記録)
  const entries = list.locator('ol.list > li').filter({ has: page.getByText('Update the repository of “gs” with git', { exact: true }) });
  await expect(entries).toHaveCount(2);
  const entry = entries.first();
  await expect(entry.locator('.status')).toHaveText('Applied');
  await expect(entry.locator('p.git')).toContainText(`${short(from)}..${short(to)}`);
  await expect(entry.getByText('No files were copied.', { exact: true })).toBeVisible();
  await noJapanese(page, 'backups with a git update');
  await entry.getByRole('button', { name: 'Restore to before this change' }).click();
  await expect(dialog.getByRole('heading', { name: 'Undo the git update of “gs”' })).toBeVisible();
  const undo = dialog.getByRole('button', { name: 'Restore with git', exact: true });
  await expect(undo).toBeVisible();
  await noJapanese(page, 'git undo plan');
  await undo.click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible();
  await expect(dialog.locator('.vline')).toHaveText(`${short(to)}→${short(from)}`);
  await noJapanese(page, 'git undo applied');
  await dialog.getByRole('button', { name: 'Close' }).click();
  expect(tree.head()).toBe(from);

  await stopAcm(page, acm!.proc, 'en');
});

test('英語の画面: 接続できないときと、計画を作るときの回数の上限で日本語が出ない', async ({ page }) => {
  const { old } = lockSkill();
  gh.offline = true;
  await page.goto(acm!.url);
  const pdf = page.getByRole('row', { name: /^pdf\b/ });
  await checkAll(page).click();
  await expect(said(page)).toHaveText('Checked. No newer versions were found. 1 could not be checked.');
  await expect(page.locator('.notice-title').filter({ hasText: 'Could not check for updates' })).toHaveText('Could not check for updates: pdf');
  const detail = page.getByRole('complementary');
  await pdf.click();
  await expect(updRow(detail, 'Checked').locator('.why')).toHaveText('Could not connect to GitHub');
  await noJapanese(page, 'check without the network');

  // つながるようになってから確かめ、計画を作るときにつながらない
  gh.offline = false;
  await detail.getByRole('button', { name: 'Check for updates' }).click();
  await expect(said(page)).toHaveText('“pdf” has a newer version.');
  gh.offline = true;
  await detail.getByRole('button', { name: 'Update', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'This update cannot be made' })).toBeVisible();
  const alert = dialog.getByRole('alert');
  // What failed, then why, in a sentence of its own (no sentence in parentheses mid-sentence)
  await expect(alert.locator('p').first()).toHaveText('acm could not get the file list from GitHub.');
  await expect(alert.locator('p').nth(1)).toHaveText(/^[A-Z][^()]+\.$/);
  await noJapanese(page, 'plan without the network');
  await dialog.getByRole('button', { name: 'Close' }).click();

  // 計画を作るときに、回数の上限に達した
  gh.offline = false;
  gh.set(treePath(SLUG, old.folderSha('skills/pdf')), rateLimited(30));
  await detail.getByRole('button', { name: 'Update', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'This update cannot be made' })).toBeVisible();
  await expect(alert.locator('p').first()).toHaveText('GitHub’s rate limit is used up, so acm does not ask GitHub for a while.');
  await expect(alert.getByText(/^You can try again after .*\d{2}:\d{2}\.$/)).toBeVisible();
  await noJapanese(page, 'plan at the rate limit');
  await dialog.getByRole('button', { name: 'Close' }).click();

  await stopAcm(page, acm!.proc, 'en');
});

// ---- 更新(P5 の段 3): 公式の CLI でのプラグインの更新 ---------------------------------------------

test('英語の画面: プラグインの CLI での更新(確認の画面・更新した・すでに最新・承認の要るコマンド・Copilot の片付け・戻せない記録)で日本語が出ない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(120_000);
  // upd は手元の marketplace の写しに 1.1.0 がある。uptodate と shown は写しにフォルダーが無い(代役の CLI の答えは名前の頭で決まる)
  addClaudeUpdatable(home, 'upd', '1.1.0');
  addClaudeUpdatable(home, 'uptodate');
  addClaudeUpdatable(home, 'shown');
  addCopilotUpdatable(home, 'cplug');
  await page.goto(acm!.url);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const detail = page.getByRole('complementary');
  const dialog = page.getByRole('dialog');
  const alert = dialog.getByRole('alert');
  const cliButton = (where: Locator) => where.getByRole('button', { name: 'Update with the CLI', exact: true });
  const cfRow = (name: string) => dialog.locator('dl.kv > dt', { hasText: name }).locator('+ dd');

  // 詳細: 確かめる前から「Update with the CLI」。全体の確認で、写しの違う版が見つかる
  await page.getByRole('row', { name: /^upd\b/ }).click();
  await expect(cliButton(detail)).toBeVisible();
  await expect(detail.locator('#detail-note-upd')).toHaveText(
    'The confirmation shows the command, what it may bring in and where it connects before anything runs. If it is already up to date, the CLI changes nothing.',
  );
  await noJapanese(page, 'detail of a CLI plugin');
  await checkAll(page).click();
  await expect(said(page)).toHaveText('Checked: 1 outdated.');
  await expect(updRow(detail, 'Newer version')).toHaveText('1.1.0');
  await noJapanese(page, 'detail of a CLI plugin after a check');

  // 確認の画面: 書き換えるものの予想・通信・持ち込みうるもの・戻せないこと
  await cliButton(detail).click();
  await expect(dialog.getByRole('heading', { name: 'Update “upd”' })).toBeVisible();
  await expect(dialog.getByText('What the CLI rewrites (expected)', { exact: true })).toBeVisible();
  await expect(cfRow('About the contents').locator('ul.brings li')).toHaveText([
    'Hooks',
    'MCP servers demo-server',
    'Dependencies left-pad',
    'Programs in bin (added to PATH)',
  ]);
  await expect(cfRow('About the contents')).toContainText('Whatever it brings takes effect the next time Claude Code starts.');
  await expect(cfRow('Backup')).toContainText('acm cannot restore this, because the official CLI keeps its own records.');
  await noJapanese(page, 'CLI update plan');
  await cliButton(dialog).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.locator('.vline')).toHaveText('1.0.0→1.1.0');
  await expect(dialog.locator('.msg.ok')).toHaveText(
    /^Copies of the files the CLI may rewrite, taken before it ran, are in ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6} \(acm cannot restore this update\)\.$/,
  );
  await noJapanese(page, 'CLI update applied');
  await dialog.getByRole('button', { name: 'Close' }).click();

  // 新しい版を acm が知らない: CLI が決める。すでに最新だった
  await page.getByRole('row', { name: /^uptodate\b/ }).click();
  await cliButton(detail).click();
  await expect(dialog.locator('.vline').first()).toHaveText('1.0.0→decided by the CLI');
  await expect(cfRow('About the contents').locator('li.lead')).toHaveText(
    'acm cannot know in advance whether the new version brings hooks, MCP servers, LSP servers, dependencies or programs in bin, because the local copy of the marketplace does not hold this plugin.',
  );
  await noJapanese(page, 'CLI update plan without a known version');
  await cliButton(dialog).click();
  await expect(dialog.getByText('It was already up to date. Nothing changed.', { exact: true })).toBeVisible({ timeout: 60_000 });
  await noJapanese(page, 'CLI update already up to date');
  await dialog.getByRole('button', { name: 'Close' }).click();

  // 承認の要るコマンド: acm は承認せず、出口を言う
  await page.getByRole('row', { name: /^shown\b/ }).click();
  await cliButton(detail).click();
  await cliButton(dialog).click();
  await expect(dialog.getByRole('heading', { name: 'Could not apply' })).toBeVisible({ timeout: 60_000 });
  await expect(alert.locator('p').first()).toHaveText('acm does not update it because the marketplace declares a command that needs your approval.');
  await expect(alert.getByText('acm does not approve that command. Look at what it does, then update it yourself in a terminal.', { exact: true })).toBeVisible();
  await expect(alert.getByText(/^Copies of the files the CLI may rewrite, taken before it ran, are in ~\/\.acm\/backups\/.+ \(acm cannot restore this update\)\.$/)).toBeVisible();
  await noJapanese(page, 'CLI update refused for a command');
  await dialog.getByRole('button', { name: 'Close' }).click();

  // Copilot: 片付けうる写しの注意。directory の marketplace のプラグインの理由
  await page.getByRole('row', { name: /^dplug\b/ }).click();
  await expect(updRow(detail, 'Reason')).toContainText('acm cannot check it because it was installed from a directory marketplace');
  await noJapanese(page, 'detail of a directory marketplace plugin');
  await page.getByRole('row', { name: /^cplug\b/ }).click();
  await cliButton(detail).click();
  await expect(dialog.getByRole('heading', { name: 'Update “cplug”' })).toBeVisible();
  await expect(cfRow('What changes').locator('.warn p').first()).toHaveText(
    'Copilot’s CLI may clear the copies and the enabledPlugins entries of plugins installed from a directory marketplace (dirmkt); acm cannot put them back.',
  );
  await expect(cfRow('What changes').locator('.warn')).toContainText('Entries it could take out of enabledPlugins in ~/.copilot/settings.json:');
  await expect(cfRow('Version')).toContainText('Even at the same version, Copilot’s CLI may replace the plugin’s files');
  await noJapanese(page, 'Copilot CLI update plan');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();

  // バックアップの一覧: 記録のためだけの写しと、戻せない理由
  await page.getByRole('button', { name: 'Backups' }).click();
  const list = page.getByRole('dialog', { name: 'Backups' });
  const entry = list.locator('ol.list > li').filter({ has: page.getByText('Update “upd”', { exact: true }) });
  await expect(entry.getByText('Copies taken before the CLI ran (kept for the record; acm does not restore from them):', { exact: true })).toBeVisible();
  await expect(entry.getByRole('button', { name: 'Restore to before this change' })).toBeDisabled();
  await expect(entry.locator('.why')).toHaveText('acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)');
  await noJapanese(page, 'backups with a CLI update');
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();

  await stopAcm(page, acm!.proc, 'en');
});

// ---- marketplace の管理(P5 の段 M) -----------------------------------------------------------------

test('英語の画面: marketplace の管理(パネル・追加・削除・Copilot への問い合わせ・拒否・戻せない記録)で日本語が出ない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(120_000);
  // beforeEach の読めない Codex の設定が、Codex の群の読み取りエラー(サーバーの文)になる
  addClaudeMarket(home, 'tools', ['tool-a'], ['tool-a']);
  addCopilotMarket(home, 'deps-tools');
  addCopilotConfigMarket(home, 'team-tools');
  const added = addMarketFolder(home, 'e2e-add', ['hello']);
  await page.goto(acm!.url);
  await page.getByRole('button', { name: 'Explore' }).click();
  await page.getByRole('tab', { name: /Plugins/ }).click();
  await noJapanese(page, 'explore plugins');
  await page.getByRole('button', { name: 'Manage marketplaces', exact: true }).click();
  const mkt = page.getByRole('dialog', { name: 'Manage marketplaces' });
  await expect(mkt.getByRole('heading', { name: 'Manage marketplaces' })).toBeFocused();
  const group = (h: string) => mkt.locator(`section[aria-labelledby="mkt-g-${h}"]`);
  const row = (h: string, name: string) =>
    group(h)
      .locator('li.row')
      .filter({ has: page.getByRole('heading', { name, exact: true }) });
  await expect(row('claude', 'tools')).toBeVisible();
  await noJapanese(page, 'marketplaces panel');

  // 追加のフォームと入力の誤り
  await group('claude').getByRole('button', { name: 'Add… (Claude Code)' }).click();
  const source = mkt.getByLabel('Source', { exact: true });
  await noJapanese(page, 'add form');
  await source.press('Enter');
  await expect(mkt.locator('#mkt-err-claude')).not.toBeEmpty();
  await noJapanese(page, 'empty source');
  await source.fill('file:///C:/x');
  await source.press('Enter');
  await expect(mkt.locator('#mkt-err-claude')).toContainText('file://');
  await noJapanese(page, 'refused source');

  // 追加の確認 → 適用
  await source.fill(added);
  await source.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Add the marketplace “e2e-add” to Claude Code' })).toBeFocused();
  await noJapanese(page, 'add plan');
  expect(cliCalls(home)).toEqual([]);
  await dialog.getByRole('button', { name: 'Add with the CLI', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.getByRole('button', { name: 'Undo the addition' })).toBeVisible();
  await noJapanese(page, 'added');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(mkt.getByRole('status').filter({ hasText: 'Added “e2e-add”' })).toBeAttached();
  await noJapanese(page, 'panel after the addition');

  // 依存のある削除
  await row('claude', 'tools').getByRole('button', { name: 'Remove “tools” (opens a confirmation)' }).click();
  await expect(dialog.getByRole('heading', { name: 'Remove the marketplace “tools” from Claude Code' })).toBeFocused();
  await noJapanese(page, 'remove plan');
  await dialog.getByRole('button', { name: 'Remove with the CLI', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible({ timeout: 60_000 });
  await noJapanese(page, 'removed');
  await dialog.getByRole('button', { name: 'Close' }).click();

  // Copilot への問い合わせ
  await group('copilot').getByRole('button', { name: 'Ask Copilot for its list' }).click();
  await expect(dialog.getByRole('heading', { name: 'Ask Copilot for its list of marketplaces' })).toBeFocused();
  await noJapanese(page, 'list plan');
  await dialog.getByRole('button', { name: 'Ask Copilot', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Applied' })).toBeVisible({ timeout: 60_000 });
  await noJapanese(page, 'listed');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row('copilot', 'team-tools')).toContainText('Only in Copilot’s list');
  await noJapanese(page, 'panel with Copilot’s list');

  // Copilot の依存の拒否
  await row('copilot', 'deps-tools').getByRole('button', { name: 'Remove “deps-tools” (opens a confirmation)' }).click();
  await dialog.getByRole('button', { name: 'Remove with the CLI', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Could not apply' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.getByRole('alert')).toContainText('copilot plugin marketplace remove --force deps-tools');
  await noJapanese(page, 'refused by Copilot');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await page.keyboard.press('Escape');
  await expect(mkt).toBeHidden();

  // バックアップ: marketplace の記録の題名と、戻せない理由
  await page.getByRole('button', { name: 'Backups' }).click();
  const list = page.getByRole('dialog', { name: 'Backups' });
  await expect(list.getByText('Remove the marketplace “tools” from Claude Code', { exact: true })).toBeVisible();
  await noJapanese(page, 'backups with marketplace operations');
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();

  // 掲載の絞り込み
  await page.getByRole('button', { name: 'Manage marketplaces', exact: true }).click();
  await row('claude', 'e2e-add').getByRole('button', { name: 'Show listings (1) of “e2e-add”' }).click();
  await expect(mkt).toBeHidden();
  await expect(page.getByRole('button', { name: 'Remove the filter “Marketplace: e2e-add”' })).toBeVisible();
  await noJapanese(page, 'listings of a marketplace');

  expect(gh.seen()).toEqual([]);
  await stopAcm(page, acm!.proc, 'en');
});
