import type { SortKey } from './filters';
import type { Lang } from './i18n.svelte';
import type { Text } from './text';

export type Kind = 'skill' | 'mcp' | 'agent' | 'command' | 'plugin';
export type HarnessId = 'claude' | 'copilot' | 'opencode' | 'codex' | 'strata';
export type Scope = 'user' | 'project' | 'local';
/** どの置き場所から読んでいるか */
export type Via = 'direct' | 'link' | 'shared' | 'plugin';
/**
 * available: 新しい版がある / latest: 確認して最新 /
 * unchecked: 更新元は分かるがまだ確認していない / unknown: 更新元が分からない
 */
export type UpdateState = 'available' | 'latest' | 'unchecked' | 'unknown';

// ---- 更新(P5)。Rust の acm_core::model・acm_core::update と 1 対 1 ----

/**
 * 更新の確かめ方。skillLock: skills ツールのロックファイル(GitHub)/ git: リンク先の git の作業ツリー /
 * claudePlugin・copilotPlugin: 公式の CLI / viaPlugin: プラグインに含まれるもの(プラグインごと更新する)
 */
export type UpdateMethod = 'skillLock' | 'git' | 'claudePlugin' | 'copilotPlugin' | 'viaPlugin';

/** 資産の更新の確かめ方と、できない理由。状態そのものは Asset.update */
export interface UpdateInfo {
  method?: UpdateMethod;
  canCheck: boolean;
  canApply: boolean;
  /** 確かめられない・更新できない理由 */
  reason?: Text;
  /** 手元の版(7 桁のハッシュか版の文字列)。等幅で出す */
  current?: string;
  latest?: string;
  /** 前回の確認ができなかった理由(記録のコードからサーバーが毎回作る) */
  problem?: Text;
  /** 前回の確認で分かったことの補足(遅れているコミットの数、marketplace の写しの版など。記録からサーバーが毎回作る) */
  note?: Text;
  /** 24 時間より古い記録 */
  stale?: boolean;
  /** 確かめるときの通信の予告 */
  network?: Text;
  /** 利用者が自分で打つコマンド(訳さない) */
  manual?: string;
  /** 親のプラグインの資産 id(viaPlugin) */
  parent?: string;
  /** 出所: owner/repo・git のホスト・name@marketplace */
  origin?: string;
  pathInRepo?: string;
  gitRef?: string;
}

/** 更新の確認の全体(GET /api/assets の updates) */
export interface UpdatesSummary {
  /**
   * 全体の確認を最後まで行った日時(ISO 8601。画面の側で日時に書く)。
   * 1 件の確認と、途中で止めた確認では進まない
   */
  checkedAt?: string;
  stale?: boolean;
  /** 全体の確認で GitHub に問い合わせる回数 */
  githubQueries: number;
  /** 全体の確認で問い合わせる git のリポジトリの数 */
  gitRepos: number;
  /** ISO 8601。この時刻までは GitHub に問い合わせない */
  rateLimitedUntil?: string;
  failed: { assetId: string; name: string; problem: Text }[];
}

/** POST /api/updates/check の要求。assetIds を省くと全体 */
export interface UpdateCheckRequest {
  assetIds?: string[];
}

/** POST /api/updates/check の応答。状態そのものは GET /api/assets を読み直して描く */
export interface UpdateCheckResponse {
  checkedAt: string;
  available: number;
  latest: number;
  failed: number;
  /** resetAt は ISO 8601 */
  github?: { remaining?: number; resetAt?: string };
  /** 途中で止めたとき true */
  cancelled?: boolean;
}

/**
 * POST /api/updates/cancel の応答(走っている確認に、残りの読み取りをやめさせる)。
 * running: 止める確認があった。止めた確認の応答は cancelled: true で返る
 */
export interface UpdateCancelResponse {
  ok: boolean;
  running?: boolean;
}

/** POST /api/update-plans の要求 */
export interface UpdatePlanRequest {
  assetId: string;
}

