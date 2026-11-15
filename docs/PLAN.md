# agent-customize-manager 実装計画

## Context

Claude Code・GitHub Copilot(CLI/アプリ)・OpenCode・Codex・Strata(ローカル LLM。DeepSeek Harness 同梱)の
skills / agents / MCP を、1 つのブラウザ画面で一覧・有効/無効・更新し、マーケットプレイスを閲覧できる管理アプリを作る。
参考は Claude デスクトップの「カスタマイズ」画面と GitHub Copilot アプリの Browse/Installed 画面。UI/UX は impeccable で再策定する。

前身の agent-console(Node + Svelte)は**破棄**し、新規に作り直す。ただし実測済みの知見(パス表・安全な書き込み・ブラウザの守り)は仕様として引き継ぐ。
ユーザーの決定: メモリ・性能優先 → **Rust 単一 exe + ブラウザ UI**、初版は「一覧+詳細+有効/無効+更新」、マーケットは読み取り専用から。

**対象外**: Claude デスクトップの「カスタマイズ」画面にある claude.ai 側の Skills とコネクタ(ローカルのファイルではない)。

**P0 で確定した前提**(詳細は `PRODUCT.md`): 公開して配布する。一番多い使い方は「整理と更新」なので、最初に開く画面は導入済みの一覧にする。画面の言語は日本語と英語。

## 構成

- **サーバー**: Rust 単一 exe `acm.exe`(axum + tokio。UI は `rust-embed` で exe に内蔵)。ダブルクリックで起動 → 既定ブラウザで開く。
  - 主要 crate: `serde_json`、`jsonc-parser`(opencode.jsonc の部分編集)、`toml_edit`(Codex config.toml を書式保持で編集)、
    `reqwest`(マーケット取得)、`open`(ブラウザ起動)。
  - TLS は P1 で rustls と native-tls(SChannel)をビルドの手間と exe サイズで比べて決める。
  - **P1 での決定: native-tls(SChannel)**。`reqwest` 0.13(json のみ)を同じ release 設定で試作して比べた(実測)。native-tls は exe 約 0.75MB・初回ビルド 17 秒、rustls(aws-lc-rs と platform-verifier)は約 1.9MB・30 秒で cmake が要る。どちらも MCP Registry への GET は成功。小ささ、C のビルド系が要らないこと、OS の証明書ストアをそのまま使えることで native-tls を採る。`reqwest` は P3 で入れる。
  - 目標値: exe 15MB 以下、常駐メモリ 30MB 以下、全ハーネスの初回走査 500ms 以下。
- **見え方と止め方**: コンソール窓は出さない。止めるのは画面の「終了」ボタンか、30 分無操作での自動停止。もう一度起動すると、新しいサーバーは立てずに画面を開き直す。
- **UI**: Svelte 5 + Vite + TypeScript。Web フォントは使わずシステムフォント(Yu Gothic UI / Segoe UI)。JS は gzip 後 80KB 以下を目安。開発用フィクスチャは本番ビルドに入れない。
  - 文言は最初から辞書に分離する(日本語・英語)。識別子は原文のまま表示する。
  - ハーネスが一部しか入っていない PC を前提にする(未検出の表示、初回の案内)。
- **ディレクトリ**:
  - `crates/core`: 資産モデル、ハーネス別アダプタ、安全な書き込み、マーケット取得
  - `crates/app`: HTTP API、守り、起動、単一インスタンス
  - `ui/`: Svelte
  - `fixtures/home/`: テスト用の偽 HOME(リンクの skill を含める)
  - `e2e/`: Playwright
- **状態置き場**: `~/.acm/`。ロック、キャッシュ、バックアップ、無効化の台帳と退避先を置く。全パスは `ACM_HOME` で差し替えられるようにして、テストは偽 HOME で回す。

## 資産モデルとハーネス対応

共通モデル: `Asset { kind: skill|agent|command|mcp|plugin, name, harnesses[], scope: user|project, origin: user|plugin|marketplace|shared, path, real_path, link_kind, enabled, source(更新元), version/hash }`。

- **リンクの扱い**: この PC の skill は大半が junction か symlink(`~/.claude/skills` は 11 件中 9 件)。一覧は `real_path` で重複をまとめ、「どのハーネスが、どの置き場所から読むか」をバッジで出す。これが一覧の中心情報になる。
- **範囲**: 書き込みはユーザーレベルだけ。プロジェクト単位の MCP(`~/.claude.json#projects[*].mcpServers` と各プロジェクトの `.mcp.json`)は初版から読み取りだけ対象にする(この PC では Claude の MCP がプロジェクト単位にしか無い)。その他のプロジェクト単位の資産は後の版。

