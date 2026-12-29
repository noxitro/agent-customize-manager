// 更新(P5 の段 1 と段 2)を、偽 HOME の acm.exe で画面から通す(日本語の画面)。
// - GitHub は 127.0.0.1 の代役(support.ts の GithubStandIn)。acm には debug ビルドだけの ACM_TEST_GITHUB_BASE で向ける
// - git の作業ツリーは偽 HOME の中の bare リポジトリ(file://)。準備の git は隔離した環境で動かす(GitSetup)。
//   acm が起動した git は、偽 HOME の .gitconfig に書いた trace2 の記録で数える
// - 代役の claude と copilot は、起動されると calls.log に記録を残す(画面を開いただけでは 1 件も起動しない)
// 確かめる流れ: 1 件の確認と全体の確認(止める)、一覧の「更新あり」の札、詳細の「更新」の表、確認の画面
// (手元で書き換えたファイルの上書きの注意)、適用、ファイルの中身、バックアップから戻す(×2 の題名)、
// 回数の上限と接続の失敗の表示、acm の子の環境に本物の claude と copilot が無いこと。
// 段 2(git の作業ツリーの skill): 1 件の確認 → 詳細 → 確認の画面の git の段(枝・範囲・コミット・作業ツリーの
// ファイル・同じ作業ツリーの資産・中身の注意)→ 早送り(フックと fsmonitor は動かない。手で git を使えば動く)→
// バックアップから reset --keep で取り消す。未コミットの変更で断ることと、無視したファイルを上書きする早送りを
// git が止めること。
// 段 3(公式の CLI でのプラグインの更新。代役の claude と copilot): 全体の確認で手元の marketplace の写しの違う版が
// 見つかる → 詳細 → 確認の画面の段(コマンドと作業フォルダー・CLI が書き換えるものの予想・通信・持ち込みうるもの・
// 戻せないこと)→ 適用 → 更新した。すでに最新・承認の要るコマンド(acm は承認しない)・CLI の失敗と出力・Copilot が
// 片付けうる写しの注意と片付けた注意・バックアップの一覧の戻せない記録。一覧・詳細・確認の画面を開いただけでは、
// CLI は 1 回も起動しない(calls.log は適用まで空)。
import { expect, test, type Locator, type Page } from '@playwright/test';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import {
  GitSetup,
  GitTree,
  GithubStandIn,
  REAL_CLI,
  Repo,
  addClaudeUpdatable,
  addCopilotUpdatable,
  addGitSkill,
  addPlugin,
  childEnv,
  claudeVersion,
  cleanUp,
  cliCalls,
  cliRuns,
  copilotVersion,
  gitCmdDir,
  installSkill,
  isUnder,
  listing,
  lockEntry,
  lockFile,
  makeHome,
  outsideObjects,
  rateLimited,
  skillMd,
  startAcm,
  stopAcm,
  traceGit,
  treeOf,
  treePath,
  write,
  writeLock,
  type Acm,
} from './support';

const SLUG = 'o/r';
/** 上流の、入れたときのコミットと、いまのコミット(代役が一番上の sha として返す) */
const OLD = 'a1'.repeat(20);
const NEW = 'b2'.repeat(20);

/** 入れたときのリポジトリ */
function oldRepo(): Repo {
  return new Repo()
    .with('README.md', 'the repository\n')
    .with('skills/pdf/SKILL.md', skillMd('pdf', 'v1'))
    .with('skills/pdf/scripts/run.py', 'print(1)\n')
    .with('skills/pdf/gone.md', 'bye\n')
    .with('skills/docx/SKILL.md', skillMd('docx', 'v1'));
}

/** いまのリポジトリ: pdf は 2 つ変わり、1 つ増え、1 つ消えた。docx も変わった */
function newRepo(): Repo {
  return oldRepo()
    .with('skills/pdf/SKILL.md', skillMd('pdf', 'v2'))
    .with('skills/pdf/scripts/run.py', 'print(2)\n')
    .with('skills/pdf/deep/new.md', 'new\n')
    .without('skills/pdf/gone.md')
    .with('skills/docx/SKILL.md', skillMd('docx', 'v2'));
}

const short = (sha: string) => sha.slice(0, 7);
/** 文の一部に一致する正規表現(括弧などはそのままの文字として) */
const part = (s: string) => new RegExp(literal(s));
const literal = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

let home = '';
let acm: Acm | null = null;
let gh: GithubStandIn;
let git: GitSetup | null = null;
/** acm が起動した git のコマンド */
let gitRuns: () => string[] = () => [];

test.beforeEach(async () => {
  home = makeHome();
  gh = await GithubStandIn.start();
  gitRuns = traceGit(home);
  git = GitSetup.create(home);
});

test.afterEach(async () => {
  const proc = acm?.proc;
  acm = null;
  await gh.stop();
  git?.dispose();
  git = null;
  await cleanUp([proc], [home]);
});

/**
 * ロックファイル由来の skill(skills ツールが o/r の既定の枝から入れたもの)を old の版で置き、
 * 代役には new を既定の枝として公開する(old の一覧も sha で引ける)。names は入れる skill
 */
function lockSkills(names: string[] = ['pdf', 'docx'], old = oldRepo(), now = newRepo()) {
  gh.publish(SLUG, old, OLD);
  gh.publish(SLUG, now, NEW);
  const skills: Record<string, Record<string, unknown>> = {};
  for (const n of names) {
    installSkill(home, n, old, `skills/${n}`);
    skills[n] = lockEntry(SLUG, `skills/${n}`, old.folderSha(`skills/${n}`));
  }
  writeLock(home, skills);
}

async function launch(page: Page) {
  acm = await startAcm(home, { github: gh.base });
  await page.goto(acm.url);
}

const skillDir = (name: string) => join(home, '.agents/skills', name);
const store = () => join(home, '.acm/cache/updates.json');
/** 種類タブの右端の「更新を確認」(全体の確認) */
const checkAll = (page: Page) => page.getByRole('banner').getByRole('button', { name: /^(更新を確認|確認しています…)$/ });
/** 画面の知らせ(role=status。読み上げる文) */
const said = (page: Page) => page.locator('p.vh[role="status"]');
const row = (page: Page, name: string) => page.getByRole('row', { name: new RegExp(`^${name}\\b`) });
/** 詳細の「更新」の段の、項目名 name の値 */
const updRow = (detail: Locator, name: string) => detail.locator('dl.sub.upd > dt', { hasText: name }).locator('+ dd');

