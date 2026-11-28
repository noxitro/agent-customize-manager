// 書き込みの失敗の読み方と描き方(src/lib/problem.ts の readProblem・errorView・isRetryable)を確かめる。
// サーバー(acm.exe)が返すエラーの本文の形をそのまま流し、各欄が画面の行まで届くことを見る。
// - cli_failed・stale・digest_mismatch・plan_not_found: 偽 HOME の acm.exe と代役の CLI(fail-demo)から
//   取った本文(バックアップの id だけ固定の値にした)
// - verify_failed・rollback_failed: 書いた後のフックでしか起きないので、crates/core/src/write/engine.rs の
//   WriteError::problem と crates/app/src/server.rs の problem_response の通りに書いた本文
// - 形の崩れた本文(オブジェクトでない・欄の型が違う・プロトタイプの名前のコード)
// node が .ts の型を取り除いて読むので、ビルドせずにそのまま動く(npm run check から呼ぶ)。
import assert from 'node:assert/strict';
import { errorView, isRetryable, readProblem } from '../src/lib/problem.ts';

const DIR = '~/.acm/backups/20261128-023019-e7033e';
const tx = (lang) => (v) => (v == null ? '' : v[lang] || v.ja || '');
/** 画面の辞書の代わり(キーをそのまま返す) */
const t = (key) => `<${key}>`;

const BODIES = {
  cli_failed: {
    error: 'cli_failed',
    message: {
      ja: `claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins.fail-demo@market が求めた状態になっていません。acm は元に戻していません。書き換える前の設定は ${DIR} にあります。CLI の出力: error: could not change "fail-demo@market" (see C:\\Users\\<user>\\AppData\\log.txt)`,
      en: `Ran claude (exit code 1), but enabledPlugins.fail-demo@market in ~/.claude/settings.json is not in the requested state. acm has not undone anything. The settings from before the change are in ${DIR}. CLI output: error: could not change "fail-demo@market" (see C:\\Users\\<user>\\AppData\\log.txt)`,
    },
    lines: [
      {
        ja: 'claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins.fail-demo@market が求めた状態になっていません。',
        en: 'Ran claude (exit code 1), but enabledPlugins.fail-demo@market in ~/.claude/settings.json is not in the requested state.',
      },
    ],
    state: { ja: 'acm は元に戻していません。', en: 'acm has not undone anything.' },
    backup: { ja: `書き換える前の設定は ${DIR} にあります。`, en: `The settings from before the change are in ${DIR}.` },
    backupDir: DIR,
    cliOutput: 'error: could not change "fail-demo@market" (see C:\\Users\\<user>\\AppData\\log.txt)',
  },
  stale: {
    error: 'stale',
    message: {
      ja: '~/.claude/settings.json が計画の後に変わりました。計画を作り直してください。',
      en: '~/.claude/settings.json changed after the plan was made. Check again.',
    },
    lines: [{ ja: '~/.claude/settings.json が計画の後に変わりました。', en: '~/.claude/settings.json changed after the plan was made.' }],
    state: { ja: '計画を作り直してください。', en: 'Check again.' },
  },
  digest_mismatch: {
    error: 'digest_mismatch',
    message: { ja: '確認した内容と計画が一致しません。作り直してください。', en: 'The plan does not match what was checked. Check again.' },
    lines: [{ ja: '確認した内容と計画が一致しません。作り直してください。', en: 'The plan does not match what was checked. Check again.' }],
  },
  plan_not_found: {
    error: 'plan_not_found',
    message: { ja: '計画の期限が切れたか、すでに使われました。作り直してください。', en: 'The plan has expired or was already used. Check again.' },
    lines: [{ ja: '計画の期限が切れたか、すでに使われました。作り直してください。', en: 'The plan has expired or was already used. Check again.' }],
  },
  verify_failed: {
    error: 'verify_failed',
    message: {
      ja: '書いた後の確認で ~/.claude/settings.json が計画と違いました。元に戻しました。',
      en: 'After writing, ~/.claude/settings.json did not match the plan. acm put everything back.',
    },
    lines: [{ ja: '書いた後の確認で ~/.claude/settings.json が計画と違いました。', en: 'After writing, ~/.claude/settings.json did not match the plan.' }],
    state: { ja: '元に戻しました。', en: 'acm put everything back.' },
  },
  rollback_failed: {
    error: 'rollback_failed',
    message: {
      ja: `書き込みに失敗しました。書いた後の確認で ~/.claude/settings.json が計画と違いました。一部のパスを元に戻せませんでした(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。元に戻していないパス: ~/.copilot/settings.json。書き換える前のファイルは ${DIR} にあります。`,
      en: `The write failed. After writing, ~/.claude/settings.json did not match the plan. acm could not put some paths back (another program had changed them, or acm could not read or write them). Paths acm did not put back: ~/.copilot/settings.json. The files from before the change are in ${DIR}.`,
    },
    lines: [
      { ja: '書き込みに失敗しました。', en: 'The write failed.' },
      { ja: '書いた後の確認で ~/.claude/settings.json が計画と違いました。', en: 'After writing, ~/.claude/settings.json did not match the plan.' },
    ],
    state: {
      ja: '一部のパスを元に戻せませんでした(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。',
      en: 'acm could not put some paths back (another program had changed them, or acm could not read or write them).',
    },
    left: ['~/.copilot/settings.json'],
    backup: { ja: `書き換える前のファイルは ${DIR} にあります。`, en: `The files from before the change are in ${DIR}.` },
    backupDir: DIR,
  },
};