| ハーネス | skills | agents / commands | MCP | プラグイン |
|---|---|---|---|---|
| Claude Code | `~/.claude/skills` | `~/.claude/agents`, `commands` | `~/.claude.json#mcpServers`、`#projects[*].mcpServers`(読み取り) | `~/.claude/plugins/installed_plugins.json`, `known_marketplaces.json` |
| Copilot CLI/アプリ | `~/.copilot/skills` に加え `~/.claude/skills` と `~/.agents/skills` も読む | `~/.copilot/agents` | `~/.copilot/mcp-config.json#mcpServers`(VS Code は `%APPDATA%/Code/User/mcp.json#servers`) | `~/.copilot/installed-plugins` |
| OpenCode | `~/.config/opencode/skill(s)/**`、`~/.claude/skills/**`、`~/.agents/skills/**` | `~/.config/opencode/agent(s)/**`, `mode(s)/`, `command(s)/**` | `opencode.json` / `opencode.jsonc` の `mcp`(V1)と `mcp.servers`(V2)。キーが無い場合あり | `plugin(s)/*.{ts,js}` と設定の `plugin` |
| Codex | `~/.codex/skills/**`(非推奨だが読む), `~/.agents/skills/**` | `~/.codex/agents/*.toml`、`~/.codex/prompts/*.md`(command) | `~/.codex/config.toml [mcp_servers.*]` | `config.toml` の `[plugins."名前@marketplace"]` と `~/.codex/plugins/cache/` |
| Strata (dsh) | `$DSH_HOME/skills`, `~/.agents/skills`、アプリの `~/.strata/data/skills` と `data/agent/home/skills` | — | `~/.strata/data/state.json#agentTools.custom[]`(Settings → Tools の独自サーバー) | — |

(P2b で更新。根拠は「P2b で確かめた置き場所」。`**` は入れ子のフォルダーも探すという意味。)

パス表は 1 ファイル(`crates/core/src/paths.rs`)に集約する。各アダプタの最初のタスクで公式文書か実物と突き合わせる
(特に Codex の agents、OpenCode の skill 探索場所、Strata の設定ファイル)。ファイルやキーが無いのは正常として扱う。

**絶対に中身を読まないもの**: `~/.claude/.credentials.json`、`~/.codex/auth.json`(`$CODEX_HOME` 側も)、`$DSH_HOME/.credentials.yaml`(`~/.dsh` 側と、Strata アプリが使う `~/.strata/data/agent/home/.credentials.yaml` も)、`~/.local/share/opencode/auth.json`、`.env`、`~/.copilot/config.json`。hard link や別名(UNC など)で抜けられないよう、属性だけのハンドルでファイル番号を取って照合する(中身は読まない)。

**伏せ字**: MCP の `env`・`headers` の値、`args` の各要素、URL のクエリは、UI・API 応答・ログのすべてで既定では伏せる(キー名と引数の個数だけ出す)。

## 守り(agent-console から仕様を引き継ぐ)

- 待ち受けは `127.0.0.1` だけ。リクエストは Host → Origin / `Sec-Fetch-Site` → トークンの順に確かめる。トークンは起動時の使い捨てコード → HttpOnly/SameSite=Strict の cookie。CSP は `default-src 'self'`。
- 単一インスタンス(`~/.acm/server.json` のロック)。自動停止は書き込みが終わってから。
- **外部コマンド**: 許可リストのものだけを、シェルを介さずに起動する。
  - `git.exe` と `gh.exe` は exe をそのまま起動する。
  - `claude` と `copilot` は npm のシム(`.ps1` / `.cmd`)なので、シムから `node.exe` と CLI の js を解決して直接起動する。
  - 解決できないとき(`codex` は PATH に無い)は、その操作を「CLI が見つかりません」として無効にする。
- 書き込みは「計画 → 差分表示 → 確認(digest 一致)→ 適用」の順に限る。適用の前に `~/.acm/backups/<ts>/` へ写し、一時ファイルを書いてから atomic rename で入れ替える。
- JSON はキー単位、JSONC と TOML は該当箇所だけを編集する。その他のキーが変わっていないことを検証し、パースに失敗したら中止する(空として扱わない)。
- `~/.claude.json` は Claude Code が頻繁に書き換える。だから適用の直前に読み直し、計画時のハッシュと違えば計画を作り直す。
- **リンク越しに書かない**: 削除・移動・差し替えは、対象がリンクならリンクそのものだけに行う。リンク先の実体には触れない。

## マーケットプレイス(読み取り専用)と懸念点

掲載元:
- 公式 MCP Registry API
- Claude プラグインの marketplace(`known_marketplaces.json` に登録済みのもの。`plugin-catalog-cache.json` も使う)
- Copilot プラグインの marketplace(既定は `github/awesome-copilot`。P3 では外部コマンドを起動せず、Copilot のキャッシュにある写しを読む。「P3 で確かめた置き場所と API」を参照)
- skills リポジトリ(既定は `anthropics/skills`、`vercel-labs/agent-skills`。設定で追加できる)

取得結果は `~/.acm/cache` に ETag 付きで 24 時間保存する。

懸念(初版の設計で対処するもの):
1. **導入はサードパーティのコードを実行することになる**(stdio MCP は npx/uvx で任意のパッケージが動く。skill にはスクリプトが入りうる)。だから初版はインストールしない。将来インストールを足すときは、実行コマンドと出所を見せたうえで確認を取る。
2. **GitHub の未認証 API は 60 回/時**。raw / codeload を優先し、API はリポジトリ単位で 1 回の取得にまとめる。ETag キャッシュと手動更新ボタンで回数を抑える。トークンは読まない。
3. **外部の説明文と README は信頼できない入力**。Markdown をサニタイズし、外部画像は読み込まない(CSP)。
4. **MCP Registry API は版が変わりうる**(preview 扱い)。取得部分はアダプタで分けて、失敗したら掲載元ごとに「取得できませんでした」と出す。
5. 外部への通信は掲載元の取得だけに限り、個人の情報は送らない。

