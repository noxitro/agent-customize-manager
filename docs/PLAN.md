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
| OpenCode | `~/.agents/skills` | `~/.config/opencode/agent(s)/`, `command(s)/` | `opencode.jsonc#mcp`(キーが無い場合あり) | `plugin/` |
| Codex | `~/.codex/skills`, `~/.agents/skills` | `~/.codex/agents/*.toml` | `~/.codex/config.toml [mcp_servers.*]` | `config.toml` の `[plugins."名前@marketplace"]` と `[marketplaces.*]` |
| Strata (dsh) | `$DSH_HOME/skills`, `~/.agents/skills` | — | Strata の Settings → Tools の独自サーバー(`~/.strata` の設定ファイル。いまは未作成なので「未検出」と表示する) | — |

パス表は 1 ファイル(`crates/core/src/paths.rs`)に集約する。各アダプタの最初のタスクで公式文書か実物と突き合わせる
(特に Codex の agents、OpenCode の skill 探索場所、Strata の設定ファイル)。ファイルやキーが無いのは正常として扱う。

**絶対に中身を読まないもの**: `~/.claude/.credentials.json`、`~/.codex/auth.json`、`$DSH_HOME/.credentials.yaml`、`.env`、`~/.copilot/config.json`。hard link や別名(UNC など)で抜けられないよう、属性だけのハンドルでファイル番号を取って照合する(中身は読まない)。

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
- Copilot プラグインの marketplace(`copilot plugin marketplace browse <名前>`。既定は `github/awesome-copilot`)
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

- MCP の `command` で、空白入りのドライブパスを連結したが実在しなかったとき、いまは先頭のトークン(例: `Program`)を出している。誤解を招くので、コマンド名なし(`None`)にする。
- 実在の確認は走査ごと・MCP 1 件ごとに行う。切断中のネットワークドライブを指す設定では待たされるおそれがある(推測、未実測)。ネットワークドライブは確かめないようにするか、結果をキャッシュする。
- 資産の有効・無効はハーネスごとに違いうる(例: Copilot だけ `disabledSkills` で無効)。いまは 1 つでも有効なら有効とし、`warnings` に書いている。P4 で、ハーネスごとの状態を API の型(`Reader` に `enabled` を足すなど)と画面に持たせる。
- `.env` への hard link は検出できない(名前でしか判定できないため。原理的な限界)。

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
