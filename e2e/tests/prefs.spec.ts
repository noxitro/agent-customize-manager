// 画面の設定(言語・種類タブ・並べ替え・1 文字キーの近道)の保存: acm.exe が ~/.acm/prefs.json に書き、次の起動では
// index.html に入れて返すので、最初の描画から保存した言語で出る。
// - 起動しただけでは PATCH を送らず、prefs.json も作らない
// - PATCH の本文は、変えたキーだけ(ほかのページで変えたキーを上書きしない)
// - 変えた直後に「終了」しても、送り切ってから止まる
// - 変えた直後に再読み込みしても、新しいページは変えた値で描き、見えている値と違う方を選べば保存される
// - 狭い幅でも、保存した種類タブ(と行の上の数字キーで選んだタブ)は、横にあふれた帯の見える位置に出る。
//   手で送った帯は、検索の入力や戻ってきたときの読み直しでは戻さない
// - 「見方」のスイッチで 1 文字キーの近道を止めると、/・数字・R は何もせず、再読み込みの後も止まったまま
// どの段階でも CSP の違反(securitypolicyviolation)が無いこと。
import { expect, test, type Browser, type Page, type Request } from '@playwright/test';
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { addPlugin, makeHome, startAcm, stopAcm, write, type Acm } from './support';

let home = '';
let running: Acm[] = [];

test.beforeEach(() => {
  home = makeHome({ ascii: true });
  running = [];
});

test.afterEach(async () => {
  for (const a of running) if (a.proc.exitCode === null) a.proc.kill();
  running = [];
  rmSync(home, { recursive: true, force: true });
});

const prefsFile = () => join(home, '.acm/prefs.json');
const readPrefs = (): Record<string, unknown> | null =>
  existsSync(prefsFile()) ? (JSON.parse(readFileSync(prefsFile(), 'utf8')) as Record<string, unknown>) : null;

async function launch(): Promise<Acm> {
  const a = await startAcm(home);
  running.push(a);
  return a;
}

/**
 * ページを読む前に仕込む: CSP の違反と、描画の途中に出た日本語の文字(lang="ja" の「日本語」を除く)を
 * window に記録する。
 */
async function watch(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { __csp: string[]; __ja: string[] };
    w.__csp = [];
    w.__ja = [];
    document.addEventListener('securitypolicyviolation', (e) => w.__csp.push(`${e.violatedDirective} ${e.blockedURI}`));
    const ja = /[　-ヿ㐀-䶿一-鿿＀-￯]/;
    const look = (n: Node) => {
      if (n.nodeType === Node.TEXT_NODE) {
        if (ja.test(n.textContent ?? '') && !n.parentElement?.closest('[lang="ja"]')) w.__ja.push(n.textContent ?? '');
      } else if (n.nodeType === Node.ELEMENT_NODE) {
        n.childNodes.forEach(look);
      }
    };
    new MutationObserver((records) => {
      for (const r of records) {
        r.addedNodes.forEach(look);
        if (r.type === 'characterData') look(r.target);
      }
    }).observe(document, { childList: true, subtree: true, characterData: true });
  });
}

async function cspViolations(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { __csp: string[] }).__csp);
}

const isPrefsPatch = (r: Request) => r.method() === 'PATCH' && new URL(r.url()).pathname === '/api/prefs';

/** /api/prefs への PATCH の本文を、送った順に集める(再読み込みの後も同じページで集め続ける) */
function patchBodies(page: Page): Record<string, unknown>[] {
  const bodies: Record<string, unknown>[] = [];
  page.on('request', (r) => {
    if (isPrefsPatch(r)) bodies.push(r.postDataJSON() as Record<string, unknown>);
  });
  return bodies;
}

/** acm.exe がいま持っている設定(GET /api/prefs。ページのセッションで読む) */
function serverPrefs(page: Page): Promise<Record<string, unknown>> {
  return page.evaluate(() => fetch('/api/prefs', { cache: 'no-store' }).then((r) => r.json() as Promise<Record<string, unknown>>));
}

test('起動して何もしなければ、PATCH は 0 件で prefs.json も作らない', async ({ page }) => {
  await watch(page);
  const patches = patchBodies(page);
  const acm = await launch();
  await page.goto(acm.url);
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();
  // まとめて送るまでの待ち(300 ms)より長く待つ
  await page.waitForTimeout(1000);
  expect(patches).toEqual([]);
  expect(existsSync(prefsFile())).toBe(false);
  await stopAcm(page, acm.proc);
  expect(patches).toEqual([]);
  expect(existsSync(prefsFile())).toBe(false);
  expect(await cspViolations(page)).toEqual([]);
});