/** 更新の計画の中身(Plan.update) */
export interface UpdatePlanView {
  method: UpdateMethod;
  /**
   * 手元の版と新しい版(7 桁のハッシュか版の文字列)。公式の CLI のプラグインで、新しい版を acm が知らない
   * (手元の marketplace の写しに版が無いか、写しの版が手元と同じ)ときは to が空(画面は「CLI が決めます」と言う)
   */
  from: string;
  to: string;
  origin: string;
  readers: HarnessId[];
  /** 起動し直すと新しい版が使われる */
  restart?: boolean;
  /** full: バックアップからバイト単位で戻せる / git: reset --keep で戻せる / none: acm では戻せない */
  undo: 'full' | 'git' | 'none';
  /** skill のフォルダーの変わるもの(ロックファイル由来の skill) */
  folder?: {
    /** 正本のフォルダー(~ 形式)。paths・kept などはここからの相対パス。無ければ見出しだけを出す */
    root?: string;
    added: number;
    modified: number;
    removed: number;
    paths: { path: string; action: 'create' | 'edit' | 'delete' }[];
    /** paths に出しきれなかった数 */
    more: number;
    /** 手元で足した・変えたため残すファイル */
    kept: string[];
    /** kept に出しきれなかった数 */
    keptMore?: number;
    /** 手元で変えていて上書きするファイル(錆色の注意) */
    overwrittenLocal: string[];
    /** 増える・変わる実行できるファイル */
    executables: string[];
  };
  /** git のコミット(最大 50 件。題は訳さない)。count が list より多ければ、残りは「ほかに n 件」 */
  commits?: { count: number; list: { sha: string; subject: string }[] };
  network: { host: string; what: Text; count?: number }[];
  /**
   * 中身の注意。git では、リンク先の実体を git が書き換えること、計画を作るときに取得したこと、
   * SKILL.md の name の変更、実行できる印の増減、フック、プログラムを動かす設定も、サーバーの文でここに入る
   */
  cautions: Text[];
  /** 同じ更新で変わる、ほかの資産の id(git の作業ツリーの下で acm が一覧に出しているもの。更新する資産は除く) */
  affectedAssets?: string[];
  /** acm が一覧に出していないファイルで、ほかに変わる数(git) */
  otherFiles?: number;
  /**
   * git の作業ツリーの更新(method が git のとき)。変わるファイルは folder に、作業ツリーからの相対パスで入る。
   * toplevel は ~ 形式。設定は名前と範囲だけで、値(URL・コマンド)は送らない。
   * フックと設定は、サーバーが中身の注意の文にもする(画面はそちらを出す)
   */
  git?: {
    /** 作業ツリー(toplevel)。git が書き換えるリンク先の実体 */
    toplevel: string;
    /** 早送りする枝(訳さない) */
    branch: string;
    /** リモートの名前(origin など) */
    remote: string;
    /** リモートのホストだけ(この PC の上のリモートでは無い) */
    host?: string;
    /** git がプログラムを動かす・接続先を変える設定の名前と範囲(system・global・local・worktree) */
    config: { scope: string; name: string }[];
    /** 作業ツリーにあるフックの名前(.sample でないもの。acm は動かさない) */
    hooks: string[];
  };
  /**
   * 公式の CLI でのプラグインの更新(method が claudePlugin・copilotPlugin のとき。段 3)。acm は書かず、CLI が書き換える。
   * 持ち込みうるもの(brings)と Copilot が片付けうる写し(cleanup)は画面がここから言い、サーバーは中身の注意に
   * 同じことを書かない(中身の注意は、承認を求められたら止めること・取得元が読めなかったことなど、この計画のほかの事実)
   */
  plugin?: {
    harness: HarnessId;
    /** name@marketplace(訳さない) */
    key: string;
    /** CLI が書き換えると予想するもの(サーバーの文。1 つずつ。パスは ~ 形式) */
    predicted: Text[];
    /**
     * 手元の marketplace の写しで読んだ、新しい版が持ち込みうるもの。known が偽なら、写しにこのプラグインが無く、
     * acm には前もって分からない(ほかの欄は空)。名前は訳さない。mcpUnnamed・lspUnnamed: 名前を読めなかったものがある
     */
    brings: {
      known: boolean;
      hooks: boolean;
      mcpServers: string[];
      mcpUnnamed?: boolean;
      lspServers: string[];
      lspUnnamed?: boolean;
      dependencies: string[];
      bin: boolean;
    };
    /**
     * 手元の marketplace の写しの版が、入っている版と同じ(写しが古いこともある)。新しい版も、持ち込みうるものも
     * acm には分からない(brings.known は偽)
     */
    copySame?: boolean;
    /** CLI の設定ファイル(~ 形式)。cleanupEntries は、この enabledPlugins の項目 */
    settings: string;
    /**
     * Copilot の設定にある directory の marketplace の名前(訳さない)。Copilot の CLI は、どのコマンドでも、
     * そこから入れたプラグインの写しと enabledPlugins の項目を片付けることがある。Claude Code では空
     */
    cleanupMarkets: string[];
    /** Copilot の CLI が片付けうる、directory の marketplace から入れたプラグインの写し(~ 形式。最大 100 件) */
    cleanup: string[];
    /** cleanup に出しきれなかった数 */
    cleanupMore?: number;
    /**
     * Copilot の CLI が settings の enabledPlugins から外しうる、そのプラグインの項目(name@marketplace。最大 100 件)。
     * 実行の後は、ここに挙げた項目が外れたときだけ注意にし、ほかの変化は cli_unexpected にする
     */
    cleanupEntries: string[];
    /** cleanupEntries に出しきれなかった数 */
    cleanupEntriesMore?: number;
  };
}

