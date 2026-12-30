// marketplace の管理(段 M)を、偽 HOME の acm.exe で画面から通す(日本語の画面)。
// - CLI は代役の claude・copilot・codex(support.ts)。本物の CLI は起動しない(ACM_TEST_REAL_CLI=1 では飛ばす。
//   本物で確かめるのは crates/core/tests/cli_real.rs)
// - 探索の通信は、ACM_TEST_GITHUB_BASE で向けた debug の acm.exe が、127.0.0.1 の代役のほかへは問い合わせない
//   (marketplace の掲載元は「許可していない接続先」になる。代役への問い合わせも 0 件)
// 確かめる流れ: 探索 → Plugins → 「marketplace を管理」→ 群と行 → 手元のフォルダーを追加(確認の画面の段)→
// 行が出て焦点が移る → 「追加を取り消す」→ 依存のある削除(外れるプラグイン)→ バックアップの戻せない理由 →
// 「掲載を見る」の絞り込み。入力の誤り、Copilot の依存の拒否と一覧の問い合わせ、Codex の CLI が無い表示、
// キーボードだけの操作、パネルと確認の画面を開いただけでは CLI を 1 回も起動しないこと。
import { expect, test, type Locator, type Page } from '@playwright/test';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  GithubStandIn,
  REAL_CLI,
  addClaudeMarket,
  addCopilotConfigMarket,
  addCopilotMarket,
  addMarketFolder,
  cleanUp,
  cliCalls,
  cliRuns,
  makeHome,
  startAcm,
  stopAcm,
  write,
  type Acm,
  type AcmOptions,
} from './support';

let home = '';
let acm: Acm | null = null;
let gh: GithubStandIn;

test.beforeEach(async () => {
  test.skip(REAL_CLI, '代役の CLI の出力で確かめる(本物の CLI は cli_real.rs)');
  home = makeHome();
  // tools は tool-a を入れてある(削除で外れる)。extra は掲載を見るため
  addClaudeMarket(home, 'tools', ['tool-a', 'tool-b'], ['tool-a']);
  addClaudeMarket(home, 'extra', ['x-one', 'x-two']);
  gh = await GithubStandIn.start();
});

test.afterEach(async () => {
  const proc = acm?.proc;
  acm = null;
  await gh?.stop();
  await cleanUp([proc], [home]);
});

/** acm.exe を起動し、探索の Plugins を開く */
async function openPlugins(page: Page, opts: AcmOptions = {}) {
  acm = await startAcm(home, { github: gh.base, ...opts });
  await page.goto(acm.url);
  await page.getByRole('button', { name: '探索' }).click();
  await page.getByRole('tab', { name: /Plugins/ }).click();
  await expect(manageButton(page)).toBeVisible();
}

const manageButton = (page: Page) => page.getByRole('button', { name: 'marketplace を管理', exact: true });
const panel = (page: Page) => page.getByRole('dialog', { name: 'marketplace の管理' });
/** パネルの群(ハーネスの見出しを持つ section) */
const group = (page: Page, harness: 'claude' | 'copilot' | 'codex') => panel(page).locator(`section[aria-labelledby="mkt-g-${harness}"]`);
/** 群の中の、名前が name の行 */
const row = (page: Page, harness: 'claude' | 'copilot' | 'codex', name: string) =>
  group(page, harness)
    .locator('li.row')
    .filter({ has: page.getByRole('heading', { name, exact: true }) });
/** 確認の画面の段(dt の文が title の dd) */
const step = (dialog: Locator, title: string) =>
  dialog.locator('dl.kv > dt').filter({ hasText: new RegExp(`^${title.replace(/[()]/g, '\\$&')}$`) }).locator('+ dd');

