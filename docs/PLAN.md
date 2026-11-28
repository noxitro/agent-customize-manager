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

- **無効化**(P4a で方針を変えた。下の「P4a での方針の変更」が優先):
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

## P4a での方針の変更

計画の「有効/無効と更新」は、skill と agent を `~/.acm/disabled/` へ退避するとしていた。P2 の調査で、多くのハーネスに公式(または実物)の無効の印があると分かったので、P4a で次のように変えた(親の決定)。

- **ハーネス自身の無効の印を最優先で使い、ハーネスごとに切り替える。** 共有の置き場所(`~/.agents/skills`・`~/.claude/skills`)の skill も、読んでいるハーネスごとに無効にできる。上の「複数のハーネスが同じ置き場所を読む skill は、ハーネスごとには無効にできない」は当てはまらなくなった。
- **退避は、印が無いものだけ**(Claude Code の user の MCP、Copilot の MCP、Copilot・Codex の agent、OpenCode・Codex の command)。
- **Strata は P4a では書き込まない**(読み取りのまま)。アプリが動いている間に `state.json` を書き戻すため、外から書くと上書きされうる。画面では「Strata ではまだ切り替えられません」と出す。
- **Claude Code と Copilot のプラグインは P4b**(公式 CLI に任せる予定)。Codex のプラグインだけは `config.toml` のフラグなので P4a に含めた。
- VS Code の `mcp.json`(Copilot が読む)は P4a では切り替えない(VS Code は状態を自分のデータベースに持つため。推測)。プロジェクト単位の skill・agent・command も読み取りのまま。

## P4a で確かめた無効の印

確度は「公式」(公式文書)、「実測」(この PC にインストール済みのプログラムのコードや実物の設定)、「推測」で示す。acm はこの印を書き、読み取り(P2)も同じ印で状態を出す。

| ハーネス | 種類 | 無効の印(acm が書くもの) | 確度 |
|---|---|---|---|
| Claude Code | skill・command | `~/.claude/settings.json#skillOverrides.<名前>` を `"off"`(値は `on`・`name-only`・`user-invocable-only`・`off`)| 実測(Claude Code 2.1.310 の実行ファイル内の設定の定義と文言)。P2a で公式文書も確認 |
| Claude Code | agent | `~/.claude/settings.json#permissions.deny` に `Agent(<名前>)`(古い `Task(<名前>)` も読む)。名前は frontmatter の `name` | 公式(Subagents の文書: 「deny に `Agent(name)` を足すと使わせない」)。一覧の表示から消えるかは文書に無い |
| Claude Code | MCP(local) | `~/.claude.json#projects[<パス>].disabledMcpServers` | 公式(MCP の文書)・実測 |
| Claude Code | MCP(`.mcp.json`) | `~/.claude.json#projects[<パス>].disabledMcpServers`(`/mcp` の切り替えと同じ場所。local のサーバーと同じく名前で判定される)。設定ファイルの `disabledMcpjsonServers`(ユーザーの `~/.claude/settings.json`、プロジェクトの `.claude/settings.local.json` と `.claude/settings.json`)で拒否されているサーバーは、acm では切り替えない(読み取りだけ。理由を出す)。`~/.claude.json#projects[<パス>].disabledMcpjsonServers` / `enabledMcpjsonServers` / `enableAllProjectMcpServers` は旧形式で、Claude Code が起動時に `<プロジェクト>/.claude/settings.local.json` へ移して消す。承認の記録が無ければ、有効に戻すと「承認待ち」になる(acm は承認しない) | 実測(Claude Code 2.1.310 の実行ファイル: 拒否の判定 `rejected` は設定ファイル側を見る、旧形式を移す処理 `migrateEnableAllProjectMcpServersToSettings`、`/mcp` の切り替えは `projects[<パス>].disabledMcpServers` に名前を足す。審査役も同じ結果)。P4a の初版は旧形式の場所に書いていた(審査で修正) |
| Claude Code | MCP(user) | **印は無い**。`/mcp` の切り替えはプロジェクトごと(`projects[<パス>].disabledMcpServers`)で、全体を止めるフラグは無い。→ 項目を台帳へ退避 | 公式(MCP の文書)・実測(実行ファイル内の切り替えの処理が現在のプロジェクトの設定を見る) |
| Copilot | skill | `~/.copilot/settings.json#disabledSkills` | 実測のみ(CLI 1.0.18 のコードに `disabledSkills` の設定と `isSkillDisabled`。公式文書には未記載) |
| Copilot | MCP | **ファイルの印は確認できず**。`/mcp disable` と `--disable-mcp-server` はある(公式)が、保存先は `config.json`(読まない)かセッション内と見られる(推測)→ 台帳へ退避 | 公式(コマンド)・推測(保存先) |
| Copilot | agent | 印は無い → ファイルを退避 | 推測(文書に無い) |
| OpenCode | MCP | V1 `mcp.<名前>.enabled: false`、V2 `mcp.servers.<名前>.disabled: true` | 公式(P2b) |
| OpenCode | agent | V1 `agent.<名前>.disable: true`、V2 `agents.<名前>.disabled: true`。frontmatter の `disable: true` は acm では切り替えない(ファイルの本文を書き換えることになるため) | 公式(P2b) |
| OpenCode | skill | V1 `permission.skill.<名前>: "deny"`(最後に一致した規則が勝つので、末尾に置く)。ファイルに V2 の `permissions` 配列があれば `{action: "skill", resource: <名前>, effect: "deny"}` を足す | 公式(P2b) |
| OpenCode | command | 印は無い → ファイルを退避 | 推測(文書に無い) |
| Codex | MCP | `[mcp_servers.<名前>] enabled = false` | 公式(Config reference: 「設定を消さずに無効にする」) |
| Codex | skill | `[[skills.config]]` に `name` と `enabled = false`。最後に一致した規則が勝つ | 公式(Config reference) |
| Codex | plugin | `[plugins."名前@marketplace"] enabled` | 公式(Config reference)。`plugins._default.enabled` もある(公式。acm は未対応) |
| Codex | agent(`agents/*.toml`)・command(`prompts/*.md`)| 1 件ずつの印は無い(`agents.enabled` は全体のスイッチ)→ ファイルを退避 | 公式(Config reference に 1 件ずつの印が無い) |
| Strata | すべて | P4a では書かない | — |

切り替えの書き方(`crates/core/src/write/toggle.rs`):