/** git の更新の計画の中身(UpdatePlanView.git) */
export type GitPlanView = NonNullable<UpdatePlanView['git']>;

/** 公式の CLI でのプラグインの更新の計画の中身(UpdatePlanView.plugin) */
export type PluginPlanView = NonNullable<UpdatePlanView['plugin']>;

/** 新しい版が持ち込みうるもの(PluginPlanView.brings) */
export type PluginBrings = PluginPlanView['brings'];

export interface Reader {
  harness: HarnessId;
  via: Via;
  /** このハーネスでの状態。null は「分からない」 */
  enabled: boolean | null;
  /** acm がこのハーネスで切り替えられるか(P4a) */
  switchable: boolean;
  /** 切り替えられない理由(switchable が false のとき) */
  reason?: Text;
}

export interface Source {
  kind: 'github' | 'plugin' | 'manual' | 'marketplace';
  label: string;
}

export interface Asset {
  id: string;
  kind: Kind;
  name: string;
  description: string;
  readers: Reader[];
  scope: Scope;
  source: Source;
  /** null は「読み取れない・分からない」 */
  enabled: boolean | null;
  update: UpdateState;
  /** ISO 8601。不明なら null */
  updatedAt: string | null;
  /** 更新を最後に確かめた日時(ISO 8601) */
  checkedAt?: string | null;
  /** 更新の確かめ方(P5)。更新元が分からないものには無い */
  updateInfo?: UpdateInfo;
  /** 表示用。ホームは ~ に置き換え済み */
  path?: string;
  /** 複数のハーネスが同じ実体を読むとき true */
  sharedRealPath?: boolean;
  /** scope が project / local のとき、そのプロジェクトの場所(~ 置き換え済み) */
  project?: string;
  /** GET /api/assets/{id}/content で中身を読めるとき、そのファイル名(例: SKILL.md) */
  contentFile?: string;
  /** kind が mcp のときだけ。値は伏せ、形だけを出す */
  mcp?: McpSummary;
  /** 読み取りで気づいた注意(例: 設定ファイルのパースに失敗) */
  warnings?: Text[];
  /** acm が ~/.acm/disabled/ へ退避して無効にしたもの */
  stashed?: boolean;
}

export interface McpSummary {
  transport: 'stdio' | 'http' | 'sse' | 'unknown';
  /** stdio のときの実行ファイル名だけ(パスは ~ 置き換え)。引数は出さない */
  command?: string;
  argCount?: number;
  /** http/sse のとき。クエリは伏せ字にした URL */
  url?: string;
  /** 値は出さず、キー名だけ */
  envKeys?: string[];
  headerKeys?: string[];
  /** どの設定ファイルに書かれているか(~ 置き換え) */
  configFile?: string;
}

/** GET /api/assets/{id}/content の応答 */
export interface AssetContent {
  file: string;
  path: string;
  text: string;
  truncated: boolean;
}

export interface Harness {
  id: HarnessId;
  name: string;
  detected: boolean;
  /** 読み取りに失敗した設定ファイルなど(UI に注意として出す) */
  errors?: Text[];
}

export interface AssetsResponse {
  assets: Asset[];
  harnesses: Harness[];
  /** どのハーネスにも属さない問題(acm の台帳が読めないなど) */
  errors?: Text[];
  /** 保存した更新の確認の全体(P5) */
  updates?: UpdatesSummary;
}

// ---- 書き込み(P4a)。Rust の acm_core::write::display / engine と 1 対 1 ----

/** POST /api/plans の要求 */
export interface PlanRequest {
  assetId: string;
  enabled: boolean;
  /** 省略すると、読んでいるハーネスすべて */
  harnesses?: HarnessId[];
}

export interface PlanEffect {
  harness: HarnessId;
  before: boolean | null;
  /** null は「承認待ちに戻る」など、状態が決まらないとき */
  after: boolean | null;
  /** 複数の資産にかかる計画(バックアップから戻す)で、どの資産か */
  asset?: { id: string; kind: Kind; name: string };
}

/**
 * 計画が実行する外部コマンド(P4b: 公式の CLI によるプラグインの切り替え、P5: git と公式の CLI による更新)。
 * シェルを介さず、引数はこのまま渡す
 */
