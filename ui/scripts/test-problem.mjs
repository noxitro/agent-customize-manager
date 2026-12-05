// 書き込みの失敗の読み方と描き方(src/lib/problem.ts の readProblem・errorView・isRetryable)を確かめる。
// サーバー(acm.exe)が返すエラーの本文の形をそのまま流し、各欄が画面の行まで届くことを見る。
// - cli_failed・stale・digest_mismatch・plan_not_found: 偽 HOME の acm.exe と代役の CLI(fail-demo)から
//   取った本文(バックアップの id だけ固定の値にした)
// - verify_failed・rollback_failed: 書いた後のフックでしか起きないので、crates/core/src/write/engine.rs の
//   WriteError::problem と crates/app/src/server.rs の problem_response の通りに書いた本文
// - rate_limited・git_dirty・remote_moved(更新。P5): 仕様の線の上の形(retryAt と paths は Problem に足す欄)の
//   とおりに書いた本文
// - git_symlink・git_filter・git_lfs・git_gitlink・git_shallow・git の stale と cli_failed(P5 段 2): 偽 HOME の
//   acm.exe から取った本文。git の verify_failed は acm.exe から起こせないので、cli_failed の code と行だけを替えた
// - 公式の CLI でのプラグインの更新の失敗(P5 段 3): cli_failed(Claude Code の failureCode は行の文に入る)・
//   cli_refused_command・cli_unexpected。偽 HOME の acm.exe と代役の CLI(failed・shown・nojson)から取った本文
//   (バックアップの id だけ固定の値にした)。行の無い cli_timeout などは形の崩れた本文への備え
// - marketplace の追加・削除(段 M): market_has_plugins(plugins と manual)・market_source_invalid・market_not_found。
//   サーバーの経路より前なので、仕様の線の上の形のとおりに書いた本文
// - 形の崩れた本文(オブジェクトでない・欄の型が違う・プロトタイプの名前のコード)
// node が .ts の型を取り除いて読むので、ビルドせずにそのまま動く(npm run check から呼ぶ)。
import assert from 'node:assert/strict';
import { errorView, isInputError, isRetryable, readProblem } from '../src/lib/problem.ts';