## 有効/無効と更新

- **無効化**:
  - プラグインは公式 CLI に任せる(`claude plugin enable/disable`、`copilot plugin enable/disable`)。設定ファイルを自前で編集しない。
  - MCP は、公式の無効フラグがあるハーネスならそれを使う(OpenCode の `enabled: false`、Codex の `enabled = false`)。フラグがあるかどうかは、各アダプタの最初のタスクで実物と公式文書で確かめる。
  - フラグが無い MCP(Claude の user MCP、Copilot の MCP)は、項目を `~/.acm/disabled/` の台帳へ移し、戻せるようにする。
  - skill と agent は、実フォルダなら `~/.acm/disabled/` へ退避する。リンクならリンクだけを外し、リンクの種類とリンク先を台帳に記録して、同じ形で戻す。
  - 複数のハーネスが同じ置き場所を読む skill(`~/.agents/skills`)は、ハーネスごとには無効にできない。確認画面で「どのハーネスから消えるか」を出す。
- **更新**:
  - プラグインは公式 CLI に任せる(`claude plugin update`、`copilot plugin update`)。
  - `~/.agents/.skill-lock.json` 由来の skill は、GitHub の `skillFolderHash` と比べて更新を検出する。適用は自前で行い、フォルダを取得してバックアップしてから差し替え、ロックファイルの `skillFolderHash` と `updatedAt` を更新する。npx は使わない。
  - リンクの skill は、リンク先の実体が git の作業ツリーなら、その実体で `git pull --ff-only` する。未コミットの変更があれば更新しない。それ以外のリンクは「更新元不明」とする。
  - 更新元が分からない資産は「更新元不明」と表示する(推測で決めない)。

## 進め方(フェーズとゲート)

ここは git リポジトリではないので、最初に `git init` する(ローカルコミットのみ。push しない)。
各フェーズのゲートは次のとおり。
- `cargo test` / `clippy -D warnings` / `svelte-check` が通る
- reviewer サブエージェントの独立審査
- 実 HOME での読み取り専用カナリア(書き込みが 0 件であることをファイルのハッシュで確認)
- UI を変えたフェーズでは `/impeccable audit` と web-design-guidelines との照合

P0 と P1 は互いに依存しないので並行して進める。