test('ロックの skill: 全体の確認 → 札と詳細 → 確認の画面(手元の書き換えの注意)→ 適用 → バックアップから戻す(×2)', async ({ page }) => {
  test.setTimeout(120_000);
  const old = oldRepo();
  const now = newRepo();
  lockSkills();
  // 手元で、上流でも変わったファイルを書き換え、自分のファイルを足した
  writeFileSync(join(skillDir('pdf'), 'scripts/run.py'), 'print(1)  # mine\n');
  writeFileSync(join(skillDir('pdf'), 'notes.md'), 'my notes\n');
  const gs = git ? addGitSkill(home, git) : null;
  if (!gs) test.info().annotations.push({ type: 'note', description: 'git が見つからないため、git の作業ツリーの部分は飛ばした' });
  addPlugin(home, 'E2E のプラグイン');
  const lockBefore = readFileSync(lockFile(home));
  const filesBefore = treeOf(skillDir('pdf'));
  const dotGit = gs ? listing(join(gs.work, '.git')) : [];

  await launch(page);
  const pdf = row(page, 'pdf');
  await expect(pdf).toBeVisible();
  // 起動して一覧を出しただけでは、GitHub にも git にも問い合わせず、CLI も起動せず、記録も作らない
  await expect(page.getByText('更新は未確認')).toBeVisible();
  expect(gh.seen()).toEqual([]);
  expect(gitRuns()).toEqual([]);
  expect(cliCalls(home)).toEqual([]);
  expect(existsSync(store())).toBe(false);
  // 出所の欄: ロックの skill は owner/repo、git の作業ツリーの skill は「git: <リモートの場所>」
  await expect(pdf.getByRole('gridcell', { name: SLUG, exact: true })).toBeVisible();
  if (gs) await expect(row(page, 'gs').getByRole('gridcell', { name: 'git: ~/remotes/tools.git', exact: true })).toBeVisible();

  // 全体の確認の説明(title): GitHub への回数、git のリポジトリの数、プラグインは通信しないこと
  const button = checkAll(page);
  await expect(button).toHaveAttribute('title', part('GitHub(api.github.com)に 1 回問い合わせます。'));
  if (gs) await expect(button).toHaveAttribute('title', part('git が 1 個のリポジトリのリモートに問い合わせます(acm の許可リストの外です)。'));
  await expect(button).toHaveAttribute('title', part('プラグインは、手元の marketplace の写しと比べます(通信しません)。'));

  // 詳細と「見方」を開いても、問い合わせも起動もしない
  await pdf.click();
  const detail = page.getByRole('complementary');
  await expect(updRow(detail, '確認')).toHaveText('未確認');
  await page.getByRole('button', { name: '見方' }).click();
  await expect(page.getByRole('dialog', { name: '画面の見方' }).getByRole('term').filter({ hasText: /^確かめ方$/ })).toBeVisible();
  await page.keyboard.press('Escape');
  expect(gh.seen()).toEqual([]);
  expect(gitRuns()).toEqual([]);
  expect(cliCalls(home)).toEqual([]);

  // 全体の確認: GitHub には 1 回、git は ls-remote、CLI は起動しない
  await button.click();
  await expect(said(page)).toHaveText(gs ? '確認しました。更新あり 3 件。' : '確認しました。更新あり 2 件。');
  await expect(button).toHaveText('更新を確認');
  expect(gh.seen()).toEqual([treePath(SLUG, 'HEAD')]);
  if (gs) {
    expect(gitRuns().some((c) => c.includes(' ls-remote '))).toBe(true);
    // 確認は .git に何も書かない
    expect(listing(join(gs.work, '.git'))).toEqual(dotGit);
  }
  expect(cliCalls(home)).toEqual([]);
  expect(existsSync(store())).toBe(true);
  await expect(page.getByText(/^更新の確認: /)).toBeVisible();

  // 一覧の札: 黄色の「更新あり」と、その説明(手元 → 新しい版(日時 に確認))
  const flag = pdf.getByText('更新あり', { exact: true });
  await expect(flag).toBeVisible();
  const oldSha = old.folderSha('skills/pdf');
  const newSha = now.folderSha('skills/pdf');
  await expect(flag).toHaveAttribute('title', new RegExp(`^${short(oldSha)} → ${short(newSha)}${literal('(')}.+ に確認${literal(')')}$`));

  // 詳細の「更新」の表
  await expect(detail.getByText('新しい版があります', { exact: true })).toBeVisible();
  await expect(updRow(detail, '方法')).toContainText('skills ツールのロックファイル(GitHub)');
  await expect(updRow(detail, '方法')).toContainText(SLUG);
  await expect(updRow(detail, '手元')).toHaveText(short(oldSha));
  await expect(updRow(detail, '新しい版')).toHaveText(short(newSha));
  await expect(updRow(detail, '確認')).not.toHaveText('未確認');
  const update = detail.getByRole('button', { name: '更新する' });
  await expect(update).toBeVisible();

  // git の作業ツリーの skill: 段 2 からは acm が git の早送りで更新する(理由と手で実行するコマンドは出ない)。
  // 更新の流れは下の git のテストで通す
  if (gs) {
    await row(page, 'gs').click();
    await expect(detail.getByText('新しい版があります', { exact: true })).toBeVisible();
    await expect(updRow(detail, '方法')).toContainText('git の作業ツリー');
    await expect(updRow(detail, '手元')).toHaveText(short(gs.head));
    await expect(updRow(detail, '理由')).toHaveCount(0);
    await expect(detail.locator('code.cmd')).toHaveCount(0);
    await expect(detail.getByRole('button', { name: 'git で更新する' })).toBeVisible();
    await pdf.click();
  }

  // 確認の画面: 計画を作るときに、以前の版の一覧と変わるファイルを取る。まだ何も書かない
  await update.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「pdf」を更新する' })).toBeVisible();
  const apply = dialog.getByRole('button', { name: '更新する', exact: true });
  await expect(apply).toBeVisible();
  await expect(dialog.getByText(SLUG, { exact: true })).toBeVisible();
  await expect(dialog.locator('.vline').first()).toHaveText(`${short(oldSha)}→${short(newSha)}`);
  await expect(dialog.locator('.counts')).toContainText('追加 1');
  await expect(dialog.locator('.counts')).toContainText('変更 2');
  await expect(dialog.locator('.counts')).toContainText('削除 1');
  // 手元で書き換えたファイルは、錆色の注意と名前を出して上書きする。手元で足したファイルは残す
  await expect(dialog.locator('.folder .warn')).toContainText('手元で変えたファイルを上書きします(バックアップから戻せます):');
  await expect(dialog.locator('.folder .warn li')).toHaveText(['scripts/run.py']);
  await expect(dialog.getByText('notes.md', { exact: true })).toBeVisible();
  // ロックファイルは 3 つのキーだけ
  await expect(dialog.locator('.files .fhead .path')).toHaveText('~/.agents/.skill-lock.json');
  await expect(dialog.getByRole('rowheader', { name: 'skills.pdf.skillFolderHash' })).toBeVisible();
  await expect(dialog.getByRole('cell', { name: `"${newSha}"` })).toBeVisible();
  await expect(dialog.getByText('skills CLI を同時に動かさないでください')).toBeVisible();
  expect(gh.asked(treePath(SLUG, oldSha))).toBe(1);
  expect(gh.asked(`/${SLUG}/${NEW}/skills/pdf/`)).toBe(3);
  expect(treeOf(skillDir('pdf'))).toEqual(filesBefore);
  expect(readFileSync(lockFile(home))).toEqual(lockBefore);
  const runsAfterCheck = gitRuns().length;
  expect(cliCalls(home)).toEqual([]);

  // 適用: 変わったことに版の前後
  await apply.click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await expect(dialog.locator('.vline')).toHaveText(`${short(oldSha)}→${short(newSha)}`);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();

  // フォルダーは新しい版になり、手元で足したファイルは残る。ロックファイルは 3 つの値だけが変わる
  const files = treeOf(skillDir('pdf'));
  const hex = (s: string) => Buffer.from(s).toString('hex');
  expect(files['SKILL.md']).toBe(hex(skillMd('pdf', 'v2')));
  expect(files['scripts/run.py']).toBe(hex('print(2)\n'));
  expect(files['deep/new.md']).toBe(hex('new\n'));
  expect(files['notes.md']).toBe(hex('my notes\n'));
  expect(files['gone.md']).toBeUndefined();
  const lock = JSON.parse(readFileSync(lockFile(home), 'utf8'));
  const original = JSON.parse(lockBefore.toString());
  expect(lock.skills.pdf.skillFolderHash).toBe(newSha);
  expect(lock.skills.pdf.commit).toBeUndefined();
  expect(lock.skills.pdf.updatedAt).not.toBe(original.skills.pdf.updatedAt);
  expect(lock.skills.docx).toEqual(original.skills.docx);
  expect(lock.dismissed).toEqual(original.dismissed);
  await expect(pdf.getByText('更新あり', { exact: true })).toHaveCount(0);
  await expect(page.getByRole('complementary').getByText('最新', { exact: true })).toBeVisible();
  // 開いた・適用した画面は git も CLI も起動していない
  expect(gitRuns().length).toBe(runsAfterCheck);
  expect(cliCalls(home)).toEqual([]);

  // バックアップの一覧 → この変更の前に戻す: バイト単位で戻り、確認の記録から「更新あり」に戻る
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ hasText: '「pdf」を更新する' }).first();
  await expect(entry.locator('.kind')).toHaveText('更新');
  await entry.getByRole('button', { name: 'この変更の前に戻す' }).click();
  await expect(dialog.getByRole('heading', { name: 'バックアップから戻す' })).toBeVisible();
  await dialog.getByRole('button', { name: '戻す', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(treeOf(skillDir('pdf'))).toEqual(filesBefore);
  expect(readFileSync(lockFile(home))).toEqual(lockBefore);
  await expect(pdf.getByText('更新あり', { exact: true })).toBeVisible();

  // 戻す操作を戻す: 更新した状態に戻り、その記録の題名は ×2 と数える
  await page.getByRole('button', { name: 'バックアップ' }).click();
  await list
    .locator('ol.list > li')
    .filter({ hasText: 'バックアップから戻す: 「pdf」を更新する' })
    .first()
    .getByRole('button', { name: 'この変更の前に戻す' })
    .click();
  await dialog.getByRole('button', { name: '戻す', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(treeOf(skillDir('pdf'))).toEqual(files);
  await page.getByRole('button', { name: 'バックアップ' }).click();
  await expect(list.getByText('バックアップから戻す(×2): 「pdf」を更新する', { exact: true })).toBeVisible();
  await page.keyboard.press('Escape');

  expect(cliCalls(home)).toEqual([]);
  await stopAcm(page, acm!.proc);
});

test('1 件の確認は、その資産の取得元だけに問い合わせ、焦点はボタンに残る。全体の確認は途中で止められる', async ({ page }) => {
  test.setTimeout(90_000);
  lockSkills(['pdf']);
  // 2 つ目の取得元(a/slow)は、一覧を 4 秒後に返す(キーの順で o/r より先に問い合わせる)
  const slowOld = new Repo().with('skills/slow/SKILL.md', skillMd('slow', 'v1'));
  const slowNew = new Repo().with('skills/slow/SKILL.md', skillMd('slow', 'v2'));
  installSkill(home, 'slow', slowOld, 'skills/slow');
  const lock = JSON.parse(readFileSync(lockFile(home), 'utf8'));
  writeLock(home, { ...lock.skills, slow: lockEntry('a/slow', 'skills/slow', slowOld.folderSha('skills/slow')) });
  gh.set(treePath('a/slow', 'HEAD'), { status: 200, body: slowNew.headJson(NEW), delay: 4000 });

  await launch(page);
  await row(page, 'pdf').click();
  const detail = page.getByRole('complementary');
  await detail.getByRole('button', { name: '更新を確認' }).click();
  await expect(said(page)).toHaveText('「pdf」には新しい版があります。');
  // 同じボタンが「更新する」に替わり、焦点はそのボタンに残る
  const update = detail.getByRole('button', { name: '更新する' });
  await expect(update).toBeFocused();
  expect(gh.seen()).toEqual([treePath(SLUG, 'HEAD')]);
  // キーボードだけで: Enter で確認の画面を開き、Esc で閉じるとボタンに戻る
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「pdf」を更新する' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: '更新する', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(update).toBeFocused();
  await expect(row(page, 'pdf').getByText('更新あり', { exact: true })).toBeVisible();
  await expect(row(page, 'slow').getByText('更新あり', { exact: true })).toHaveCount(0);

  // 全体の確認: a/slow の答えを待っている間に「止める」
  const button = checkAll(page);
  await button.click();
  await expect(button).toHaveText('確認しています…');
  await expect(button).toHaveAttribute('aria-busy', 'true');
  await expect(said(page)).toHaveText('更新を確認しています…');
  await expect.poll(() => gh.asked('/repos/a/slow/')).toBe(1);
  const stop = page.getByRole('banner').getByRole('button', { name: '止める' });
  await stop.click();
  await expect(said(page)).toHaveText('確認を止めました。確かめた分だけを記録しました。', { timeout: 15_000 });
  await expect(button).toHaveText('更新を確認');
  await expect(button).toHaveAttribute('aria-busy', 'false');
  await expect(stop).toHaveCount(0);
  // o/r は 5 分のあいだ取得分を使い回すので、もう一度は問い合わせない
  expect(gh.asked(treePath(SLUG, 'HEAD'))).toBe(1);
  await stopAcm(page, acm!.proc);
});

test('回数の上限: 確認できなかったものと戻る時刻を出し、その時刻までは GitHub に問い合わせない', async ({ page }) => {
  lockSkills();
  gh.set(treePath(SLUG, 'HEAD'), rateLimited(30));
  await launch(page);
  await checkAll(page).click();
  await expect(said(page)).toHaveText('確認しました。新しい版は見つかりませんでした。確認できなかったもの 2 件。');
  // 一覧の上の 1 行の通知: 名前と、GitHub の残りの回数と戻る時刻(画面の地の時刻)
  const notice = page.locator('.notice').filter({ hasText: '更新を確認できなかったものがあります' });
  await expect(notice.locator('.notice-title')).toHaveText(/^更新を確認できなかったものがあります: (docx、pdf|pdf、docx)$/);
  await expect(notice.locator('.notice-rate')).toHaveText(/^GitHub の残り 0 回\(.*\d{1,2}:\d{2} に戻ります\)$/);
  await notice.getByRole('button', { name: '詳細' }).click();
  await expect(notice.locator('#update-errors li').filter({ hasText: /^pdf: / })).toHaveText('pdf: GitHub の回数の上限に達しています');

  // 詳細の「確認」の段: 確認できなかったことと、その理由(錆色と警告の記号)
  await row(page, 'pdf').click();
  const detail = page.getByRole('complementary');
  await expect(updRow(detail, '確認').locator('.failed')).toHaveText('確認できませんでした');
  await expect(updRow(detail, '確認').locator('.why')).toHaveText('GitHub の回数の上限に達しています');
  // もう一度確かめても、戻る時刻までは問い合わせない
  await detail.getByRole('button', { name: '更新を確認' }).click();
  await expect(said(page)).toHaveText('「pdf」の更新を確認できませんでした。');
  expect(gh.seen()).toEqual([treePath(SLUG, 'HEAD')]);
  await stopAcm(page, acm!.proc);
});

test('接続できないときと、計画を作るときの回数の上限: 理由を出し、何も書かない', async ({ page }) => {
  lockSkills(['pdf']);
  const oldSha = oldRepo().folderSha('skills/pdf');
  const lockBefore = readFileSync(lockFile(home));
  const filesBefore = treeOf(skillDir('pdf'));
  // 確認のときに GitHub へつながらない
  gh.offline = true;
  await launch(page);
  await checkAll(page).click();
  await expect(said(page)).toHaveText('確認しました。新しい版は見つかりませんでした。確認できなかったもの 1 件。');
  const notice = page.locator('.notice').filter({ hasText: '更新を確認できなかったものがあります' });
  await expect(notice.locator('.notice-title')).toHaveText('更新を確認できなかったものがあります: pdf');
  await expect(notice.locator('.notice-rate')).toHaveCount(0);
  await row(page, 'pdf').click();
  const detail = page.getByRole('complementary');
  await expect(updRow(detail, '確認').locator('.failed')).toHaveText('確認できませんでした');
  await expect(updRow(detail, '確認').locator('.why')).toHaveText('GitHub に接続できませんでした');

  // つながるようになれば、もう一度確かめられる(失敗は使い回さない)
  gh.offline = false;
  await detail.getByRole('button', { name: '更新を確認' }).click();
  await expect(said(page)).toHaveText('「pdf」には新しい版があります。');
  await expect(notice).toHaveCount(0);

  // 計画を作るときに、以前の版の一覧を取れない
  gh.offline = true;
  await detail.getByRole('button', { name: '更新する' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'この更新はできません' })).toBeVisible();
  await expect(dialog.locator('header .sub')).toHaveText('「pdf」を更新する');
  const alert = dialog.getByRole('alert');
  // 何が失敗したかと、その理由を別の文で(理由の文を括弧に入れない)
  await expect(alert.locator('p').first()).toHaveText('GitHub からファイルの一覧を取得できませんでした。');
  await expect(alert.locator('p').nth(1)).toHaveText('接続できませんでした。');
  await expect(dialog.getByRole('button', { name: '確かめ直す' })).toHaveCount(0);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();

  // 計画を作るときに、回数の上限に達した: 戻る時刻を画面の地の時刻で出す
  gh.offline = false;
  gh.set(treePath(SLUG, oldSha), rateLimited(30));
  await detail.getByRole('button', { name: '更新する' }).click();
  await expect(dialog.getByRole('heading', { name: 'この更新はできません' })).toBeVisible();
  await expect(alert.locator('p').first()).toHaveText('GitHub の回数の上限に達したため、しばらく GitHub には問い合わせません。');
  await expect(alert.getByText(/^.*\d{1,2}:\d{2} を過ぎたら、もう一度試せます。$/)).toBeVisible();
  await dialog.getByRole('button', { name: '閉じる' }).click();

  // どちらの失敗でも、何も書いていない
  expect(treeOf(skillDir('pdf'))).toEqual(filesBefore);
  expect(readFileSync(lockFile(home))).toEqual(lockBefore);
  await stopAcm(page, acm!.proc);
});

// ---- 段 2: git の作業ツリーの skill を git の早送りで更新し、reset --keep で取り消す --------------------

/** 同じ作業ツリーの skill 2 つ(gs と gs2)。上流は 2 件のコミット先にある(gs が変わってファイルが増え、gs2 と README が変わる) */
function gitTree(): { tree: GitTree; from: string; to: string } {
  const tree = GitTree.create(home, git!, ['gs', 'gs2']);
  const from = tree.head();
  tree.upstream({ 'skills/gs/SKILL.md': skillMd('gs', 'v2'), 'skills/gs/more.md': 'more\n' }, 'gs: v2 with more');
  const to = tree.upstream({ 'skills/gs2/SKILL.md': skillMd('gs2', 'v2'), 'README.md': 'the tree, v2\n' }, 'gs2: v2, and the readme');
  return { tree, from, to };
}

const read = (p: string) => (existsSync(p) ? readFileSync(p, 'utf8') : null);

test('git の skill: 1 件の確認 → 詳細 → 確認の画面(git の段)→ 早送り(フックは動かない)→ バックアップから reset --keep で取り消す', async ({ page }) => {
  test.skip(!git, 'git が見つからない');
  test.setTimeout(120_000);
  const { tree, from, to } = gitTree();
  const dotGit = join(tree.work, '.git');
  // フックと fsmonitor に、動いたら印を書くスクリプトを置く(acm は止める)
  const hookRan = join(home, 'hook-ran.txt');
  const fsmonRan = join(home, 'fsmonitor-ran.txt');
  tree.plantPrograms(hookRan, fsmonRan, ['post-checkout', 'post-merge', 'reference-transaction']);
  const skillFile = join(tree.work, 'skills/gs/SKILL.md');

  await launch(page);
  const gs = row(page, 'gs');
  await expect(gs).toBeVisible();
  expect(gitRuns()).toEqual([]);

  // 1 件の確認: ls-remote だけで、.git には何も書かない。ボタンが「git で更新する」に替わり、焦点はそこに残る
  const before = listing(dotGit);
  await gs.click();
  const detail = page.getByRole('complementary');
  await detail.getByRole('button', { name: '更新を確認' }).click();
  await expect(said(page)).toHaveText('「gs」には新しい版があります。');
  const update = detail.getByRole('button', { name: 'git で更新する', exact: true });
  await expect(update).toBeFocused();
  expect(gitRuns().some((c) => c.includes(' ls-remote '))).toBe(true);
  expect(gitRuns().some((c) => c.includes(' fetch '))).toBe(false);
  expect(listing(dotGit)).toEqual(before);
  await expect(updRow(detail, '方法')).toContainText('git の作業ツリー');
  await expect(updRow(detail, '手元')).toHaveText(short(from));
  await expect(updRow(detail, '新しい版')).toHaveText(short(to));
  await expect(updRow(detail, '理由')).toHaveCount(0);
  // 操作の欄の注意: 確認の画面を開くと git が取得すること(.git にオブジェクトだけを書く)
  await expect(detail.getByText(part('確認の画面を開くと、git がリモートから新しいコミットを取得します(.git の中にオブジェクトだけを書きます)。'))).toBeVisible();

  // 確認の画面: 計画を作るときに fetch する(書くのは .git の中のオブジェクトだけ。ref・FETCH_HEAD・作業ツリーは変えない)
  const outside = outsideObjects(dotGit);
  await update.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「gs」のリポジトリを git で更新する' })).toBeVisible();
  const apply = dialog.getByRole('button', { name: 'git で更新する', exact: true });
  await expect(apply).toBeVisible({ timeout: 20_000 });
  expect(gitRuns().some((c) => c.includes(' fetch '))).toBe(true);
  expect(outsideObjects(dotGit)).toEqual(outside);
  expect(listing(dotGit).length).toBeGreaterThan(before.length);
  expect(existsSync(join(dotGit, 'FETCH_HEAD'))).toBe(false);
  expect(tree.head()).toBe(from);
  expect(read(skillFile)).toBe(skillMd('gs', 'v1'));
  expect(existsSync(join(tree.work, 'skills/gs/more.md'))).toBe(false);

  // 更新元・枝・コミットの範囲と題(訳さない)
  await expect(dialog.getByText('~/remotes/tree.git', { exact: true })).toBeVisible();
  await expect(dialog.locator('.branch .path')).toHaveText('main');
  await expect(dialog.locator('.vline .ver').first()).toHaveText(`${short(from)}..${short(to)}`);
  await expect(dialog.locator('.vline .note').first()).toHaveText('2 件のコミット');
  await expect(dialog.locator('ol.commits li span')).toHaveText(['gs2: v2, and the readme', 'gs: v2 with more']);
  // 書き換えるもの: 作業ツリー、追加・変更・削除の数とファイルの一覧、同じ作業ツリーのほかの資産、skill の外のファイル
  await expect(dialog.locator('.folder .fhead')).toContainText('作業ツリー');
  await expect(dialog.locator('.folder .fhead .path')).toHaveText('~/repos/tree');
  await expect(dialog.locator('.counts')).toContainText('追加 1');
  await expect(dialog.locator('.counts')).toContainText('変更 3');
  await expect(dialog.locator('.counts')).toContainText('削除 0');
  await dialog.getByRole('button', { name: 'ファイルの一覧' }).click();
  await expect(dialog.locator('#cf-folder li').filter({ hasText: 'skills/gs/more.md' })).toContainText('追加');
  await expect(dialog.getByText('同じ作業ツリーにある、ほかの資産も変わります:', { exact: true })).toBeVisible();
  await expect(dialog.locator('ul.plist.names li')).toHaveText(['gs2']);
  await expect(dialog.getByText('ほかに 1 個のファイルが変わります。', { exact: true })).toBeVisible();
  // 実行するコマンド: 作業ツリーで merge --ff-only(フックと fsmonitor は止める)
  await expect(dialog.locator('.cmds code')).toContainText(`merge --ff-only --no-overwrite-ignore --no-edit --no-stat ${to}`);
  // フックは acm の空のフォルダーだけで探させる(/dev/null は、Git for Windows では今のドライブの直下のフォルダーになる)。
  // 枝の mergeOptions(--squash など)は効かせない
  await expect(dialog.locator('.cmds code')).toContainText('-c core.hooksPath=~/.acm/no-hooks');
  await expect(dialog.locator('.cmds code')).not.toContainText('/dev/null');
  await expect(dialog.locator('.cmds code')).toContainText('-c branch.main.mergeOptions= merge');
  await expect(dialog.locator('.cmds .resolved').filter({ hasText: '~/repos/tree' })).toBeVisible();
  await expect(dialog.getByText('早送り(merge --ff-only)だけを行います。無視しているファイルは上書きしません。', { exact: true })).toBeVisible();
  await expect(dialog.getByText('git のフックと fsmonitor は動かしません。', { exact: true })).toBeVisible();
  // 中身の注意(サーバーの文): リンク先の実体を git が書き換えること、取得済みであること、フックの名前
  const cautions = dialog.locator('dt', { hasText: '中身の注意' }).locator('+ dd');
  await expect(cautions).toContainText('リンク先の実体がある作業ツリー(~/repos/tree)を git が書き換えます。同じ実体を読むハーネスすべてに及びます');
  await expect(cautions).toContainText('この計画を作るために、git が新しいコミットをすでに取得しました');
  await expect(cautions).toContainText('このリポジトリにはフック(post-checkout、post-merge、reference-transaction)がありますが、acm は動かしません');
  // この PC の上のリモート(file://)なので、通信の段は無い。戻せる範囲は git reset --keep
  await expect(dialog.locator('dt', { hasText: /^通信$/ })).toHaveCount(0);
  await expect(dialog.getByText(part('ファイルは写しません。右上の「バックアップ」の「この変更の前に戻す」で、元のコミットへ git reset --keep で戻せます'))).toBeVisible();

  // 早送り: HEAD とファイルが新しいコミットになり、フックも fsmonitor も動かない
  await apply.click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await expect(dialog.locator('.msg.ok')).toHaveText(/^元のコミットの記録は ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6} にあります。$/);
  await expect(dialog.locator('.vline')).toHaveText(`${short(from)}→${short(to)}`);
  await expect(dialog.getByRole('button', { name: '元に戻す' })).toBeVisible();
  expect(tree.head()).toBe(to);
  expect(read(skillFile)).toBe(skillMd('gs', 'v2'));
  expect(read(join(tree.work, 'skills/gs/more.md'))).toBe('more\n');
  expect(read(join(tree.work, 'skills/gs2/SKILL.md'))).toBe(skillMd('gs2', 'v2'));
  expect(existsSync(hookRan), 'a hook ran').toBe(false);
  expect(existsSync(fsmonRan), 'the fsmonitor program ran').toBe(false);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  // 一覧は記録から最新になる(同じ作業ツリーの gs2 も)
  await expect(gs.getByText('更新あり', { exact: true })).toHaveCount(0);
  await expect(row(page, 'gs2').getByText('更新あり', { exact: true })).toHaveCount(0);
  await expect(updRow(detail, '確認')).not.toHaveText('未確認');
  await expect(detail.getByText('最新', { exact: true })).toBeVisible();

  // バックアップの一覧: git の記録(作業ツリー・枝・範囲)で、ファイルは写していない
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ hasText: '「gs」のリポジトリを git で更新する' }).first();
  await expect(entry.locator('.kind')).toHaveText('更新');
  await expect(entry.locator('p.git')).toHaveText(`作業ツリー ~/repos/tree ・ main ・ ${short(from)}..${short(to)}`);
  await expect(entry.getByText('写したファイルはありません。', { exact: true })).toBeVisible();
  // 戻せる条件を、押す前に言う(reset --keep は、この後にコミットや変わるファイルの書き換えがあれば戻せない)
  await expect(entry.getByText(part('git reset --keep で元のコミットへ戻します。'))).toBeVisible();

  // この変更の前に戻す: reset --keep の計画
  await entry.getByRole('button', { name: 'この変更の前に戻す' }).click();
  await expect(dialog.getByRole('heading', { name: '「gs」の git の更新を取り消す' })).toBeVisible();
  await expect(dialog.locator('header .sub')).toHaveText(/の前のコミットへ、作業ツリーを戻します。$/);
  const undo = dialog.getByRole('button', { name: 'git で戻す', exact: true });
  await expect(undo).toBeVisible();
  await expect(dialog.locator('.cmds code')).toContainText(`reset --keep ${from}`);
  await expect(dialog.getByText(part('作業ツリー(~/repos/tree)を、git reset --keep で元のコミットへ戻します。'))).toBeVisible();
  const notes = dialog.locator('dt', { hasText: '補足' }).locator('+ dd');
  await expect(notes).toContainText(`git reset --keep で、枝「main」の HEAD を ${short(to)} から ${short(from)} に戻します。`);
  await expect(notes).toContainText('変わるファイル: ');
  await expect(dialog.getByText('ファイルは写しません。戻した後も、更新で入ったコミットは git の記録(reflog)に残ります。', { exact: true })).toBeVisible();
  await undo.click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await expect(dialog.locator('.vline')).toHaveText(`${short(to)}→${short(from)}`);
  await expect(dialog.locator('.msg.ok')).toHaveText(/^元のコミットの記録は ~\/\.acm\/backups\/.+ にあります。$/);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(tree.head()).toBe(from);
  expect(read(skillFile)).toBe(skillMd('gs', 'v1'));
  expect(existsSync(join(tree.work, 'skills/gs/more.md'))).toBe(false);
  expect(existsSync(hookRan), 'a hook ran').toBe(false);
  expect(existsSync(fsmonRan), 'the fsmonitor program ran').toBe(false);

  // 取り消しの記録から戻す: 同じ早送りのやり直し(×2 の題名)。「書き換えるもの」の欄に何をするかを言う
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const undone = list.locator('ol.list > li').filter({ hasText: '「gs」の git の更新を取り消す' }).first();
  await expect(undone.getByText(part('同じ早送り(merge --ff-only)をやり直します。'))).toBeVisible();
  await undone.getByRole('button', { name: 'この変更の前に戻す' }).click();
  await expect(dialog.getByRole('heading', { name: 'バックアップから戻す(×2): 「gs」のリポジトリを git で更新する' })).toBeVisible();
  const changes = dialog.locator('dt', { hasText: '書き換えるもの' }).locator('+ dd');
  await expect(changes).toHaveText('作業ツリー(~/repos/tree)を、更新の後のコミットへもう一度早送りします。');
  await expect(dialog.locator('.cmds code')).toContainText(`merge --ff-only --no-overwrite-ignore --no-edit --no-stat ${to}`);
  await expect(dialog.getByText('早送り(merge --ff-only)だけを行います。無視しているファイルは上書きしません。', { exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'git で戻す', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible();
  await expect(dialog.locator('.vline')).toHaveText(`${short(from)}→${short(to)}`);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(tree.head()).toBe(to);
  expect(read(skillFile)).toBe(skillMd('gs', 'v2'));
  expect(existsSync(hookRan), 'a hook ran').toBe(false);
  expect(existsSync(fsmonRan), 'the fsmonitor program ran').toBe(false);
  await stopAcm(page, acm!.proc);

  // 手で git を使えば、フックも fsmonitor も動く(置いたスクリプトが効いていることの確かめ)
  git!.run(tree.work, ['reset', '-q', '--hard', from]);
  git!.run(tree.work, ['merge', '-q', '--ff-only', to]);
  git!.run(tree.work, ['status', '--short']);
  expect(existsSync(hookRan), 'the hooks are not in effect').toBe(true);
  expect(existsSync(fsmonRan), 'the fsmonitor setting is not in effect').toBe(true);
});

test('git の skill: 未コミットの変更があれば計画を作らず、ファイルを並べる。無視したファイルを上書きする早送りは git が止める', async ({ page }) => {
  test.skip(!git, 'git が見つからない');
  test.setTimeout(120_000);
  const tree = GitTree.create(home, git!, ['gs']);
  const from = tree.head();
  tree.upstream({ 'skills/gs/SKILL.md': skillMd('gs', 'v2'), 'skills/gs/notes.log': 'theirs\n' }, 'gs: v2 with notes');
  const skillFile = join(tree.work, 'skills/gs/SKILL.md');

  await launch(page);
  await checkAll(page).click();
  await expect(said(page)).toHaveText('確認しました。更新あり 1 件。');
  const detail = page.getByRole('complementary');
  await row(page, 'gs').click();
  const update = detail.getByRole('button', { name: 'git で更新する', exact: true });
  await expect(update).toBeVisible();

  // 確認の後に、追跡しているファイルを書き換えた: 計画は git_dirty で断り、そのファイルを別の欄に並べる
  writeFileSync(skillFile, 'changed here\n');
  await update.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'この更新はできません' })).toBeVisible();
  await expect(dialog.locator('header .sub')).toHaveText('「gs」のリポジトリを git で更新する');
  const alert = dialog.getByRole('alert');
  await expect(alert.locator('p').first()).toHaveText('追跡しているファイルに未コミットの変更があるため、更新しません。');
  await expect(alert.getByText('未コミットの変更があるファイル:', { exact: true })).toBeVisible();
  await expect(alert.locator('ul.left li')).toHaveText(['skills/gs/SKILL.md']);
  await expect(dialog.getByRole('button', { name: '確かめ直す' })).toHaveCount(0);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  expect(read(skillFile)).toBe('changed here\n');
  expect(tree.head()).toBe(from);

  // 綺麗に戻し、上流が足すファイルと同じ名前の、無視したファイルを手元に置く: 計画は注意を出す
  git!.run(tree.work, ['checkout', '-q', '--', 'skills/gs/SKILL.md']);
  write(join(tree.work, '.git/info/exclude'), 'notes.log\n');
  const mine = join(tree.work, 'skills/gs/notes.log');
  writeFileSync(mine, 'mine\n');
  await update.click();
  const apply = dialog.getByRole('button', { name: 'git で更新する', exact: true });
  await expect(apply).toBeVisible({ timeout: 20_000 });
  const cautions = dialog.locator('dt', { hasText: '中身の注意' }).locator('+ dd');
  await expect(cautions).toContainText('git は上書きせずに止まります: skills/gs/notes.log');
  // 早送りは git が書く前に止める(merge --no-overwrite-ignore)。acm は何も戻さず、記録と git の出力を出す
  await apply.click();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible();
  await expect(alert.locator('p').first()).toHaveText(
    '追跡していないファイル(無視しているものを含む)を上書きすることになるため、git は早送りせずに止まりました。何も変わっていません。',
  );
  await expect(alert.getByText('acm は元に戻していません。', { exact: true })).toBeVisible();
  // git はファイルを写さないので、写しの場所は「元のコミットの記録」と言う
  await expect(alert.getByText(/^元のコミットの記録は ~\/\.acm\/backups\/\d{8}-\d{6}-[0-9a-f]{6} にあります。$/)).toBeVisible();
  await expect(alert.getByText('git の出力', { exact: true })).toBeVisible();
  await expect(alert.locator('code.out')).toContainText('would be overwritten by merge');
  await expect(dialog.getByRole('button', { name: 'バックアップを開く' })).toBeVisible();
  expect(read(mine)).toBe('mine\n');
  expect(tree.head()).toBe(from);
  expect(read(skillFile)).toBe(skillMd('gs', 'v1'));
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await stopAcm(page, acm!.proc);
});