- 有効に戻すときは、acm が入れる形の印を取り除く(印のために作った入れ物が空になれば、それも取り除く)。だから多くの場合「無効 → 有効」で元のバイト列に戻る(下の例外を除く)。ほかの規則がまだ無効にしているとき(OpenCode のワイルドカード、Codex のパス指定の規則)は、名前で有効にする規則を足す。結果を P2 と同じ評価の仕方で確かめ、求めた状態にならない計画は作らない。
- 例外(有効に戻しても元のバイト列に戻らないもの。すべて):
  1. OpenCode V1 の MCP で `enabled` が無かったもの: 有効に戻すと `enabled: true` が残る(OpenCode 自身が書くキーなので、`false` を `true` に置き換える方式にした)。
  2. Claude Code の `skillOverrides` に `name-only` などがあった skill: 無効にすると `off` に置き換わり、有効に戻すと既定(on)になる(確認の画面に注意を出す)。
  3. OpenCode V1 の `permission.skill` に、その skill の `ask` や `allow` があったもの: 無効にすると `deny` に置き換わって末尾へ移り、有効に戻すとその規則は無くなる(確認の画面に注意を出す)。
  4. Codex の `[[skills.config]]` で `name` と `enabled = false` だけの、コメントの無い規則: 利用者が書いたものでも「その skill の無効の印」として取り除く(コメントのある規則は残し、`enabled` だけを `true` にする)。
  5. Codex の MCP で、コメントの無い `enabled = true` があったもの: 無効 → 有効で行ごと無くなる(コメントのある行は、値だけを書き換えて残す)。
  6. 中身が空白だけの入れ物(`{ }` や `{` 改行 `}`): acm が中に足して消すと `{}` になる。
  7. ほかの規則がまだ無効にしているために acm が足した「有効にする規則」: Codex の `enabled = true` の規則は、もう一度無効にしても残る(その後ろに無効の規則を足す)。OpenCode の allow は、無効にするときに deny に置き換わる。どちらも、元の規則(ワイルドカードやパス指定)はそのまま。
  8. 退避したファイルの更新日時は、写した時点になる(中身は同じ)。
- JSON / JSONC は自前の書式保持の編集器(`write/jsonc_edit.rs`)で、変える項目だけを差し替える。インデント・改行コード(`\r\n` も)・BOM・キーの順序はそのまま。項目を消すときに切り取るのは、その項目と区切りのカンマ、その前の改行とインデント(1 行の中ならその前後の空白)だけで、コメントは切らない(隣の項目の行末のコメント、上の行のコメント、消した項目の行末にあったコメントも残る。最後の項目の後ろのコメントは、その項目の行に付いたまま)。消す項目の行にほかの項目や閉じ括弧が続き、上の行が `//` コメントで終わるときは、改行を残して項目だけを切る(残りがコメントに吸い込まれないように)。行頭にカンマを置く書き方でも、戻すときにカンマを元の位置へ戻す。足すときは、最後の項目の行末のコメントの後ろに新しい行を置き、空の入れ物の中のコメントも残す。足して消すと元のバイト列に戻ることを、先頭・中間・末尾、行コメント・ブロックコメント、空の入れ物、末尾のカンマの形でテストしている(`remove_restore_keeps_comments_everywhere`)。P4a の初版は、消すときに隣のコメントまで切っていた(審査で修正)。
- 書き込みは、scan と同じ読み方をそろえる。OpenCode の設定と VS Code の `mcp.json` は JSONC、それ以外(`~/.claude.json`・Claude Code と Copilot の設定・`mcp-config.json`)は BOM もコメントも無い厳密な JSON として読み、読めないファイルには計画を作らない(「読めないので切り替えません」)。
- JSON は、同じ編集を値にも当て(`write/value_ops.rs`。削除は `shift_remove`)、書き換えた文字列を読み直した値と、キーの順序まで一致することを確かめる。元が厳密な JSON なら、書いた後も厳密な JSON であることを確かめる。TOML は `toml_edit` で、値の前後の空白とコメントを保つ。`toml_edit` は `\n` で書き出すので、元のファイルが CRLF なら書き出した後に CRLF へ戻し、BOM もそのまま付け直す。CRLF と LF が混ざったファイルは書式を保てないので、計画を作らない。値を書き換えるとき(`true` ↔ `false`)は、行末のコメントを残す。
- `jsonc-parser` は使わなかった。挿入と削除が対称で(足して消すと元のバイト列に戻る)、消したものを同じ場所へ戻せることを、自分で保証したかったため。

退避(印が無いもの):

- MCP の項目は、前後の区切りを含めた元の文字列ごと切り取り、`~/.acm/disabled/ledger.json` に「どのファイルのどのキーか・切り取った文字列・前後のキー」を記録する。戻すときは同じ場所へ同じ文字列を入れる(前後のキーが消えていれば末尾に足す)。台帳には値(env など)も入るので、画面や API には出さない。
- ファイルは `~/.acm/disabled/<記録の id>/<ファイル名>` へ写して元を消す。リンクなら、リンクだけを外して種類とリンク先を記録する(リンク先には触れない)。ファイルのシンボリックリンクを作り直せるかは、Windows の権限や開発者モードによる(管理者の権限か開発者モードが要る)。作れない PC ではリンクを外さない(計画を作るときに `~/.acm` の中で試す)。
- 退避したものは一覧で「無効(acm が退避)」と出し、元の id のまま選べる。元の場所に同じものが置き直されたときは、重なるので有効にできない(警告を出す)。

書き込みの守り(`crates/core/src/write/engine.rs`。「守り」の節の実装):