export interface CliCommand {
  /** どのハーネスの CLI か。git には無い */
  harness?: HarnessId;
  /** 許可リストのコマンド名(claude / copilot / git) */
  program: string;
  args: string[];
  /** 計画を作ったときに解決した、実際に起動するファイル(~ 表記) */
  resolved: string;
  /** resolved を動かすプログラム(npm のシムのときの node.exe)。無ければ resolved を直接起動する */
  runner?: string;
  /** 起動するフォルダー(~ 表記)。無ければ acm のフォルダー */
  cwd?: string;
  /**
   * 段 M の marketplace の計画だけ: check は確かめのために実行するコマンド(Copilot の plugin list --json・
   * plugin marketplace list --json)。無ければ操作そのもの(送らないサーバーでは、画面が引数から見分ける)
   */
  role?: 'check';
}

export interface PlanSkipped {
  harness: HarnessId;
  reason: Text;
}

/** 書き換える 1 つのキー。値は伏せ字の規則を当てた表示用の文字列 */
export interface DiffLine {
  key: string;
  before?: string;
  after?: string;
}

/** config: ハーネスの設定 / file: 移すファイル・リンク / stash: acm の退避先 / ledger: acm の台帳 */
export type FileRole = 'config' | 'file' | 'stash' | 'ledger';
/** unlink: リンクだけを外す(リンク先はそのまま)/ link: リンクを作る */
export type FileAction = 'edit' | 'create' | 'delete' | 'unlink' | 'link';

export interface PlanFile {
  /** ~ に置き換え済み */
  path: string;
  action: FileAction;
  role: FileRole;
  lines: DiffLine[];
  truncated?: boolean;
  summary?: Text;
  /** 例: acm が書いた後にも変わっている(戻すとその変更も消える) */
  warning?: Text;
  /** 後の状態は CLI が書く予想(acm は書かず、実行の後に確かめる) */
  predicted?: boolean;
}

/** POST /api/plans と POST /api/backups/{id}/restore-plan の応答 */
export interface Plan {
  id: string;
  /** 適用のときに送り返す。計画の中身と結びついている */
  digest: string;
  kind: 'toggle' | 'restore' | 'update' | 'market';
  title: Text;
  assetId?: string;
  enabled?: boolean;
  createdAt: string;
  effects: PlanEffect[];
  skipped: PlanSkipped[];
  files: PlanFile[];
  /** 適用したときに元のファイルを写す場所(~ 置き換え済み) */
  backupDir: string;
  notes: Text[];
  /** 差分のどこかに伏せ字があるとき true */
  masked: boolean;
  /** 実行する外部コマンド(あれば acm は設定ファイルを書かない) */
  commands?: CliCommand[];
  /** 更新の計画の中身(kind が update のとき) */
  update?: UpdatePlanView;
  /** marketplace の計画の中身(kind が market のとき。段 M) */
  market?: MarketPlanView;
}

/** POST /api/plans/{id}/apply の成功時 */
export interface ApplyResult {
  ok: true;
  backupId: string;
  backupDir: string;
  /** 結果についての注意(失敗ではない。CLI が飛ばした理由、Copilot が片付けたほかのプラグインなど) */
  notes?: Text[];
  /**
   * 更新と marketplace の操作の結果。upToDate: すでに最新だった / skipped: CLI が飛ばした(理由は notes。情報として出し、
   * 失敗にしない)。段 M: added・alreadyAdded(すでに登録されていて何も変わっていない。錆色にしない)・removed・
   * listed(Copilot が一覧を答えた)。name・marketplaceId・readd は marketplace のときだけ。readd は削除の後に
   * もう一度追加するときに送り直す取得元(入力の検査を通ったものだけ。名前と取得元は訳さない)
   */
  outcome?: {
    kind: 'updated' | 'upToDate' | 'skipped' | 'added' | 'alreadyAdded' | 'removed' | 'listed';
    from?: string;
    to?: string;
    name?: string;
    marketplaceId?: string;
    readd?: { harness: HarnessId; source: string; gitRef?: string };
  };
}