const DIR = '~/.acm/backups/20261128-023019-e7033e';
const RETRY = '2026-11-29T05:40:00Z';
const tx = (lang) => (v) => (v == null ? '' : v[lang] || v.ja || '');
/** 画面の辞書の代わり(キーをそのまま返す。値があれば添える) */
const t = (key, params) => (params ? `<${key}|${JSON.stringify(params)}>` : `<${key}>`);
/** 時刻の書き方の代わり(画面の地の時刻にする関数を渡せることを見る) */
const time = (iso) => `[${iso}]`;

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
  rate_limited: {
    error: 'rate_limited',
    message: {
      ja: 'GitHub の回数の上限に達したため、しばらく GitHub には問い合わせません。',
      en: 'GitHub’s rate limit is used up, so acm does not ask GitHub for a while.',
    },
    lines: [
      {
        ja: 'GitHub の回数の上限に達したため、しばらく GitHub には問い合わせません。',
        en: 'GitHub’s rate limit is used up, so acm does not ask GitHub for a while.',
      },
    ],
    retryAt: RETRY,
  },
  git_dirty: {
    error: 'git_dirty',
    message: {
      ja: '追跡しているファイルに未コミットの変更があるため、更新しません。',
      en: 'acm does not update it because tracked files have uncommitted changes.',
    },
    lines: [
      {
        ja: '追跡しているファイルに未コミットの変更があるため、更新しません。',
        en: 'acm does not update it because tracked files have uncommitted changes.',
      },
    ],
    paths: ['README.md', 'skills/x/SKILL.md'],
  },
  remote_moved: {
    error: 'remote_moved',
    message: { ja: '確かめた後に、リモートが動きました。計画を作り直してください。', en: 'The remote moved after the check. Check again.' },
    lines: [{ ja: '確かめた後に、リモートが動きました。', en: 'The remote moved after the check.' }],
    state: { ja: '計画を作り直してください。', en: 'Check again.' },
  },
  // git の更新を断る理由と git の失敗(段 2)。偽 HOME の acm.exe(ACM_HOME を一時フォルダーにし、git は隔離した環境)
  // から取った本文(バックアップの id だけ固定の値にした)。verify_failed_git だけは acm.exe からは起こせないので
  // (枝の mergeOptions で起きていたものは、早送りの -c で止めた)、同じ形の cli_failed_git の code と行だけを替えた
  git_symlink: {
    "error": "git_symlink",
    "message": {
      "ja": "更新でシンボリックリンクが入るため、acm では更新しません。該当するファイル: skills/gs/bin/run。",
      "en": "acm does not update it because the update brings in a symbolic link. The files concerned: skills/gs/bin/run."
    },
    "lines": [
      {
        "ja": "更新でシンボリックリンクが入るため、acm では更新しません。",
        "en": "acm does not update it because the update brings in a symbolic link."
      }
    ],
    "paths": [
      "skills/gs/bin/run"
    ]
  },
  git_filter: {
    "error": "git_filter",
    "message": {
      "ja": "更新するファイルに LFS のほかの git の filter が設定されていて、取り出すときにプログラムが動くため、acm では更新しません。該当するファイル: secrets/token.age。",
      "en": "acm does not update it because files the update changes use a git filter other than LFS, which would run a program when they are checked out. The files concerned: secrets/token.age."
    },
    "lines": [
      {
        "ja": "更新するファイルに LFS のほかの git の filter が設定されていて、取り出すときにプログラムが動くため、acm では更新しません。",
        "en": "acm does not update it because files the update changes use a git filter other than LFS, which would run a program when they are checked out."
      }
    ],
    "paths": [
      "secrets/token.age"
    ]
  },
  git_lfs: {
    "error": "git_lfs",
    "message": {
      "ja": "更新に Git LFS のファイルが含まれるため、acm では更新しません。該当するファイル: assets/logo.png。",
      "en": "acm does not update it because the update includes Git LFS files. The files concerned: assets/logo.png."
    },
    "lines": [
      {
        "ja": "更新に Git LFS のファイルが含まれるため、acm では更新しません。",
        "en": "acm does not update it because the update includes Git LFS files."
      }
    ],
    "paths": [
      "assets/logo.png"
    ]
  },
  git_gitlink: {
    "error": "git_gitlink",
    "message": {
      "ja": "更新で submodule が変わるため、acm では更新しません。該当するファイル: vendor/lib。",
      "en": "acm does not update it because the update changes a submodule. The files concerned: vendor/lib."
    },
    "lines": [
      {
        "ja": "更新で submodule が変わるため、acm では更新しません。",
        "en": "acm does not update it because the update changes a submodule."
      }
    ],
    "paths": [
      "vendor/lib"
    ]
  },
  git_shallow: {
    "error": "git_shallow",
    "message": {
      "ja": "浅いクローン(shallow clone)です。",
      "en": "It is a shallow clone."
    },
    "lines": [
      {
        "ja": "浅いクローン(shallow clone)です。",
        "en": "It is a shallow clone."
      }
    ]
  },
  stale_git: {
    "error": "stale",
    "message": {
      "ja": "~/repos/tree が計画の後に変わりました。計画を作り直してください。",
      "en": "~/repos/tree changed after the plan was made. Check again."
    },
    "lines": [
      {
        "ja": "~/repos/tree が計画の後に変わりました。",
        "en": "~/repos/tree changed after the plan was made."
      }
    ],
    "state": {
      "ja": "計画を作り直してください。",
      "en": "Check again."
    }
  },
  cli_failed_git: {
    "error": "cli_failed",
    "message": {
      "ja": "追跡していないファイル(無視しているものを含む)を上書きすることになるため、git は早送りせずに止まりました。何も変わっていません。acm は元に戻していません。書き換える前の設定は ~/.acm/backups/20261128-023019-e7033e にあります。CLI の出力: Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting",
      "en": "git stopped without fast-forwarding because it would overwrite files that are not tracked (ignored ones included). Nothing changed. acm has not undone anything. The settings from before the change are in ~/.acm/backups/20261128-023019-e7033e. CLI output: Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting"
    },
    "lines": [
      {
        "ja": "追跡していないファイル(無視しているものを含む)を上書きすることになるため、git は早送りせずに止まりました。何も変わっていません。",
        "en": "git stopped without fast-forwarding because it would overwrite files that are not tracked (ignored ones included). Nothing changed."
      }
    ],
    "state": {
      "ja": "acm は元に戻していません。",
      "en": "acm has not undone anything."
    },
    "backup": {
      "ja": "書き換える前の設定は ~/.acm/backups/20261128-023019-e7033e にあります。",
      "en": "The settings from before the change are in ~/.acm/backups/20261128-023019-e7033e."
    },
    "backupDir": "~/.acm/backups/20261128-023019-e7033e",
    "cliOutput": "Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting"
  },
  verify_failed_git: {
    "error": "verify_failed",
    "message": {
      "ja": "git の実行の後、~/repos/tree の HEAD が 96766cf ではなく 48bb2e6 にあります。acm は元に戻していません。書き換える前の設定は ~/.acm/backups/20261128-023019-e7033e にあります。CLI の出力: Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting",
      "en": "After git ran, HEAD of ~/repos/tree is at 48bb2e6, not at 96766cf. acm has not undone anything. The settings from before the change are in ~/.acm/backups/20261128-023019-e7033e. CLI output: Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting"
    },
    "lines": [
      {
        "ja": "git の実行の後、~/repos/tree の HEAD が 96766cf ではなく 48bb2e6 にあります。",
        "en": "After git ran, HEAD of ~/repos/tree is at 48bb2e6, not at 96766cf."
      }
    ],
    "state": {
      "ja": "acm は元に戻していません。",
      "en": "acm has not undone anything."
    },
    "backup": {
      "ja": "書き換える前の設定は ~/.acm/backups/20261128-023019-e7033e にあります。",
      "en": "The settings from before the change are in ~/.acm/backups/20261128-023019-e7033e."
    },
    "backupDir": "~/.acm/backups/20261128-023019-e7033e",
    "cliOutput": "Updating 48bb2e6..96766cf\nerror: The following untracked working tree files would be overwritten by merge:\n\tskills/gs/notes.log\nPlease move or remove them before you merge.\nAborting"
  },
  // 公式の CLI でのプラグインの更新の失敗(段 3)
  cli_failed_plugin: {
    error: 'cli_failed',
    message: {
      ja: `claude が更新に失敗しました(failureCode: not_found)。acm は元に戻していません。書き換える前の設定は ${DIR} にあります。CLI の出力: {"command":"update","plugin":"failed@upmkt","pluginId":"failed@upmkt","scope":"user","outcome":"failed","message":"Plugin \\"failed\\" not found","failureCode":"not_found"}\n× Failed to update plugin "failed@upmkt": Plugin "failed" not found`,
      en: `claude could not update it (failureCode: not_found). acm has not undone anything. The settings from before the change are in ${DIR}. CLI output: {"command":"update","plugin":"failed@upmkt","pluginId":"failed@upmkt","scope":"user","outcome":"failed","message":"Plugin \\"failed\\" not found","failureCode":"not_found"}\n× Failed to update plugin "failed@upmkt": Plugin "failed" not found`,
    },
    lines: [{ ja: 'claude が更新に失敗しました(failureCode: not_found)。', en: 'claude could not update it (failureCode: not_found).' }],
    state: { ja: 'acm は元に戻していません。', en: 'acm has not undone anything.' },
    backup: { ja: `書き換える前の設定は ${DIR} にあります。`, en: `The settings from before the change are in ${DIR}.` },
    backupDir: DIR,
    cliOutput:
      '{"command":"update","plugin":"failed@upmkt","pluginId":"failed@upmkt","scope":"user","outcome":"failed","message":"Plugin \\"failed\\" not found","failureCode":"not_found"}\n× Failed to update plugin "failed@upmkt": Plugin "failed" not found',
  },
  cli_refused_command: {
    error: 'cli_refused_command',
    message: {
      ja: `marketplace が宣言したコマンドの承認が要るため、acm では更新しません。acm は元に戻していません。書き換える前の設定は ${DIR} にあります。CLI の出力: {"command":"update","plugin":"shown@upmkt","pluginId":"shown@upmkt","scope":"user","outcome":"failed","message":"The marketplace declares a command that needs approval","failureCode":"needs_approval","shownCommand":"npm run setup"}`,
      en: `acm does not update it because the marketplace declares a command that needs your approval. acm has not undone anything. The settings from before the change are in ${DIR}. CLI output: {"command":"update","plugin":"shown@upmkt","pluginId":"shown@upmkt","scope":"user","outcome":"failed","message":"The marketplace declares a command that needs approval","failureCode":"needs_approval","shownCommand":"npm run setup"}`,
    },
    lines: [
      {
        ja: 'marketplace が宣言したコマンドの承認が要るため、acm では更新しません。',
        en: 'acm does not update it because the marketplace declares a command that needs your approval.',
      },
    ],
    state: { ja: 'acm は元に戻していません。', en: 'acm has not undone anything.' },
    backup: { ja: `書き換える前の設定は ${DIR} にあります。`, en: `The settings from before the change are in ${DIR}.` },
    backupDir: DIR,
    cliOutput:
      '{"command":"update","plugin":"shown@upmkt","pluginId":"shown@upmkt","scope":"user","outcome":"failed","message":"The marketplace declares a command that needs approval","failureCode":"needs_approval","shownCommand":"npm run setup"}',
  },
  cli_unexpected: {
    error: 'cli_unexpected',
    message: {
      ja: `claude の答え(JSON)を読めませんでした。acm は元に戻していません。書き換える前の設定は ${DIR} にあります。CLI の出力: Plugin "nojson" updated.`,
      en: `Could not read the answer (JSON) of claude. acm has not undone anything. The settings from before the change are in ${DIR}. CLI output: Plugin "nojson" updated.`,
    },
    lines: [{ ja: 'claude の答え(JSON)を読めませんでした。', en: 'Could not read the answer (JSON) of claude.' }],
    state: { ja: 'acm は元に戻していません。', en: 'acm has not undone anything.' },
    backup: { ja: `書き換える前の設定は ${DIR} にあります。`, en: `The settings from before the change are in ${DIR}.` },
    backupDir: DIR,
    cliOutput: 'Plugin "nojson" updated.',
  },
  // marketplace の追加・削除(段 M)。サーバーの経路より前なので、仕様の線の上の形
  // (plugins と manual は Problem に足す欄)のとおりに書いた本文
  market_has_plugins: {
    error: 'market_has_plugins',
    message: {
      ja: `Copilot は、導入済みのプラグインがある marketplace を外しませんでした: team-tools、docs-kit。acm は元に戻していません。書き換える前の設定は ${DIR} にあります。`,
      en: `Copilot did not remove the marketplace because plugins are installed from it: team-tools, docs-kit. acm has not undone anything. The settings from before the change are in ${DIR}.`,
    },
    lines: [
      {
        ja: 'Copilot は、導入済みのプラグインがある marketplace を外しませんでした: team-tools、docs-kit。',
        en: 'Copilot did not remove the marketplace because plugins are installed from it: team-tools, docs-kit.',
      },
    ],
    state: { ja: 'acm は元に戻していません。', en: 'acm has not undone anything.' },
    backup: { ja: `書き換える前の設定は ${DIR} にあります。`, en: `The settings from before the change are in ${DIR}.` },
    backupDir: DIR,
    cliOutput: 'Cannot remove marketplace "sample-copilot-market". Installed plugins from this marketplace: team-tools, docs-kit',
    plugins: ['team-tools', 'docs-kit'],
    manual: 'copilot plugin marketplace remove --force sample-copilot-market',
  },
  market_source_invalid: {
    error: 'market_source_invalid',
    message: {
      ja: 'ユーザー情報やクエリを含む URL は受け付けません(認証情報が含まれることがあるため)。',
      en: 'acm does not accept a URL with user information or a query (it may hold credentials).',
    },
    lines: [
      {
        ja: 'ユーザー情報やクエリを含む URL は受け付けません(認証情報が含まれることがあるため)。',
        en: 'acm does not accept a URL with user information or a query (it may hold credentials).',
      },
    ],
  },
  market_not_found: {
    error: 'market_not_found',
    message: { ja: 'この marketplace は、いまの一覧にありません。計画を作り直してください。', en: 'This marketplace is not in the current list. Check again.' },
    lines: [{ ja: 'この marketplace は、いまの一覧にありません。', en: 'This marketplace is not in the current list.' }],
    state: { ja: '計画を作り直してください。', en: 'Check again.' },
  },
};