/** 新しいブラウザの文脈(localStorage を持ち越さない)。ブラウザの言語は日本語のまま */
async function freshPage(browser: Browser): Promise<Page> {
  const ctx = await browser.newContext({ locale: 'ja-JP', viewport: { width: 1500, height: 900 } });
  const page = await ctx.newPage();
  await watch(page);
  return page;
}

test('EN・種類タブ・並べ替えは、終了して起動し直しても最初の描画から戻る', async ({ page, browser }) => {
  await watch(page);
  const bodies = patchBodies(page);
  const acm = await launch();
  await page.goto(acm.url);
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();

  // EN を押すと、PATCH が 200 で返り、prefs.json の lang が en になる。本文は変えたキー(lang)だけ
  const saved = page.waitForResponse((r) => isPrefsPatch(r.request()));
  await page.getByRole('button', { name: 'EN', exact: true }).click();
  const res = await saved;
  expect(res.status()).toBe(200);
  expect(res.request().postDataJSON()).toEqual({ lang: 'en' });
  expect(readPrefs()).toEqual({ version: 1, lang: 'en' });

  // 種類タブを MCP、並べ替えを名前順に
  await page.getByRole('tab', { name: /MCP/ }).click();
  await page.getByRole('combobox', { name: 'Sort' }).selectOption('name');
  await expect.poll(readPrefs).toEqual({ version: 1, lang: 'en', kind: 'mcp', sort: 'name' });
  // 後の PATCH も変えたキーだけ(lang は送り直さない。300 ms でまとめるので、kind と sort は 1 つの本文に入ることがある)
  await expect.poll(() => Object.assign({}, ...bodies.slice(1))).toEqual({ kind: 'mcp', sort: 'name' });
  expect(bodies[0]).toEqual({ lang: 'en' });
  for (const b of bodies.slice(1)) expect(Object.keys(b).every((k) => k === 'kind' || k === 'sort'), JSON.stringify(b)).toBe(true);
  expect(await cspViolations(page)).toEqual([]);
  await stopAcm(page, acm.proc, 'en');

  // 同じ HOME で起動し直す(ポートは変わる)。別の文脈なので、localStorage は使えない
  const again = await launch();
  const page2 = await freshPage(browser);
  await page2.goto(again.url, { waitUntil: 'domcontentloaded' });
  // index.html の時点で英語(acm.exe が html の属性と meta に入れて返す)
  const first = await page2.evaluate(() => ({
    lang: document.documentElement.lang,
    acmLang: document.documentElement.dataset.acmLang,
    meta: document.querySelector('meta[name="acm-prefs"]')?.getAttribute('content') ?? null,
  }));
  expect(first.lang).toBe('en');
  expect(first.acmLang).toBe('en');
  expect(JSON.parse(first.meta ?? '{}')).toMatchObject({ lang: 'en', kind: 'mcp', sort: 'name' });
  await expect(page2.getByRole('tab', { name: /MCP/ })).toHaveAttribute('aria-selected', 'true');
  await expect(page2.getByRole('row', { name: /e2e-srv/ })).toBeVisible();
  await expect(page2.getByRole('combobox', { name: 'Sort' })).toHaveValue('name');
  await expect(page2.getByRole('button', { name: 'Quit' })).toBeVisible();
  // 描画の途中にも日本語は出ていない
  expect(await page2.evaluate(() => (window as unknown as { __ja: string[] }).__ja)).toEqual([]);
  expect(await cspViolations(page2)).toEqual([]);
  await stopAcm(page2, again.proc, 'en');
  await page2.context().close();
});

test('変えた直後に「終了」しても、変更は保存される', async ({ page }) => {
  await watch(page);
  const acm = await launch();
  await page.goto(acm.url);
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();
  // まとめて送るまでの待ち(300 ms)を待たずに終了する
  await page.getByRole('button', { name: 'EN', exact: true }).click();
  await page.getByRole('tab', { name: /Agents/ }).click();
  await stopAcm(page, acm.proc, 'en');
  expect(readPrefs()).toMatchObject({ lang: 'en', kind: 'agent' });
  expect(await cspViolations(page)).toEqual([]);
});