const view = (body, lang = 'en') => {
  const { code, problem } = readProblem(body);
  return errorView(code, problem, t, tx(lang));
};
const empty = { lines: [], state: undefined, left: [], backup: undefined, backupDir: undefined, cliOutput: undefined };

const cases = [
  // ---- readProblem: サーバーの本文の各欄 ----
  ['cli_failed: 全部の欄を読む', () => {
    const b = BODIES.cli_failed;
    assert.deepEqual(readProblem(b), {
      code: 'cli_failed',
      problem: { lines: b.lines, state: b.state, left: [], backup: b.backup, backupDir: DIR, cliOutput: b.cliOutput },
    });
  }],
  ['rollback_failed: 戻していないパスと 2 行', () => {
    const { code, problem } = readProblem(BODIES.rollback_failed);
    assert.equal(code, 'rollback_failed');
    assert.equal(problem.lines.length, 2);
    assert.deepEqual(problem.left, ['~/.copilot/settings.json']);
    assert.equal(problem.backupDir, DIR);
    assert.equal(problem.cliOutput, undefined);
  }],
  ['stale・verify_failed: state を読み、写しは無い', () => {
    for (const k of ['stale', 'verify_failed']) {
      const { code, problem } = readProblem(BODIES[k]);
      assert.equal(code, k);
      assert.deepEqual(problem.state, BODIES[k].state);
      assert.equal(problem.backup, undefined);
      assert.equal(problem.backupDir, undefined);
      assert.deepEqual(problem.left, []);
    }
  }],
  // ---- readProblem: 形の崩れた本文 ----
  ['オブジェクトでない本文は、中身の無い internal', () => {
    for (const b of [null, undefined, 'text', 1, [], [{ error: 'stale' }]]) assert.deepEqual(readProblem(b), { code: 'internal', problem: empty });
  }],
  ['lines が無いか読めなければ、message を 1 行にする', () => {
    const message = { ja: '全文', en: 'Whole' };
    for (const lines of [undefined, 'x', [], [{ ja: '', en: '' }]]) assert.deepEqual(readProblem({ error: 'io', message, lines }).problem.lines, [message]);
  }],
  ['lines の文でないものと空の文は捨てる', () => {
    const ok = { ja: 'あ', en: 'a' };
    assert.deepEqual(readProblem({ error: 'io', lines: [{ ja: '', en: '' }, 1, null, { ja: 'あ' }, ok, { ja: '', en: 'b' }] }).problem.lines, [ok, { ja: '', en: 'b' }]);
  }],
  ['欄の型が違えば捨てる', () => {
    const p = readProblem({ error: '', state: 'acm', left: ['~/a', 2, null], backup: { ja: 'x' }, backupDir: '', cliOutput: 3 });
    assert.equal(p.code, 'internal');
    assert.deepEqual(p.problem, { ...empty, left: ['~/a'] });
  }],
  // ---- errorView: 画面に出す行 ----
  ['cli_failed: サーバーの行・state・写しの文・CLI の出力・「バックアップを開く」', () => {
    const b = BODIES.cli_failed;
    assert.deepEqual(view(b), {
      head: b.lines[0].en,
      detail: [],
      state: 'acm has not undone anything.',
      left: [],
      backup: b.backup.en,
      out: b.cliOutput,
      backupDir: DIR,
    });
    // 日本語の画面ではサーバーの日本語を出す(CLI の出力は訳さない)
    const ja = view(b, 'ja');
    assert.equal(ja.head, b.lines[0].ja);
    assert.equal(ja.state, b.state.ja);
    assert.equal(ja.backup, b.backup.ja);
    assert.equal(ja.out, b.cliOutput);
  }],
  ['rollback_failed: 先頭の行が見出し、残りの行・state・戻していないパス・写し', () => {
    const b = BODIES.rollback_failed;
    assert.deepEqual(view(b), {
      head: 'The write failed.',
      detail: [b.lines[1].en],
      state: b.state.en,
      left: ['~/.copilot/settings.json'],
      backup: b.backup.en,
      out: '',
      backupDir: DIR,
    });
  }],
  ['stale: サーバーの行が見出しで、state の代わりに「何も書いていません」', () => {
    const v = view(BODIES.stale);
    assert.equal(v.head, '~/.claude/settings.json changed after the plan was made.');
    assert.deepEqual(v.detail, ['<cf.err.staleNothing>']);
    assert.equal(v.state, '');
    assert.equal(v.backupDir, undefined);
    // 行の無い stale は画面の文
    assert.equal(view({ error: 'stale' }).head, '<cf.err.stale>');
  }],
  ['verify_failed: 画面の文が見出しで、どのファイルかはサーバーの行。state は出さない', () => {
    const v = view(BODIES.verify_failed);
    assert.equal(v.head, '<cf.err.verify>');
    assert.deepEqual(v.detail, [BODIES.verify_failed.lines[0].en]);
    assert.equal(v.state, '');
  }],
  ['digest_mismatch・plan_not_found・network: 画面の文だけ', () => {
    for (const [body, key] of [
      [BODIES.digest_mismatch, 'cf.err.expired'],
      [BODIES.plan_not_found, 'cf.err.expired'],
      [{ error: 'network' }, 'cf.err.network'],
    ]) {
      const v = view(body);
      assert.equal(v.head, `<${key}>`);
      assert.deepEqual(v.detail, []);
      assert.equal(v.state, '');
    }
  }],
  ['形の崩れた本文: 「理由は分かりませんでした」だけ', () => {
    for (const b of [null, 'text', {}, { error: 'toString' }, { error: 'constructor' }]) {
      assert.deepEqual(view(b), { head: '<cf.err.unknown>', detail: [], state: '', left: [], backup: '', out: '', backupDir: undefined });
    }
  }],
  // ---- isRetryable: 「確かめ直す」を出すか ----
  ['作り直せば通るのは stale・digest_mismatch・plan_not_found だけ', () => {
    for (const k of ['stale', 'digest_mismatch', 'plan_not_found']) assert.equal(isRetryable(k), true, k);
    for (const k of ['cli_failed', 'verify_failed', 'rollback_failed', 'network', 'internal', 'toString']) assert.equal(isRetryable(k), false, k);
  }],
];

let failed = 0;
for (const [name, run] of cases) {
  try {
    run();
  } catch (e) {
    failed++;
    console.error(`NG: ${name}\n${e.message}`);
  }
}
if (failed) {
  console.error(`test-problem: ${failed} / ${cases.length} failed`);
  process.exit(1);
}
console.log(`test-problem: ${cases.length} passed`);