- 計画: 変えるパスごとに、いまの状態(無い・ファイルのバイト列・リンクとリンク先)と書いた後の状態を持つ。digest は計画の id と、各パスの前後の状態のハッシュから作る。確認の画面は、書く予定のバイト列を前後とも読み直して作った差分を出す(画面と計画がずれない)。値は伏せ字の規則で隠す(切り替えの値・skill の名前・`enabled` などだけを出し、ほかの文字列と数値は `••••`。コマンドはプログラム名だけ、URL はクエリを伏せる)。
- 適用: 1 つずつ(プロセス内のロック)。直前に全部のパスを読み直し、計画と違えば「計画の後に変わりました」で止める(何も書かない)。`~/.acm/backups/<日時>-<id>/` へ元の状態と `manifest.json`(何をどこから写したか)を置き、写しを読み直して一致を確かめる。一時ファイルを同じフォルダーに書き、置き換えの直前にもう一度読み直してから rename する。書いた後に全部を読み直して計画と比べ、違えば全部を元に戻して失敗にする。途中のエラーでも、書いたものは元に戻す。
- 書かないもの: 認証ファイル(SafeFs と同じ拒否リスト。ハードリンクも、元の状態を SafeFs で読むので拒む)と `.env`。リンクの先(書くファイルの途中のフォルダーがリンクなら書かずに止める。対象のファイル自体がリンクのときも止める。親の勧めのとおり)。
- 戻す: バックアップの時点へ戻すのも計画を作ってから。acm が書いた後にほかのプログラムが変えたファイルには「戻すと、その後の変更も消えます」と出す。戻す操作自体も新しいバックアップを残す。
- サーバー: `POST /api/plans`・`POST /api/plans/{id}/apply`(digest 付き)・`GET /api/backups`・`POST /api/backups/{id}/restore-plan`。Host・Origin・cookie の守りの内側。計画は 15 分で期限切れ、1 回しか使えない(適用の要求で取り出した時点で消す。digest が違っても作り直しになる)。メモリに持つ計画は 32 件までで、古いものから捨てる。適用中は終了ボタンと 30 分の自動停止が待つ。ロック・書き込み・後始末(走査の結果を古いとし、操作のあった時刻を進める)は 1 つの取り消されない処理で、画面が書き込みの途中で接続を切っても、ロックは書き終わるまで外れない(以前は切れた時点で外れ、終了や次の適用が書き込みの終わりを待たなかった。2026-11 の審査で修正。`write_api.rs` の `a_write_from_a_client_that_hangs_up_keeps_the_lock_to_its_end`)。
- 途中で失敗したとき: 書いたパスと、acm が実際に手を付けた後に失敗したパス(リンクを外した後にリンクを作れなかった、など)を元に戻す。手を付けたかどうかは書き込みの段階で記録し、手を付ける前に失敗したパス(読めなかった、ほかのプログラムが変えていた)には触らない。さらに、元に戻す前にもう一度読み、中身が「計画時点の内容」でも「acm が書いた内容」(リンクを外した後なら「何も無い」)でもなければ、ほかのプログラムのものとして触らない。触らずに残したパスがあれば、`manifest.json` を `failed` にし、エラー文にバックアップの場所を出す(「元に戻しました」とは言わない)。P4a の 2 回目の版は、読めずに失敗したパスを、書いていないのに計画時点の内容で上書きしていた(審査で修正。審査役の手順そのものを `a_path_that_could_not_be_read_is_not_overwritten` にした)。書いた後の確認で、ほかのプログラムの内容に変わっていたファイルも同じ扱いで、上書きしない(`a_foreign_change_found_after_writing_is_left_alone`)。
- 戻す計画も同じ検査を通す: バックアップの id は `<日時>-<id>` の形だけ(`..` などで別のフォルダーを指せない)、写しのファイル名は `<番号>.bin` だけ、パスは書き込みと同じ拒否リストとリンクの検査を通す。

P4a に残したこと:

- `~/.claude.json` は Claude Code が頻繁に書き換える。読み直しは置き換えの直前にもするが、その一瞬の間に Claude Code が書いた変更は上書きされうる(OS のファイルの鍵は使っていない)。
- 置き換えると、ファイルの作成日時とアクセス権は新しいファイルのものになる(親フォルダーから継承)。`~/.acm/backups` と台帳にも明示的なアクセス権は付けていない(P1 からの持ち越しと同じ)。
- 退避したファイルの更新日時は、写した時点になる。
- OpenCode で `opencode.json` と `opencode.jsonc` の 2 つに規則が分かれているとき、OpenCode がどう合わせるか(後のファイルのキーで上書きか、規則を足し合わせるか)は確かめていない。acm は「書かれた順に積み、最後に一致した規則が勝つ」として評価し、規則は後のファイル(`opencode.jsonc`)に書く。
- サーバーが返す理由の文(切り替えられない理由、注意、エラー)は日本語だけ。画面の題やボタンは英語にも切り替わる。

## P4b: プラグインの有効・無効(公式の CLI)

確度は「公式」(公式文書・CLI の `--help`)、「実測」(この PC のインストール済みの CLI を偽 HOME に向けて動かした結果)、「推測」で示す。確かめたのは Claude Code 2.1.310 と Copilot CLI 1.0.112(2026-11)。

- **Claude Code**: `claude plugin disable|enable <plugin> --scope user --json`(公式: `--help`。`-s, --scope <scope>` は user / project / local で、既定は自動判定。`--json` は結果を 1 行の JSON で返し、終了コードは同じ)。acm は `名前@marketplace` を渡し、範囲は `user` に固定する。
  - 実測: 偽 HOME の `settings.json#enabledPlugins` の `名前@marketplace` だけが `true`/`false` に変わる。あわせて、Claude Code 自身の `.claude.json` とその控え(`backups/`)も書き換わる。すでにその状態なら、終了コード 1 と `"failureCode":"already_in_goal_state"`。
  - 向き先: `CLAUDE_CONFIG_DIR` で設定の置き場所を変えられる(実測。設定は `$CLAUDE_CONFIG_DIR/settings.json`、全体の設定は `$CLAUDE_CONFIG_DIR/.claude.json`)。
- **Copilot**: `copilot plugin disable|enable <name>`(公式: `--help`。`name`・`name@marketplace`・直接導入の source id を受け付け、「設定に保存する」とある)。acm は `名前@marketplace` を渡す。
  - 実測: marketplace のプラグインは `settings.json#enabledPlugins` の `名前@marketplace` が変わる(`copilot help config` にも、`enabledPlugins` は `name@marketplace` をキーにすると公式の記載がある)。
  - 実測: marketplace を通さずに入れた(直接導入の)プラグインは、状態が `config.json`(acm は読まない。認証情報も入る)に書かれ、`settings.json` は変わらない。そのため acm は直接導入のプラグインを切り替えない(「切り替えた結果を確かめられません」と出す)。
  - 実測: 入っていないプラグインを指定しても、警告を出して終了コード 0 で終わる。だから終了コードではなく、実行後の設定で確かめる。
  - 向き先: `COPILOT_HOME`(公式: `copilot help environment`)。実測でも偽 HOME に向いた。
  - **外部への通信**(実測、独立審査): 偽 HOME に向けても、`copilot plugin` の 4 つのコマンド(`marketplace add`・`install`・`disable`・`enable`)はすべて外部(443 番)へ接続し、`gh.exe` も起動した。プラグインの切り替えはオフラインでは閉じない。