test('変えた直後に再読み込みしても、新しいページは変えた値で描き、見えている値と違う方を選べば保存される', async ({ page }) => {
  // 言語は保存済み(ja)から変える。種類タブは保存の無い状態から変える
  write(prefsFile(), JSON.stringify({ version: 1, lang: 'ja' }) + '\n');
  await watch(page);
  const bodies = patchBodies(page);
  const acm = await launch();
  await page.goto(acm.url);
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('lang', 'ja');

  // 言語: EN を押し、まとめて送るまでの待ち(300 ms)の間に読み込み直す。新しいページの GET / は古い
  // ページの PATCH より先に届きうる(meta は ja のまま)が、画面は EN で描き、acm.exe とファイルも en になる
  await page.getByRole('button', { name: 'EN', exact: true }).click();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Quit' })).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await expect(page.getByRole('button', { name: 'EN', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => serverPrefs(page)).toMatchObject({ lang: 'en' });
  await expect.poll(readPrefs).toMatchObject({ lang: 'en' });
  // 見えている EN と違う「日本語」を押すと、保存済みの比べる相手が en なので送られる
  const toJa = page.waitForResponse((r) => isPrefsPatch(r.request()) && r.request().postDataJSON()?.lang === 'ja');
  await page.getByRole('button', { name: '日本語', exact: true }).click();
  expect((await toJa).status()).toBe(200);
  await expect.poll(readPrefs).toMatchObject({ lang: 'ja' });
  await expect(page.locator('html')).toHaveAttribute('lang', 'ja');

  // 種類タブ: Agents を押してすぐに読み込み直す。新しいページは Agents で描く
  await page.getByRole('tab', { name: /Agents/ }).click();
  await page.reload();
  await expect(page.getByRole('tab', { name: /Agents/ })).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => serverPrefs(page)).toMatchObject({ kind: 'agent' });
  await expect.poll(readPrefs).toMatchObject({ kind: 'agent' });
  // 見えている Agents と違う Skills を押すと、送られる(本文は kind だけ)
  const toSkill = page.waitForResponse((r) => isPrefsPatch(r.request()) && r.request().postDataJSON()?.kind === 'skill');
  await page.getByRole('tab', { name: /Skills/ }).click();
  const res = await toSkill;
  expect(res.status()).toBe(200);
  expect(res.request().postDataJSON()).toEqual({ kind: 'skill' });
  await expect.poll(readPrefs).toMatchObject({ lang: 'ja', kind: 'skill' });
  // どの PATCH も、そのとき変えたキーだけ(送り直しも含めて lang と kind のどちらか)
  for (const b of bodies) expect(Object.keys(b).length === 1 && ('lang' in b || 'kind' in b), JSON.stringify(b)).toBe(true);
  expect(await cspViolations(page)).toEqual([]);
  await stopAcm(page, acm.proc);
});

test('2 つのページ: 変えたキーだけを送るので、片方で変えた並べ替えを、もう片方の言語の切り替えで消さない', async ({ page }) => {
  await watch(page);
  const acm = await launch();
  await page.goto(acm.url);
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();
  // 同じブラウザの文脈で 2 つ目のページを開く(セッションの cookie を共有する)
  const other = await page.context().newPage();
  await other.goto(new URL('/', acm.url).href);
  await expect(other.getByRole('row', { name: /e2e-skill/ })).toBeVisible();

  // B で並べ替えを名前順にし、保存されるまで待つ
  const sorted = other.waitForResponse((r) => isPrefsPatch(r.request()));
  await other.getByRole('combobox', { name: '並べ替え' }).selectOption('name');
  expect((await sorted).request().postDataJSON()).toEqual({ sort: 'name' });
  // A(並べ替えを読み直していない)で EN を押す。本文は lang だけなので、B の並べ替えは残る
  const lang = page.waitForResponse((r) => isPrefsPatch(r.request()));
  await page.getByRole('button', { name: 'EN', exact: true }).click();
  expect((await lang).request().postDataJSON()).toEqual({ lang: 'en' });
  expect(readPrefs()).toEqual({ version: 1, lang: 'en', sort: 'name' });
  await other.close();
  await stopAcm(page, acm.proc, 'en');
});

/** 選ばれた種類タブが、タブの帯(tablist)の矩形の内側にあるか。帯が横にあふれているか(確かめる意味があるか)も返す */
async function selectedTabShown(page: Page): Promise<{ overflow: boolean; inside: boolean }> {
  return page.getByRole('tablist').evaluate((strip) => {
    const tab = strip.querySelector('[role="tab"][aria-selected="true"]');
    const s = strip.getBoundingClientRect();
    const r = tab?.getBoundingClientRect();
    return { overflow: strip.scrollWidth > strip.clientWidth, inside: !!r && r.left >= s.left - 0.5 && r.right <= s.right + 0.5 };
  });
}