/** Tab だけで target まで進む(キーボードだけで届くことを確かめる) */
async function tabTo(page: Page, target: Locator) {
  await expect(target).toBeVisible();
  for (let i = 0; i < 80; i++) {
    if (await target.evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press('Tab');
  }
  await expect(target).toBeFocused();
}

/** 偽 HOME の JSON を読む */
const json = (path: string) => JSON.parse(readFileSync(join(home, path), 'utf8'));

test('marketplace の管理: キーボードで追加 → 追加を取り消す → 依存のある削除 → 戻せない記録 → 掲載を見る', async ({ page }) => {
  test.setTimeout(120_000);
  const added = addMarketFolder(home, 'e2e-add', ['hello']);
  const undone = addMarketFolder(home, 'e2e-undo', ['bye']);
  await openPlugins(page);

  // 探索の掲載元は手元のファイルだけを読み、外への接続は断られている
  await page.getByRole('tab', { name: /MCP/ }).click();
  await expect(page.getByText('許可していない接続先です').first()).toBeVisible();
  await page.getByRole('tab', { name: /Plugins/ }).click();

  // パネル: 開くと見出しに焦点。3 つの群と行
  await manageButton(page).focus();
  await page.keyboard.press('Enter');
  const mkt = panel(page);
  await expect(mkt.getByRole('heading', { name: 'marketplace の管理' })).toBeFocused();
  await expect(group(page, 'claude').getByRole('heading', { name: 'Claude Code', exact: true })).toBeVisible();
  await expect(group(page, 'copilot').getByRole('heading', { name: 'Copilot', exact: true })).toBeVisible();
  await expect(group(page, 'codex').getByRole('heading', { name: 'Codex', exact: true })).toBeVisible();
  await expect(group(page, 'codex').getByRole('button', { name: '追加…(Codex)' })).toBeVisible();
  const tools = row(page, 'claude', 'tools');
  await expect(tools.locator('.st')).toHaveText('読めました');
  await expect(tools.locator('dl.facts')).toContainText('この PC のフォルダー');
  await expect(tools.locator('dl.facts')).toContainText('e2e-owner');
  await expect(tools.getByRole('button', { name: '「tools」の掲載を見る(2)' })).toBeVisible();
  await expect(group(page, 'claude').locator('.clipath')).toContainText('stub-bin');

  // 追加のフォーム → 確認の画面(段)。開いただけでは CLI を起動しない
  const addButton = group(page, 'claude').getByRole('button', { name: '追加…(Claude Code)' });
  await tabTo(page, addButton);
  await page.keyboard.press('Enter');
  const source = mkt.getByLabel('取得元', { exact: true });
  await expect(source).toBeFocused();
  await page.keyboard.type(added);
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  const title = dialog.getByRole('heading', { name: 'Claude Code に marketplace「e2e-add」を追加する' });
  await expect(title).toBeFocused();
  await expect(step(dialog, '取得元')).toContainText('この PC のフォルダー');
  await expect(step(dialog, '名前')).toHaveText('e2e-add');
  await expect(step(dialog, '実行するコマンド').locator('code')).toContainText('claude plugin marketplace add --scope user --json --');
  await expect(step(dialog, '実行するコマンド')).toContainText('~/.acm/run');
  await expect(step(dialog, '書き換えるもの(予想)')).toContainText('~/.claude/plugins/known_marketplaces.json');
  await expect(step(dialog, '書き換えるもの(予想)')).toContainText('~/.claude/settings.json');
  await expect(step(dialog, '通信')).toContainText('acm に分かる範囲では、接続しません');
  await expect(step(dialog, 'バックアップ')).toContainText('acm では戻せません。戻すには逆の操作を使います。');
  expect(cliCalls(home)).toEqual([]);

  // 適用(主ボタンは Tab で届く)→ 閉じると、足した行の名前に焦点と読み上げ
  await tabTo(page, dialog.getByRole('button', { name: 'CLI で追加する', exact: true }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(step(dialog, '変わったこと')).toContainText('marketplace「e2e-add」を追加しました。');
  await expect(dialog.getByRole('button', { name: '追加を取り消す' })).toBeVisible();
  expect(cliCalls(home)).toHaveLength(1);
  expect(cliCalls(home)[0].slice(0, 4)).toEqual(['claude', 'plugin', 'marketplace', 'add']);
  const run = cliRuns(home)[0];
  expect(run.cwd.replaceAll('\\', '/')).toMatch(/\/\.acm\/run$/);
  expect(run.env.DISABLE_TELEMETRY).toBe('1');
  await expect(dialog.getByRole('button', { name: '閉じる' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(mkt.getByRole('heading', { name: 'e2e-add', exact: true })).toBeFocused();
  await expect(mkt.getByRole('status').filter({ hasText: '「e2e-add」を追加しました' })).toBeAttached();
  await expect(row(page, 'claude', 'e2e-add').getByRole('button', { name: '「e2e-add」を削除(確認の画面が開きます)' })).toBeVisible();
  expect(json('.claude/settings.json').extraKnownMarketplaces['e2e-add']).toBeTruthy();

  // もう 1 つ追加して、結果の画面から「追加を取り消す」
  await tabTo(page, addButton);
  await page.keyboard.press('Enter');
  await expect(source).toBeFocused();
  await page.keyboard.type(undone);
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: 'Claude Code に marketplace「e2e-undo」を追加する' })).toBeFocused();
  await tabTo(page, dialog.getByRole('button', { name: 'CLI で追加する', exact: true }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await tabTo(page, dialog.getByRole('button', { name: '追加を取り消す' }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: 'Claude Code から marketplace「e2e-undo」を削除する' })).toBeFocused();
  await expect(step(dialog, '外れるプラグイン')).toHaveText('この marketplace から入れたプラグインはありません。');
  await tabTo(page, dialog.getByRole('button', { name: 'CLI で削除する', exact: true }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await page.keyboard.press('Escape');
  await expect(mkt).toBeVisible();
  await expect(row(page, 'claude', 'e2e-undo')).toHaveCount(0);
  await expect(group(page, 'claude').getByRole('heading', { name: 'Claude Code', exact: true })).toBeFocused();

  // 依存のある削除: 外れるプラグインを実行の前に並べる
  await tabTo(page, tools.getByRole('button', { name: '「tools」を削除(確認の画面が開きます)' }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: 'Claude Code から marketplace「tools」を削除する' })).toBeFocused();
  const gone = step(dialog, '外れるプラグイン');
  await expect(gone.locator('li')).toHaveCount(1);
  await expect(gone.locator('li')).toContainText('tool-a@tools');
  await expect(gone.locator('li')).toContainText('ユーザー');
  await expect(gone.locator('li')).toContainText('有効');
  await expect(step(dialog, '注意')).toContainText('元のフォルダー(~/sources/tools)には触れません');
  await tabTo(page, dialog.getByRole('button', { name: 'CLI で削除する', exact: true }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(step(dialog, '変わったこと')).toContainText('marketplace「tools」を削除しました。');
  await expect(step(dialog, '変わったこと')).toContainText('外れたプラグインは戻りません');
  await expect(dialog.getByRole('button', { name: 'もう一度追加する' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(tools).toHaveCount(0);
  const settings = json('.claude/settings.json');
  expect(settings.enabledPlugins?.['tool-a@tools']).toBeUndefined();
  expect(json('.claude/plugins/known_marketplaces.json').tools).toBeUndefined();
  expect(json('.claude/plugins/installed_plugins.json').plugins?.['tool-a@tools']).toBeUndefined();
  // 取得元のフォルダーは残る
  expect(existsSync(join(home, 'sources/tools/.claude-plugin/marketplace.json'))).toBe(true);

  // 適用の後は、一覧の読み直しが済んでからパネルに戻る。戻る前の Esc は効かないので、焦点が移るまで待つ
  await expect(group(page, 'claude').getByRole('heading', { name: 'Claude Code', exact: true })).toBeFocused();

  // Esc でパネルを閉じると、開いたボタンへ焦点が戻る
  await page.keyboard.press('Escape');
  await expect(mkt).toBeHidden();
  await expect(manageButton(page)).toBeFocused();

  // バックアップ: 戻せない理由を出し、「戻す」は出さない
  await tabTo(page, page.getByRole('button', { name: 'バックアップ' }));
  await page.keyboard.press('Enter');
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ has: page.getByText('Claude Code から marketplace「tools」を削除する', { exact: true }) });
  await expect(entry).toHaveCount(1);
  await expect(entry.locator('.why')).toHaveText(
    '公式の CLI で追加・削除した marketplace は、acm では戻せません(CLI が写しを作ったり消したりし、プラグインの記録も変えるため)',
  );
  await expect(entry.getByRole('button', { name: 'この変更の前に戻す' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();

  // 掲載を見る: パネルを閉じ、一覧をその marketplace に絞る。絞り込みは外せる
  await tabTo(page, manageButton(page));
  await page.keyboard.press('Enter');
  await tabTo(page, row(page, 'claude', 'extra').getByRole('button', { name: '「extra」の掲載を見る(2)' }));
  await page.keyboard.press('Enter');
  await expect(mkt).toBeHidden();
  const grid = page.getByRole('grid', { name: 'Plugins' });
  const chip = page.getByRole('button', { name: '絞り込み「marketplace: extra」を外す' });
  await expect(chip).toBeVisible();
  await expect(grid.getByRole('row', { name: /x-one/ })).toBeVisible();
  await expect(grid.getByRole('row', { name: /x-two/ })).toBeVisible();
  await expect(grid.locator('.row:not(.head)')).toHaveCount(2);
  await tabTo(page, chip);
  await page.keyboard.press('Enter');
  await expect(chip).toBeHidden();

  expect(gh.seen()).toEqual([]);
  await stopAcm(page, acm!.proc);
});

test('marketplace の管理: 入力の誤りは入力の下に出る。パネルと確認の画面を開いただけでは CLI を起動しない', async ({ page }) => {
  const again = addMarketFolder(home, 'tools-again', []);
  // 同じ名前(tools)の manifest を持つ別のフォルダー
  write(join(home, 'sources/tools-again/.claude-plugin/marketplace.json'), JSON.stringify({ name: 'tools', owner: { name: 'x' }, plugins: [] }));
  const fine = addMarketFolder(home, 'fine', []);
  await openPlugins(page);

  // 掲載元の行の「管理」からは、その群の見出しに焦点を置いて開く
  await page.getByRole('button', { name: 'Claude Code の marketplace を管理' }).click();
  const mkt = panel(page);
  await expect(group(page, 'claude').getByRole('heading', { name: 'Claude Code', exact: true })).toBeFocused();
  await group(page, 'claude').getByRole('button', { name: '追加…(Claude Code)' }).click();
  const source = mkt.getByLabel('取得元', { exact: true });
  const alert = mkt.locator('#mkt-err-claude');
  const submit = mkt.getByRole('button', { name: '追加の確認へ' });

  const refused = async (input: string, why: string | RegExp) => {
    await source.fill(input);
    await source.press('Enter');
    await expect(alert).toContainText(why);
    await expect(source).toBeFocused();
    await expect(source).toHaveAttribute('aria-invalid', 'true');
    await expect(source).toHaveAttribute('aria-describedby', /mkt-err-claude/);
    await expect(mkt.getByRole('heading', { name: 'marketplace の管理' })).toBeVisible();
  };
  await refused('', '取得元を入れてください。');
  await refused('file:///C:/x', 'file:// の URL は受け付けません');
  await refused('git@github.com:o/r.git', 'ssh の形の取得元は受け付けません');
  await refused('https://u:p@example.com/m.git', 'ユーザー情報やクエリを含む URL は受け付けません');
  await expect(alert).not.toContainText('u:p');
  await refused('relative\\folder', '相対パスは受け付けません');
  await refused(again, '「tools」はすでに登録されています');

  // ブランチ・タグの誤りは、その欄の下に出て、焦点もその欄
  const ref = mkt.locator('#mkt-ref-claude');
  const refAlert = mkt.locator('#mkt-ref-err-claude');
  await source.fill('owner/repo');
  await ref.fill('a b');
  await ref.press('Enter');
  await expect(refAlert).not.toHaveText('');
  await expect(alert).toHaveText('');
  await expect(ref).toBeFocused();
  await expect(ref).toHaveAttribute('aria-invalid', 'true');
  await expect(ref).toHaveAttribute('aria-describedby', /mkt-ref-err-claude/);
  await expect(source).not.toHaveAttribute('aria-invalid', 'true');
  await ref.fill('');
  await expect(refAlert).toHaveText('');

  // 通る入力: 確認の画面。「やめる」で戻ると、焦点は確認のボタン。入力は残る
  await source.fill(fine);
  await submit.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Claude Code に marketplace「fine」を追加する' })).toBeFocused();
  // やめた後の一覧の読み直しを止めておき、その間も次の確認の画面を閉じられることを確かめる
  let finish = () => {};
  const held = new Promise<void>((ok) => (finish = ok));
  await page.route('**/api/market', async (route) => {
    await held;
    await route.continue();
  });
  await dialog.getByRole('button', { name: 'やめる' }).click();
  await expect(mkt).toBeVisible();
  await expect(submit).toBeFocused();
  await expect(source).toHaveValue(fine);

  // 削除の確認の画面も開いてやめる。焦点は「削除…」へ戻る
  const remove = row(page, 'claude', 'tools').getByRole('button', { name: '「tools」を削除(確認の画面が開きます)' });
  await remove.click();
  await expect(dialog.getByRole('heading', { name: 'Claude Code から marketplace「tools」を削除する' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(remove).toBeFocused();
  // 読み直しが済んでも、焦点は動かない
  const reread = page.waitForResponse('**/api/market');
  finish();
  await reread;
  await expect(row(page, 'claude', 'tools')).toBeVisible();
  await expect(remove).toBeFocused();
  await page.unrouteAll({ behavior: 'wait' });

  // 何も起動せず、何も書いていない
  expect(cliCalls(home)).toEqual([]);
  expect(existsSync(join(home, '.acm/backups'))).toBe(false);
  expect(gh.seen()).toEqual([]);
  await page.keyboard.press('Escape');
  await stopAcm(page, acm!.proc);
});

test('marketplace の管理: Copilot への問い合わせ(確認の画面)と、依存を理由にした Copilot の拒否', async ({ page }) => {
  test.setTimeout(90_000);
  addCopilotMarket(home, 'deps-tools');
  addCopilotConfigMarket(home, 'team-tools');
  await openPlugins(page);
  await page.getByRole('button', { name: 'Copilot の marketplace を管理' }).click();
  const copilot = group(page, 'copilot');
  await expect(copilot.getByRole('heading', { name: 'Copilot', exact: true })).toBeFocused();
  // 問い合わせるまで、限界の注記があり、config.json にだけある登録は出ない
  await expect(copilot).toContainText('Copilot に問い合わせるまで出ません');
  await expect(row(page, 'copilot', 'team-tools')).toHaveCount(0);
  await expect(row(page, 'copilot', 'awesome-copilot').locator('.mark', { hasText: '既定' })).toBeVisible();
  await expect(row(page, 'copilot', 'awesome-copilot').getByRole('button', { name: /削除/ })).toHaveCount(0);
  await expect(row(page, 'copilot', 'awesome-copilot')).toContainText('Copilot の既定の marketplace は削除できません');

  // 問い合わせも確認の画面を通す。キーボードで
  const ask = copilot.getByRole('button', { name: 'Copilot に一覧を問い合わせる' });
  await tabTo(page, ask);
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Copilot に marketplace の一覧を問い合わせる' })).toBeFocused();
  await expect(step(dialog, '実行するコマンド').locator('code')).toHaveText('copilot plugin marketplace list --json');
  await expect(step(dialog, '書き換えるもの(予想)')).toContainText('片付けの対象になりうる写しと項目はありません');
  await expect(step(dialog, '通信')).toContainText('gh');
  await expect(step(dialog, '通信')).toContainText('api.github.com');
  expect(cliCalls(home)).toEqual([]);
  await tabTo(page, dialog.getByRole('button', { name: 'Copilot に問い合わせる', exact: true }));
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(step(dialog, '変わったこと')).toContainText('Copilot の一覧を受け取りました');
  expect(cliCalls(home)).toEqual([['copilot', 'plugin', 'marketplace', 'list', '--json']]);
  await page.keyboard.press('Enter');
  await expect(ask).toBeFocused();
  await expect(copilot.locator('.asked')).toHaveText(/^Copilot の一覧: .+ に確認$/);
  const team = row(page, 'copilot', 'team-tools');
  await expect(team).toContainText('Copilot の一覧だけ');
  await expect(team).toContainText('古い登録(config.json)か、組織・Team の marketplace です');

  // 依存を理由に断られる: 名前と手で打つコマンドを出し、--force を付け直さない
  const remove = row(page, 'copilot', 'deps-tools').getByRole('button', { name: '「deps-tools」を削除(確認の画面が開きます)' });
  await remove.click();
  await expect(dialog.getByRole('heading', { name: 'Copilot から marketplace「deps-tools」を削除する' })).toBeVisible();
  await expect(step(dialog, '外れるプラグイン')).toHaveText('この marketplace から入れたプラグインはありません。');
  await dialog.getByRole('button', { name: 'CLI で削除する', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible({ timeout: 60_000 });
  const alert = dialog.getByRole('alert');
  await expect(alert).toContainText('alpha');
  await expect(alert).toContainText('beta');
  await expect(alert.locator('code.out').first()).toHaveText('copilot plugin marketplace remove --force deps-tools');
  await expect(alert).toContainText('acm は --force を付け直しません');
  // 名前は一覧に 1 回だけ。計画の「外れるプラグインはありません」は失敗の後は出さない
  await expect(alert.locator('li', { hasText: 'alpha' })).toHaveCount(1);
  await expect(alert.locator('p').filter({ hasText: 'alpha' })).toHaveCount(0);
  await expect(step(dialog, '外れるプラグイン')).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'バックアップを開く' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(row(page, 'copilot', 'deps-tools')).toBeVisible();
  const calls = cliCalls(home).filter((c) => c.includes('remove'));
  expect(calls).toEqual([['copilot', 'plugin', 'marketplace', 'remove', 'deps-tools']]);
  // 保持した一覧は、Copilot の CLI が動いた後は捨てる
  await expect(row(page, 'copilot', 'team-tools')).toHaveCount(0);

  expect(gh.seen()).toEqual([]);
  await page.keyboard.press('Escape');
  await stopAcm(page, acm!.proc);
});

test('marketplace の管理: codex の CLI が無いときは、理由と手で打つコマンドを出す', async ({ page }) => {
  const dir = addMarketFolder(home, 'cx-tools', ['cx-one'], 'codex');
  write(join(home, '.codex/config.toml'), `[marketplaces.cx-tools]\nsource_type = 'local'\nsource = '${dir}'\n`);
  await openPlugins(page, { codex: false });
  await manageButton(page).click();
  const codex = group(page, 'codex');
  await expect(codex.getByRole('button', { name: '追加…(Codex)' })).toHaveCount(0);
  await expect(codex).toContainText('codex の CLI が見つからないため、acm からは追加できません');
  const cx = row(page, 'codex', 'cx-tools');
  await expect(cx.getByRole('button', { name: /削除/ })).toHaveCount(0);
  await expect(cx).toContainText('codex の CLI が見つからないため、acm からは追加も削除もできません');
  await expect(cx.locator('code.manual')).toHaveText(/codex plugin marketplace remove cx-tools/);
  // ほかのハーネスは使える
  await expect(group(page, 'claude').getByRole('button', { name: '追加…(Claude Code)' })).toBeVisible();
  expect(cliCalls(home)).toEqual([]);
  await page.keyboard.press('Escape');
  await stopAcm(page, acm!.proc);
});

test('marketplace の管理: acm が追加し直せない削除は逆の操作を勧めない。狭い画面の「見方」の状態の説明', async ({ page }) => {
  test.setTimeout(90_000);
  // ssh の取得元で登録された marketplace(acm の入力の検査は受け付けない)
  addClaudeMarket(home, 'old-ssh', ['dep'], ['dep']);
  const copy = join(home, '.claude/plugins/marketplaces/old-ssh');
  write(join(copy, '.claude-plugin/marketplace.json'), JSON.stringify({ name: 'old-ssh', owner: { name: 'x' }, plugins: [] }));
  const source = { source: 'git', url: 'git@example.com:o/old-ssh.git' };
  const known = json('.claude/plugins/known_marketplaces.json');
  known['old-ssh'] = { source, installLocation: copy, lastUpdated: '2026-11-20T10:00:00.000Z' };
  write(join(home, '.claude/plugins/known_marketplaces.json'), JSON.stringify(known));
  const settings = json('.claude/settings.json');
  settings.extraKnownMarketplaces['old-ssh'] = { source };
  write(join(home, '.claude/settings.json'), JSON.stringify(settings));
  await openPlugins(page);

  await manageButton(page).click();
  await row(page, 'claude', 'old-ssh').getByRole('button', { name: '「old-ssh」を削除(確認の画面が開きます)' }).click();
  const dialog = page.getByRole('dialog');
  await expect(step(dialog, 'バックアップ')).toContainText('acm からは追加し直せません');
  await expect(step(dialog, 'バックアップ')).toContainText('known_marketplaces.json');
  await expect(step(dialog, 'バックアップ')).not.toContainText('逆の操作');
  await dialog.getByRole('button', { name: 'CLI で削除する', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(step(dialog, '変わったこと')).toContainText('外れたプラグインは戻りません');
  await expect(dialog.getByRole('button', { name: 'もう一度追加する' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(panel(page)).toBeHidden();

  // 375px: 入れ子の状態の一覧は 1 段組で、説明が数文字の幅にならない
  await page.setViewportSize({ width: 375, height: 800 });
  await page.getByRole('button', { name: '見方' }).click();
  const states = page.getByRole('dialog', { name: '画面の見方' }).locator('dl.sub.states', { hasText: 'manifest を読めた' });
  const widths = await states.locator('dd').evaluateAll((els) => els.map((el) => el.getBoundingClientRect().width));
  expect(widths.length).toBeGreaterThan(5);
  expect(Math.min(...widths)).toBeGreaterThan(180);
  expect(await states.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.keyboard.press('Escape');
  await stopAcm(page, acm!.proc);
});