1. **P0 デザイン再策定**:
   - `/impeccable init` を実行し、`PRODUCT.md` と `DESIGN.md` を作る。
   - 情報設計(Installed と Browse の 2 面、種類タブ、ハーネス横断のバッジ、詳細ペイン)をユーザーと合わせる。
   - スクリーンショットの要素は踏まえて再構成する(種類タブ、検索・絞り込み・並べ替え、行の構成、Editor's picks のカード、カテゴリのチップ)。
   - ダーク/ライト両対応。
2. **P1 骨組み**: Cargo ワークスペース、axum、UI 内蔵、守り、単一インスタンス、起動・終了、空の画面、TLS の選定、CLI シムの解決。
3. **P2a 一覧(Claude + Copilot + 共有 skills)**: アダプタ、統合モデル、リンクの重複まとめ、一覧と詳細(SKILL.md の表示、MCP 設定は伏せ字)、プロジェクト単位の MCP の読み取り、偽 HOME での snapshot テスト。
4. **P2b 一覧(OpenCode + Codex + Strata)**: 残りのアダプタ。
5. **P3 マーケット閲覧**: 掲載元アダプタ、キャッシュ、Browse 画面、導入済みとの照合(「導入済み」バッジ)。
6. **P4 有効/無効**: 計画・差分・確認・適用・退避・復元、バックアップ一覧。偽 HOME に対する Playwright の e2e(差分確認 → 適用 → 復元)をゲートに加える。
7. **P5 更新**: 更新の検出、適用、結果の表示。
8. **納品**: README(日本語と英語。目的・起動・使い方)、LICENSE、`acm.exe` の release ビルド、性能の実測値を記録する。

## P1 の審査から持ち越す項目

- `~/.acm/server.json`(再起動用の秘密を含む)に、本人だけが読めるアクセス権を明示的に付ける。いまは親フォルダーの継承に頼っている。
- ~~CLI シムの解決で、起動先をシムのフォルダーの中に限る(`..` で外を指すシムを拒否する)。~~ P2a で対応(字面での判定)。
- ~~release 版で起動に失敗したとき(終了直後の再起動など)、ログだけでなく利用者に見える形で知らせる。~~ P2a で対応(メッセージボックス)。
- 配布する exe は `build.bat` でビルドする(ビルドした人のフォルダー名を `--remap-path-prefix` で消している)。

## P2a の審査から持ち越す項目

- ~~MCP の `command` で、空白入りのドライブパスを連結したが実在しなかったとき、いまは先頭のトークン(例: `Program`)を出している。誤解を招くので、コマンド名なし(`None`)にする。~~ P2b で対応(連結した候補が実在しなければ `None`)。
- ~~実在の確認は走査ごと・MCP 1 件ごとに行う。切断中のネットワークドライブを指す設定では待たされるおそれがある(推測、未実測)。ネットワークドライブは確かめないようにするか、結果をキャッシュする。~~ P2b で対応。ドライブの種類を `GetDriveTypeW` で調べ、固定ディスクと RAM ディスクだけを確かめる(ネットワーク・リムーバブル・光学・不明・UNC は確かめずに「実在しない」扱い)。ドライブの種類と各パスの結果は 1 回の走査の中でキャッシュする。リムーバブルを外したのは、空のカードリーダーで「ディスクがありません」の確認が出たり待たされたりしうるため(推測)。
- 資産の有効・無効はハーネスごとに違いうる(例: Copilot だけ `disabledSkills` で無効)。いまは 1 つでも有効なら有効とし、`warnings` に書いている。P4 で、ハーネスごとの状態を API の型(`Reader` に `enabled` を足すなど)と画面に持たせる。
- `.env` への hard link は検出できない(名前でしか判定できないため。原理的な限界)。


## P2b の審査から持ち越す項目

- `serde_json` の `preserve_order` を有効にしたので、P4 で JSON を書き換えるときに `Map::remove` を使うと `swap_remove` になり、キーの順序が変わる。順序を保つ `shift_remove` を使う。
- 入れ子の skill 探索は、潜るフォルダー数の上限(根ごとに 2,000)で打ち切る。病的に大きな木では、まだ 1 回の走査に約 1.8 秒かかる(審査での実測)。項目数か時間でも打ち切るかを、実際の利用で困ったときに検討する。
- `node_modules` には潜らない。OpenCode が `node_modules` の中の skill も読む場合、それは一覧に出ない(未確認)。
## P2a で確かめた置き場所

実物(この PC)と公式文書で突き合わせた結果。ファイルやキーが無いのは正常として扱う。

- Claude Code
  - skill は `~/.claude/skills/<名前>/SKILL.md`。`SKILL.md` の無いフォルダー(例: claude.ai から同期される `synced/`)は skill ではない。
  - MCP の範囲は公式文書のとおり 3 つ: `~/.claude.json#mcpServers` が user、`#projects[<パス>].mcpServers` が **local**、`<プロジェクト>/.mcp.json` が project。
  - 無効の印: `~/.claude/settings.json#skillOverrides` の `"off"`(skill と command)、`projects[*].disabledMcpServers`(local の MCP)、`disabledMcpjsonServers`(`.mcp.json` の MCP)、`settings.json#enabledPlugins`(プラグイン。キーは `名前@marketplace`)。
  - `.mcp.json` のサーバーは承認されるまで接続されない(公式)。承認の記録は `enabledMcpjsonServers` / `enableAllProjectMcpServers`(設定ファイル。実物では `~/.claude.json#projects[*]` にも同名のキーがある)。P2a は `~/.claude/settings.json` と `~/.claude.json` だけを見るので、どちらにも記録が無いサーバーは「不明」(`enabled: null`)にする。
  - `installed_plugins.json` は `version: 2` で、値はインストールの配列(`scope`・`installPath`・`lastUpdated` など)。説明はプラグインの `.claude-plugin/plugin.json`、無ければ marketplace の `marketplace.json` から取る。
- Copilot
  - agent は `~/.copilot/agents/*.agent.md`(公式文書)。
  - プラグインは `~/.copilot/installed-plugins/<marketplace>/<名前>/`(marketplace を介さないものは `_direct/`)。マニフェストは `plugin.json`(`.github/plugin/` や `.claude-plugin/` の下の場合もある)。
  - 有効/無効は `~/.copilot/settings.json` の `enabledPlugins`(公式)と `disabledSkills`(実物のみ確認。公式文書には未記載)。`settings.json` に無いプラグインの状態は `config.json`(読まない)にしか無いので「不明」とする。
  - `mcp-config.json` の stdio は `"type": "local"`。
- 共有フォルダー: `~/.agents/.skill-lock.json` は `skills.<名前>.{source, sourceType, sourceUrl, updatedAt}`。
- 未対応(P2b 以降): `CLAUDE_CONFIG_DIR` と `COPILOT_HOME` による置き場所の変更、VS Code のプロファイルごとの `mcp.json`、プラグインが持つ MCP、プロジェクト単位のプラグインの有効状態。

## P2b で確かめた置き場所

公式文書・この PC の実物・インストール済みのプログラムのコードと突き合わせた結果(読み取りのみ)。確度は「公式」(公式文書・公式ソース)、「実測」(この PC の実物やインストール済みのコード)、「既報」(第三者の記事)、「推測」で示す。ファイルやキーが無いのは正常として扱う。

- OpenCode(この PC は 1.19.3。V1 の形式)
  - 全体設定は `~/.config/opencode/opencode.json` と `opencode.jsonc`。両方あれば両方読み、後の `opencode.jsonc` が勝つ(公式: Config。実測: 1.19.3 の実行ファイルが `["opencode.json","opencode.jsonc"]` の順に読む)。`XDG_CONFIG_HOME` で場所が変わる(推測: xdg の規約。acm は環境変数に従う)。この PC の `opencode.jsonc` に `mcp` キーは無い(実測)。
  - フォルダー名は単数・複数の両方を読む: `{agent,agents}/**/*.md`、`{mode,modes}/*.md`(主エージェント)、`{command,commands}/**/*.md`、`{skill,skills}/**/SKILL.md`、`{plugin,plugins}/*.{ts,js}`(実測: 1.19.3 の実行ファイル内の glob。公式: V1 からの移行ガイドが V2 でも両方を探すと明記)。この PC は単数の `agent/`・`command/`・`plugin/`(実測)。
  - skill は自分のフォルダーに加え `~/.claude/skills/**/SKILL.md` と `~/.agents/skills/**/SKILL.md` も読む(公式: Skills。実測: 実行ファイル内の表)。入れ子も探すので、Claude Code が skill と見なさない `~/.claude/skills/synced/<id>/<名前>/SKILL.md`(claude.ai から同期されたもの。この PC に 13 件)も OpenCode には skill として見える(実測)。P2a で `~/.agents/skills` を OpenCode に割り当てたのは正しく、`~/.claude/skills` も OpenCode の読み取り元に加えた。
  - MCP の形式は 2 つ。V1 はサーバー名を `mcp` の直下に置き、無効は `enabled: false`。V2 は `mcp.servers.<名前>` で、無効は `disabled: true`(公式: MCP servers と移行ガイド。V1 の `enabled` は移行ガイドの例による)。local は `command` が配列(実行ファイル+引数)で、環境変数は `environment`。remote は `url`・`headers`・`oauth`(公式)。1 つのファイルに両方の形式が混ざってよい(公式)。acm は両方読む。
  - skill の無効: V1 は `permission.skill` のパターン(`allow`/`ask`/`deny`)、V2 は `permissions` 配列(`action: "skill"`)。`deny` は一覧から隠して読み込みも拒む(公式: Skills)。V2 は「最後に一致した規則が勝つ」(公式)。V1 も同じで、規則は設定に書かれた順に評価する(審査役が V1 の公式文書で確認。acm では未確認)。書かれた順を保つため、`serde_json` を `preserve_order` 付きで使う(P2b の審査で修正。以前はキーのアルファベット順になっていた)。`permission` 直下の `"*"` も、`skill` との書かれた順のまま積む。
  - agent の無効: V1 は設定の `agent.<名前>.disable`(と frontmatter の `disable`)、V2 は `agents.<名前>.disabled`(公式: Agents と移行ガイド)。frontmatter の `disable` は既報・推測(V1 の公式文書は確認できず)。
  - プラグイン: 設定の `plugin`(npm 名などの配列)と `plugin/*.ts|js`。無効の印は無い(推測: 文書に無い)。
  - 認証情報は `$XDG_DATA_HOME/opencode/auth.json`(既定 `~/.local/share/opencode/auth.json`。実測: 存在を確認。中身は見ていない)。`XDG_DATA_HOME` を設定していれば、その下と既定の位置の両方を deny-list に入れる(`ACM_HOME` のときは偽 HOME の下)。
  - プラグインの指定にある URL は、どこにあっても(`別名@git+https://...` など)ユーザー情報とクエリを伏せて表示する(P2b の審査で修正)。
- Codex(この PC は Codex アプリ。CLI は PATH に無い)
  - `$CODEX_HOME`(既定 `~/.codex`)。`config.toml` に `[mcp_servers.<名前>]`(`command`・`args`・`env`・`env_vars`・`cwd`、HTTP は `url`・`bearer_token_env_var`・`http_headers`・`env_http_headers`、OAuth の `client_secret` など)と `enabled`(公式: MCP と Config reference)。値は出さず、キー名と個数だけにする。`bearer_token_env_var` は `Authorization` ヘッダーのキー名として出す。この PC は `node_repl` が 1 件(実測)。
  - プラグイン: `[plugins."名前@marketplace"] enabled`(公式: Config reference)、`[marketplaces.<名前>] source_type / source`(公式)。実体は `~/.codex/plugins/cache/<marketplace>/<名前>/<版>/`、マニフェストは `.codex-plugin/plugin.json`(`name`・`description`・`skills` など)、skill は `skills/`(実測)。キャッシュにあって `config.toml` に記録の無いもの(この PC では `openai-curated-remote` の 2 件)は状態を「不明」にする(推測: リモートのプラグインはアカウント側の記録の可能性)。
  - プラグインの名前と marketplace に区切り文字(`/` `\` `:` `..`)が入っていれば、パスとして使わず(キャッシュの外を読まないため)、警告を付けて設定の記録だけを出す(P2b の審査で修正)。
  - skill: `$CODEX_HOME/skills`(非推奨だが互換のため読む)、`~/.agents/skills`、同梱の `$CODEX_HOME/skills/.system`(公式ソース: `codex-rs/ext/skills/src/host_roots.rs`。文書は `~/.agents/skills` だけを挙げる)。入れ子を 6 段まで探し、隠しフォルダーは飛ばす(公式ソース: loader)。`.system` は Codex 同梱なので一覧に出さない。無効は `[[skills.config]]` の `name` か `path` と `enabled = false`、最後に一致した規則が勝つ(公式)。
  - custom prompts は `~/.codex/prompts/*.md`(直下だけ。非推奨だが文書あり。公式)。kind は `command`。この PC には無い(実測)。
  - custom agents は `~/.codex/agents/*.toml`(1 ファイル 1 エージェント、`name`・`description`・`developer_instructions`。公式: Subagents)。この PC には無い(実測)。設定の上書き(MCP の `env` など)を含みうるので、acm は TOML の中身を表示しない(`contentFile` なし。名前と説明だけを出す)。
- Strata(この PC にはアプリ 0.2.13 が入っているが、`~/.dsh` も `~/.strata` も無いので「未検出」。実測)
  - 同梱の DeepSeek Harness(`@deepseek-ai/dsh` 0.2.1-alpha.3)は `$DSH_HOME`(既定 `~/.dsh`)と `$DSH_AGENTS_HOME`(既定 `~/.agents`)を使い、skill を `$DSH_HOME/skills` と `$DSH_AGENTS_HOME/skills` から 1 段だけ読む。フラットな `<名前>.md` も skill になる。認証情報は `$DSH_HOME/.credentials.yaml`(実測: インストール済みパッケージ `dsh-skill-filesystem`・`dsh-home-paths`・`dsh-credentials-local` のコード)。
  - アプリのデータは `$STRATA_HOME`(既定 `~/.strata`)。設定は `~/.strata/data/state.json` の 1 ファイルで、Settings → Tools の独自サーバーは `agentTools.custom[]` の `kind: "server"`(`address` は URL かプログラム、`args`、`enabled`)。同じファイルに API キーや検索キーも入るので、acm は `agentTools.custom` と `skillPreferences` だけを取り出す(実測: アプリのコード `host/server/store.mjs`、`agent/tools-settings.mjs`)。
  - アプリはエージェントを `DSH_HOME=~/.strata/data/agent/home` で起動する(`DSH_AGENTS_HOME` は渡さないので `~/.agents/skills` も読む)。アプリの Skills 画面で書いた skill は `~/.strata/data/skills/<名前>/SKILL.md`、オン・オフは `state.json#skillPreferences["my-<名前>"].enabled`。エージェントには `data/agent/skills-live` に書き出した写しを読ませる(写しなので acm は読まない)(実測: `agent/agent-bridge.mjs`、`agent/harness-runtime.mjs`、`agent/preset.mjs`、`index.mjs`)。
  - 検出は `$DSH_HOME` か `$STRATA_HOME` のどちらかのフォルダーがあること。
- 入れ子の skill の探索(OpenCode と Codex)には上限を設けた。`SKILL.md` の無いフォルダーに潜るのは、根ごとに 2,000 個まで。超えたら打ち切り、そのハーネスの `errors` に「〜の下が大きすぎるため、途中までしか読んでいません」と出す。`node_modules` と隠しフォルダーには潜らず、`SKILL.md` のあるフォルダーより下も探さない。上限は実測で決めた: 66,820 個のフォルダーを置いた偽 HOME で、上限なしだと審査では 7.5 秒、5,000 個では約 0.52 秒、2,000 個では約 0.22 秒(release ビルド)。`node_modules` に潜らないのは OpenCode と Codex の探索規則には無い(推測: 実害のない差)。
- 置き場所を変える環境変数: `XDG_CONFIG_HOME`(OpenCode)、`XDG_DATA_HOME`(OpenCode の認証情報。deny-list だけに使う)、`CODEX_HOME`、`DSH_HOME`、`STRATA_HOME` に従う。`ACM_HOME` を設定したときは、どれも偽 HOME の下に固定する。
- 未対応(後の版): OpenCode の `OPENCODE_CONFIG` / `OPENCODE_CONFIG_DIR` と設定の中の agent 定義(ファイルの無いもの)、Codex の `[agents.<名前>]`(設定で宣言するロール)とプロジェクト単位の `.codex/config.toml`、プラグインが持つ MCP(Codex の `.mcp.json`、OpenCode)、DeepSeek Harness 単体(CLI)の MCP 設定と `$DSH_AGENTS_HOME` の変更、フラットな `<名前>.md` の skill、Strata のモデルごとの MCP(実行設定 `strata-<モデル>.json` の `mcpServers`)とアプリ内蔵の skill。

## P3 で確かめた置き場所と API

公式文書・この PC の実物(読み取りのみ)・実際の応答と突き合わせた結果。確度は「公式」「実測」「既報」「推測」で示す。

- 公式 MCP Registry
  - 版とパス: `GET https://registry.modelcontextprotocol.io/v0.1/servers`(公式: 2026-11 時点の `openapi.yaml`。`/v0/` も同じ形で残っている)。パラメータは `cursor`・`limit`(既定 30、最大 100)・`search`(名前の部分一致、3 文字以上)・`updated_since`・`version`(`latest` で最新版だけ)・`include_deleted`(公式)。応答は `{ servers: [{ server, _meta }], metadata: { nextCursor, count } }`。`server` は `name`(`名前空間/名前`)・`title`・`description`・`version`・`websiteUrl`・`repository.url`・`remotes[].{type,url}`・`packages[].{registryType,identifier,version,transport.type}`、`_meta["io.modelcontextprotocol.registry/official"]` に `status`(`active`/`deprecated`/`deleted`)・`updatedAt` など(公式)。
  - 件数: `version=latest` でも 2 万件を超える(実測: 100 件 × 200 ページを 161 秒で取得してもまだ続いた)。1 ページは約 80KB で、接続を毎回張り直すと約 0.8 秒(実測)。acm は接続を使い回すので 5 ページで約 1.8 秒(実測)。ETag と Last-Modified は返らない(実測)。
  - acm の扱い: 名前順の先頭 5 ページ(500 件)だけを取り、まとめて 1 つのキャッシュにして 24 時間使う(条件付き取得はできないため)。版に依存するのは `crates/core/src/market/registry.rs` だけで、知らない形の応答はこの掲載元だけを「取得できませんでした(API の版が変わった可能性があります)」にする。`deleted` は出さず、`deprecated` は「非推奨」と出す。サーバー側の検索(`search`)は、通信を「探索を開いたとき・「更新」を押したとき・SKILL.md の取得ボタンを押したとき」の 3 つに限る決まりのため使っていない(後の版の候補)。
- Claude Code のプラグイン marketplace
  - 登録は `~/.claude/plugins/known_marketplaces.json`(キーが marketplace の名前、`source.{source,repo}`・`installLocation`・`lastUpdated`)。写しは `<installLocation>/.claude-plugin/marketplace.json`(実測。`claude-plugins-official` の 317 件)。
  - `marketplace.json` の `plugins[]` は `name`・`description`・`source`(`./plugins/x` の文字列、または `{source: github|url|git-subdir, repo|url, path, ref, sha}`)・`homepage`・`author`・`category`・`version` など(実測)。
  - `~/.claude/plugins/plugin-catalog-cache.json` は `{version, fetchedAt, catalog: {plugins: {"名前@marketplace": {version, unique_installs, last_updated, marketplace_entry, ...}}}}`(実測。公式文書は見当たらない)。版と導入数をここから足す。
  - 写しが無い marketplace だけ、GitHub の `raw.githubusercontent.com/<repo>/HEAD/.claude-plugin/marketplace.json` を取る(推測: Claude Code が使う場所と同じ。この PC では写しがあるので通信しない)。
  - 導入済みは `installed_plugins.json` のキー(`名前@marketplace`)と一致したとき(実測)。
- Copilot のプラグイン marketplace
  - P3 では外部コマンド(`copilot plugin marketplace browse`)を起動しない。代わりに Copilot のキャッシュを読む。キャッシュは `%LOCALAPPDATA%/copilot`(`COPILOT_CACHE_HOME` で変わる。公式: CLI の設定フォルダーの文書)。marketplace の写しは `marketplaces/<キー>/.github/plugin/marketplace.json` と `marketplaces/_pinned/<キー>/...`(実測。キーは `github-awesome-copilot`・`https---github-com-<owner>-<repo>`・`url+<名前>-<ハッシュ>` などで、同じ marketplace の古い写しも残る)。同じ `name` の写しは更新日時が新しいものを使う(この PC では `_pinned` の方が新しかった。実測)。
  - 登録済みの一覧は `~/.copilot/config.json` にあり(公式: 内部の状態を置くファイル)、acm は読まない。だから「写しがあるもの全部」と、既定の `awesome-copilot`(公式: 既定で入っている)と `~/.copilot/settings.json#extraKnownMarketplaces`(実物で確認。公式文書は `.claude/settings.json` 側の同名のキーだけを挙げる)を出す。登録を外した marketplace の写しが残っていれば、それも出てしまう(推測)。
  - 写しが無い登録済みの marketplace は `raw.githubusercontent.com/<repo>/HEAD/.github/plugin/marketplace.json`(無ければ `.claude-plugin/marketplace.json`)を取る。`github/awesome-copilot` の場所は実測(`.github/plugin/marketplace.json` は 200、ほかは 404)。`directory` の marketplace は、そのフォルダーを読む。
  - 導入済みは `~/.copilot/installed-plugins/<marketplace>/<名前>/` があるとき(公式: 置き場所の文書)。
- Codex の marketplace
  - `~/.codex/config.toml` の `[marketplaces.<名前>]` は `source_type` と `source`(実測。この PC は `local` が 2 つ)。`local` のフォルダーに `.agents/plugins/marketplace.json`(`name`・`plugins[].{name, source.{source: local, path}, category, policy}`)があり、各プラグインの `.codex-plugin/plugin.json` に `description`・`version`・`interface.{displayName, shortDescription}`(実測)。`local` 以外は読まずに注意を出す(この PC には無い)。通信はしない。
  - 導入済みは `config.toml` の `[plugins."名前@marketplace"]` か `~/.codex/plugins/cache/<marketplace>/<名前>/` があるとき(実測)。
- skill のリポジトリ
  - 一覧はリポジトリごとに API 1 回: `GET https://api.github.com/repos/<owner>/<repo>/git/trees/HEAD?recursive=1`(公式: Git trees API)。`truncated` が真なら注意を出す。ETag を返し、`If-None-Match` で 304 になる(実測)。未認証の上限は 1 時間に 60 回で、304 でも残りの回数が減った(実測。公式文書は条件付き要求の 304 は数えないとするが、未認証では減った)。
  - `skills/` の下に `SKILL.md` があるリポジトリでは、その下だけを出す(`anthropics/skills` の `template/SKILL.md` を除くため。推測による決め方)。
  - `SKILL.md` は `https://raw.githubusercontent.com/<owner>/<repo>/HEAD/<path>` から、詳細の「SKILL.md を取得して表示」を押したときに取る(実測: `HEAD` で既定のブランチを指せる。ETag と 304 も使える)。一度取ったものは一覧にも説明を出す。
  - 導入済みは `~/.agents/.skill-lock.json` の `source`(`owner/repo`)と `skillPath` が一致したとき(実測)。名前だけ一致は「同じ名前あり」。
- MCP の照合: 手元の MCP の接続先 URL(走査の結果。クエリは伏せたまま)と、Registry の `remotes[].url` を、スキーム・ホスト・パスで比べる。npm などのパッケージ名での照合は、`args` の値を使うことになるので P3 ではしない。
- 通信の時機: 探索を開いたとき・「更新」を押したとき・詳細の「SKILL.md を取得して表示」を押したときの 3 つだけ(README と同じ)。起動しただけでは通信しない(実測: 起動直後に `~/.acm/cache` が作られない)。
- 通信の守り(`crates/core/src/market/net.rs`): `https` で 3 つのホストだけ、既定のポートだけ、ユーザー情報入りの URL は拒否。転送は 5 回までで(6 回目で止める)、行き先も同じ条件。プロキシは使わない(`no_proxy`。環境変数のプロキシを経由すると、許可リストの外のホストへつなぐことになるため)。応答は 5MB まで(`Content-Length` と読みながらの両方)、接続 10 秒・全体 20 秒。User-Agent は `agent-customize-manager/<版>`。cookie・Referer・認証ヘッダーは送らない。TLS は P1 で決めた native-tls(`reqwest` 0.13、既定の機能は切る)。
- 手元の写し(marketplace.json・plugin.json・設定)は P2 と同じ SafeFs で読む(認証ファイルの拒否リストとハードリンクの照合を通す)。marketplace の場所がネットワーク上(`\\server\share`・`\\?\UNC\`・`\\.\`)なら開かずに注意を出す(P2b の MCP の実在確認と同じ考え)。Codex が書く `\\?\C:\...` は手元のドライブとして読む。
- 掲載元の状態: 一部の marketplace / リポジトリだけ読めなかったときは `partial`(画面は「取得済み(一部失敗)」と錆色の印)、全部だめなら `error`、通信に失敗して前回の分を出すなら `stale`。
- キャッシュ: `~/.acm/cache/<掲載元>/<URL のハッシュ>.json`(`ACM_HOME` に従う)。本文・ETag・Last-Modified・確認した日時を持ち、一時ファイル(名前はプロセス番号と連番で一意)に書いてから rename で置き換える。24 時間以内は通信しない。過ぎたら条件付きで確かめ、304 なら日時だけ更新する。失敗したら前回の分を「前回の取得分」として出す。
- 測った数字(この PC、release ビルド、2026-11-15、実測): キャッシュなしで探索を開くと全掲載元で約 1.8 秒・1,081 件(MCP Registry 500 件 1,760 ms、Claude Code 317 件 12 ms、Copilot 223 件 4 ms、Codex 13 件 1 ms、skill 28 件 543 ms。掲載元は並行に読む)。「更新」は約 1.9 秒(Registry は ETag が無いので毎回 5 ページを取り直す。skill は 304 で 41 ms)。24 時間以内に開き直すと約 30 ms。探索を使った後の常駐メモリは約 19MB(ワーキングセット)。exe は 1.83MB(P2b から約 0.6MB 増。`reqwest` と native-tls)。

## P3 の審査から持ち越す項目

- MCP Registry の全件を見る手段(サーバー側の検索を「検索ボタンを押したときだけ」通信する形で入れるか)。
- 掲載元(skill のリポジトリ)を設定で足す形。
- Copilot の登録済み marketplace を、`config.json` を読まずに判定する方法(公式 CLI に任せるなら、P4 の外部コマンドの守りの後)。
- 一時ファイル名の一意化(プロセス番号と連番)には、壊すと落ちるテストが無い。同時に書いて壊れても、次回に取り直すだけ。
- Copilot の `directory` の marketplace に、ネットワーク上の場所の判定が効くことを守るテストが無い(実装は効いている。審査で確認)。
- ネットワーク上の場所の判定は、パスの先頭の形(UNC・`\\.\`)だけを見る。ドライブ文字に割り当てたネットワークドライブ(`Z:\` など)は判定にかからない。P2b の MCP の実在確認のように、ドライブの種類で判定するかを決める。
- `\\.\` のデバイスパスにも「ネットワーク上の場所にあるため読みません」と出る。文言が実態と少しずれる。
- 狭い幅(390px)で「一部失敗」のとき、取得の列が細く折り返す。`partial` と `error` は色と下線が同じで、区別は文言だけ。

## 検証

- `cargo test`:
  - アダプタ(偽 HOME の fixture。実フォルダ・junction・symlink の 3 種を含む)
  - 書き込みの往復(バックアップ → 適用 → 復元でバイト一致。リンクは種類とリンク先が一致)
  - リンク先の実体が変わらないこと
  - 伏せ字(`env`・`headers`・`args`・URL クエリ)
  - 守り(Host・Origin・トークンの拒否)
- Playwright e2e(偽 HOME): 一覧の表示、無効化の差分確認 → 適用 → 復元。
- UI の目視: built-in browser で起動し、各画面を操作して確かめる。mobile 幅、ダーク/ライト、キーボード操作も見る。
- 実 HOME カナリア: 読み取り系の API を全部叩き、`~/.claude.json` などのハッシュが変わらないことを確認する。
- 性能: release ビルドで常駐メモリ・exe サイズ・走査時間を実測し、README に記録する。