test('狭い幅(375px): 保存した種類タブと、行の上の数字キーで選んだタブは、帯の見える位置に出る', async ({ page }) => {
  write(prefsFile(), JSON.stringify({ version: 1, kind: 'plugin' }) + '\n');
  addPlugin(home, 'E2E plugin');
  await page.setViewportSize({ width: 375, height: 812 });
  await watch(page);
  const acm = await launch();
  await page.goto(acm.url);
  const tab = (name: RegExp) => page.getByRole('tab', { name });
  const demo = page.getByRole('row', { name: /demo/ });
  await expect(demo).toBeVisible();
  // 保存した Plugins で描く。帯には全部のタブが入らないが、Plugins は見える位置にある
  await expect(tab(/Plugins/)).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => selectedTabShown(page)).toEqual({ overflow: true, inside: true });

  // 行の上で 1: 焦点は移った先の行へ(タブには当たらない)。帯は Skills が見える位置へ戻る
  await demo.focus();
  await page.keyboard.press('1');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[role="row"]:focus')).toContainText('e2e-skill');
  await expect.poll(() => selectedTabShown(page)).toEqual({ overflow: true, inside: true });
  // 行の上で 5: Plugins へ。帯は右端へ送られる
  await page.keyboard.press('5');
  await expect(tab(/Plugins/)).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[role="row"]:focus')).toContainText('demo');
  await expect.poll(() => selectedTabShown(page)).toEqual({ overflow: true, inside: true });
  expect(await cspViolations(page)).toEqual([]);
  await stopAcm(page, acm.proc);
});

/** タブの帯の横の位置(left)と、送れる右端(max) */
function stripScroll(page: Page): Promise<{ left: number; max: number }> {
  return page
    .getByRole('tablist')
    .evaluate((s) => ({ left: Math.round(s.scrollLeft), max: s.scrollWidth - s.clientWidth }));
}

test('狭い幅(375px): 手で送った種類タブの帯は、検索の入力でも、戻ってきたときの読み直しでも戻らない', async ({ page }) => {
  addPlugin(home, 'E2E plugin');
  await page.setViewportSize({ width: 375, height: 812 });
  await watch(page);
  const isList = (url: string) => new URL(url).pathname === '/api/assets';
  const acm = await launch();
  await page.goto(acm.url);
  const tab = (name: RegExp) => page.getByRole('tab', { name });
  await expect(page.getByRole('row', { name: /e2e-skill/ })).toBeVisible();
  // 件数が描かれて帯の幅が決まってから、ホイールで右端まで送る(選んでいる Skills は左に隠れる)
  await expect(tab(/Plugins/)).toHaveAttribute('aria-label', /^Plugins 1/);
  const { max } = await stripScroll(page);
  expect(max).toBeGreaterThan(0);
  await page.getByRole('tablist').hover();
  await page.mouse.wheel(max + 200, 0);
  await expect.poll(() => stripScroll(page)).toEqual({ left: max, max });

  // 検索で打つ: タブの件数が変わっても(配列が作り直されても)帯は動かない
  const search = page.getByRole('searchbox');
  await search.click();
  await page.keyboard.type('e2e-skill', { delay: 30 });
  await expect(tab(/Plugins/)).toHaveAttribute('aria-label', /^Plugins 0/);
  await page.waitForTimeout(300);
  expect(await stripScroll(page)).toEqual({ left: max, max });
  await page.keyboard.press('Backspace');
  await search.fill('');
  await expect(tab(/Plugins/)).toHaveAttribute('aria-label', /^Plugins 1/);
  await page.waitForTimeout(300);
  expect(await stripScroll(page)).toEqual({ left: max, max });

  // タブに戻ってきたときの読み直し(前の読み込みから 5 秒より後だけ走る)でも動かない
  await page.waitForTimeout(5200);
  const reread = page.waitForResponse((r) => isList(r.url()));
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await reread;
  await page.waitForTimeout(300);
  expect(await stripScroll(page)).toEqual({ left: max, max });

  // 選び直したときは、手で送った後でも選んだタブを見せる
  await page.getByRole('row', { name: /e2e-skill/ }).focus();
  await page.keyboard.press('5');
  await expect(tab(/Plugins/)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('1');
  await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => selectedTabShown(page)).toEqual({ overflow: true, inside: true });
  expect(await cspViolations(page)).toEqual([]);
  await stopAcm(page, acm.proc);
});