- **起動の仕方**(`crates/core/src/cli.rs` の `run`):
  - 許可リストのコマンド名(`claude`・`copilot` など)だけを、P1 の解決で `PATH` から探す。npm のシムは `node.exe` と CLI の js(または CLI の exe)に直す。
  - シェルを介さず、引数は 1 つずつ渡す(`&`・`%VAR%`・引用符・`^`・`|` も文字のまま届くことをテストで確かめている)。
  - プラグイン名は `名前@marketplace` の形で、英数字と `._-` だけ、英数字で始まるもの(`-` で始まる名前・空白・区切り文字・`..` は拒否)。
  - 窓を出さず(`CREATE_NO_WINDOW`)、停止した状態で起動してジョブオブジェクトに入れ、それから動かす(`CREATE_SUSPENDED` → 登録 → 再開。std は最初のスレッドのハンドルを渡さないため、プロセス ID からスレッドを探して再開する)。ジョブに入れられなければ実行しない。時間切れ(既定 90 秒)と終了時には、子孫ごと終わらせる。標準出力と標準エラーは、それぞれ 64KiB まで取り込む(残りは読んで捨てる)。
  - acm が偽 HOME(`ACM_HOME`)で動くときは、CLI の環境を空にしてから、起動に要るもの(`SystemRoot`・`ComSpec`・`PATHEXT`・`TEMP`・`TMP`・`ProgramFiles` など。`cli::KEPT_VARS`)と、検索に使った `PATH` だけを渡す。そのうえで `USERPROFILE`・`HOME`・`APPDATA`・`LOCALAPPDATA`・`CLAUDE_CONFIG_DIR`・`COPILOT_HOME`・`COPILOT_CACHE_HOME`・`XDG_CONFIG_HOME`・`XDG_DATA_HOME`・`CODEX_HOME` を偽 HOME の下で渡し、実際の設定に触れさせない(実測: 実 HOME の `settings.json` のハッシュは前後で同じ)。
    - 環境を空にする理由(実測、独立審査): 親の環境をそのまま受け継ぐと、動いているセッションのアカウントの変数が子の CLI に渡り、偽 HOME の `.claude.json` にアカウント情報(`oauthAccount`)が書かれた。
  - 本物の HOME で動くときは、環境を変えない(CLI が自分のサインインを見つけられるように。CLI の自動更新だけ止める: `COPILOT_AUTO_UPDATE=false`・`DISABLE_AUTOUPDATER=1`)。
  - 本物の HOME で `CLAUDE_CONFIG_DIR` や `COPILOT_HOME` が設定されているときは、CLI が書く場所と acm が読む場所(`~/.claude`・`~/.copilot`)が食い違うので、そのハーネスのプラグインは切り替えられない扱いにして理由を出す(acm の scan をこれらの変数に合わせるのは見送った。`.claude.json` の場所も変わるなど、読む側の変更が大きいため)。
  - 計画には、実際に起動するファイルの解決後のパス(`~` 表記。npm のシムなら CLI の js と `node.exe`)を添える。digest はコマンド名・解決後のパス・引数を含み、適用の前に解決し直して違えば「計画の後に変わりました」で止める(何も起動しない)。
- **計画と適用**:
  - 計画は、実行するコマンドと、予想される設定の変化(`enabledPlugins` のキー)を出す。対象の設定ファイルをバックアップしてから CLI を実行する。
  - 実行後に設定を読み直し、狙ったキーが狙った値になったか、そのキー以外が変わっていないかを確かめる。最後に scan と同じ評価(一覧での状態)でも確かめる。
  - CLI が見つからないときは「CLI が見つかりません」として、切り替えられない扱いにする(scan のたびに確かめる)。
  - CLI の実行を含む計画は、ファイルを自分では書かない。そのため、CLI が書くと予想した設定ファイル以外の変更が混ざった計画は、計画の作成と適用の両方で拒否する。
  - CLI の出力の要約では、ホームを `~` にし、ホーム以外のパスでも `Users` の次のフォルダー名(ユーザー名)を `<user>` に伏せる。
- **巻き戻さない**(決めたこと): CLI が狙った状態にしなかったとき、またはほかのキーも変えたときは、失敗として CLI の出力の要約(ホームは `~`)とバックアップの場所を出し、acm は元に戻さない。理由: CLI は acm の読まない状態(Copilot の `config.json`、Claude Code の `.claude.json` など)も変えうる。設定ファイルだけを上書きすると、CLI の記録と食い違うおそれがある。戻すのは利用者が「バックアップ」から選ぶ(差分を見てから)。
- **動いているセッションとの競合**:
  - Copilot の CLI は書くときに `settings.json.lock` と `installed-plugins.lock` を作る(実測)。動いている Copilot がロックを持っていると待たされうる(推測)。時間切れで止まり、失敗として出る。
  - Claude Code の CLI は `settings.json` と `.claude.json` を書く(実測)。動いている Claude Code も `.claude.json` を頻繁に書くが、acm が確かめるのは `settings.json` だけなので、`.claude.json` の変化は失敗扱いにしない。動いているセッションが設定の変更をいつ読むか(すぐか、次の起動か)は確かめていない。
- **戻す計画の影響**: バックアップから戻す計画は、いまの状態と「戻した後の設定ファイル(と台帳)で scan したときの状態」を資産とハーネスごとに比べ、変わるものを一覧にする(`scan_overlaid`)。台帳から消える(元の場所へ戻る)ものは「有効」になる。戻した後に元の場所から消えるファイルは、戻した後の scan では読まない(退避を戻し、それをさらに戻す計画が「有効 → 無効」と出るように)。
  - CLI で切り替えたときのバックアップを戻す計画には、「CLI を使わず設定ファイルを直接書き戻すため、CLI の記録と食い違うことがある」という注意を出す(バックアップの記録 `manifest.json` の `commands` で見分ける)。
- **テスト**: テスト用のスタブ(`crates/core/tests/cli_stub/`)を使ったテスト(時間切れ・出力の上限・状態にならない・ほかのキーが変わる・引数の拒否・環境の受け渡し・残ったプロセスの終了・起動前の読み直し・混ざった計画)と、e2e(既定は代役の CLI。acm.exe の `PATH` を代役と node のフォルダーだけにする)。
  - 本物の CLI を偽 HOME に向けるテスト(`crates/core/tests/cli_real.rs` と e2e のプラグインの 1 件)は、`ACM_TEST_REAL_CLI=1` を付けて選んだときだけ走る。既定の `cargo test` と e2e では、本物の CLI は 1 つも起動しない(プロセスの監視で確かめた)。本物の CLI のテストが作る偽 HOME は、成否にかかわらず最後に消す(アカウント情報が残りうるため)。本物の CLI が無い PC では飛ばす。
- **分かったこと(P4b の範囲外)**: Copilot 1.0.112 の `copilot help config` には、`disabledSkills`(P2a では実物でだけ確認していた)と `disabledMcpServers`(「設定されているが起動しない MCP サーバー」、`settings.json` の印)が公式に載っている。P4a は Copilot の MCP を台帳へ退避しているので、この印へ移すかを次の版で検討する。
- 未対応: 範囲が project・local のプラグイン、Copilot の直接導入のプラグイン、ディレクトリの marketplace から「その場で読み込む」Copilot のプラグイン(`installed-plugins` にフォルダーが無いので、一覧に出ない。実測)。