/**
 * 失敗の種類(サーバーの error)。stale: 計画の後にファイルが変わった /
 * digest_mismatch / plan_not_found / parse: 設定を読めない / denied: 認証情報のため書かない /
 * link: リンク越しになる / not_switchable / nothing_to_do /
 * verify_failed: 書いた後の確認で違った(元に戻した)/ network: サーバーに届かない。
 * 更新(P5)の分は Rust の acm_core::model::UpdateCode と 1 対 1(段 1〜3 のすべて):
 * not_updatable: acm では更新しない(理由あり)/ not_restorable: 戻せない記録 /
 * rate_limited: GitHub の回数の上限 / fetch_failed: 取得元へ通信できない(更新の確認の network もこれ)/
 * too_large / folder_missing: 取得元の一覧に skill のフォルダーが無い / upstream_changed: 取得の間に上流が変わった /
 * remote_moved: 計画の後にリモートが動いた(作り直せば通る)/ git_*: git の作業ツリーの状態 /
 * cli_refused_command: marketplace が宣言したコマンドの承認が要る(Claude の shownCommand。acm は承認しない)。
 * 公式の CLI でのプラグインの更新(段 3)の失敗は、P4b と同じ cli_failed(CLI の failureCode はサーバーの行の文に入る)・
 * cli_unexpected(答えの JSON が無い・ほかの記録も変わった)・cli_timeout。
 * marketplace(段 M)の分は Rust の acm_core::model::MarketCode と 1 対 1: market_source_invalid: 取得元の形を受け付けない /
 * market_ref_invalid: ブランチ・タグの形か、取得元がブランチ・タグを受け付けない(追加の欄の ref の側の誤り)/
 * market_name_invalid: CLI に渡せない名前 / market_reserved: 予約された名前 / market_exists: すでに登録されている /
 * market_not_found: 行が今の一覧に無い(作り直せば通る)/ market_not_removable: acm では削除しない(行の理由あり)/
 * market_has_plugins: Copilot が導入済みのプラグインを理由に断った。戻せないことは更新と同じ not_restorable
 */
export type WriteErrorCode =
  | 'stale'
  | 'digest_mismatch'
  | 'plan_not_found'
  | 'parse'
  | 'denied'
  | 'link'
  | 'not_switchable'
  | 'nothing_to_do'
  | 'verify_failed'
  | 'backup_failed'
  | 'unsupported'
  | 'not_found'
  | 'bad_request'
  | 'io'
  | 'network'
  | 'rollback_failed'
  | 'cli_not_found'
  | 'cli_unsupported'
  | 'cli_failed'
  | 'cli_unexpected'
  | 'cli_timeout'
  | 'internal'
  | 'not_updatable'
  | 'not_restorable'
  | 'rate_limited'
  | 'fetch_failed'
  | 'too_large'
  | 'folder_missing'
  | 'upstream_changed'
  | 'remote_moved'
  | 'git_dirty'
  | 'git_detached'
  | 'git_no_upstream'
  | 'git_local_upstream'
  | 'git_upstream_gone'
  | 'git_diverged'
  | 'git_ahead'
  | 'git_auth'
  | 'git_timeout'
  | 'git_unsafe_dir'
  | 'git_locked'
  | 'git_missing'
  | 'git_too_old'
  | 'git_failed'
  | 'git_lfs'
  | 'git_gitlink'
  | 'git_symlink'
  | 'git_filter'
  | 'git_shallow'
  | 'cli_refused_command'
  | 'market_source_invalid'
  | 'market_ref_invalid'
  | 'market_name_invalid'
  | 'market_reserved'
  | 'market_exists'
  | 'market_not_found'
  | 'market_not_removable'
  | 'market_has_plugins';

export interface Backup {
  id: string;
  createdAt: string;
  /** market: 公式の CLI での marketplace の追加・削除・一覧の問い合わせ(段 M。restorable は偽で、reason が付く) */
  kind: 'toggle' | 'restore' | 'update' | 'market';
  /** acm で戻せるか。無ければ戻せる(P5 より前のサーバー) */
  restorable?: boolean;
  /** 戻せない理由 */
  reason?: Text;
  /**
   * git の作業ツリーの更新の記録(段 2。ファイルは写さないので files は空)。toplevel は ~ 形式、from・to は 7 桁。
   * 段 1 のサーバーは送らない(無ければ「写したファイルはありません」とだけ出す)
   */
  git?: {
    toplevel: string;
    branch?: string;
    from: string;
    to: string;
    /**
     * 戻すときの動き: reset(git reset --keep で取り消す。更新とやり直しの記録)/ merge(同じ早送りをやり直す。
     * 取り消しの記録)。段 2 の初めのサーバーは送らない
     */
    restoreBy?: 'reset' | 'merge';
  };
  title: Text;
  /** applied / rolledBack / failed / pending */
  status: string;
  assetId?: string | null;
  /** ~ に置き換え済み */
  dir: string;
  /** 戻すときに書き戻すファイル(~ 形式) */
  files: string[];
  /**
   * 記録のためだけに写したファイル(~ 形式。段 3 の公式の CLI での更新が、CLI の書き換える前に写したもの。
   * acm はここから戻さない。そのとき files は空)
   */
  kept?: string[];
}

export interface BackupsResponse {
  backups: Backup[];
}