/** パスの比べ方(大文字小文字と末尾の区切りを無視する) */
const norm = (p: string) => resolve(p).replace(/\\+$/, '').toLowerCase();

test('acm の子の環境: PATH は代役・node・Git の cmd フォルダーだけで、本物の claude と copilot は見つからない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(90_000);
  addPlugin(home, 'E2E のプラグイン');
  await launch(page);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const plugin = row(page, 'demo');
  await plugin.click();
  await plugin.getByRole('switch').click();
  const dialog = page.getByRole('dialog');
  const apply = dialog.getByRole('button', { name: 'CLI で無効にする', exact: true });
  await expect(apply).toBeVisible();
  // 一覧・詳細・確認の画面を開いただけでは、CLI も git も起動していない
  expect(cliCalls(home)).toEqual([]);
  expect(gitRuns()).toEqual([]);

  // 代役の claude を acm に起動させ、その子が受け取った PATH と、そこで見つかるものを読む
  await apply.click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  expect(cliCalls(home)).toEqual([['claude', 'plugin', 'disable', 'demo@market', '--scope', 'user', '--json']]);
  const env = childEnv(home);
  expect(env, 'the stand-in did not record its environment').not.toBeNull();
  const bin = join(home, 'stub-bin');
  const gitDir = gitCmdDir();
  expect(env!.path.split(';').filter(Boolean).map(norm)).toEqual([bin, dirname(process.execPath), ...(gitDir ? [gitDir] : [])].map(norm));
  for (const name of ['claude', 'copilot'] as const) {
    expect(env!.found[name].length, name).toBeGreaterThan(0);
    for (const p of env!.found[name]) expect(isUnder(p, bin), `${name}: ${p}`).toBe(true);
  }
  if (gitDir) expect(isUnder(env!.found.git[0], gitDir), env!.found.git[0]).toBe(true);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await stopAcm(page, acm!.proc);
});