## P4b の審査から持ち越す項目

- 代役の CLI のテストは `PATHEXT` に `.CMD` があることに頼っている。`.CMD` が無く、しかも node のフォルダーに本物の `claude` や `copilot` がある PC では、代役が見つからずに本物へ解決されうる。テスト用の探索で拡張子を固定するか、`PATH` を代役のフォルダーだけにする。
- 偽 HOME でも、子の CLI には本物の `TEMP` と `TMP` を渡している。CLI が一時ファイルを書けば、偽 HOME の外に出る。
- 出力の要約でユーザー名を伏せるのは、`Users` の次のフォルダー名だけ。`Users` の下にないプロファイル、URL エンコードされたパス、パスでない文中の名前は伏せられない。
- 本物の HOME では、子の CLI に親の環境をそのまま渡す。acm を別の CLI のターミナルから起動すると、そのセッションの変数も受け継ぐ。
- 再開の途中で一部のスレッドだけ失敗した場合、子は少し動いた後に終了させられるが、エラー文は「実行しませんでした」になる。
- 環境を空にした状態で本物の CLI が動くことは、審査では確かめていない(実装役が 1 回確かめただけ)。Copilot の CLI がそのときも外部へ通信するかは未確認。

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
6. **P4 有効/無効**: 計画・差分・確認・適用・退避・復元、バックアップ一覧。偽 HOME に対する Playwright の e2e(差分確認 → 適用 → 復元)をゲートに加える。P4a(印と退避、Strata とプラグインを除く)と P4b(Claude・Copilot のプラグインを公式 CLI で)に分けた。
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
- ~~資産の有効・無効はハーネスごとに違いうる(例: Copilot だけ `disabledSkills` で無効)。いまは 1 つでも有効なら有効とし、`warnings` に書いている。P4 で、ハーネスごとの状態を API の型(`Reader` に `enabled` を足すなど)と画面に持たせる。~~ P4a で対応(`Reader` に `enabled`・`switchable`・`reason`。警告の文は出さない)。
- `.env` への hard link は検出できない(名前でしか判定できないため。原理的な限界)。


## P2b の審査から持ち越す項目

- ~~`serde_json` の `preserve_order` を有効にしたので、P4 で JSON を書き換えるときに `Map::remove` を使うと `swap_remove` になり、キーの順序が変わる。順序を保つ `shift_remove` を使う。~~ P4a で対応(`write/value_ops.rs` は `shift_remove` / `shift_insert`。キーの順序まで比べる)。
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
- 通信の時機: 探索を開いたとき・「再取得」(P3 の時点では「更新」)を押したとき・詳細の「SKILL.md を取得して表示」を押したときの 3 つだけ(README と同じ)。起動しただけでは通信しない(実測: 起動直後に `~/.acm/cache` が作られない)。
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

## P4 の後の画面の見直し(2026-11)

独立した 2 つの点検(設計の批評と、検出器・実測)の結果から、画面だけを直した(サーバーと書き込みの仕組みは変えていない)。

- 片付ける対象: 種類タブに「更新あり」の件数を黄色の札で出す。検索は、タブの件数を一致した数に替え、ほかの種類に一致があればそこへ移るボタンを出す。「状態不明」を絞り込めるようにした。
- 鮮度: 「再読み込み」のボタンと、タブに戻ってきたときの自動の読み直し(確認の画面を開いている間はしない。5 秒以内の連続はしない)。`/api/assets` は毎回走査し直すので、サーバーは変えていない。定期的な読み直しはしない(30 分の自動停止を妨げないため)。
- 幅: 1024px で説明の列が 0px になり横にあふれていたのを直した(1440px 未満で出所、1200px 未満で範囲と更新日をたたむ)。詳細の「読み込み」欄は、ハーネス名を省略せず、経路を下へ折り返す。
- 確認の画面: 適用した後に「変わったこと」と「元に戻す」。戻す確認には、どの日時のどの変更かを添え、「やめる」は一覧へ戻る。失敗の文は 1 文ずつに分け、CLI の出力を別の枠にし、「バックアップを開く」を添える。
- 文言: 列の「更新」は「更新日」、探索の「更新」は「再取得」、「作り直す」は「確かめ直す」、「この時点に戻す」は「この変更の前に戻す」。英語は Enabled / Disabled にそろえ、「Update」(命令に見える)を「Outdated」、「No source」を「Unknown source」にした。
- ハーネスの絞り込みは、1 つも選ばないのが既定(絞り込まない)にした。以前は検出済みの全部を選んだ状態が既定で、1 つだけを見るのに 3 回外す必要があった。

2 回目の見直し(同じ 2026-11。画面だけ): 読めなかった設定の通知を 1 行にたたむ、数字キー(自分のものは 1–5、探索は 1–3)と R の近道、上部の帯の「見方」、確認の画面の主ボタンに操作の名前(「無効にする」「CLI で無効にする」「戻す」「元に戻す」など)、詳細の操作の欄を下端に貼り付ける、記号の下の線(そのハーネスで無効・状態不明)と凡例、狭い幅の頭文字、Plugins の出所の表記、MCP Registry の取得範囲の注意、URL をホスト名の途中で折らない、探索の長い名前を 1 行で省く、CLI の計画の注意の重複をなくす、広い幅の状態の欄から「有効」を外す、行を詰めて 1440×900 で 20 行以上を見せる。どれも `DESIGN.md` と README に書いた。

持ち越す項目(解決したものは消し線と、どこで対応したか。残るのは P5 の更新・行の Space / Enter・狭い幅の一覧のスイッチ・375px の種類タブの帯・既定の並び順の 5 つ):