export const KINDS: Kind[] = ['skill', 'mcp', 'agent', 'command', 'plugin'];
export const HARNESS_ORDER: HarnessId[] = ['claude', 'copilot', 'opencode', 'codex', 'strata'];
export const HARNESS_LETTER: Record<HarnessId, string> = {
  claude: 'C',
  copilot: 'P',
  opencode: 'O',
  codex: 'X',
  strata: 'S',
};
export const HARNESS_NAME: Record<HarnessId, string> = {
  claude: 'Claude Code',
  copilot: 'Copilot',
  opencode: 'OpenCode',
  codex: 'Codex',
  strata: 'Strata',
};

// ---- マーケット(読み取り専用)。Rust の acm_core::market::model と 1 対 1 ----

/** 掲載の種類 */
export type MarketKind = 'mcp' | 'plugin' | 'skill';
/** 掲載元(アダプタ)。表示順 */
export type MarketSourceId = 'mcp-registry' | 'claude-plugins' | 'copilot-plugins' | 'codex-plugins' | 'skill-repos';
/**
 * yes: 確実に一致(プラグインは「名前@marketplace」、skill は .skill-lock.json の取得元、MCP は接続先 URL)/
 * sameName: 名前だけが一致(同じものとは限らない)/ no: 一致なし
 */
export type MarketInstalled = 'yes' | 'sameName' | 'no';
/**
 * ok: 読めた / partial: 一部の marketplace・リポジトリだけ読めなかった /
 * stale: 通信に失敗し、前回の取得分を出している /
 * error: 何も読めなかった / none: 登録された marketplace が無い
 */
export type MarketSourceState = 'ok' | 'partial' | 'stale' | 'error' | 'none';
/** network: いま取得 / cache: 24 時間以内の取得分 / disk: ハーネスが持つ手元の写し / mixed: 混在 */
export type MarketOrigin = 'network' | 'cache' | 'disk' | 'mixed';

export interface MarketLink {
  kind: 'homepage' | 'repository' | 'source';
  /** サーバーが https だけに絞ったもの */
  url: string;
}

export interface MarketMcp {
  remotes?: { transport: string; url?: string }[];
  packages?: { registry: string; identifier: string; version?: string; transport?: string }[];
}

export interface MarketItem {
  id: string;
  source: MarketSourceId;
  kind: MarketKind;
  name: string;
  title?: string;
  /** 1 行。skill は詳細で SKILL.md を取得するまで空のことがある */
  description: string;
  version?: string;
  /** marketplace の名前、または skill の owner/repo */
  catalog: string;
  links?: MarketLink[];
  installed: MarketInstalled;
  category?: string;
  author?: string;
  /** ISO 8601 */
  updatedAt?: string;
  installs?: number;
  mcp?: MarketMcp;
  deprecated?: boolean;
  /** true なら GET /api/market/items/{id} で SKILL.md などを取得できる */
  hasDetail?: boolean;
  /** 掲載元の中での場所(skill: skills/x/SKILL.md) */
  path?: string;
  /**
   * 掲載を載せた marketplace の行の id(プラグインの掲載だけ。段 M の「掲載を見る」の絞り込みに使う)。
   * 送らないサーバーでは、画面が掲載元と catalog(marketplace の名前。大文字小文字を区別しない)で照らす
   */
  marketplaceId?: string;
}

export interface MarketSource {
  id: MarketSourceId;
  name: string;
  kind: MarketKind;
  harness?: HarnessId;
  state: MarketSourceState;
  origin?: MarketOrigin;
  /** ISO 8601。掲載元の中で一番古い取得日時 */
  fetchedAt: string | null;
  count: number;
  /** 読んだ marketplace / リポジトリ */
  catalogs?: string[];
  /** 失敗や注意(画面にそのまま出す文) */
  messages?: Text[];
  /** MCP Registry を先頭のページで打ち切ったとき */
  limited?: { pages: number; shown: number };
  /** ハーネスの marketplace(プラグインの 3 つの掲載元だけ。段 M)。messages の文はそのまま */
  markets?: Marketplace[];
  /** marketplace を追加できるか(プラグインの 3 つの掲載元だけ) */
  add?: MarketplaceAdd;
  /** Copilot に一覧を問い合わせた結果(10 分持つ。問い合わせていなければ無い) */
  cliList?: { ranAt: string; ok: boolean; problem?: Text };
  /**
   * ハーネス全体の注記(claude.ai から同期したものがある、など。行の名前を前に付けた messages とは分ける。
   * 失敗ではないので錆色にしない)
   */
  notes?: Text[];
  /**
   * そのハーネスを検出したか(プラグインの 3 つの掲載元だけ)。false なら marketplace の管理の群の見出しに
   * 「未検出」を添える。無ければ検出したものとして扱う
   */
  detected?: boolean;
  /**
   * 見つけたハーネスの CLI(プラグインの 3 つの掲載元だけ。resolved・runner は ~ 形式で、訳さない)。
   * 見つからない・Moved のときは送らず、理由と手で打つコマンドは add.reason・add.manual が言う
   */
  cli?: { resolved: string; runner?: string };
}