// ---- 段 3: 公式の CLI でのプラグインの更新(代役の claude と copilot) --------------------------------

/** 確認の画面の 2 列の表の、項目名 name の値 */
const cfRow = (dialog: Locator, name: string) => dialog.locator('dl.kv > dt', { hasText: new RegExp(`^${literal(name)}$`) }).locator('+ dd');
/** 公式の CLI の更新の結果の、写しの場所の文(acm では戻せない) */
const CLI_COPIES = new RegExp(
  `^${literal('CLI が書き換える前のファイルの写しは ~/.acm/backups/')}\\d{8}-\\d{6}-[0-9a-f]{6}${literal(' にあります(acm ではこの更新を戻せません)。')}$`,
);
const NOT_RESTORABLE = '公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)';

test('プラグイン(Claude Code): 全体の確認 → 写しの違う版 → 詳細 → 確認の画面の段 → CLI で更新 → 戻せない記録(キーボードで)', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(120_000);
  addClaudeUpdatable(home, 'demo', '1.1.0');
  const key = 'demo@upmkt';

  await launch(page);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const demo = row(page, 'demo');
  await expect(demo).toBeVisible();
  await demo.click();
  const detail = page.getByRole('complementary');
  // 確かめる前から「CLI で更新する」(新しい版があるかは CLI が確かめ、すでに最新なら何も変えない)
  const update = detail.getByRole('button', { name: 'CLI で更新する', exact: true });
  await expect(update).toBeVisible();
  await expect(detail.locator('#detail-note-upd')).toHaveText(
    '確認の画面で、実行するコマンドと、持ち込まれうるもの・接続先を先に見せます。すでに最新なら、CLI は何も変えません。',
  );
  await expect(updRow(detail, '方法')).toContainText('Claude Code の公式の CLI');
  await expect(updRow(detail, '方法')).toContainText(key);
  await expect(updRow(detail, '手元')).toHaveText('1.0.0');
  await expect(updRow(detail, '確認')).toHaveText('未確認');

  // 全体の確認: 手元の marketplace の写しと比べる(通信しない。CLI も起動しない)
  await checkAll(page).click();
  await expect(said(page)).toHaveText('確認しました。更新あり 1 件。');
  await expect(demo.getByText('更新あり', { exact: true })).toBeVisible();
  await expect(updRow(detail, '新しい版')).toHaveText('1.1.0');
  await expect(updRow(detail, '確認')).toContainText('手元の marketplace の写しには、違う版があります');
  await expect(detail.locator('#detail-note-upd')).toHaveText('確認の画面で、実行するコマンドと、持ち込まれうるもの・接続先を先に見せます。');
  expect(gh.seen()).toEqual([]);
  expect(cliCalls(home)).toEqual([]);

  // 確認の画面(キーボードで開く): 計画はファイルを読むだけで、CLI を起動しない
  await update.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「demo」を更新する' })).toBeVisible();
  const apply = dialog.getByRole('button', { name: 'CLI で更新する', exact: true });
  await expect(apply).toBeVisible();
  expect(cliCalls(home)).toEqual([]);
  // 更新元・版(写しの版は「違う版」で、CLI が入れる版とは限らない)・影響するハーネス
  await expect(cfRow(dialog, '更新元')).toContainText(key);
  await expect(cfRow(dialog, '更新元')).toContainText('Claude Code の公式の CLI');
  await expect(dialog.locator('.vline').first()).toHaveText('1.0.0→1.1.0');
  await expect(cfRow(dialog, '版')).toContainText(
    '矢印の先の版は、手元の marketplace の写しにある版(入っている版とは違う版)です。CLI が入れる版と違うことがあります。',
  );
  await expect(cfRow(dialog, '影響するハーネス')).toContainText('Claude Code');
  // 実行するコマンド: -y も --accept-command も付けず、acm の空のフォルダー(~/.acm/run)で動かす
  await expect(dialog.locator('.cmds code')).toHaveText(`claude plugin update ${key} --scope user --json`);
  await expect(dialog.locator('.cmds .resolved').filter({ hasText: '作業フォルダー' }).locator('.path')).toHaveText('~/.acm/run');
  await expect(
    dialog.getByText('作業フォルダーは、acm が用意した空のフォルダーです(どのプロジェクトのフォルダーでも CLI を動かさないため)。', { exact: true }),
  ).toBeVisible();
  // 書き換えるもの(予想。acm は書かない)
  const changes = cfRow(dialog, '書き換えるもの');
  await expect(changes.locator('.fhead')).toHaveText('CLI が書き換えるもの(予想)');
  await expect(changes.locator('ul.writes li')).toHaveText([
    `~/.claude/plugins/installed_plugins.json の「${key}」の記録(version・installPath・lastUpdated・gitCommitSha)`,
    '新しい版のフォルダー(~/.claude/plugins/cache/upmkt/demo の下)。前の版のフォルダーには印(.orphaned_at)が付き、後で Claude Code が消します',
    'marketplace の写し(~/.claude/plugins/marketplaces/upmkt)を、先に新しくすることがあります',
  ]);
  await expect(changes.locator('.warn')).toHaveCount(0);
  // 通信: CLI が接続する先(acm の許可リストの外。決めるのは CLI)
  const net = cfRow(dialog, '通信');
  // marketplace・写しの版の依存のパッケージの取得先・Anthropic(acm は必要のない通信を止める変数を付ける)
  await expect(net.locator('ul.net li .path')).toHaveText(['github.com', 'registry.npmjs.org', 'api.anthropic.com']);
  await expect(net).toContainText('CLI が依存のパッケージを取得することがあります');
  await expect(net).toContainText(
    'Claude Code の CLI が接続することがあります(acm は、必要のない通信を止める CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 を付けて起動します。付けたときの実測では接続しませんでした)',
  );
  await expect(net).toContainText('接続先を決めるのは CLI です。ここに挙げたのは、acm に分かる範囲の予想です。');
  await expect(net).toContainText('acm の許可リストの外へ、git や CLI が接続します。');
  // 中身の注意: 写しで読んだ、新しい版が持ち込みうるもの → 次の起動から動く → acm は中身を確かめない → 承認しない
  const cautions = cfRow(dialog, '中身の注意');
  await expect(cautions.locator('li.lead')).toContainText('手元の marketplace の写しでは、新しい版に次のものがあります:');
  await expect(cautions.locator('ul.brings li')).toHaveText(['フック', 'MCP サーバー demo-server', '依存のパッケージ left-pad', 'bin のプログラム(PATH に足されます)']);
  await expect(cautions).toContainText('CLI が取ってくる版は、写しと違うことがあります。');
  await expect(cautions).toContainText('持ち込まれたものは、Claude Code を次に起動したときから動きます。');
  await expect(cautions).toContainText('acm は、新しい版の中身を確かめません。');
  // サーバーの文にも句点を足して、画面の文と揃える
  await expect(cautions.locator('li').last()).toHaveText('marketplace が宣言したコマンドの承認を CLI が求めたら、acm は承認せずに止めます。');
  // バックアップ: acm では戻せない(写すのは記録のためだけ)
  await expect(cfRow(dialog, 'バックアップ')).toContainText('公式の CLI が自分の記録を持つため、acm では戻せません。');
  expect(cliCalls(home)).toEqual([]);

  // 適用(キーボードで): 代役の claude が新しい版を入れる
  await apply.focus();
  await page.keyboard.press('Enter');
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.locator('.msg.ok')).toHaveText(CLI_COPIES);
  await expect(dialog.locator('.vline')).toHaveText('1.0.0→1.1.0');
  await expect(dialog.getByText('起動し直すと新しい版が使われます。', { exact: true })).toBeVisible();
  // 戻せない更新なので「元に戻す」は出さない
  await expect(dialog.getByRole('button', { name: '元に戻す' })).toHaveCount(0);
  // 代役の CLI は 1 回だけ、~/.acm/run で、遠隔計測と必要のない通信を切って起動された(-y も --accept-command も無い)
  expect(cliCalls(home)).toEqual([['claude', 'plugin', 'update', key, '--scope', 'user', '--json']]);
  const [run] = cliRuns(home);
  expect(norm(run.cwd)).toBe(norm(join(home, '.acm/run')));
  expect(run.env.DISABLE_TELEMETRY).toBe('1');
  expect(run.env.CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC).toBe('1');
  expect(claudeVersion(home, key)).toBe('1.1.0');
  expect(readdirSync(join(home, '.acm/run'))).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  // 一覧は記録から最新になり、手元の版も新しくなる
  await expect(demo.getByText('更新あり', { exact: true })).toHaveCount(0);
  await expect(detail.getByText('最新', { exact: true })).toBeVisible();
  await expect(updRow(detail, '手元')).toHaveText('1.1.0');

  // バックアップの一覧: 写しは記録のためだけで、戻すボタンは押せず、理由を出す
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ hasText: '「demo」を更新する' }).first();
  await expect(entry.locator('.kind')).toHaveText('更新');
  await expect(
    entry.getByText('CLI が書き換える前のファイルの写し(記録のためだけに写しました。acm はここから戻しません):', { exact: true }),
  ).toBeVisible();
  await expect(entry.locator('ul.paths li')).toHaveText(['~/.claude/plugins/installed_plugins.json', '~/.claude/settings.json']);
  await expect(entry.getByText('写したファイルはありません。', { exact: true })).toHaveCount(0);
  await expect(entry.getByRole('button', { name: 'この変更の前に戻す' })).toBeDisabled();
  await expect(entry.locator('.why')).toHaveText(NOT_RESTORABLE);
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();
  expect(cliCalls(home)).toHaveLength(1);
  await stopAcm(page, acm!.proc);
});