- ~~サーバーが返す文(切り替えられない理由、注意、エラー、バックアップの題名)は日本語だけ。英語の画面にも日本語のまま出る(P4a からの持ち越しと同じ)。~~ 「サーバーの文の 2 言語化と設定の保存」で対応(サーバーは文を日本語と英語の両方で返す)。
- ~~言語の選択は `localStorage` に保存しているが、ポートが起動のたびに変わるので、次の起動には引き継がれない(オリジンが変わるため。実測ではなく、仕組みからの推測)。種類タブ・並べ替えも同じ理由で保存していない。引き継ぐなら `~/.acm/` に設定を持つ。~~ 同じ節で対応(`~/.acm/prefs.json`。起動し直して最初の描画から戻ることを e2e で確かめた)。
- 「更新あり」は P5 まで画面から片付けられない。それまでの出口は、詳細の「更新元」のリンク(GitHub のリポジトリと分かるものだけ)。手元の版と新しい版は、資産のモデルに無いので出していない。
- 行の Space / Enter は、広い幅では詳細を選ぶだけ(切り替えにはしていない)。
- ~~種類タブの数字キーなどの近道は無い。~~ 2 回目の見直しで対応(数字キーと R。一覧・絞り込み・詳細・種類タブに焦点があるときだけ効く)。WCAG 2.1.4 は、効く範囲を絞るだけでは例外に当たらないので、審査の後に「見方」のスイッチで `/`・数字・R をまとめて止められるようにした(利用者の判断。設定の `shortcuts` に保存し、止めている間は `aria-keyshortcuts` も付けない)。
- 狭い幅(1023px 以下)の一覧には、スイッチが無い(詳細で切り替える)。出すかどうかは製品の判断として残す。
- 375px では種類タブの帯が横にスクロールし、全部のタブは一度に見えない。選んだタブは、保存した設定から戻したとき・行の上の数字キーで選んだとき・幅を変えたときも帯の見える位置へ自動で送る(審査で修正。帯だけを動かし、文書はスクロールしない)が、選んでいないタブは横に送らないと見えない。手で送った帯は、検索の入力や読み直しでは戻さない(ほかの種類の件数を読んでいる途中で戻さないため。最後の審査で修正)。
- ~~狭い幅(1023px 以下)の一覧には、列見出し(C P O X S)が無い。~~ 2 回目の見直しで対応(各記号の左に頭文字)。
- ~~失敗の文は画面の側で「。」で区切って分けている。サーバーの文の括弧の中に「。」があると、文の途中で分かれる(情報は消えない)。きちんと分けるなら、サーバーが文を配列で返す。~~ 「サーバーの文の 2 言語化と設定の保存」で対応(サーバーが lines・state・left・backup・cliOutput に分けて返し、画面は句点で分けない)。
- 既定の並び順(いまは更新日順)を変えるかは、製品の判断として残す。
- ~~「ほかの種類に一致」のボタンを押すと、ボタンが消えて焦点が失われる。読み直しが重なると、適用の後の状態を取りこぼす(独立の審査で指摘)。~~ 最初の見直しの中で対応(押すと移った先の行へ焦点を移す。読み直しが重なったときは、捨てずに終わってからもう一度読む)。

## サーバーの文の 2 言語化と設定の保存(2026-11)

英語の画面に、サーバーが返す日本語の文がそのまま出ていた件と、言語・種類タブ・並べ替えが次の起動に引き継がれない件を直した。

### 方式

- サーバーが画面に返す文は、すべて `Text { ja, en }`(`crates/core/src/text/`)にした。線上では `{"ja": "…", "en": "…"}` で、画面が今の言語の方を出す(`ui/src/lib/text.ts` の `tx()`)。言語を切り替えても取り直さない。
- サーバーは要求ごとの言語を持たない。キャッシュ・承認を待つ計画・バックアップの記録のどれにも言語の状態が残らないので、作った時点の言語で文が固まることがない。例外は画面より前に出す文(起動の失敗のメッセージボックス・stderr・セッションの無いページ・text/plain の答え)だけで、これは設定の言語で 1 つに決める。
- 文は、作る場所で 1 回だけ `text!("日本語の型", "English template", 名前 = 値)` で書く(約 280 か所)。次はコンパイルで止まる: 英語が無い、英語に日本語の文字がある、片方が使わない引数、名前の無い変数の取り込み、`Path` を引数に渡す、`Text` を `{t}` で 1 つの言語に埋め込む(`Text` には `Display` が無い)。
- エラーは `Problem`(何が起きたか `lines`・acm がどうしたか `state`・元に戻していないパス `left`・写しの場所 `backup`/`backupDir`・CLI の出力 `cliOutput`)で返す。全文 `message` も両言語で付ける。ログと `Display` は日本語のまま。
- 移行の間だけ置いた `From<&str>` と `From<String>`(英語 = 日本語)は消した。文字列から `Text` を作るのは、訳さない文(保存された古い題名など)の `Text::verbatim` だけで、`text/` と `write/subject.rs` の外では使えない(走査テストで止める)。

### 書き方の規則

1. 引数は必ず `名前 = 値` で渡す。入れ子の文は `Text` のまま渡し、パスは `~` 形式の文字列にする。
2. 文法の断片を組み合わせない。場合ごとに完結した文を `match` で書き、英語の複数形は 2 つの `text!` に分ける。
3. 句読点は日本語に合わせる(「。」で終わる文は英語も「.」で終える)。`Problem` の行は完結した文にする。
4. かぎ括弧は型の中に書く(「{name}」/ “{name}”)。並べるものは `text::list` でつなぐ。英語の引用符と省略の記号は “ ” ’ を使う(画面の英語の辞書と同じ)。
5. 画面のボタンの名前を文に書かない(例外は、画面の「Check again」と同じ「計画を作り直してください」)。
6. ログは日本語のまま書く。

用語集(英語は画面の辞書 `ui/src/lib/i18n.svelte.ts` に合わせる。`crates/core/src/text/mod.rs` にも同じ表がある):

| 日本語 | 英語 |
|---|---|
| 有効にする / 無効にする | Enable / Disable(題名) |
| 有効 / 無効 | enabled / disabled |
| 切り替え / 切り替えられません | switch / acm cannot switch it |
| 計画 | plan |
| 計画を作り直してください | Check again. |
| 適用 | apply |
| バックアップ / 戻す | backup / restore(題名は Restore from backup) |
| 退避 / 退避先 | move(acm moves it to `~/.acm/disabled/`)/ acm storage |
| 台帳 | ledger |
| ハーネス | harness |
| 伏せ字 | hidden(values hidden) |
| 掲載元 | source |
| 認証情報の可能性があるため | it may hold credentials |
| 書き換えません / 読みません | acm does not rewrite it / acm does not read it |
| 見つかりません | was not found |
| 形式が正しくありません | is not valid {kind} |