/** marketplace を管理するハーネス(段 M) */
export type MarketHarness = 'claude' | 'copilot' | 'codex';
export const MARKET_HARNESSES: MarketHarness[] = ['claude', 'copilot', 'codex'];

// ---- marketplace の一覧と追加・削除(段 M)。Rust の acm_core::market::model・market::manage と 1 対 1 ----

/** marketplace の取得元の種類。builtIn: Claude Code の組み込みの Directory / claudeai: claude.ai から同期 / unknown: acm が読まない種類 */
export type MarketSourceKind = 'github' | 'git' | 'url' | 'directory' | 'file' | 'builtIn' | 'claudeai' | 'unknown';
/**
 * ok: 読めた / stale: 前回の取得分 / notFetched: まだ取得していない / inaccessible: acm からは取得できない(未認証で 404・403)/
 * missing: 見つからない / invalid: 形式が違う / unsupported: 読めない種類 / networkPath: ネットワーク上(開かない)/
 * off: 組み込みの Directory が切られている
 */
export type MarketplaceState =
  | 'ok'
  | 'stale'
  | 'notFetched'
  | 'inaccessible'
  | 'missing'
  | 'invalid'
  | 'unsupported'
  | 'networkPath'
  | 'off';
/**
 * 行の出どころ。user: 利用者の範囲の登録 / knownOnly: Claude Code の known_marketplaces.json だけ /
 * declaredOnly: 設定の宣言だけ / copyOnly: Copilot の写しだけ(登録は不明)/ cliOnly: Copilot に問い合わせた一覧だけ /
 * default: 既定 / builtIn: 組み込み / personal: Codex の個人の marketplace
 */
export type MarketplaceLayer =
  | 'user'
  | 'knownOnly'
  | 'declaredOnly'
  | 'copyOnly'
  | 'cliOnly'
  | 'default'
  | 'builtIn'
  | 'personal';
/** 追加のフォームで受け付ける形。jsonFile は Claude Code だけ */
export type MarketplaceAddForm = 'ownerRepo' | 'https' | 'folder' | 'jsonFile';

/** ハーネスの marketplace の 1 行。名前・取得元・所有者は訳さない */
export interface Marketplace {
  /** 行の id(削除の要求はこれで指す。名前は送らない) */
  id: string;
  harness: HarnessId;
  name: string;
  /** shown: URL はユーザー情報とクエリを伏せたもの、パスは ~ 形式 / sub: リポジトリの中の場所など */
  source: { kind: MarketSourceKind; shown: string; gitRef?: string; sub?: string };
  /** 数えられないときは無い(理由は画面の title) */
  plugins?: number;
  /** 導入数。plugins は違うプラグインの数、user・project・local は範囲ごとの記録の数 */
  installed: { plugins: number; user: number; project: number; local: number };
  owner?: string;
  state: MarketplaceState;
  /** ISO 8601。画面の側で日時に書く */
  fetchedAt: string | null;
  /**
   * 最終取得の根拠。recorded: ハーネスの記録 / copyTime: 写しの更新日時 / network・cache: acm の取得分 /
   * inPlace: その場で読む(日時は無い)
   */
  fetchedBasis?: 'recorded' | 'copyTime' | 'network' | 'cache' | 'inPlace';
  default?: boolean;
  autoUpdate?: 'explicit' | 'officialDefault';
  layer: MarketplaceLayer;
  /** Copilot に問い合わせた一覧に名前があるか */
  cliListed?: boolean;
  removable?: boolean;
  /** 削除できない理由 */
  reason?: Text;
  /** コマンドが無いときの、手で外す手順(理由の下に出す) */
  byHand?: Text;
  /** 利用者が自分で打つコマンド(訳さない。PowerShell で動く形) */
  manual?: string;
  /** manual を打つときの注意(コマンドの下に出す) */
  caution?: Text;
  /** 行の問題と注記(名前の前置きは無い) */
  messages?: Text[];
}

/** marketplace を追加できるか。can が偽なら reason と manual */
export interface MarketplaceAdd {
  can: boolean;
  reason?: Text;
  manual?: string;
  forms: MarketplaceAddForm[];
}

/**
 * POST /api/market/plans の要求。削除は行の id で指す。list は Copilot だけ(Copilot の CLI はどのコマンドでも写しを
 * 片付けることがあるため、一覧の問い合わせも確認の画面を通す計画にする)
 */