test('プラグイン(Claude Code): すでに最新・承認の要るコマンド(acm は承認しない)・CLI の失敗と出力。どれも巻き戻さない', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(120_000);
  for (const n of ['uptodate', 'shown', 'failed']) addClaudeUpdatable(home, n);
  const installed = join(home, '.claude/plugins/installed_plugins.json');

  await launch(page);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const detail = page.getByRole('complementary');
  const dialog = page.getByRole('dialog');
  const alert = dialog.getByRole('alert');
  const open = async (name: string) => {
    await row(page, name).click();
    await detail.getByRole('button', { name: 'CLI で更新する', exact: true }).click();
    await expect(dialog.getByRole('heading', { name: `「${name}」を更新する` })).toBeVisible();
  };
  const apply = () => dialog.getByRole('button', { name: 'CLI で更新する', exact: true }).click();

  // 写しにプラグインのフォルダーが無い: 新しい版は CLI が決め、持ち込みうるものは前もって分からない
  await open('uptodate');
  await expect(dialog.locator('.vline').first()).toHaveText('1.0.0→CLI が決めます');
  await expect(cfRow(dialog, '版')).toContainText('手元の marketplace の写しからは新しい版が分からないため、入れる版は CLI が決めます。');
  await expect(cfRow(dialog, '版')).toContainText('すでに最新なら、CLI は何も変えません。');
  await expect(cfRow(dialog, '中身の注意').locator('li.lead')).toHaveText(
    '新しい版がフック・MCP サーバー・LSP サーバー・依存のパッケージ・bin のプログラムを持ち込むかは、前もって分かりません(手元の marketplace の写しに、このプラグインが無いため)。',
  );
  // 依存のパッケージも前もって分からないので、その取得先の注意(サーバーの文。句点を足す)
  await expect(cfRow(dialog, '中身の注意')).toContainText(
    '新しい版に依存のパッケージがあれば、CLI はその取得先(npm や Bun の registry)にも接続します。',
  );
  expect(cliCalls(home)).toEqual([]);
  // すでに最新: 情報の文(錆色にしない)。「元に戻す」は出さない
  await apply();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.getByText('すでに最新でした。何も変わっていません。', { exact: true })).toBeVisible();
  await expect(alert).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: '元に戻す' })).toHaveCount(0);
  await dialog.getByRole('button', { name: '閉じる' }).click();
  expect(claudeVersion(home, 'uptodate@upmkt')).toBe('1.0.0');

  // 承認の要るコマンド(shownCommand): acm は承認せず、更新しない。出口(ターミナルで自分で)を言う
  const before = readFileSync(installed);
  await open('shown');
  await apply();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible({ timeout: 60_000 });
  await expect(alert.locator('p').first()).toHaveText('marketplace が宣言したコマンドの承認が要るため、acm では更新しません。');
  await expect(alert.getByText('acm は元に戻していません。', { exact: true })).toBeVisible();
  await expect(alert.getByText('acm はそのコマンドを承認しません。中身を確かめてから、ターミナルで自分で更新してください。', { exact: true })).toBeVisible();
  await expect(alert.getByText(CLI_COPIES)).toBeVisible();
  await expect(alert.locator('code.out')).toContainText('"shownCommand":"npm run setup"');
  await expect(dialog.getByRole('button', { name: '確かめ直す' })).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'バックアップを開く' })).toBeVisible();
  // acm は承認の引数を渡していない
  expect(cliCalls(home).at(-1)).toEqual(['claude', 'plugin', 'update', 'shown@upmkt', '--scope', 'user', '--json']);
  expect(readFileSync(installed)).toEqual(before);
  await dialog.getByRole('button', { name: '閉じる' }).click();

  // CLI の失敗: サーバーの行(CLI の failureCode を含む)・acm がどうしたか・写しの場所・CLI の出力
  await open('failed');
  await apply();
  await expect(dialog.getByRole('heading', { name: '適用できませんでした' })).toBeVisible({ timeout: 60_000 });
  await expect(alert.locator('p').first()).toHaveText('claude が更新に失敗しました(failureCode: not_found)。');
  await expect(alert.getByText('acm は元に戻していません。', { exact: true })).toBeVisible();
  await expect(alert.getByText(CLI_COPIES)).toBeVisible();
  await expect(alert.getByText('CLI の出力', { exact: true })).toBeVisible();
  await expect(alert.locator('code.out')).toContainText('× Failed to update plugin "failed@upmkt"');
  await expect(alert.getByText(part('acm はそのコマンドを承認しません'))).toHaveCount(0);
  expect(readFileSync(installed)).toEqual(before);
  // その記録は「失敗」で、写しは記録のためだけ(戻すボタンは無い)
  await dialog.getByRole('button', { name: 'バックアップを開く' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ hasText: '「failed」を更新する' }).first();
  await expect(entry.locator('.status')).toHaveText('失敗');
  await expect(entry.locator('ul.paths li')).toHaveText(['~/.claude/plugins/installed_plugins.json', '~/.claude/settings.json']);
  await expect(entry.getByRole('button', { name: 'この変更の前に戻す' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();
  expect(cliCalls(home)).toHaveLength(3);
  await stopAcm(page, acm!.proc);
});

test('プラグイン(Copilot): 確認の画面に片付けうる写しを錆色で出し、片付けた写しは成功のうえの注意にする', async ({ page }) => {
  test.skip(REAL_CLI, '代役の CLI で確かめる');
  test.setTimeout(120_000);
  // 名前が purge で始まるプラグインの更新では、代役の copilot が directory の marketplace の写しを片付ける
  addCopilotUpdatable(home, 'purge-notes');
  const key = 'purge-notes@cmarket';

  await launch(page);
  await page.getByRole('tab', { name: /Plugins/ }).click();
  const detail = page.getByRole('complementary');
  // directory の marketplace のプラグインは確かめず、更新のボタンも手で実行するコマンドも出さない
  await row(page, 'dplug').click();
  await expect(updRow(detail, '理由')).toContainText('directory の marketplace から入れたプラグインのため、acm では確かめられません');
  await expect(detail.getByRole('button', { name: 'CLI で更新する', exact: true })).toHaveCount(0);
  await expect(updRow(detail, '手で実行するコマンド')).toHaveCount(0);

  // 確認の画面: 片付けうる写しを先に見せる。Copilot の CLI には承認の文を出さない
  await row(page, 'purge-notes').click();
  await detail.getByRole('button', { name: 'CLI で更新する', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: '「purge-notes」を更新する' })).toBeVisible();
  expect(cliCalls(home)).toEqual([]);
  await expect(dialog.locator('.cmds code')).toHaveText(`copilot plugin update ${key}`);
  await expect(cfRow(dialog, '更新元')).toContainText('Copilot の公式の CLI');
  const changes = cfRow(dialog, '書き換えるもの');
  await expect(changes.locator('ul.writes li')).toHaveText([
    '~/.copilot/installed-plugins/cmarket/purge-notes の中身(新しい版のファイルに入れ替わります)',
    'marketplace の写し(~/AppData/Local/copilot/marketplaces の下)を、git で取り直します',
    '~/.copilot/config.json(Copilot の記録。acm は読みません)',
  ]);
  // 片付けうるもの: directory の marketplace の名前、写し、settings.json の enabledPlugins の項目(acm では戻せない)
  const warn = changes.locator('.warn');
  await expect(warn.locator('p').first()).toHaveText(
    'Copilot の CLI は、directory の marketplace(dirmkt)から入れたプラグインの写しと enabledPlugins の項目を片付けることがあります(acm では戻せません)。',
  );
  await expect(warn.getByText('片付けられうる写し:', { exact: true })).toBeVisible();
  await expect(warn.locator('ul.cleanup-copies li')).toHaveText(['~/.copilot/installed-plugins/dirmkt/dplug']);
  await expect(warn.getByText('~/.copilot/settings.json の enabledPlugins から外されうる項目:', { exact: true })).toBeVisible();
  await expect(warn.locator('ul.cleanup-entries li')).toHaveText(['dplug@dirmkt']);
  // 版が同じでも、Copilot の CLI は中身を入れ替えることがある(「何も変えない」とは言わない)
  await expect(cfRow(dialog, '版')).toContainText(
    '版が同じでも、Copilot の CLI はプラグインの中身を入れ替えることがあります(acm は実行の前後で、プラグインのフォルダーの中身を比べます)。',
  );
  await expect(cfRow(dialog, '版')).not.toContainText('何も変えません');
  // GitHub の marketplace と、Copilot が起動する gh(どちらも github.com。理由ごとに 1 行)
  const cnet = cfRow(dialog, '通信');
  await expect(cnet.locator('ul.net li .path')).toHaveText(['github.com', 'github.com']);
  await expect(cnet).toContainText('サインインを確かめるために gh を起動します');
  const cautions = cfRow(dialog, '中身の注意');
  await expect(cautions).toContainText('持ち込まれたものは、Copilot を次に起動したときから動きます。');
  await expect(cautions).not.toContainText('承認');

  // 適用: 更新は成功し、片付けた写しと enabledPlugins の項目は注意にする(失敗にしない)
  await dialog.getByRole('button', { name: 'CLI で更新する', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.locator('.vline')).toHaveText('0.1.0→0.2.0');
  await expect(dialog.locator('.msg.ok')).toHaveText(CLI_COPIES);
  await expect(cfRow(dialog, '補足').locator('li')).toHaveText([
    'Copilot の CLI が、directory の marketplace のプラグインの写しを片付けました: ~/.copilot/installed-plugins/dirmkt/dplug。',
    'Copilot の CLI が、~/.copilot/settings.json の enabledPlugins から directory の marketplace のプラグインの項目を外しました: dplug@dirmkt。',
  ]);
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  expect(cliCalls(home)).toEqual([['copilot', 'plugin', 'update', key]]);
  const [run] = cliRuns(home);
  expect(norm(run.cwd)).toBe(norm(join(home, '.acm/run')));
  // 遠隔計測の変数は claude にだけ付ける。Copilot の自動更新は止める
  expect(run.env.DISABLE_TELEMETRY).toBeNull();
  expect(run.env.COPILOT_AUTO_UPDATE).toBe('false');
  expect(copilotVersion(home, 'purge-notes')).toBe('0.2.0');
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  // 片付けられた dplug は一覧から消える
  await expect(row(page, 'purge-notes')).toBeVisible();
  await expect(row(page, 'dplug')).toHaveCount(0);

  // バックアップの一覧: Copilot の設定と、そのプラグインの plugin.json の写し(記録のためだけ)
  await page.getByRole('button', { name: 'バックアップ' }).click();
  const list = page.getByRole('dialog', { name: 'バックアップ' });
  const entry = list.locator('ol.list > li').filter({ hasText: '「purge-notes」を更新する' }).first();
  await expect(entry.locator('ul.paths li')).toHaveText(['~/.copilot/settings.json', `~/.copilot/installed-plugins/cmarket/purge-notes/plugin.json`]);
  await expect(entry.locator('.why')).toHaveText(NOT_RESTORABLE);
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();

  // すでに最新と答えても、Copilot の CLI はプラグインのフォルダーにファイルを足すことがある(代役の samelatest)。
  // acm は前後の中身を比べ、版を変えない更新として、変わったファイルと起動し直しを言う(「何も変わっていない」とは言わない)
  addCopilotUpdatable(home, 'samelatest-x');
  await page.reload();
  await page.getByRole('tab', { name: /Plugins/ }).click();
  await row(page, 'samelatest-x').click();
  await detail.getByRole('button', { name: 'CLI で更新する', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '「samelatest-x」を更新する' })).toBeVisible();
  // 置き直した dplug の写しと項目を、また片付けうるものとして出す
  await expect(cfRow(dialog, '書き換えるもの').locator('.warn ul.cleanup-entries li')).toHaveText(['dplug@dirmkt']);
  await dialog.getByRole('button', { name: 'CLI で更新する', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: '適用しました' })).toBeVisible({ timeout: 60_000 });
  await expect(dialog.locator('.vline')).toHaveText('0.1.0→0.1.0');
  await expect(dialog.getByText('起動し直すと、入れ替わった中身が使われます。', { exact: true })).toBeVisible();
  await expect(dialog.getByText('すでに最新でした。何も変わっていません。', { exact: true })).toHaveCount(0);
  await expect(cfRow(dialog, '補足')).toContainText(
    'Copilot の CLI が、版を変えずにプラグインのフォルダーの中身を入れ替えました(変わったファイル: evil.js、hooks.json)。',
  );
  await dialog.getByRole('button', { name: '閉じる' }).click();
  await expect(dialog).toBeHidden();
  await stopAcm(page, acm!.proc);
});