英文は一覧で読める(`ACM_I18N_DUMP=i18n.tsv cargo test -p acm-core --test i18n_lint` で `target/i18n.tsv` に書き出す)。仕上げで一度通して読み、省略の記号の向き(' → ’)と綴り(recognised → recognized)をそろえた。

### 互換

- 日本語の文は、移行の前とバイト単位で同じにした。変えたのは次だけ:
  - 文末に「。」が付く失敗の全文、ResolveError のパスの `~` 形式、`edit_err` などの 2 行の完結文、ボタン名を書かない取得し直しの文、戻す操作を重ねたときの題名(移行の中で)。
  - 811d048(i18n の仕上げ): プラグインに含まれるものの理由(`via_plugin`。「プラグインごと切り替えます(次の版)」→「プラグインごと切り替えます」)と、切り替えられないプラグインの理由(`plugin_cli`。「プラグインの切り替えは次の版で使えます(公式の CLI に任せます)」→「このプラグインは、acm では切り替えられません」)から「次の版」を外した(日本語と英語)。
  - 審査の修正: 読み込みで壊れていた JSON 系のファイルの理由を、「形式が正しくありません」から「JSONC の形式が正しくありません」と「JSON の形式が正しくありません」に分けた(走査の文とそろえた)。編集中の読み直しの失敗は「形式が正しくありません」のまま(英語は “it is not in a valid format”)。
  - fixture の一覧の応答を日本語に射影したもの(`crates/core/tests/snapshots/fixture_assets.json`)は、`via_plugin` の理由の 2 行を除いて、移行の前から変わっていない。英語に射影したもの(`fixture_assets.en.json`)も置いた。
- `~/.acm/backups/<id>/manifest.json` には、構造(`subject`: どの資産をどのハーネスで有効・無効にしたか、どのバックアップから何重に戻したか)と、日本語の題名(`title`)の両方を書く。`title` は以前の版の acm が必須として読むので書き続ける(無いと一覧から黙って落ちる)。`version` は 1 のまま。新しい manifest を以前の版の定義で読めることを、定義を写したテストで確かめている。
- 一覧の題名は、`subject` → 以前の版が書いた題名の解析(「「名前」を Claude Code・Codex で無効にする」と「バックアップから戻す: …」の 2 つの形) → 保存された文のまま、の順で作る。知らない形の `subject` や壊れた `subject` があっても、その記録は一覧から落ちない。
- 戻す操作をさらに戻したときは、題名を入れ子にせず「バックアップから戻す(×2): …」/ “Restore from backup (×2): …” にする。
- `~/.acm/disabled/ledger.json` と `~/.acm/cache/` は文を持たないので、形も移行も要らない。

### 設定の保存

- `~/.acm/prefs.json` に、言語・自分のものの種類タブと並べ替え・探索の種類タブと種類ごとの並べ替え・1 文字キーの近道を使うか(`shortcuts`。真偽値だけ。無ければ使う。`null` で消す)を保存する。値は決まった選択肢だけ(自由な文字列を持たない)。知らないキーは残して書き戻し、画面には出さない。読むときは寛容(64 KiB を超える・壊れた・合わない値は既定に)で、フォルダーを作らない。
- 画面は `PATCH /api/prefs`(守りの内側。4 KiB まで、知らないキーと合わない値は 422)で、最後に保存できた状態からの差分のキーだけを 300 ms まとめて送る。値が保存済みと同じなら送らない。起動しただけでは 1 件も送らず、`prefs.json` も作らない。「終了」の前は送り切ってから止め(長くても 1.5 秒待つ)、タブを閉じるときは keepalive の PATCH で送る。書くときは一時ファイルから rename で置き換える。
- 再読み込み: 新しいページの `GET /` が、古いページの `pagehide` の PATCH より先に届くことがあり、そのときの meta は変える前の値になる。そこで `pagehide` では、届いたか分からない差分(送っている最中のものと残り)を `sessionStorage` にも書き、新しいページはそれを meta に重ねて最初から描き、meta と違うキーだけをすぐに送り直す(同じ値を二度送っても害はない)。送り直している間はそれを保存済みとみなして比べるので、見えている値を選び直しても送り漏らさない。10 秒より古い持ち越しと、bfcache から戻ったときの持ち越しは使わない。
- 保存とメモリの更新は 1 つの取り消されない処理にした。送った側が途中で接続を切っても(ブラウザを閉じる途中の `pagehide` など)、ファイルを書いたならメモリも同じ値になり、ロックも書き終わるまで外れない(`prefs_api.rs` の `a_change_from_a_client_that_hangs_up_reaches_the_memory_too`)。
- acm.exe は `index.html` を返すときに、保存した言語を `<html lang data-acm-lang>` に、設定を `<meta name="acm-prefs">` に入れる。画面はそれを読み込みの時点で同期で読むので、最初の描画から保存した言語で出る(CSP には触れない)。保存した言語が無ければ何も入れず、ブラウザの言語に従う。
- 画面より前の文の言語は、起動の最初に 1 回だけ決める: `ACM_LANG` → `prefs.json` → Windows の表示言語 → 日本語。
- 保存しないもの: 自分のものと探索のどちらを開いていたか(探索を開いたまま起動すると、起動しただけで通信するため)、検索語と絞り込み(検出されなくなったハーネスで絞ったまま起動すると、行が理由も示されずに消えるため)。

### 応答の大きさ

`GET /api/assets` の大きさを、core の fixture で測った(`crates/core/tests/scan.rs` の `response_size_with_both_languages`。送るのと同じ詰めた JSON。2026-11-28、実測):

| 形 | バイト数 |
|---|---|
| 日本語に射影したもの(移行の前の応答と同じ。基準値) | 26,275 |
| 両言語(いまの応答) | 28,351(+2,076、1.079 倍) |

増えるのは文を持つ欄だけで、一覧の大半を占める名前・パス・説明は変わらない。テストは 1.5 倍を超えたら落ちる(大きな退行だけを止める目安)。

### 実 HOME での読み取りのカナリア(2026-11-28、release ビルド、実測)

- 手順: 設定ファイル 14 個のハッシュと、skill・agent・command・バックアップ・退避の置き場所 15 か所の一覧(名前・大きさ・更新日時)の指紋を取る。release の acm.exe を `--no-browser` で起動し、画面と読み取りの API(`/api/assets`・`/api/backups`・`/api/prefs`・中身 8 件)を使う。英語の画面は、設定を保存しない方法(その起動のポートだけで有効な localStorage)で開く。「Quit」で止め、もう一度ハッシュと指紋を取って比べる。
- 結果:
  - 14 個のファイル(`~/.claude.json` を含む)と 15 か所の一覧が、前後で完全に同じだった。
  - `~/.acm/prefs.json` は作られなかった(PATCH は 0 件)。
  - 両言語の文は 25 件あり、英語が空のものは 0 件、英語に日本語が混ざったものも 0 件だった。
  - 英語の画面で、資産の説明(外部の文章)以外に日本語が出た箇所は 0 件だった(文字・title・aria-label・placeholder を調べた)。
  - 旧版で作ったバックアップの題名も、解析して英語で出た。
  - `[object Object]` は 0 件だった。
- 大きさ: 資産 86 件・検出したハーネス 4 つで、`GET /api/assets` は 63,277 バイト。
- 調べていないもの:
  - 書き込みの API(計画・適用)
  - 探索(外部へ通信するため)
  - release ビルドのメッセージボックスの目視(文は `notify` の単体テストで、英語と日本語の両方を確かめている)

### 残る弱点

| 弱点 | 状態 |
|---|---|
| 3 つ目の言語を足しにくい | 約 280 か所の `text!` を直すことになる。`PRODUCT.md` は日本語と英語に限っているので受け入れる |
| 英語の文言が Rust と画面の辞書に分かれる | 用語集・ボタン名を書かない規則・英文の一覧(`ACM_I18N_DUMP`)で補う。意味の食い違いは自動では見つけられない |
| 英語の質 | エージェントが書いた英文なので、人の目で一度通して読む必要がある |
| 文字列を経由した日本語の混入 | 走査テストと、API の応答を全部たどる英語の検査(`crates/app/tests/english.rs`)で捕まえる。fixture が通らない経路は漏れうる |
| 形の分からない古い題名 | 英語の画面でも、保存された日本語の文のまま出る |
| 2 つのタブで設定を変える | キーごとに後勝ち(別々のキーは消し合わない) |
| `prefs.json` の書き換え | 手元のほかのプロセスも書き換えられる。値は選択肢の許可リストで捨てるので注入にはならないが、言語を勝手に変えることは防げない |
| 初回の言語の食い違い | `prefs.json` が無い初回は、メッセージボックスが Windows の言語、画面がブラウザの言語になり、食い違うことがある。OS が返すエラーの文は OS の言語のまま出る |
| ~~「次の版」と書いた理由の文~~ | ~~プラグインに含まれるものと、CLI で切り替えない種類のプラグインの理由が、P4b の前に書いた文のまま~~ i18n の仕上げ(811d048)で対応(日本語と英語を同時に直した。互換を参照) |
| 同じ秒のバックアップの並び | バックアップの id は秒までの日時と乱数なので、同じ秒に作った記録どうしの並びは決まらない(英語の e2e で気づいた。e2e は題名で選ぶ) |
| 画面の失敗の描き分けのテストの本文 | `ui/scripts/test-problem.mjs` の本文のうち、cli_failed・stale・digest_mismatch・plan_not_found は acm.exe から取ったものだが、verify_failed と rollback_failed は書いた後のフックでしか作れないので、サーバーのコードから手で写した。サーバーの形が変わっても自動では追従しない |
| バックアップから戻す計画の二重の読み込み | `POST /api/backups/{id}/restore-plan` は、記録があるかを確かめるために manifest を読み、計画を作るときにもう一度読む。間に消されると、404 の `not_found` ではなく、同じ文(このバックアップは見つかりません)の `backup_failed`(500)になる。1 回の読み込みにして `not_found` に写すかは未定 |
| 待ち受けの拒否の文 | 127.0.0.1 以外で待ち受けようとしたときの文(`start_with_options`)は日本語だけの io::Error のまま。`main` からは届かない(テスト用の入口だけ) |

## 検証

- `cargo test`:
  - アダプタ(偽 HOME の fixture。実フォルダ・junction・symlink の 3 種を含む)
  - 書き込みの往復(バックアップ → 適用 → 復元でバイト一致。リンクは種類とリンク先が一致)
  - リンク先の実体が変わらないこと
  - 伏せ字(`env`・`headers`・`args`・URL クエリ)
  - 守り(Host・Origin・トークンの拒否)
- 文の 2 言語(`cargo test`):
  - ソースの走査(`crates/core/tests/i18n_lint.rs`): `text!` の外に日本語の文字列が無いこと(ログ・テスト・`// i18n-allow:` の行を除く)、英語に日本語と真っすぐの引用符が無いこと、引数の作り方、`Text::verbatim` の置き場所、日本語の `#[error]` が無いこと。
  - エラーの型ごとの見本(全 variant を 1 つ以上。英語が空でなく、日本語が無いこと)。
  - API の応答を全部たどる英語の検査(`crates/app/tests/english.rs`): fixture のそのままと壊したもので、一覧・中身・全資産の全ハーネスの on と off の計画・適用(成功・計画の後の変更・承認の不一致・代役の CLI の失敗・元に戻せなかった失敗)・バックアップ(以前の版の manifest 3 つ)と戻す計画・探索(通信なし)・守りの拒否・存在しない API・英語のページと text/plain。
  - スナップショット: 日本語に射影した一覧は移行の前と同じ、英語に射影した一覧に日本語が無い。
- Playwright e2e(偽 HOME):
  - 日本語の画面(`toggle.spec.ts`): 一覧の表示、無効化の差分確認 → 適用 → 復元、元に戻す、検索で種類を移る、キー操作(数字・R・検索欄と確認の画面では効かない・「見方」、重ねた画面の見出しからの Shift+Tab、背景を押した後の Esc)、代役の CLI の失敗(見出し・サーバーの行・state・写しの場所・CLI の出力・「バックアップを開く」・設定が変わらない)、広い幅(1100px・1280px)で長い名前を 1 行で省き、行の高さが 1 種類であること。
  - 英語の画面(`english.spec.ts`): ASCII だけの偽 HOME で、切り替え・元に戻す・バックアップから戻す・計画の後の変更・代役の CLI のプラグイン(成功と失敗)を通し、`body` の下の文字すべてと title・aria-label・placeholder・alt の値に日本語が出ないこと。読み取りエラーの通知と「How to read」も描かせる。通知のために壊すのは `~/.codex/config.toml`(`~/.copilot` を作ると Copilot が検出されて `~/.claude/skills` を共有として読み、計画とバックアップの題名が変わるので、Copilot のファイルは使わない)。
  - 設定(`prefs.spec.ts`): EN・種類タブ・並べ替えが終了と起動し直しの後も最初の描画から戻る、PATCH の本文は変えたキーだけ、2 つのページで別のキーを消し合わない、変えた直後の終了と再読み込みでも保存される、起動しただけでは PATCH も `prefs.json` も無い、狭い幅(375px)で選んだ種類タブが帯の見える位置に出る(手で送った帯は検索の入力と読み直しで戻らない)、「見方」のスイッチで 1 文字キーの近道を止めると `/`・2・r が何もせず再読み込みの後も止まったまま(入れ直すと効く)、CSP の違反が無い。
- UI の目視: built-in browser で起動し、各画面を操作して確かめる。mobile 幅、ダーク/ライト、キーボード操作も見る。
- 実 HOME カナリア: 読み取り系の API を全部叩き、`~/.claude.json` などのハッシュが変わらないことを確認する。
- 性能: release ビルドで常駐メモリ・exe サイズ・走査時間を実測し、README に記録する。