test('1 文字キーの近道: 「見方」のスイッチで止めると 2・r・/ は何もせず、再読み込みの後も止まったまま。入れ直すと効く', async ({ page }) => {
  await watch(page);
  const bodies = patchBodies(page);
  // 一覧の読み直し(GET /api/assets)の回数。R が効いたか・効かなかったかを確かめる
  const isList = (url: string) => new URL(url).pathname === '/api/assets';
  let lists = 0;
  page.on('request', (r) => {
    if (isList(r.url())) lists++;
  });
  const acm = await launch();
  await page.goto(acm.url);
  const row = page.getByRole('row', { name: /e2e-skill/ });
  await expect(row).toBeVisible();
  const tab = (name: RegExp) => page.getByRole('tab', { name });
  const search = page.getByRole('searchbox');
  const reload = page.getByRole('button', { name: '再読み込み' });
  const help = page.getByRole('button', { name: '見方' });
  const sheet = page.getByRole('dialog', { name: '画面の見方' });
  const sw = sheet.getByRole('switch', { name: '1 文字キーの近道を使う' });
  await expect(tab(/MCP/)).toHaveAttribute('aria-keyshortcuts', '2');
  await expect(reload).toHaveAttribute('aria-keyshortcuts', 'R');

  /** 行の上で 2・r・/ を押し、どれも何もしなかったことを確かめる */
  async function nothingHappens() {
    await row.click();
    const before = lists;
    await page.keyboard.press('2');
    await page.keyboard.press('r');
    await page.keyboard.press('/');
    await page.waitForTimeout(400);
    await expect(tab(/Skills/)).toHaveAttribute('aria-selected', 'true');
    expect(lists).toBe(before);
    await expect(search).not.toBeFocused();
    await expect(row).toBeFocused();
    // 効かないキーは読み上げさせず、検索欄の / の印も出さない
    await expect(tab(/MCP/)).not.toHaveAttribute('aria-keyshortcuts');
    await expect(reload).not.toHaveAttribute('aria-keyshortcuts');
    await expect(page.locator('.search kbd')).toHaveCount(0);
  }

  // 「見方」のキー操作の段で、見える名前を押して止める。本文は shortcuts だけ
  await help.click();
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  const off = page.waitForResponse((r) => isPrefsPatch(r.request()));
  await sheet.getByText('1 文字キーの近道を使う', { exact: true }).click();
  await expect(sw).toHaveAttribute('aria-checked', 'false');
  expect((await off).request().postDataJSON()).toEqual({ shortcuts: false });
  expect(readPrefs()).toEqual({ version: 1, shortcuts: false });
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await nothingHappens();

  // 再読み込みの後も止まったまま(acm.exe が meta に入れて返す)
  await page.reload();
  await expect(row).toBeVisible();
  const meta = await page.evaluate(() => document.querySelector('meta[name="acm-prefs"]')?.getAttribute('content') ?? null);
  expect(JSON.parse(meta ?? '{}')).toEqual({ shortcuts: false });
  await nothingHappens();

  // 入れ直すと効く: 行の上の 2 で MCP へ、r で読み直し、/ で検索欄へ
  await help.click();
  await expect(sw).toHaveAttribute('aria-checked', 'false');
  const on = page.waitForResponse((r) => isPrefsPatch(r.request()));
  await sw.click();
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  expect((await on).request().postDataJSON()).toEqual({ shortcuts: true });
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await expect(tab(/MCP/)).toHaveAttribute('aria-keyshortcuts', '2');
  await expect(reload).toHaveAttribute('aria-keyshortcuts', 'R');
  await row.click();
  await page.keyboard.press('2');
  await expect(tab(/MCP/)).toHaveAttribute('aria-selected', 'true');
  const reread = page.waitForRequest((r) => isList(r.url()));
  await page.keyboard.press('r');
  await reread;
  await page.keyboard.press('/');
  await expect(search).toBeFocused();
  expect(readPrefs()).toMatchObject({ version: 1, shortcuts: true });
  // どの PATCH も shortcuts だけ(種類タブを MCP にした分は kind だけ)
  for (const b of bodies) expect(Object.keys(b).length === 1 && ('shortcuts' in b || 'kind' in b), JSON.stringify(b)).toBe(true);
  expect(await cspViolations(page)).toEqual([]);
  await stopAcm(page, acm.proc);
});