export type MarketPlanRequest =
  | { harness: 'claude' | 'copilot' | 'codex'; action: 'add'; source: string; gitRef?: string }
  | { harness: 'claude' | 'copilot' | 'codex'; action: 'remove'; marketplaceId: string }
  | { harness: 'copilot'; action: 'list' };

/** marketplace の計画の中身(Plan.market)。writes と plugins はすべて予想(acm は書かず、CLI が書き換える) */
export interface MarketPlanView {
  harness: HarnessId;
  action: 'add' | 'remove' | 'list';
  /** 実行するまで分からなければ無い */
  name?: string;
  /** Copilot の --force */
  force?: boolean;
  /** 取得元(list には無い)。read: acm がどの形として読んだか */
  source?: { kind: MarketSourceKind; shown: string; gitRef?: string; read: Text };
  writes: { path: string; what: Text; change: 'create' | 'edit' | 'delete' }[];
  /** 外れるプラグイン(pluginsFate が uninstalled)か、残るプラグイン(kept。Codex) */
  plugins: { key: string; scope?: Scope; project?: string; enabled?: boolean | null; installed: boolean }[];
  pluginsFate?: 'uninstalled' | 'kept';
  /** この marketplace の宣言が残る、ほかのプロジェクト(Claude Code。shown は ~ 形式で 5 件まで) */
  otherProjects?: { count: number; shown: string[] };
  /** CLI の接続(acm の許可リストの外)。by: 接続するプログラム */
  network: { host: string; what: Text; by: string }[];
  cautions: Text[];
  /** Copilot の CLI が片付けうる、directory の marketplace から入れたプラグインの写し(~ 形式) */
  cleanup?: string[];
  /** cleanup に出しきれなかった数 */
  cleanupMore?: number;
  /** Copilot の CLI が cleanupSettings の enabledPlugins から外しうる項目(`name@marketplace`) */
  cleanupEntries?: string[];
  /** cleanupEntries に出しきれなかった数 */
  cleanupEntriesMore?: number;
  /** cleanupEntries のある設定ファイル(~ 形式。項目が無ければ無い) */
  cleanupSettings?: string;
  /** 削除のうち、acm から追加し直せないもの(サーバーの文。追加し直せるなら無い) */
  noReadd?: Text;
  /** plugins に出しきれなかった数(サーバーが切ったとき。画面も 50 件までしか出さない) */
  pluginsMore?: number;
  /** 実行の前に記録のためだけに写すファイル(Plan.kept。~ 形式。acm はここから戻さない) */
  kept?: string[];
  /**
   * コメントのある設定ファイルで、CLI が書き直すとコメントが消えるもの(~ 形式。Copilot の settings.json。
   * 段 M: 追加や削除は断らず、確認の画面に錆色の注意を出す)
   */
  commentsLost?: string[];
}

/** 適用の結果(ApplyResult.outcome) */
export type ApplyOutcome = NonNullable<ApplyResult['outcome']>;
/** 削除した marketplace をもう一度追加するときに送り直す取得元(ApplyResult.outcome.readd) */
export type MarketReadd = NonNullable<ApplyOutcome['readd']>;

/** GET /api/market と POST /api/market/refresh の応答 */
export interface MarketResponse {
  sources: MarketSource[];
  items: MarketItem[];
}

/** GET /api/market/items/{id} の応答 */
export interface MarketDetail {
  id: string;
  description: string;
  file?: string;
  /** プレーンテキスト(HTML として描画しない) */
  text?: string;
  truncated: boolean;
  fetchedAt: string | null;
  origin?: MarketOrigin;
  /** 取得できなかった理由 */
  message?: Text;
}

export const MARKET_KINDS: MarketKind[] = ['mcp', 'plugin', 'skill'];

// ---- 画面の設定(~/.acm/prefs.json。GET・PATCH /api/prefs)----

/** 探索の並べ替え(種類ごと。種類に無い並べ替えは持たない) */
export interface MarketSorts {
  mcp?: 'name' | 'updated';
  plugin?: 'name' | 'updated' | 'installs';
  skill?: 'name';
}

/**
 * 次の起動でも使う画面の設定。保存したキーだけを持つ(無いキーは既定)。
 * view・検索語・絞り込みは保存しない(起動しただけで通信したり、行が理由も示されずに消えたりするため)
 */
export interface Prefs {
  lang?: Lang;
  /** 自分のもの: 種類タブ */
  kind?: Kind;
  /** 自分のもの: 並べ替え */
  sort?: SortKey;
  /** 探索: 種類タブ */
  marketKind?: MarketKind;
  marketSort?: MarketSorts;
  /** 1 文字キーの近道(/・数字・R)を使うか。無ければ使う(「見方」のスイッチで止める。WCAG 2.1.4) */
  shortcuts?: boolean;
}