const view = (body, lang = 'en') => {
  const { code, problem } = readProblem(body);
  return errorView(code, problem, t, tx(lang), time);
};
const empty = {
  lines: [],
  state: undefined,
  left: [],
  paths: [],
  retryAt: undefined,
  backup: undefined,
  backupDir: undefined,
  cliOutput: undefined,
  plugins: [],
  manual: undefined,
};
/** errorView の欄のうち、更新(P5)と marketplace(段 M)で足した欄の既定 */
const noUpd = { retry: '', paths: [], pathsHead: '', hint: '', plugins: [], pluginsHead: '', manual: '' };

const cases = [
  // ---- readProblem: サーバーの本文の各欄 ----
  ['cli_failed: 全部の欄を読む', () => {
    const b = BODIES.cli_failed;
    assert.deepEqual(readProblem(b), {
      code: 'cli_failed',
      problem: {
        lines: b.lines,
        state: b.state,
        left: [],
        paths: [],
        retryAt: undefined,
        backup: b.backup,
        backupDir: DIR,
        cliOutput: b.cliOutput,
        plugins: [],
        manual: undefined,
      },
    });
  }],
  ['rate_limited: 再開の時刻を読む(日時として読めないものは捨てる)', () => {
    assert.equal(readProblem(BODIES.rate_limited).problem.retryAt, RETRY);
    for (const retryAt of ['', 'soon', 3, null, {}]) assert.equal(readProblem({ ...BODIES.rate_limited, retryAt }).problem.retryAt, undefined);
  }],
  ['git_dirty: 該当するファイルを、戻していないパスとは別の欄で読む', () => {
    const { problem } = readProblem(BODIES.git_dirty);
    assert.deepEqual(problem.paths, ['README.md', 'skills/x/SKILL.md']);
    assert.deepEqual(problem.left, []);
    assert.deepEqual(readProblem({ ...BODIES.git_dirty, paths: ['a', 1, null] }).problem.paths, ['a']);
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
      ...noUpd,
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
      ...noUpd,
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
  ['stale で state が無い(確かめのコマンドを実行してから断った): 「何も書いていません」を足さない', () => {
    const line = { ja: '一覧と違うため、削除していません。', en: 'Nothing was removed because the list differs.' };
    const v = view({ error: 'stale', message: line, lines: [line] });
    assert.equal(v.head, line.en);
    assert.deepEqual(v.detail, []);
    assert.equal(isRetryable('stale'), true);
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
    for (const b of [null, 'text', {}, { error: 'toString' }, { error: 'constructor' }, { error: '__proto__' }]) {
      assert.deepEqual(view(b), { ...noUpd, head: '<cf.err.unknown>', detail: [], state: '', left: [], backup: '', out: '', backupDir: undefined });
    }
  }],
  // ---- errorView: 更新(P5)のコード ----
  ['rate_limited: サーバーの行が見出しで、再開の時刻を画面の地の時刻で書いた行を足す', () => {
    const v = view(BODIES.rate_limited);
    assert.equal(v.head, BODIES.rate_limited.lines[0].en);
    assert.equal(v.retry, `<cf.err.retryAt|${JSON.stringify({ time: `[${RETRY}]` })}>`);
    // 時刻が無ければ行を足さない。上限でないコードの retryAt は使わない
    assert.equal(view({ ...BODIES.rate_limited, retryAt: undefined }).retry, '');
    assert.equal(view({ error: 'fetch_failed', retryAt: RETRY }).retry, '');
  }],
  ['git_dirty: 該当するファイルは「未コミットの変更があるファイル」の見出しで、ほかのコードは「該当するファイル」', () => {
    const v = view(BODIES.git_dirty);
    assert.equal(v.head, BODIES.git_dirty.lines[0].en);
    assert.deepEqual(v.paths, BODIES.git_dirty.paths);
    assert.equal(v.pathsHead, '<cf.err.dirtyPaths>');
    assert.deepEqual(v.left, []);
    assert.equal(view({ error: 'not_updatable', paths: ['~/.agents/skills/x/.env.local'] }).pathsHead, '<cf.err.paths>');
  }],
  ['remote_moved: 作り直せば通るので、サーバーの state(作り直してください)は出さない', () => {
    const v = view(BODIES.remote_moved);
    assert.equal(v.head, 'The remote moved after the check.');
    assert.equal(v.state, '');
    assert.equal(isRetryable('remote_moved'), true);
  }],
  ['行の無い更新の失敗は、コードごとの画面の文(git の更新を断る理由はコードごと、ほかの git_* はまとめて 1 つ)', () => {
    for (const [code, key] of [
      ['rate_limited', 'cf.err.rateLimited'],
      ['fetch_failed', 'cf.err.fetch'],
      ['too_large', 'cf.err.tooLarge'],
      ['upstream_changed', 'cf.err.upstream'],
      ['remote_moved', 'cf.err.remoteMoved'],
      ['cli_refused_command', 'cf.err.cliRefused'],
      ['not_updatable', 'cf.err.notUpdatable'],
      ['not_restorable', 'cf.err.notRestorable'],
      ['git_dirty', 'cf.err.gitDirty'],
      ['git_diverged', 'cf.err.gitDiverged'],
      ['git_locked', 'cf.err.gitLocked'],
      ['git_auth', 'cf.err.gitAuth'],
      ['git_shallow', 'cf.err.gitShallow'],
      ['git_lfs', 'cf.err.gitLfs'],
      ['git_gitlink', 'cf.err.gitGitlink'],
      ['git_symlink', 'cf.err.gitSymlink'],
      ['git_filter', 'cf.err.gitFilter'],
      ['git_detached', 'cf.err.git'],
      ['git_upstream_gone', 'cf.err.git'],
      ['git_too_old', 'cf.err.git'],
    ]) {
      assert.equal(view({ error: code }).head, `<${key}>`, code);
    }
  }],
  ['git の更新を断る理由(段 2): サーバーの行が見出しで、該当するファイルはコードごとの見出しで出す', () => {
    for (const [code, key] of [
      ['git_symlink', 'cf.err.symlinkPaths'],
      ['git_filter', 'cf.err.filterPaths'],
      ['git_lfs', 'cf.err.lfsPaths'],
      ['git_gitlink', 'cf.err.gitlinkPaths'],
    ]) {
      const v = view(BODIES[code]);
      assert.equal(v.head, BODIES[code].lines[0].en, code);
      assert.deepEqual(v.paths, BODIES[code].paths, code);
      assert.equal(v.pathsHead, `<${key}>`, code);
      assert.deepEqual(v.left, [], code);
      assert.equal(isRetryable(code), false, code);
    }
    // 浅いクローンは該当するファイルを持たない(見出しも出さない)
    const v = view(BODIES.git_shallow);
    assert.equal(v.head, BODIES.git_shallow.lines[0].en);
    assert.deepEqual([v.paths, v.pathsHead], [[], '']);
  }],
  ['git の確かめの失敗(verify_failed で写しの場所がある): 巻き戻していないので、サーバーの行と state を出す', () => {
    const b = BODIES.verify_failed_git;
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.equal(v.backupDir, DIR);
    assert.equal(v.out, b.cliOutput);
    // acm が書いたファイルの確かめ(写しの場所が無い)は、今までどおり「すべて元に戻しました」
    assert.equal(view(BODIES.verify_failed).head, '<cf.err.verify>');
  }],
  ['git の HEAD が計画の後に動いた(stale): サーバーの行が見出しで、「何も書いていません」', () => {
    const v = view(BODIES.stale_git);
    assert.equal(v.head, BODIES.stale_git.lines[0].en);
    assert.deepEqual(v.detail, ['<cf.err.staleNothing>']);
    assert.equal(isRetryable('stale'), true);
  }],
  ['git が止まった(cli_failed): サーバーの行と state、写しの場所、git の出力は改行を保ったまま', () => {
    const b = BODIES.cli_failed_git;
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.equal(v.backupDir, DIR);
    // git は止まったファイルを 1 行ずつ挙げる(サーバーは ' / ' でつながない)
    assert.ok(v.out.includes('\n\tskills/gs/notes.log\n'), v.out);
  }],
  // ---- errorView: 公式の CLI でのプラグインの更新(段 3) ----
  ['プラグインの cli_failed: サーバーの行(CLI の failureCode を含む)が見出しで、state・写しの場所・CLI の出力', () => {
    const b = BODIES.cli_failed_plugin;
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.ok(v.head.includes('failureCode: not_found'), v.head);
    assert.equal(view(b, 'ja').head, b.lines[0].ja);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.equal(v.hint, '');
    assert.equal(v.backupDir, DIR);
    assert.equal(v.out, b.cliOutput);
  }],
  ['cli_refused_command: サーバーの行と state に、acm が承認しないことと出口の文を足す。作り直しても通らない', () => {
    const b = BODIES.cli_refused_command;
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.equal(v.hint, '<cf.err.cliRefusedHint>');
    assert.equal(v.backupDir, DIR);
    assert.ok(v.out.includes('shownCommand'), v.out);
    assert.equal(isRetryable('cli_refused_command'), false);
    // ほかのコードには出口の文を足さない
    for (const k of ['cli_failed_plugin', 'cli_unexpected']) assert.equal(view(BODIES[k]).hint, '', k);
  }],
  ['cli_unexpected: サーバーの行と state、写しの場所、CLI の出力', () => {
    const b = BODIES.cli_unexpected;
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.equal(v.backupDir, DIR);
    assert.equal(v.out, b.cliOutput);
  }],
  ['行の無い外部のコマンドの失敗は、コードごとの画面の文', () => {
    for (const [code, key] of [
      ['cli_failed', 'cf.err.cliFailed'],
      ['cli_unexpected', 'cf.err.cliUnexpected'],
      ['cli_timeout', 'cf.err.cliTimeout'],
    ]) {
      assert.equal(view({ error: code }).head, `<${key}>`, code);
      assert.equal(isRetryable(code), false, code);
    }
  }],
  // ---- errorView: marketplace の追加・削除(段 M) ----
  ['market_has_plugins: サーバーの行と state に、CLI が挙げたプラグイン・手で打つコマンド・--force を付け直さない文', () => {
    const b = BODIES.market_has_plugins;
    const { problem } = readProblem(b);
    assert.deepEqual(problem.plugins, ['team-tools', 'docs-kit']);
    assert.equal(problem.manual, b.manual);
    const v = view(b);
    assert.equal(v.head, b.lines[0].en);
    assert.equal(v.state, 'acm has not undone anything.');
    assert.deepEqual(v.plugins, ['team-tools', 'docs-kit']);
    assert.equal(v.pluginsHead, '<cf.err.pluginsHead>');
    assert.equal(v.manual, b.manual);
    assert.equal(v.hint, '<cf.err.forceHint>');
    assert.equal(v.backupDir, DIR);
    assert.equal(v.out, b.cliOutput);
    assert.equal(isRetryable('market_has_plugins'), false);
    // 名前でないものは捨てる。ほかのコードには --force の文を足さない
    assert.deepEqual(readProblem({ ...b, plugins: ['a', 1, null, ''] }).problem.plugins, ['a', '']);
    assert.equal(view(BODIES.cli_failed).hint, '');
  }],
  ['market_source_invalid: 入力の誤り(確認の画面を開かず、フォームの入力の下に出す)。サーバーの行が見出し', () => {
    const v = view(BODIES.market_source_invalid);
    assert.equal(v.head, BODIES.market_source_invalid.lines[0].en);
    assert.equal(view(BODIES.market_source_invalid, 'ja').head, BODIES.market_source_invalid.lines[0].ja);
    for (const k of ['market_source_invalid', 'market_ref_invalid', 'market_name_invalid', 'market_reserved', 'market_exists', 'bad_request'])
      assert.equal(isInputError(k), true, k);
    for (const k of ['market_not_found', 'market_not_removable', 'market_has_plugins', 'cli_not_found', 'parse', 'stale'])
      assert.equal(isInputError(k), false, k);
  }],
  ['market_not_found: 作り直せば通る(「確かめ直す」)ので、サーバーの state は出さない', () => {
    const v = view(BODIES.market_not_found);
    assert.equal(v.head, BODIES.market_not_found.lines[0].en);
    assert.equal(v.state, '');
    assert.equal(isRetryable('market_not_found'), true);
  }],
  ['行の無い marketplace の失敗は、コードごとの画面の文', () => {
    for (const [code, key] of [
      ['market_source_invalid', 'cf.err.mktSource'],
      ['market_ref_invalid', 'cf.err.mktRef'],
      ['market_name_invalid', 'cf.err.mktName'],
      ['market_reserved', 'cf.err.mktReserved'],
      ['market_exists', 'cf.err.mktExists'],
      ['market_not_found', 'cf.err.mktNotFound'],
      ['market_not_removable', 'cf.err.mktNotRemovable'],
      ['market_has_plugins', 'cf.err.mktHasPlugins'],
    ]) {
      assert.equal(view({ error: code }).head, `<${key}>`, code);
    }
  }],
  // ---- isRetryable: 「確かめ直す」を出すか ----
  ['作り直せば通るのは stale・digest_mismatch・plan_not_found・remote_moved・upstream_changed・market_not_found だけ', () => {
    for (const k of ['stale', 'digest_mismatch', 'plan_not_found', 'remote_moved', 'upstream_changed', 'market_not_found'])
      assert.equal(isRetryable(k), true, k);
    for (const k of ['cli_failed', 'verify_failed', 'rollback_failed', 'network', 'internal', 'toString', 'rate_limited', 'git_dirty', 'market_exists'])
      assert.equal(isRetryable(k), false, k);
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
