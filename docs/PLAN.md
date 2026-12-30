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

- **サーバー**: Rust 単一 exe `acm.exe`(axum + tokio。UI は `rust-embed` で exe に内蔵)。ダブルクリックで起動 → 既定ブラウザで開く(2026-12 に専用ウィンドウへ変えた。「専用ウィンドウ・インストーラー・自動更新」)。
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
- **範囲**: 書き込みはユーザーレベルだけ。プロジェクト単位の MCP(`~/.claude.json#projects[*].mcpServers` と各プロジェクトの `.mcp.json`)は初版から読み取りだけ対象にする(この PC では Claude の MCP がプロジェクト単位にしか無い)。その他のプロジェクト単位の資産は後の版。段 M は、marketplace を削除する前の注意のためだけに、ほかのプロジェクトの設定(`~/.claude.json#projects` の各フォルダーの `.claude/settings.json` と `settings.local.json`)を読む(書かない)。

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
  - `codex`(段 M で追加。marketplace の追加と削除だけ)は、`PATH` にあるものを同じ解決で使う。Codex アプリが同梱する CLI は探さない。
  - 解決できないとき(`codex` は PATH に無い)は、その操作を「CLI が見つかりません」として無効にする。
- 書き込みは「計画 → 差分表示 → 確認(digest 一致)→ 適用」の順に限る。適用の前に `~/.acm/backups/<ts>/` へ写し、一時ファイルを書いてから atomic rename で入れ替える。
  - P5 の例外(段 2 で実装した): git の作業ツリーの更新は写さない(元のコミットは HEAD の祖先と reflog に残り、`reset --keep` の計画で戻す。バックアップには `manifest.json` だけを置き、`subject.git` に作業ツリー・枝・前と後のコミットを記録する)。計画を作るときの `git fetch --refmap=` は、確認より前に `.git/objects` へオブジェクトだけを書く(ref・FETCH_HEAD・作業ツリーは書かない。実測)。fetch の途中で acm が止まると、`.git/objects/pack` に `tmp_pack_*` が残りうる(git の `gc` が片付ける。acm は消さない)。どちらも確認の画面(ボタンの下の注意・中身の注意・バックアップの段)に出す。
  - 段 M の marketplace の追加・削除は、公式の CLI に任せる。acm は設定ファイルを書かず、CLI が書き換えると予想するファイルを記録のために写すだけで、バックアップからは戻さない(`not_restorable`。結果の画面が逆の操作を出す)。
  - 段 1 の「更新を確認」が書くのは `~/.acm/cache/updates.json` と探索と同じキャッシュ(`~/.acm/cache/skill-repos/`)だけで、設定ファイルには書かない。
- JSON はキー単位、JSONC と TOML は該当箇所だけを編集する。その他のキーが変わっていないことを検証し、パースに失敗したら中止する(空として扱わない)。
- `~/.claude.json` は Claude Code が頻繁に書き換える。だから適用の直前に読み直し、計画時のハッシュと違えば計画を作り直す。
- **リンク越しに書かない**: 削除・移動・差し替えは、対象がリンクならリンクそのものだけに行う。リンク先の実体には触れない。
  - P5 の例外(段 2 で実装した。ユーザーの判断 2): リンク越しに読まれる skill の実体が git の作業ツリーなら、git の早送りでその実体を書き換える。条件は、早送りだけ・追跡しているファイルが綺麗なときだけ・フックと fsmonitor は動かさない・確認の画面で「リンク先の実体を git が書き換え、同じ実体を読むハーネスすべてに及ぶ」と明示する(中身の注意の先頭の文)・`reset --keep` で戻せること。
  - 段 1 のロックの skill の更新が書くのは、`~/.agents/skills/<名前>` の実体(途中も含めてリンクでないことを確かめる)と、ロックファイル(リンクなら書かない)だけ。Claude Code の `~/.claude/skills/<名前>` のジャンクションには触れない。同じパスの中身が変わるので、リンクは有効なまま。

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
   - P5 の例外(段 1 から): acm 自身の通信は 3 つのホストのまま(更新の確認と計画でも `api.github.com` と `raw.githubusercontent.com` だけ)。ただし、acm が起動するプログラム(git・claude・copilot)は、それぞれのリモートへ通信する(acm の許可リストとプロキシの決まりは効かない)。段 1 では「更新を確認」の `git ls-remote` と、P4b からのプラグインの切り替えの CLI。段 2 で、git の更新の確認の画面を開いたとき(計画を作るとき)の `git fetch` が加わった(適用の早送りと取り消しは通信しない)。README の「どこへ通信するか」に別の表として書いた。段 3 で `claude plugin update`・`copilot plugin update` が加わった(どこへ接続したかの実測は「P5: 更新(段 3)」)。段 M で `claude plugin marketplace add|remove`・`copilot plugin marketplace add|remove|list`・`codex plugin marketplace add|remove` が加わった(「段 M」)。

## 有効/無効と更新

- **無効化**(P4a で方針を変えた。下の「P4a での方針の変更」が優先):
  - プラグインは公式 CLI に任せる(`claude plugin enable/disable`、`copilot plugin enable/disable`)。設定ファイルを自前で編集しない。
  - MCP は、公式の無効フラグがあるハーネスならそれを使う(OpenCode の `enabled: false`、Codex の `enabled = false`)。フラグがあるかどうかは、各アダプタの最初のタスクで実物と公式文書で確かめる。
  - フラグが無い MCP(Claude の user MCP、Copilot の MCP)は、項目を `~/.acm/disabled/` の台帳へ移し、戻せるようにする。
  - skill と agent は、実フォルダなら `~/.acm/disabled/` へ退避する。リンクならリンクだけを外し、リンクの種類とリンク先を台帳に記録して、同じ形で戻す。
  - 複数のハーネスが同じ置き場所を読む skill(`~/.agents/skills`)は、ハーネスごとには無効にできない。確認画面で「どのハーネスから消えるか」を出す。
- **更新**(P5 で書き直した。詳細は「P5: 更新」):
  - 確かめるのは「更新を確認」を押したときだけ(全体と 1 件ずつ)。起動したときも定期的にも確かめない。結果は `~/.acm/cache/updates.json` に残す。
  - `~/.agents/.skill-lock.json` 由来の skill は、GitHub の trees の一覧のフォルダーの tree の sha を、ロックファイルの `skillFolderHash` と比べて検出する。適用は自前で行う(段 1 で実装): 変わるファイルだけをコミットに固定して取得し、既存の書き込みのエンジン(バックアップ・読み直し・巻き戻し)でファイル単位に差し替え、ロックファイルは `skillFolderHash`・`updatedAt` を書き換えて `commit` を消す。フォルダーの丸ごとの差し替えと npx はしない。
  - リンク越しに読まれる skill の実体が git の作業ツリーなら、確認では `git ls-remote` だけをする(段 1)。適用は段 2 で実装した: `git pull` ではなく、計画を作るときの `fetch --refmap=`(オブジェクトだけ)と、適用の `merge --ff-only --no-overwrite-ignore <sha>` に分ける。追跡しているファイルに未コミットの変更があれば更新しない。取り消しは `reset --keep`(下の「P5: 更新(段 2)」)。
  - プラグインは、確認では手元の marketplace の写しと比べる(通信も CLI もなし。段 1)。適用は段 3 で公式 CLI に任せた(`claude plugin update`・`copilot plugin update`)。失敗しても巻き戻さない(P4b の方針)。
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
  - **外部への通信**(実測、独立審査): 偽 HOME に向けても、`copilot plugin` の 4 つのコマンド(`marketplace add`・`install`・`disable`・`enable`)はすべて外部(443 番)へ接続し、`gh.exe` も起動した。プラグインの切り替えはオフラインでは閉じない。(段 M の追記: このとき `gh.exe` は本物で、利用者のキーリングのトークンを渡せた状態だった。通信はそのトークンのためかもしれない(推測)。gh の代役を置いて測った段 M では、認証の無い偽 HOME の Copilot 1.0.118 は gh を起動しなかった。)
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
7. **P5 更新**: 更新の検出、適用、結果の表示。段 1(検出と、ロックの skill の適用)→ 段 2(git の作業ツリーの適用と取り消し)→ 段 3(公式の CLI でのプラグインの更新)→ 段 M(marketplace の表示・追加・削除)の順に進め、段ごとにゲートと独立の審査を置く。段 1・2・3 と段 M は実装した(「P5: 更新」「P5: 更新(段 2)」「P5: 更新(段 3)」「段 M」)。
8. **納品**: README(日本語と英語。目的・起動・使い方)、LICENSE、`acm.exe` の release ビルド、性能の実測値を記録する。実施した(「納品(2026-12)」)。

## P1 の審査から持ち越す項目

- `~/.acm/server.json`(再起動用の秘密を含む)に、本人だけが読めるアクセス権を明示的に付ける。いまは親フォルダーの継承に頼っている。
- ~~CLI シムの解決で、起動先をシムのフォルダーの中に限る(`..` で外を指すシムを拒否する)。~~ P2a で対応(字面での判定)。
- ~~release 版で起動に失敗したとき(終了直後の再起動など)、ログだけでなく利用者に見える形で知らせる。~~ P2a で対応(メッセージボックス)。
- 配布するインストーラーは `build.bat`(`scripts/build-installer.mjs`)で作る(ビルドした人のフォルダー名を `--remap-path-prefix` で消している)。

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
    - 段 M の訂正: 写しの場所は `source` の種類で違う。github・git は `<installLocation>/` の下の `source.path`(無ければ `.claude-plugin/marketplace.json`)、url は `installLocation` そのものがファイル、directory・file は利用者のフォルダーかファイル。段 M の前は、url・file・`path` 欄のある登録を読み損ねていた。
  - `marketplace.json` の `plugins[]` は `name`・`description`・`source`(`./plugins/x` の文字列、または `{source: github|url|git-subdir, repo|url, path, ref, sha}`)・`homepage`・`author`・`category`・`version` など(実測)。
  - `~/.claude/plugins/plugin-catalog-cache.json` は `{version, fetchedAt, catalog: {plugins: {"名前@marketplace": {version, unique_installs, last_updated, marketplace_entry, ...}}}}`(実測。公式文書は見当たらない)。版と導入数をここから足す。
  - 写しが無い marketplace だけ、GitHub の `raw.githubusercontent.com/<repo>/HEAD/.claude-plugin/marketplace.json` を取る(推測: Claude Code が使う場所と同じ。この PC では写しがあるので通信しない)。
  - 導入済みは `installed_plugins.json` のキー(`名前@marketplace`)と一致したとき(実測)。
- Copilot のプラグイン marketplace
  - P3 では外部コマンド(`copilot plugin marketplace browse`)を起動しない。代わりに Copilot のキャッシュを読む。キャッシュは `%LOCALAPPDATA%/copilot`(`COPILOT_CACHE_HOME` で変わる。公式: CLI の設定フォルダーの文書)。marketplace の写しは `marketplaces/<キー>/.github/plugin/marketplace.json` と `marketplaces/_pinned/<キー>/...`(実測。キーは `github-awesome-copilot`・`https---github-com-<owner>-<repo>`・`url+<名前>-<ハッシュ>` などで、同じ marketplace の古い写しも残る)。同じ `name` の写しは更新日時が新しいものを使う(この PC では `_pinned` の方が新しかった。実測)。
    - 段 M の訂正: manifest は `marketplace.json` → `.plugin/marketplace.json` → `.github/plugin/marketplace.json` → `.claude-plugin/marketplace.json` の順に探す(公式: プラグインの reference の並び)。キャッシュのフォルダーの名前は `_pinned/github-awesome-copilot-<ハッシュ>`・`github-<owner>-<repo>`・`url+<名前>-<ハッシュ>` などと版で変わるので、名前ではなく manifest の `name` で照らし、同じものは新しい方を使う。最終取得は `marketplaces/freshness.json`(実測。公式文書には無い)。
  - 登録済みの一覧は `~/.copilot/config.json` にあり(公式: 内部の状態を置くファイル)、acm は読まない。だから「写しがあるもの全部」と、既定の `awesome-copilot`(公式: 既定で入っている)と `~/.copilot/settings.json#extraKnownMarketplaces`(実物で確認。公式文書は `.claude/settings.json` 側の同名のキーだけを挙げる)を出す。登録を外した marketplace の写しが残っていれば、それも出てしまう(推測)。
    - 段 M の訂正: Copilot CLI 1.0.114 の `marketplace add` は `settings.json#extraKnownMarketplaces` に書く。`config.json` の古い登録も今も読まれる(実測)。ファイルから出せるのは settings.json と写しの分で、全部は「Copilot に一覧を問い合わせる」を押したときだけ重ねる(「段 M」)。既定の `awesome-copilot` は削除できない。
  - 写しが無い登録済みの marketplace は `raw.githubusercontent.com/<repo>/HEAD/.github/plugin/marketplace.json`(無ければ `.claude-plugin/marketplace.json`)を取る。`github/awesome-copilot` の場所は実測(`.github/plugin/marketplace.json` は 200、ほかは 404)。`directory` の marketplace は、そのフォルダーを読む。
  - 導入済みは `~/.copilot/installed-plugins/<marketplace>/<名前>/` があるとき(公式: 置き場所の文書)。
- Codex の marketplace
  - `~/.codex/config.toml` の `[marketplaces.<名前>]` は `source_type` と `source`(実測。この PC は `local` が 2 つ)。`local` のフォルダーに `.agents/plugins/marketplace.json`(`name`・`plugins[].{name, source.{source: local, path}, category, policy}`)があり、各プラグインの `.codex-plugin/plugin.json` に `description`・`version`・`interface.{displayName, shortDescription}`(実測)。`local` 以外は読まずに注意を出す(この PC には無い)。通信はしない。
    - 段 M の訂正: git の marketplace の写しは `$CODEX_HOME/.tmp/marketplaces/<名前>`、同梱の curated は `$CODEX_HOME/.tmp/plugins`、個人の marketplace は `HOME`(無ければ `USERPROFILE`)の下にある(公式ソース)。manifest の候補は 4 つ(`.agents/plugins/marketplace.json` → `.agents/plugins/api_marketplace.json` → `.claude-plugin/marketplace.json` → `.cursor-plugin/marketplace.json`。openai/codex main の `codex-rs/core-plugins/src/marketplace.rs`、2026-11 取得)。プラグインの `source` は文字列の形も読む。「`local` 以外は読めない」は、git も読むように直した。
  - 導入済みは `config.toml` の `[plugins."名前@marketplace"]` か `~/.codex/plugins/cache/<marketplace>/<名前>/` があるとき(実測)。
- skill のリポジトリ
  - 一覧はリポジトリごとに API 1 回: `GET https://api.github.com/repos/<owner>/<repo>/git/trees/HEAD?recursive=1`(公式: Git trees API)。`truncated` が真なら注意を出す。ETag を返し、`If-None-Match` で 304 になる(実測)。未認証の上限は 1 時間に 60 回で、304 でも残りの回数が減った(実測。公式文書は条件付き要求の 304 は数えないとするが、未認証では減った)。
  - `skills/` の下に `SKILL.md` があるリポジトリでは、その下だけを出す(`anthropics/skills` の `template/SKILL.md` を除くため。推測による決め方)。
  - `SKILL.md` は `https://raw.githubusercontent.com/<owner>/<repo>/HEAD/<path>` から、詳細の「SKILL.md を取得して表示」を押したときに取る(実測: `HEAD` で既定のブランチを指せる。ETag と 304 も使える)。一度取ったものは一覧にも説明を出す。
  - 導入済みは、ロックファイル(`~/.agents/.skill-lock.json`、`XDG_STATE_HOME` を設定していれば `$XDG_STATE_HOME/skills/.skill-lock.json`。`Paths::skill_lock`)の `source`(`owner/repo`)と `skillPath` が一致したとき(実測)。名前だけ一致は「同じ名前あり」。
- MCP の照合: 手元の MCP の接続先 URL(走査の結果。クエリは伏せたまま)と、Registry の `remotes[].url` を、スキーム・ホスト・パスで比べる。npm などのパッケージ名での照合は、`args` の値を使うことになるので P3 ではしない。
- 通信の時機: 探索を開いたとき・「再取得」(P3 の時点では「更新」)を押したとき・詳細の「SKILL.md を取得して表示」を押したときの 3 つだけ(README と同じ)。起動しただけでは通信しない(実測: 起動直後に `~/.acm/cache` が作られない)。
  - P5 で 2 つ足した: 「更新を確認」を押したとき(全体と 1 件ずつ)と、更新の確認の画面を開いたとき(計画を作るとき)。起動しただけでは、通信も git の起動も `updates.json` の作成もしない(e2e で確かめた)。acm が起動する git の通信は、P3 の 3 つのホストの外(「守り」の 5 の例外)。
  - 段 M で足したのは、marketplace の追加・削除を適用したときと、「Copilot に問い合わせる」を適用したときに、公式の CLI が行う通信だけ。パネルと確認の画面を開くだけでは、CLI も git も起動せず、acm の通信も増えない。
- 通信の守り(`crates/core/src/market/net.rs`): `https` で 3 つのホストだけ、既定のポートだけ、ユーザー情報入りの URL は拒否。転送は 5 回までで(6 回目で止める)、行き先も同じ条件。プロキシは使わない(`no_proxy`。環境変数のプロキシを経由すると、許可リストの外のホストへつなぐことになるため)。応答は 5MB まで(`Content-Length` と読みながらの両方)、接続 10 秒・全体 20 秒。User-Agent は `agent-customize-manager/<版>`。cookie・Referer・認証ヘッダーは送らない。TLS は P1 で決めた native-tls(`reqwest` 0.13、既定の機能は切る)。
- 手元の写し(marketplace.json・plugin.json・設定)は P2 と同じ SafeFs で読む(認証ファイルの拒否リストとハードリンクの照合を通す)。marketplace の場所がネットワーク上(`\\server\share`・`\\?\UNC\`・`\\.\`)なら開かずに注意を出す(P2b の MCP の実在確認と同じ考え)。Codex が書く `\\?\C:\...` は手元のドライブとして読む。段 M からは、ドライブ文字に割り当てたネットワークドライブもドライブの種類で判定し、写しの中で manifest までの途中にリンクがあれば読まない。
- 掲載元の状態: 一部の marketplace / リポジトリだけ読めなかったときは `partial`(画面は「取得済み(一部失敗)」と錆色の印)、全部だめなら `error`、通信に失敗して前回の分を出すなら `stale`。
- キャッシュ: `~/.acm/cache/<掲載元>/<URL のハッシュ>.json`(`ACM_HOME` に従う)。本文・ETag・Last-Modified・確認した日時を持ち、一時ファイル(名前はプロセス番号と連番で一意)に書いてから rename で置き換える。24 時間以内は通信しない。過ぎたら条件付きで確かめ、304 なら日時だけ更新する。失敗したら前回の分を「前回の取得分」として出す。
- 測った数字(この PC、release ビルド、2026-11-15、実測): キャッシュなしで探索を開くと全掲載元で約 1.8 秒・1,081 件(MCP Registry 500 件 1,760 ms、Claude Code 317 件 12 ms、Copilot 223 件 4 ms、Codex 13 件 1 ms、skill 28 件 543 ms。掲載元は並行に読む)。「更新」は約 1.9 秒(Registry は ETag が無いので毎回 5 ページを取り直す。skill は 304 で 41 ms)。24 時間以内に開き直すと約 30 ms。探索を使った後の常駐メモリは約 19MB(ワーキングセット)。exe は 1.83MB(P2b から約 0.6MB 増。`reqwest` と native-tls)。

## P3 の審査から持ち越す項目

- MCP Registry の全件を見る手段(サーバー側の検索を「検索ボタンを押したときだけ」通信する形で入れるか)。
- 掲載元(skill のリポジトリ)を設定で足す形。
- ~~Copilot の登録済み marketplace を、`config.json` を読まずに判定する方法(公式 CLI に任せるなら、P4 の外部コマンドの守りの後)。~~ 段 M で対応(ファイルから出せる分と、押したときだけの CLI の一覧)。
- 一時ファイル名の一意化(プロセス番号と連番)には、壊すと落ちるテストが無い。同時に書いて壊れても、次回に取り直すだけ。
- Copilot の `directory` の marketplace に、ネットワーク上の場所の判定が効くことを守るテストが無い(実装は効いている。審査で確認)。
- ~~ネットワーク上の場所の判定は、パスの先頭の形(UNC・`\\.\`)だけを見る。ドライブ文字に割り当てたネットワークドライブ(`Z:\` など)は判定にかからない。P2b の MCP の実在確認のように、ドライブの種類で判定するかを決める。~~ 段 M で対応(ドライブの種類でも判定する)。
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

持ち越す項目(解決したものは消し線と、どこで対応したか。残るのは行の Space / Enter・狭い幅の一覧のスイッチ・375px の種類タブの帯・既定の並び順の 4 つ。P5 の更新は段 3 のプラグインまで対応した):

- ~~サーバーが返す文(切り替えられない理由、注意、エラー、バックアップの題名)は日本語だけ。英語の画面にも日本語のまま出る(P4a からの持ち越しと同じ)。~~ 「サーバーの文の 2 言語化と設定の保存」で対応(サーバーは文を日本語と英語の両方で返す)。
- ~~言語の選択は `localStorage` に保存しているが、ポートが起動のたびに変わるので、次の起動には引き継がれない(オリジンが変わるため。実測ではなく、仕組みからの推測)。種類タブ・並べ替えも同じ理由で保存していない。引き継ぐなら `~/.acm/` に設定を持つ。~~ 同じ節で対応(`~/.acm/prefs.json`。起動し直して最初の描画から戻ることを e2e で確かめた)。
- ~~「更新あり」は P5 まで画面から片付けられない。それまでの出口は、詳細の「更新元」のリンク(GitHub のリポジトリと分かるものだけ)。手元の版と新しい版は、資産のモデルに無いので出していない。~~ P5 の段 1 で一部対応: 「更新を確認」で確かめ、skills ツールの skill は詳細の「更新する」で片付けられる。手元の版と新しい版は `updateInfo.current`・`latest` で詳細と札の説明に出す。git の作業ツリーは段 2 で「git で更新する」で片付けられるようになった。プラグインは段 3 で「CLI で更新する」で片付けられるようになった(CLI が見つからないときなどは、手で実行するコマンドが出口)。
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
7. 日時は文に入れない(`{date}`・`{time}` を置かない)。ISO 8601 の欄で渡し、画面がその言語と時刻帯で書く(P5 で足した規則。`crates/core/src/text/mod.rs` の 6)。手で実行するコマンドは `Text` にしない(訳さない)。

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
| 更新する | Update(題名) |
| 更新を確認 | check for updates |
| 更新あり / 最新 | outdated / up to date |
| 更新元 / 更新元不明 | update source / unknown source |
| 取得元 / 上流 | source / the source(skill を取得する先) |
| 確認できませんでした | could not check |
| acm では確かめません | acm does not check it |
| acm では確かめられません / acm では更新できません | acm cannot check it / acm cannot update it |
| 手元の版 / 新しい版 / 違う版 | installed version / newer version / a different version |
| 手元の写し(marketplace の) | the local copy (of the marketplace) |
| 問い合わせます | acm asks … / git asks … |
| 許可リスト | allow list |
| 作業ツリー | working tree |
| 未コミットの変更 | uncommitted changes |
| 早送り | fast-forward |
| 回数の上限 | rate limit |
| 手で実行するコマンド | command to run yourself |
| marketplace の管理 / marketplace を管理 | manage marketplaces |
| 追加する / 削除する | Add / Remove(題名) |
| 取得元(marketplace の) | from(行の欄)/ source(追加の入力。CLI の呼び方) |
| 既定 / 組み込み / 自動更新 | default / built in / auto-update |
| まだ取得していません | not fetched yet |
| acm からは取得できません | acm cannot fetch it |
| 写しだけ(登録は不明) | copy only (registration unknown) |
| 外れるプラグイン / 残るプラグイン | plugins that will be uninstalled / plugins that stay |
| 宣言(設定の) | declaration |
| 逆の操作 | the opposite operation |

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

P5 の段 1 の後(fixture は 63 資産に増えた。更新の欄 `updateInfo`・`updates` と新しい資産の分): 日本語に射影したもの 34,508 バイト、両言語 38,623 バイト(1.119 倍)。release の acm.exe をこの fixture の偽 HOME で起動して `GET /api/assets` を取っても 38,623 バイトだった(2026-11-29、実測。数字は「P5: 更新」の「測った数字」)。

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

### 実 HOME での marketplace の読み取りのカナリア(2026-12-06、debug ビルド、実測)

利用者の許可を得て行った(読み取りだけ)。

- 手順: 設定ファイル 11 個の内容のハッシュ(Copilot の `config.json` は数えず読まない)と、`~/.claude/plugins`・skill・agent・`~/.copilot/installed-plugins`・`~/.codex`・`~/.acm` などの木の指紋(パス・大きさ・更新時刻。中身は読まない)を取る。debug の acm.exe を本物の HOME で `--no-browser` で起動し、`GET /api/health`・`/api/assets`・`/api/market` だけを送り、`POST /api/shutdown` で止めて、もう一度比べる。acm の子プロセスは 150 ms ごとに記録した。計画・適用・更新の確認・Copilot への問い合わせは送っていない。
- 結果:
  - 11 個のファイルのハッシュは、前後で変わらなかった(起動の前に 3 秒あけて 2 回取った指紋も同じで、動いている Claude Code 自身の書き込みによる揺れは出なかった)。
  - 木の指紋で変わったのは `~/.acm/cache` の 3 ファイル(MCP レジストリと skill リポジトリ 2 つの取得結果)だけ。増えたものも消えたものも 0 件。
  - acm の子プロセスは 0 件(`claude`・`copilot`・`codex`・`git` のどれも起動しなかった)。
  - `GET /api/market` は 200、約 659 KB(掲載 1,179 件)、2.9 秒。Claude Code・Copilot・Codex の 3 つとも marketplace の行が出て、Claude Code と Copilot は追加できる形、Codex は CLI が PATH に無いので理由つきで追加できない形になった。
- 調べていないもの: marketplace の追加・削除と Copilot への問い合わせ(実 HOME を書き換える、または CLI を起動する)、「更新を確認」(通信して git も起動する)。どちらも利用者の許可を得てから別に行う。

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

## P5: 更新(段 1、2026-11)

確度は「公式」(公式文書・公式のソース)、「実測」(この PC で動かした結果)、「既報」、「推測」で示す。

### 段の分け方

- **段 1(実装した)**: P5a 検出(3 種類の更新元の方法の判定・押したときだけの確認・`~/.acm/cache/updates.json`・一覧と詳細への重ね合わせ)と、P5b ロックの skill の適用(GitHub の木と raw のファイルで計画を作り、既存の書き込みのエンジンで適用・確かめ・巻き戻し・戻す)。
- **段 2(実装した。下の「P5: 更新(段 2)」)**: P5c git の作業ツリーの適用(計画の `fetch --refmap=` → 適用の直前の読み直し → `merge --ff-only --no-overwrite-ignore <sha>` → HEAD の確かめ)と、`reset --keep` での取り消し。
- **段 3(実装した。下の「P5: 更新(段 3)」)**: P5d 公式の CLI でのプラグインの更新(`claude plugin update <名前@mkt> --scope user --json` と `copilot plugin update <名前@mkt>`。実行の後に確かめ、巻き戻さない)。
- **段 M(実装した。下の「段 M」)**: marketplace の表示と、公式の CLI での追加・削除。
- 段 1 だけでも出せる形にした。段 1 では、git とプラグインは確かめるだけで、詳細に「この方法の更新には、acm はまだ対応していません」と手で実行するコマンドを出した。段 2 で git を、サーバーの `GIT_APPLY_READY`(`update/method.rs`)と画面の `APPLY_METHODS`(`ui/src/lib/labels.ts`)に足した。プラグインは段 3 で足した(`PLUGIN_APPLY_READY` と、画面の `APPLY_METHODS` の `claudePlugin`・`copilotPlugin`)。型(`Expect::GitFastForward`・`GitResetKeep`・`PluginUpdate`、`UpdateCode` の git と CLI のコード、`Subject::Update` の `git`)は段 1 で先に入れてある。

### 確かめた事実

- GitHub の trees API(`GET /repos/{o}/{r}/git/trees/{ref か sha}?recursive=1`)は、tree の sha でも引け、100,000 件・7MB で `truncated` になる(公式: REST の git/trees)。ref で問い合わせた一番上の `sha` はコミットになる(実測。公式文書には無い。blob の照合で守る)。
- skills ツールの `skillFolderHash` は、そのフォルダーの tree の sha(公式のソース: `blob.ts` の `getSkillFolderHashFromTree`)。上流のフォルダーの一覧の mode・名前・sha から git の tree を組み立て直すと、その SHA-1 が上流の tree の sha と一致した(実測: `skills/find-skills`。acm は計画のたびにこれを確かめる)。
- ロックファイルの場所は `$XDG_STATE_HOME/skills/.skill-lock.json`、無ければ `~/.agents/.skill-lock.json`(公式のソース: `skill-lock.ts` の `getSkillLockPath`)。skills ツールは、分からないときは `commit` を消す(公式のソース: `update.ts`)。写すときに `metadata.json`・`.git`・`__pycache__`・`__pypackages__` を除く(公式のソース: `installer.ts` の `copyDirectory`)。ロックファイルは排他なしで書く(公式のソース: `local-lock.ts`)。
- 未認証の GitHub は 1 時間に 60 回で(公式)、条件付きの 304 でも残りが減る(実測。P3 と同じ)。二次の上限は 403 か 429 で返り、`retry-after` が付くことがある。`retry-after` が無く、`x-ratelimit-remaining` が 0 でもないときは「少なくとも 1 分待つ」(公式: rate-limits-for-the-rest-api)。
- git(段 1 の確認): `status --no-optional-locks` と `ls-remote` は何も書かない。フラグの無い `git status` は、`core.fsmonitor` のプログラムを動かし、index を書く(実測)。`fetch --refmap= --no-tags --no-recurse-submodules --no-write-fetch-head --no-auto-maintenance` は、オブジェクトだけを書き、ref・FETCH_HEAD・`.git` 直下の一覧は変わらなかった(実測: 空にした環境・一時 HOME・file:// の bare リポジトリ、Git 2.53.0.windows.2。段 2 の根拠)。
- Git 2.53.0.windows.2 で `core.askPass=` と `GIT_TERMINAL_PROMPT=0` のとき、401 の http のリモートへつなぐと、標準エラーは `fatal: unable to get password from user` だった(実測。`git_auth` に分類した)。URL に利用者・パスワード・クエリを入れたリモートの 401 では、git は `Authentication failed for '<url>'` を出し、パスワードは消すがクエリは残す(実測。acm の `mask_output` はクエリも伏せる。単体テストで確かめた)。
- `GIT_CEILING_DIRECTORIES` に toplevel の親を渡すと、中身の無い `.git` の下では git が上へ探さない(実測: ログが `not a git repository` になる。外すと上の作業ツリーを見つけた)。
- git は `\\?\` の形の HOME の下の設定を読まない(実測: Git 2.53 で「unknown error occurred while reading the configuration files」)。偽 HOME が `\\?\` の形でも、git には接頭辞を外したパスを渡す。
- git の trace2 の行き先(`trace2.normalTarget`)は、`GIT_CONFIG_GLOBAL` が指す設定からも読まれる(実測。e2e は、acm が偽 HOME で起動した git をこれで数える)。
- Codex の公式の CLI には、プラグインを 1 件ずつ更新するコマンドが無い(公式: developer-commands)。この PC の PATH に codex は無い(実測)。
- Claude Code のプラグインの版は、manifest の `version` が最優先(公式: loading.md「How Claude Code computes the version」)。`plugin list --json` に更新の印は無い(実測)。
- Copilot の CLI は、どのコマンドでも directory の marketplace のプラグインの写しを片付ける(段 1 の実測。段 3 の実測(Copilot 1.0.114・偽 HOME・手で置いた写し)では再現しなかったので、文は「片付けることがあります」に弱めた。「P5: 更新(段 3)」)。
- 推測のまま残したもの: `/` を含む ref の trees と raw の URL(acm は `[A-Za-z0-9._-]` 以外の ref を確かめない)、raw の未認証の上限の数値(GitHub は公表していない。既報: changelog 2025-05-08)、`check-attr --source` の最低の版(git 2.40 以上を求める理由)、`git status` が stat の変わったファイルに clean filter(LFS など)を走らせうること、`GCM_INTERACTIVE=never` のときに `CREATE_NO_WINDOW` の下で GCM が画面を出さないこと、ロックの skill の更新の後の `skills check -g` が最新と判定すること(tree の sha を書くので、そうなるはず)。

### ユーザーの判断(2026-11-28〜29)

| 問い | 答え(どの段で効くか) |
|---|---|
| P5 にどこまで入れるか | 段 1・2・3 と marketplace の段 M まで、このフェーズで全部。段ごとにゲートを通す |
| git にリンク先の実体を書き換えさせてよいか | よい。ただし早送りに限り、追跡しているファイルに変更が無いときだけ、フックは止め、確認の画面でそのことを言い、`reset --keep` で戻せる場合に限る(段 2) |
| プラグインの更新を公式の CLI にさせてよいか | よい。確認の画面で、持ち込まれるもの(フック・MCP・依存)・接続先・acm では戻せないことを先に見せる(段 3) |
| 手元で書き換えたファイルを上書きしてよいか | よい。錆色の注意で名前を見せたうえで上書きし、バックアップから戻せるようにする。手元で足したファイルと、上流で消えたのに手元で変えてあったファイルは消さない(段 1 で実装) |
| marketplace はどこまで扱うか | 表示に加えて、追加と削除も(公式の CLI で、確認の画面を通す。段 M) |

ほかの問いは、仕様の推奨をそのまま採った。主なもの: git で扱うのはリンク越しに読まれる skill だけにする。確認では `ls-remote` を使い、計画を作るときに `--refmap=` 付きの fetch をする。git のフックと fsmonitor は動かさない。追跡していないファイルは断る理由にしない。marketplace が承認を求めるコマンド(`shownCommand`)付きの更新は acm ではしない。`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` は測ってから決め、それまでは付けない。確認は押したときだけで、1 件ずつと全体の両方を用意し、結果は `updates.json` に置く。GitHub の取得分は 5 分間使い回す。無効の資産の「更新あり」は件数に入れない。状態の種類は増やさず `canCheck=false` で表す。手で打つコマンドを見せる。manifest の `kind` には `toggle` を書く。既定のテストでも隔離した本物の git を動かす。ロックファイルは `XDG_STATE_HOME` に従って探す。まとめて更新する操作は作らない。

### 親が決めたこと(仕様の点検から)

- **上流の名前でフォルダーの外へ書かせない**: 木の各要素は、区切りや NUL・`.` と `..`・空・制御文字・Windows で使えない文字と名前・末尾の点や空白・8.3 形式に見える名前を拒む。組み立てた絶対パスは、文字列の前方一致ではなく要素ごとの包含で正本の下にあると確かめ、作成・置き換え・削除の全部について、計画のときと適用の直前の 2 回行う。以前の版の木にも同じ検査をかける。`ensure_parent` と根の判定も要素ごとの包含に替え、その過程で `~/.acm` の判定が `~/.acm-x` も通していた古い不具合も直した。
- **テストから本物の HOME に届かせない**: `.git` を上へ探すときは、偽 HOME でも OS の本当のホームより手前で止め、偽 HOME ならその親(テストの一時フォルダー)より上を見ない。テスト用のリポジトリは偽 HOME の中に作り、探した場所を記録して、本物のプロフィールの `.git` を一度も見ないことを確かめる。e2e が自分で動かす git も環境を空にして隔離し、e2e の `PATH` に足すのは解決した Git の cmd フォルダーだけにして、本物の claude と copilot が見えないことをテストにする。
- **回数の上限の見分け**: 上限とみなすのは 429 と、残りが 0 か `retry-after` の付いた 403 だけにし、それ以外の 403 はただの 403 として扱う(`FetchError::RateLimited` に status・remaining・reset・retry_after を持たせた)。待つ時刻は reset、なければ retry-after、どちらもなければ 1 分(仕様にあった 15 分はやめた)。キャッシュの古い取得分を返すときも、元の失敗の種類を残す。
- **git に渡す環境**: 本物の HOME では acm の環境を引き継ぐ(利用者の autocrlf や認証の設定を活かすため)。ただし、呼び出し元のセッションが差し込みうる `GIT_CONFIG_PARAMETERS`・`GIT_CONFIG_COUNT`・`GIT_CONFIG_KEY_*`・`GIT_CONFIG_VALUE_*` と、守りを弱める `GIT_ALLOW_PROTOCOL`・`GIT_SSL_NO_VERIFY`・`GIT_CURL_VERBOSE` などは消す。`GIT_CONFIG_GLOBAL`・`GIT_CONFIG_SYSTEM`・`GIT_CONFIG_NOSYSTEM` は利用者の選んだ設定として残す(仕様では消す案だったが、取り消した)。`-c` の守り(`cli::GIT_SAFE_CONFIG`)に ext の禁止・askPass の無効化・submodule と commit-graph の抑止を足した。偽 HOME では環境を空にし、偽 HOME の `.gitconfig` だけを読ませる。
- **出力**: 上限で切れた git の出力からは答えを出さない。標準エラーと URL は伏せてから画面とログに渡し、記録には標準エラーを残さない。
- **戻す**: ロックファイルはその skill の 3 つの値だけを戻し、消した `commit` も元の並びに戻す(合否は「3 つが一致し、残りは順序まで同じ」)。空になったフォルダーは初版では消さない。戻す計画も正本のフォルダーを根として宣言する。戻した記録をさらに戻すときは更新の情報を引き継ぎ、題名を ×N と数える。
- **ロックの照合**: ロックの記録を結び付けるのは `~/.agents/skills` の直下の skill だけにし、キーは大文字小文字を変えずに持つ。小文字にして重なるキーがあれば、どちらの記録とも結び付けない。
- **ロックの skill の細部**: 上流で増えるパスに利用者のファイルが先にあれば、上書きの注意に入れる。大文字小文字だけの重なりは、手元にしか無い名前とも照らす。書いた後のロックファイルが厳密な JSON かを確かめる。3 つの値は伏せ字にしない。除外する名前の照合は大文字小文字を区別する。ロックファイルが 2 か所にあれば更新しない。tree の mode は `40000` として扱い、各段で検める。
- **サーバー**: `updates.json` に書くのは 1 つの Mutex を持ったときだけ。新しい失敗のコードは画面の型と HTTP の状態の対応にすべて載せ、通信の失敗は `fetch_failed` 1 つにまとめた。`ACM_TEST_GITHUB_BASE` は debug ビルドかつ `ACM_HOME` があるときだけ読む。メモリに置く更新の計画は、戻す計画も数えて 2 件・計 16MiB まで(常駐メモリは下で測った)。
- **文と画面**: 日時は文に埋めず ISO の欄で送り、画面が書く。詳細は `update==='available'` を見て、無効の資産の「更新あり」も出す。詳細の更新のボタンは普通のボタンにとどめ、主ボタンは確認の画面だけに置く。「未確認」は、状態不明を表す点線と紛れないよう、線を引かない薄墨にする。手で打つコマンドは方法ごとに組み、PowerShell でそのまま動くよう `$HOME` を使う。git の skill の出所は「git: <ホスト>/<パス>」と出す。プラグインに含まれるものは親の状態を映すだけで、黄色の数に入れない。全体の確認は途中で止められるようにする。
- **仕様が決めていなかった点**: ロックの `commit` は消す。`sourceType` を厳しく見るのは出所の表示にも当てはめ、`sourceType` の無い記録は「手動で配置」にした(スナップショットも作り直した。下の互換)。名前の変わる更新は、git では注意を出すだけ、ロックの skill では断る(ロックの skill は無効の印を名前で付けるので、名前が変わると印が外れるため)。計画を作るときの fetch は認める(段 2。「守り」の例外)。`--upload-pack` は、リモートが file:// か手元のパスのときだけ付ける(ssh の利用者が設定した uploadpack を上書きしないため)。

### 実装の要点(段 1)

- **走査**(`GET /api/assets`)は通信もプロセスの起動もしない。`update::method::annotate` が方法・確かめられるか・更新できるか・理由・手元の版・通信の予告・手で打つコマンドを決め、`update::state` が `updates.json` の記録を重ねる。記録には、確かめたときの手元の事実(ロックは (repo, ref) ごとの上流のフォルダーの sha、git は HEAD、プラグインは入っている版と `gitCommitSha`)を入れ、今と違えば重ねずに「未確認」へ戻す。24 時間より古い記録は `stale`。
- **状態**は今の 4 つのまま(`unknown`・`unchecked`・`available`・`latest`)。確かめる手段が無いものは `unchecked` に `canCheck=false` と理由を付ける。
- **git の探索**: リンク越しに読まれる skill の実体から、`.git` を属性だけで上へ探す(`scan/gitdir.rs`。最大 40 段、ネットワーク上の場所は見ない、フォルダーごとに結果を覚える)。HEAD は `.git/HEAD` → `refs/heads/<b>` → `packed-refs` の順に字面で読む。走査のたびに git は起動しない(`git status` が fsmonitor を動かし index を書くため)。
- **確認**(`POST /api/updates/check {assetIds?}`): ロックの skill は (repo, ref) ごとに trees を 1 回(5 分以内なら使い回し)。git は作業ツリーごとに 1 回、同時に 4 つまで(版・rev-parse・status・for-each-ref・`ls-remote --get-url`・`ls-remote --exit-code`・cat-file・rev-list。書き込みなし)。プラグインは手元の marketplace の写し(通信なし。写しの版が違えば「違う版があります」で、新しい版とは言わない)。`POST /api/updates/cancel` で、読み取りの合間に止める(確かめ終わった分は残す)。
- **計画**(`POST /api/update-plans {assetId}`): 仕様の 9 段(条件 → 上流の木 → 以前の木 → 項目の検査 → 木の組み立て直し → 手元との比較(生のバイト列と CRLF を LF に直したものの両方) → 変わる blob だけをコミットに固定して取得(同時に 4 本) → 新しい SKILL.md の name → Change を並べ、最後にロックファイル)。`Plan.kind` は `update`(manifest には `toggle`)、`dir_roots` は正本のフォルダー。
- **適用**は既存の `POST /api/plans/{id}/apply`。根の下でだけフォルダーを作れ、失敗して巻き戻すときは作ったフォルダーも取り除く。成功したら `updates.json` に記録し、画面に `notes` と `outcome`(版の前後)を返す。
- **戻す**: `update::restore::plan` が、ファイルは `file`/`absent` で、ロックファイルは 3 つの値だけを書き戻す計画を作る。以前の版の acm は、項目が `file`・`absent`・`Config` だけなので、ロックファイルを丸ごと戻す(既存の「その後の変更も消えます」の注意が出る)。

### 段 1 の審査で直したこと

- **計画の保持**: 更新の計画(と更新を戻す計画)は、作ることと保持することを更新の Mutex の下で 1 件ずつ行い、古い計画を捨てるのは新しい計画がファイルを持ち始める直前にした。すでに最新・回数の上限・接続できない・戻すものが無い、で断られた要求は、承認を待っている計画を捨てない(`update_api.rs` の `a_plan_that_fails_drops_no_held_plan`)。
- **コマンドの出力**: 画面に出す CLI と git の出力(`output_summary`)は、すべての URL を `mask_url` で伏せてから出す(段 2・3 の更新のコマンドも同じ道を通る)。
- **git の探索の天井**: ホームと偽 HOME の親は、書かれた形と解決した形(junction・リンク・8.3 を辿った形)の両方で比べる。プロフィールが junction 越しでも、そのホームの `.git` を見ない。偽 HOME の側も、一時フォルダーが 8.3 の形でも作業ツリーを見つける。
- **Copilot の directory の marketplace**: そこから入れたプラグインは確かめず(`canCheck=false`、理由を出す)、手で実行するコマンドも出さない(打つと写しが片付けられるため)。判定は探索の一覧と同じ関数(`update::plugins::is_copilot_directory_source`)。
- **CLI で更新した後の記録**: プラグインの記録は、一覧が照らすのと同じ指紋(Claude Code は `版@gitCommitSha`)で残す。入っている記録を読み直して作り、CLI の答えた版と食い違えば記録しない(段 3 で「最新」が出るように)。
- **GitHub の残りの回数**: 成功した答え(200・304)の `x-ratelimit-*` を、その答えごとに運ぶ(`FetchOutcome` の `rate`。共有の「最後の状態」は持たない)。残りが 10 回以下なら、確認の答えの `github` に入れる。
- **件数と鮮度**: 確認の答えの「更新あり」は、一覧と同じく無効の資産を数えない。絞り込みの帯の日時は、全体の確認を最後まで行った日時(`updates.json` の `lastFullCheck`)にした。開発用の代役も同じ規則にした。
- **手で実行するコマンド**: ロックファイルの版が 3 より古いときは出さない(skills ツールが空として読むため)。
- **文**: 計画のときの取得の失敗は 2 つの文にした。ロックファイルの書き換えの失敗の理由は小文字の句。1 ファイルの上限は MiB と書く。英語の用語を揃えた(戻す = restore、上流 = the source、数は数字、git は小文字)。更新の確認の画面のファイルの一覧の印は、上の数と同じ語(追加・変更・削除)。日時の title は年月日と時:分。`upstream_changed` を画面でも「確かめ直す」の対象にした(サーバーの `retryable` と同じ組)。
- **e2e の後片付け**: 止めた acm.exe が終わるのを待ってから、開いたままのファイルが閉じるまでやり直して一時フォルダーを消す(以前は待たずに消して、`%TEMP%` に `acm-e2e-*` が残っていた)。

### 互換(変わった文)

- 出所の欄(`sourceType` の無いロックの項目、または github.com の `sourceUrl` があっても `sourceType` が `github` でない項目): 「owner/repo」から「手動で配置」/ Placed manually(`source.manual`)に変わります。状態も「未確認」から「更新元不明」に変わります。
- 出所の欄(`~/.agents/skills` より下の入れ子の skill。例: `~/.agents/skills/x/y`): 名前が同じロックの項目の「owner/repo」を拾わなくなり、「手動で配置」/ Placed manually に変わります。
- 出所の欄(リンク越しに読まれ、実体が git の作業ツリーにある skill): 「手動で配置」/ Placed manually から「git: <host>/<path>」(訳さない)に変わります。
- 出所の欄(小文字にすると重なるキーがロックファイルにある skill): 片方の項目の「owner/repo」から「手動で配置」に変わります。新しい注意も出ます: 「ロックファイル({p})に、大文字と小文字だけが違う名前の記録が複数あるため、どの記録の skill か分かりません」/ “The lock file ({p}) has several entries whose names differ only in case, so acm cannot tell which one is this skill”
- fixture のスナップショットでは、以前からある文は 1 つも変わっていません。足したのは `updateInfo`・`updates` の欄と、新しい資産だけです。
- `help.stUpdate`: 「新しい版がある(更新の操作は次の版で使えます)」→「新しい版がある」/ “A newer version exists (updating arrives in the next version)” → “A newer version is available”
- `detail.updateNotYet` を消した: 「更新の操作は、次の版で使えるようになります。」/ “Updating arrives in the next version.”
- `detail.unchecked` を消した: 「更新はまだ確認していません」/ “Updates not checked yet”。代わりに「確認」の段の「未確認」/ “Not checked”。
- `detail.latestChecked` を消した: 「最新({date} に確認)」/ “Up to date (checked {date})”。代わりに「最新」/ “Up to date” と、「確認」の段の日時。
- 詳細の「更新を確認」/ “Check for updates” は、錠の付いた押せないボタンから、押せる普通のボタンになった。
- git の作業ツリーの skill の出所の列(画面): 「手動で配置」/ “Placed manually” → 「git: host/path」(サーバーが `updateInfo.method` を `git` で送るとき)。
- バックアップの記録: 更新の `manifest.json` は `kind` を `toggle`、`subject` を `{"type": "update", …}` で書く。以前の版の acm でも一覧に残る(題名は日本語の `title`)。以前の版の acm がロックの skill の更新を戻すと、ロックファイルを丸ごと戻す。以前の版の定義(`PlanKind{Toggle,Restore}`・`Role`・`BackupEntry`・`Subject::Restore`)をテストの中に写して、読めることを確かめている。

### 製品の上限

| 上限 | 値 | 由来 |
|---|---|---|
| 更新 1 件で変わるファイル | 300 件 | 自分で決めた値 |
| 1 ファイル | 5MiB | 探索の取得の上限(`market/net.rs`)と同じ |
| 計画が持つ前と後のバイト列 | 8MiB | 自分で決めた値 |
| 保持する更新の計画 | 2 件(合わせて 16MiB)。作るのは更新の Mutex の下で 1 件ずつ。3 件目がファイルを持ち始める直前に古いものから捨てる(その前に断られた計画は何も捨てない) | 常駐 30MB の目標から(下の実測) |
| フォルダーの深さ / パスの長さ | 8 段 / skill のフォルダーから 200 文字 | 推測: MAX_PATH の余裕 |
| git | 2.40 以上(`check-attr --source` のため。推測) | |
| 記録の古さ / 取得分の使い回し / 上限の既定の待ち | 24 時間 / 5 分 / 1 分 | 公式(1 分)・自分で決めた値 |
| `updates.json` | 256KiB を超える・壊れている・版が違うときは空として読む | 自分で決めた値 |
| 確認の画面の一覧 | `paths` と `kept` は 1 リストあたり 100 件、1 件のパスは 260 文字、文の中の取得元の名前は 160 文字 | 自分で決めた値(実測ではない) |
| git の確認 | 同時に 4 つ。コマンドごとの時間切れ(20 秒、ls-remote は 60 秒) | 仕様のまま |

### 測った数字(2026-11-29、この PC、実測)

- `GET /api/assets` の大きさ(core の fixture、63 資産): 日本語に射影したもの 34,508 バイト、両言語 38,623 バイト(1.119 倍。上限 1.5 倍)。release の acm.exe をこの fixture の偽 HOME で起動して取っても 38,623 バイト。f1d6030 の記録(元の fixture)は 26,275 / 28,351(1.079 倍)、走査を広げる前の fixture では 28,589 / 31,629(1.106 倍)だった。
- 走査時間(fixture 63 資産、release、50 回の平均、一時的なテストで測り、テストは消した): 10.72〜11.20 ms(最短 9.74 ms・最長 14.02 ms、3 回)。release の acm.exe で `GET /api/assets` を 30 回取った平均は 14.05〜16.27 ms(走査と HTTP を含む、3 回)。S の単位が変更の前後で測った値は、変更前 25.0 / 18.9 / 19.6 / 16.5 ms、変更後 14.1 / 18.4 / 19.7 / 15.6 ms で、誤差の範囲だった。
- fixture の全体の確認の回数(スナップショットの `updates`): `githubQueries` は 2(owner/repo@main と owner/repo@HEAD)、`gitRepos` は 0。
- 常駐メモリ(最適化した build、偽 HOME、2 回測定): 走査の後のワーキングセット 7,766,016〜7,794,688 B。最大の大きさの更新の計画を 2 件保持したとき、ワーキングセット 25,706,496〜25,735,168 B、プライベート 27,340,800〜27,467,776 B、ピーク 27,815,936〜27,820,032 B(2 件の `held_bytes` の合計は 16,720,000 B とロックファイルの分)。3 件目を作ったとき(作る前に 1 件捨てる)ワーキングセット 25,681,920〜25,755,648 B、ピーク 27,815,936〜27,844,608 B。作る前に捨てる処理を入れる前は、3 件目を作っている間のピークのワーキングセットが 37,638,144 B だった。30MB の目標に対しては、2 件を保持したときのワーキングセット約 25.7MB・ピーク約 27.8MB で内側に収まる。段 1 の審査で、捨てる時点を「作る前」から「新しい計画がファイルを持ち始める直前」(`before_holding`。ロックの skill は手元のフォルダーを読む前、戻す計画は最初の変更を持つ前)に移し、作ることと保持することを更新の Mutex の下に置いた(同時の要求で 3 件分がメモリに乗らないように)。ファイルを持つのはその時点より後なので、上の数字と同じ形になるはずだが、移した後は測り直していない。未解決: 探索を使った後の常駐(約 19MB、P3 の記録)が、この数字に足されるのか(探索の一覧と 2 件の計画を同時に持つと 30MB を超えうるか)は測っていない。
- release の acm.exe: 2,924,544 B。exe の中の文字列 `ACM_TEST_GITHUB_BASE` は release で 0 回、debug で 2 回(`grep -c -a`)。
- 依存: `sha1` 0.11.0 で Cargo.lock に 1 パッケージ(+12 行)。その依存(`cfg-if`・`cpufeatures`・`digest` 0.11.3)は既にあった(`cargo tree -p acm-core -i sha1`)。
- UI のビルド: `index-*.js` 225.86 kB(gzip 69.63 kB)、css 56.96 kB(gzip 9.47 kB)。画面の辞書は 339 → 455 項目(121 足して 5 消した。check-i18n で数えた)。check-i18n が確かめる開発用の `text()` の組は 79 個、test-problem は 14 → 20 件。
- テスト: `cargo test --workspace` は 37 個のテスト結果で 551 passed・0 failed・3 ignored。`update_lock.rs` 21 件(1.66〜2.64 秒)、`update_git.rs` 17 件(11〜17 秒。最長は黙るサーバーでの 3 秒の時間切れ)、`update_plugins.rs` 6 件、`update_restore.rs` 10 件、`i18n_update.rs` 10 件、`update_api.rs` 10 passed・1 ignored(常駐メモリの計測)、`english.rs` 7 件。e2e は 25 passed(44.0 秒。更新の 7 件を含む)。

### 残る弱点

| 弱点 | 状態 |
|---|---|
| skills ツールとの同時の書き込み | skills ツールはロックファイルを排他なしで書く。acm は置き換えの直前に読み直すが、重なる窓はゼロにならない。確認の画面に「skills CLI を同時に動かさないでください」と出す |
| 適用の間の新旧の混ざり | ファイル単位で置き換えるので、適用している数ミリ秒〜数百ミリ秒のあいだ、動いているハーネスが新旧の混ざった skill を読みうる。丸ごとの差し替えは、下位フォルダーを監視されると rename が拒まれる(審査の実測)ので採らなかった |
| 共有違反 | ハーネスやインデクサーがファイルを開いていて置き換えが 1 つでも失敗すると、全部を戻して失敗にする。どのくらいの頻度で起きるかは測っていない |
| 戻した後の空のフォルダー | 初版では消さない(更新で増えたフォルダーは空のまま残る。補足に出す) |
| `commit` を消すこと | acm で更新した後のロックには `commit` が無い。skills ツールの `check` が tree の sha で最新と判定するのは推測(公式のソースの読み) |
| Copilot の CLI と directory の marketplace | Copilot の CLI は、どのコマンドでも directory の marketplace のプラグインの写しを片付ける(段 1 の実測)。P4b のプラグインの切り替え(`copilot plugin disable|enable`)でも、ほかの directory の marketplace のプラグインが消えうる。段 3 の更新では、確認の画面で片付けうる写しを錆色で予告し、実行の後に消えていれば成功のうえで注意を出す(失敗にはしない)。段 3 の実測では再現しなかった(「P5: 更新(段 3)」) |
| GitHub の枠 | 未認証の 60 回/時を探索・更新の確認・skills ツールで分け合う。304 でも減る。残りの回数は、最後の確認で 10 回以下になったときと尽きたときだけ出す |
| 確認を止める | 止めるのは読み取りの合間。答えを待っている 1 件は、答えか時間切れまで待つ(e2e では 4 秒の遅い答えの後に止まった) |
| 手元の marketplace の写し | 写しが古いと、プラグインの「違う版」も「同じ版」も外れうる。だから「最新」とは言わない |
| 英文 | 段 1 の審査で直した: 計画のときの取得の失敗は「何が失敗したか」と「理由」を別の文にし(“acm could not get the file list from GitHub.” / “Could not connect.”)、ロックファイルをその場で書き換えられない理由は小文字の句にした(“not valid JSON”)。ほかの文の括弧の中の文は、まだ通して読んでいない |
| 実 HOME の 2 つ目のカナリア | 「更新を確認」を押すカナリアは通信して git も起動するので、利用者の許可を得てから別に行う(まだしていない) |
| 画面の点検 | `/impeccable audit` と web-design-guidelines の照合は、段 1 の後の審査で行う(`impeccable detect` は 0 件) |
| 段 1 の審査の残り W-1(計画の保持) | 親の判断で案 (a) を採った: ファイルのバイト列を持ち始めた後に失敗した更新の計画も、いちばん古い保持中の計画を捨てたままにする(まれで、利用者はその計画を作り直せる)。一時的に 3 件目を持つ案は、30MB の目標を破る(作っている間のピークのワーキングセット 37.6MB を実測)ので採らなかった |
| 段 2 で残ること | 段 2 で実装した。残りは下の「P5: 更新(段 2)」の「残る弱点」 |

## P5: 更新(段 2、2026-11)

段 2(P5c)は、リンク越しに読まれる skill の実体が git の作業ツリーにあるとき、その作業ツリーを git の早送りで更新し、`git reset --keep` で取り消す。確度の書き方は段 1 と同じ。

### 実装の要点

- **計画**(`update/git.rs` の `plan`): 確認と同じ読み取り(版・HEAD と枝・`status --no-optional-locks`・追跡先)で、未コミットの変更(`git_dirty` とファイルの一覧)・`index.lock`(`git_locked`)・分離 HEAD などを断る。`ls-remote` でリモートの先端を得てから `fetch --refmap= --no-tags --no-recurse-submodules --no-write-fetch-head --no-auto-maintenance`(リモートが file:// か手元のパスのときだけ `--upload-pack=git-upload-pack`)。取得したコミットが無ければ `remote_moved`(作り直せば通る)、早送りで届かなければ `git_diverged`。差分(`diff --raw`)で、gitlink(`git_gitlink`)・新しいシンボリックリンク(`git_symlink`)・LFS(`git_lfs`)・LFS のほかの filter(`git_filter`。`check-attr --source`、コマンドラインの長さで分けて呼ぶ)を断る。確認の画面のために、コミット(50 件まで)・変わるファイル・実行できる印の増減・フック・プログラムを動かす設定の名前と範囲・同じ作業ツリーで変わるほかの資産・資産の外のファイルの数を集める。`Plan.commands = [git merge --ff-only --no-overwrite-ignore --no-edit --no-stat <sha>]`、`changes = []`、`Expect::GitFastForward`。コマンドは `-C` ではなく、作業ツリーを作業フォルダー(`cwd`)にして動かす。
- **適用**(既存の `POST /api/plans/{id}/apply`。`engine::apply_cli`): 直前に `update::git::precheck` が、HEAD と枝が計画のとき と同じ・追跡しているファイルが綺麗・移る先のコミットがある、を確かめる(違えば `stale` で何も起動しない)。`index.lock` があれば `stale` ではなく `git_locked` で断る。バックアップは `manifest.json` だけ(`entries` は空、`subject.git` に記録)。早送りの後に `verify` が HEAD と枝を確かめ、追跡しているファイルの変更は注意(`notes`)にする。git の失敗は巻き戻さず、`cli_failed`(何も変わっていない・HEAD が動いた、で文を分ける)・`cli_timeout`(作業ツリーが途中のままで `index.lock` が残りうる。acm は何も直さない)・`verify_failed` で、写しの場所(元のコミットの記録)と git の出力を返す。成功したら `updates.json` に記録し、同じ作業ツリーの資産は確認し直さずに「最新」になる。
- **取り消し**(`update/restore.rs` の `git_tree`): 更新のバックアップ(と、偶数回戻した記録)は `reset --keep <前のコミット>`(`Expect::GitResetKeep`)、取り消しの記録(奇数回)は同じ早送りのやり直し。どちらも作業ツリーを読み直してから計画を作り、HEAD がその記録の置いたコミットで同じ枝にあることを求める。その後のコミット・ほかへの移動・枝の違い・コミットが無い・履歴の書き換え・`index.lock`・LFS と filter・戻すと変わるファイルの未コミットの変更と「触られた」ファイル・戻す所の追跡していないファイルは、理由を出して断る(`not_restorable`・`git_dirty`・`git_locked`・`git_lfs`・`git_filter`。どれも 422)。適用の結果には HEAD の前と後(`outcome`)を返す。
- **一覧とバックアップの一覧**: `GET /api/backups` は git の記録に `git: {toplevel, branch, from, to}`(その記録が HEAD を動かした向き。取り消しの記録は逆向き)を付ける。取り消しの後の一覧は「未確認」になる(記録は更新した後のコミットについてのもの。「指紋が違えば未確認」の規則どおり)。
- **画面**: 詳細は「git で更新する」(普通のボタン)と、確認の画面を開くと git が取得することの注意。確認の画面の git の段(枝・`abc1234..def5678` の範囲・コミットの題・作業ツリーの変わるファイル・同じ作業ツリーの資産・コマンドと作業フォルダー)。リンク先の実体の書き換え・取得済み・フック・設定・実行できる印の増減は、サーバーの中身の注意の文だけで出す(画面の側の同じ文は外した。二重に出ていた)。取り消しの計画はサーバーが更新の中身を付けないので、作業ツリーはコマンドの作業フォルダーから出す。主ボタンは「git で更新する」「git で戻す」「git で元に戻す」。

### 確かめた事実(Git 2.53.0.windows.2。空にした環境・一時 HOME・`GIT_CONFIG_NOSYSTEM=1`・一時の `GIT_CONFIG_GLOBAL` の、使い捨てのリポジトリで実測)

- `config -z --show-scope --get-all` の出力は `範囲\0値\0` の並び。フックの有無は、利用者の設定の `core.hooksPath`(acm の `-c` を除く)か `.git/hooks` を、acm がファイルの一覧で読んで決める。
- `-c core.hooksPath=/dev/null` の下の `rev-parse --git-path hooks/post-merge` は `/dev/null/post-merge` を返し、Git for Windows はドライブの無いこのパスを今のドライブの直下(`C:\dev\null\post-merge`)として読む。同じ形のパスを一時フォルダーに向けて置いた `post-merge.exe` は、acm と同じ引数の `merge` で起動した(段 2 の審査 W-2。`C:\dev\null` そのものには書いていない。`C:\` には Authenticated Users がフォルダーを作れる)。いまは acm の空のフォルダー(`~/.acm/no-hooks`、ドライブ付きの絶対パス)を渡す。
- `merge --ff-only --no-overwrite-ignore` は、無視したファイルか追跡していないファイルが更新の入れる場所にあると、終了コード 1 と `would be overwritten by merge` で止まり、何も変えない。
- `reset --keep`:
  - 戻す所に追跡していないファイルがあると、終了コード 128 と `Untracked working tree file ... would be overwritten by merge` で止まり、ファイルは残る。
  - 戻す所に無視したファイル(`.git/info/exclude`)があると、終了コード 0 で黙って上書きする。acm は計画のときに断り、適用の直前にもう一度確かめる。
  - 変わるファイルに手元の編集があると、終了コード 128 と `Entry ... not uptodate. Cannot merge.`。消すファイルにステージだけの変更があると、終了コード 128 と `would be overwritten by merge`。
  - 変えないファイルの手元の編集は残る(終了コード 0)。ステージした変更は、ステージから外れる。
  - 同じバイト列で書き直しただけのファイル(更新日時だけが変わったもの)は、`status --no-optional-locks --porcelain=v2` には出ないが、`diff-files --name-only` には出て、`reset --keep` は `not uptodate` で止まる。普通の `git status`(index を読み直す)の後なら通る。`diff-files` は `.git/index` の更新日時を変えなかった。acm はこのファイルを名前で示して断る(作業ツリーで `git status` をすると解ける)。
- テストの遅い smudge filter(シェルの組み込みだけ)は、1 ファイルの checkout に 1,421 ms かかり、中身を変えないことを、別の使い捨てのリポジトリで確かめた。
- `merge --ff-only` は、「触られた」だけのファイル(同じバイト列で更新日時だけが変わったもの。`diff-files` に出て `status` に出ない)では止まらず、終了コード 0 で早送りする(index を読み直してから比べるため。段 2 の審査で実測)。だから更新の計画には `diff-files` の確かめを足さない(取り消しの `reset --keep` だけが止まる)。
- 部分クローン(`clone --filter=blob:none`)では、確認の `cat-file -e <リモートのコミット>^{commit}` が、手元に無いコミットを promisor のリモートから勝手に取りに行き、`.git/objects/pack` に `pack-*.{idx,pack,promisor,rev}` を書いた。計画の後の `merge` も足りない blob を取りに行き、リモートに届かないと終了コード 128 で失敗した(段 2 の審査 I-1・C-1・C-2)。`GIT_NO_LAZY_FETCH=1` の下では、同じ `cat-file -e` は取りに行かずに 128 で答える。
- `fetch.bundleURI` があると、計画の `fetch` が先にバンドルを読み、`refs/bundles/*` を書いた(段 2 の審査 I-2)。`-c fetch.bundleURI=` を付けると書かない。
- `branch.<枝>.mergeOptions=--squash` の下の `merge --ff-only` は、作業ツリーと index を書き換えて HEAD を動かさなかった(`Squash commit -- not updating HEAD`。段 2 の審査 W-7)。`-c branch.<枝>.mergeOptions=` を付けると普通に早送りする。
- 作業ツリーの中のジャンクションの先(追跡していないジャンクションと、追跡しているフォルダーを置き換えたジャンクションの両方)に、`merge` はそのままファイルを書いた(段 2 の審査 W-3)。

### 親が決めたこと(段 2 の取り込み)

- **段 1 の審査の残り W-1**: 案 (a) を採った。ファイルのバイト列を持ち始めた後に失敗した更新の計画も、いちばん古い保持中の計画を捨てたままにする(まれで、利用者はその計画を作り直せる)。失敗するまで一時的に 3 件目を持つ案は、30MB の目標を破るので採らなかった(作っている間のピークのワーキングセット 37.6MB を実測。段 1 の「測った数字」)。
- **画面とサーバーの形のつなぎ**(取り込みのときに決めた): `UpdatePlanView.git` はサーバーの形(toplevel・branch・remote・host・config・hooks の名前の列)にし、types.ts の `UpdatePlanView` の中に書いた(`i18n_update.rs` が両向きで同じ鍵を確かめる)。`affectedAssets` は、更新する資産を除いたほかの資産の id にした(画面が一覧から名前を引く。以前のサーバーは自分を含む名前を送っていた)。取り消しの適用の結果にも `outcome` を返す(画面の「変わったこと」)。git の失敗の写しの場所は、画面が「元のコミットの記録は {dir} にあります。」に言い換える(サーバーの外部のコマンドの文は「書き換える前の設定は…」のまま)。

### 段 2 の審査で直したこと(2026-11)

- **フック**(W-2): `core.hooksPath` は `/dev/null` をやめ、acm が作る空のフォルダー `~/.acm/no-hooks`(`Paths::git_no_hooks_dir`。ドライブ付きの絶対パス)にした。git を起動する前に毎回、それが空のフォルダーでリンクでないことを確かめ、違えば git を起動しない(`git_failed` と「フックを探させる acm の空のフォルダー(~/.acm/no-hooks)が空のフォルダーではないため…」)。画面のコマンドでは `~` の形で見せる(`display::view`)。
- **部分クローン**(I-1・C-1・C-2): `.git/config` の `remote.*.promisor`・`partialclonefilter`・`extensions.partialClone`、または `objects/pack/*.promisor` で見分け(`scan::gitdir::is_partial_clone`。git は起動しない)、確認も更新もしない(理由を出し、手で実行するコマンドは出す)。git には読むときも書くときも `GIT_NO_LAZY_FETCH=1` を渡す(Git 2.45 以上。`include` の先の設定で見分けられないときの備え)。
- **取り消しで上書きしないこと**(W-1・W-5): 戻す所の追跡していないファイルは、どんな名前でも確かめる(以前は `~` と数字の名前などを確かめずに通していた)。同じ取り消しで消える追跡しているファイル(ファイルがフォルダーになった・フォルダーがファイルになった・大文字と小文字だけの名前の変更)は、邪魔とは数えない。フォルダーがファイルに戻るときは、そのフォルダーの中に消えるファイルのほかが無いことを確かめる。
- **リンクの先に書かないこと**(W-3): 更新・取り消し・やり直しの計画と適用の直前に、書き換える・足す・消すファイルへの途中のフォルダーがリンクかジャンクションなら断る(名前を並べる)。
- **大文字と小文字だけが違う名前**(W-4): 更新の先のコミットで、ファイルを足すフォルダー(とその上)の名前を `ls-tree` で読み、大文字と小文字だけが違う 2 つがあれば断る(`not_updatable`、2 つの名前を並べる)。
- **作業ツリーの境**(W-6): 取り消し・やり直しの計画と、適用の直前(両方の向き)にも、作業ツリーが acm やハーネスの置き場所を含まないことを確かめる(`method::toplevel_holds`)。
- **枝の mergeOptions**(W-7)・**バンドルの一覧**(I-2)・**署名の確かめ**(C-4): 早送りに `-c branch.<枝>.mergeOptions=`、計画の取得に `-c fetch.bundleURI=` を付けた。開示する設定に `fetch.bundleuri`・`merge.verifysignatures`・`gpg.*program` を足した。
- **共有フォルダーの上のリモート**(C-3): UNC のパス・`file://server/…`・ネットワークドライブは、そのサーバー(ドライブは `Z:`)への通信として、確認の画面の「通信」の段と詳細の通信の予告に出す。`--upload-pack=git-upload-pack` はこれまでどおり付ける(git はパスとして読むため)。
- **手元がリモートより先**(A2 の報告): 計画は `git_diverged` ではなく `git_ahead` で断る。
- **取り消しを断るときのファイル**(EW2 の報告): `WriteError::Refused` に `paths` を足し、取り消しの未コミットの変更・触られたファイル・戻す所のファイル・LFS・filter・リンクは、文の中ではなく別の欄に並べる。
- **git の出力**(U-3): 画面に出すコマンドの出力の最後の 8 行は、`' / '` でつながず改行のまま送る。
- **手で実行するコマンド**(U-4): git の作業ツリーでは、それが通るときだけ出す(分離 HEAD・git が無い・作業ツリーが acm やハーネスの置き場所を含むときは出さない)。
- **画面**: やり直し(取り消しの記録から戻す早送り)の確認の画面の「書き換えるもの」に「作業ツリー(…)を、更新の後のコミットへもう一度早送りします。」を出し、早送りの注意(`merge --ff-only` だけ)も出す。中身の無い「書き換えるもの」の見出しは出さない(U-1)。バックアップの一覧の git の記録の下に、戻せる条件を出す(`git.restoreBy` が `reset` か `merge`。C-5)。開発用の合成データを本物の答えに合わせた(U-8)。英語の言い回しを揃えた(U-7)。
- **測った確かめ**: `merge --ff-only` は「触られた」だけのファイルで止まらない(上の「確かめた事実」)ので、更新の計画には `diff-files` の確かめを足さない。

### 互換(変わった文)

- 段 2 の審査で変えた文(英語。日本語は括弧の位置だけ変えたもの以外は同じ): `rewrites_link_target` “… It affects every harness that reads it”(“This reaches …” から)、`untracked_in_the_way` “Untracked files are where the update adds files with the same names; git stops without overwriting them: {list}”、`config` “git follows these settings, which can start programs or send it elsewhere (their values are not shown): {list}”(日本語も「(値は出しません)」を前に移した)、`reset_blocked` “… because files it would change have local changes (uncommitted, staged or untracked), or git sees them as touched. Nothing changed”、`git::code_text(GitDiverged)` と画面の `cf.err.gitDiverged` “acm cannot fast-forward it because the histories have diverged”。`git_restore` の `dirty_undo`・`touched`・`dirty_redo`・`in_the_way`・`lfs`・`filter` は末尾の `: {list}` を外した(ファイルは `paths` で別に送る)。新しい文: `reason::git_partial`、計画の `Skip::Partial`、`git_plan::refused(GitAhead)`・`toplevel_holds`・`case_only`・`through_links`・`no_hooks_folder`、`git_restore::toplevel_holds`・`through_links`、画面の `cf.gitRedo`・`cf.gitRedoNoPath`・`bk.gitUndo`・`bk.gitRedo`。
- 詳細(git の作業ツリーの skill): `canApply` が真になり、理由(「この方法の更新には、acm はまだ対応していません」/ “acm does not support updates of this kind yet”)と手で実行するコマンドが出なくなった(acm が更新できる間)。
- 確認が未コミットの変更・`index.lock`・履歴の分かれを記録した後の `POST /api/update-plans` は、以前の `not_updatable`(一覧の理由の文)ではなく、git の計画のコード(`git_dirty` とファイルの一覧・`git_locked`・`git_diverged`)とその文で答える。作業ツリーが綺麗に戻っていれば計画を作る。新しい文は無い。
- 新しいサーバーの文(日本語と英語。`crates/core/src/text/update.rs`):
  - `reason::git_path_not_unicode`: 「作業ツリーのパスに git へそのまま渡せない文字があるため、acm では更新できません」/ “acm cannot update it because the path of its working tree holds characters acm cannot pass to git as they are”
  - `already_latest`(`lock.rs` から移した。文は同じ): 「すでに最新です」/ “It is already up to date”
  - `git_plan::refused`(`GitSymlink`・`GitGitlink`・`GitLfs`・`GitFilter`・`RemoteMoved`・`TooLarge`)、`path_too_long`、`not_in_tree`、`name_not_unicode`
  - 確認の画面の注意(`git_plan`): `rewrites_link_target`・`fetched`・`fetched_what`・`hooks`・`config`・`renamed`・`removes_skill`・`gains_exec`・`loses_exec`・`more_executables`(1 件と n 件)・`untracked_in_the_way`・`names`(「{list} ほか {n} 件」/ “{list} and {n} more”)
  - 適用の直前と後・時間切れ(`git_plan`): `unreadable`・`merge_blocked`・`command_failed_unchanged`・`command_failed_moved`・`head_elsewhere`・`branch_elsewhere`・`left_partway`・`dirty_after`(1 件と n 件)・`not_a_plan_of_acm`
  - `git_plan::reset_blocked`: 「変わるファイルに手元の変更(未コミットの変更・ステージした変更・追跡していないファイル)があるか、git がそのファイルを触られたものと見ているため、git は取り消さずに止まりました。何も変わっていません」/ “git stopped without undoing the update because files it would change have changes of yours (uncommitted or staged changes, or files that are not tracked), or git sees them as touched. Nothing changed”
  - 計画の `Skip` の文(`git.rs` の中): 「HEAD を読めないため、acm では更新できません」/ “acm cannot update it because it cannot read HEAD”、「reftable の形式で持つリポジトリのため、acm では更新できません(HEAD を読めません)」/ “acm cannot update it because the repository keeps its refs as a reftable, which acm does not read”、「.git がフォルダーではない(サブモジュールか worktree の)ため、acm では更新できません」/ “acm cannot update it because its .git is not a folder (a submodule or a worktree)”、「作業ツリーがホームフォルダーか、その上にあるため、acm では更新できません」/ “acm cannot update it because its working tree is the home folder or above it”
  - 取り消し(`git_restore`。英語): `no_record` “acm cannot restore it because the record of the backup does not say where the git update was”、`tree_gone(p)` “acm cannot restore it because the working tree {p} is gone”、`locked` “acm does not restore it because another git process is running (.git/index.lock exists)”、`other_branch(p, branch)` “acm cannot restore it because HEAD of {p} is not on the branch “{branch}” any more”、`commits_after(head)` “acm cannot restore it because commits were added to the branch after this backup (HEAD is at {head})”、`moved(p, head, want)` “acm cannot restore it because HEAD of {p} is at {head}, not at {want} where this backup left it”、`commit_gone(sha)` “acm cannot restore it because the commit it goes to ({sha}) is not in the repository any more”、`not_in_history` “acm cannot restore it because the commit from before the update is not in the history of the one after it (the history seems to have been rewritten)”、`dirty_undo(list)` “acm does not restore it because files the undo changes have uncommitted changes (git reset --keep would stop there): {list}”、`touched(list)` “acm does not restore it because git sees files the undo changes as touched since it last looked at them (their contents may be the same, but git reset --keep would stop there; a git status in the working tree makes git look again): {list}”、`dirty_redo(list)` “acm does not restore it because tracked files have uncommitted changes (acm fast-forwards only while tracked files are clean): {list}”、`in_the_way(list)` “acm does not restore it because files that are not tracked are where the undo puts files back (git would overwrite ignored ones): {list}”、`lfs(list)` と `filter(list)` “acm does not restore it because files it writes back are Git LFS files: {list}” / “… use a git filter other than LFS, which would run a program when they are checked out: {list}”、`undo_moves(branch, head, target)` “git reset --keep moves HEAD of the branch “{branch}” back from {head} to {target}. The commits of the update leave the branch; git’s reflog keeps them”、`redo_moves(branch, head, target)` “git fast-forwards the branch “{branch}” from {head} to {target} again (the commits are here already, so no network is used)”、`files(list)` “Files that change: {list}”、`others_stay` “Uncommitted changes in other files stay in the working tree (staged changes become unstaged)”
- 画面の辞書(`ui/src/lib/i18n.svelte.ts`。日本語と英語を同時に直した):
  - `help.upd.netBody`: git が接続するのは、確認するときと、git の更新の確認の画面を開いたとき、と書いた。
  - `help.upd.undoBody`: 「git の作業ツリーとプラグインは acm ではまだ更新しません」→ git の更新は `git reset --keep` で元のコミットへ戻せる(条件つき)、プラグインはまだ、に変えた。
  - 「見方」に段を足した: `help.upd.git` / `help.upd.gitBody`(「git で更新するとき」/ “Updating with git”)。「更新」の段は 5 項目から 6 項目になった。
  - 戻す計画(restore・undo)を作れないときの見出し: 「この切り替えはできません」/ “This cannot be switched” から `cf.planFailedRestore`「この変更の前には戻せません」/ “This change cannot be restored” に変えた(切り替えは変えていない)。
  - git の計画を適用した後の状態の文: `cf.doneBackup`「元のファイルは {dir} に写してあります。」の代わりに `cf.doneGit`「元のコミットの記録は {dir} にあります。」/ “The record of the previous commit is in {dir}.”。git の失敗の写しの場所も同じ文。
  - git の失敗の出力の見出し: 「CLI の出力」の代わりに `cf.gitOutput`「git の出力」/ “git output”(プラグインの CLI は「CLI の出力」のまま)。
  - git の記録から戻すときの見出しの下の文: `cf.restoreSubGit`「{date} の変更({title})の前のコミットへ、作業ツリーを戻します。」
  - 詳細の更新のボタンの下の文: git のときは `detail.updateNoteGit`(確認の画面を開くと git がコミットを取得し、.git にオブジェクトだけを書く)。
  - git の更新を開くときの仮の題名 `cf.titleGitUpdate`「「{name}」のリポジトリを git で更新する」(サーバーの題名と同じ形)と、読み込み中の文 `cf.loadingGitUpdate`。
  - 主ボタン: `cf.doGitRestore`「git で戻す」/ “Restore with git”、`cf.doGitUndo`「git で元に戻す」/ “Undo with git”。
  - 失敗の描き方: 写しの場所のある `verify_failed` は、`cf.err.verify`「…すべて元に戻しました。」ではなく、サーバーの行と state を出す。git の断る理由(dirty・diverged・locked・auth・shallow・lfs・gitlink・symlink・filter)で行が無いときは、まとめた `cf.err.git` の代わりにコードごとの文(`cf.err.git*`)を出す。
  - 辞書は 458 → 491 項目(U2 で 45 足し、取り込みで、サーバーの中身の注意と重なる 12 項目を外した)。

### 測った数字(2026-11-29、この PC、実測)

- `update_git.rs` は 32 件で 40〜53 秒(3 秒の時間切れのテストがいちばん長い)。`update_api.rs` のテスト 18 件(git の 4 件を含む)は 29.87 秒、`english.rs` 8 件は 33.13 秒(どれも本物の git)。
- `check-attr` を分けて呼ぶテスト: 402 個のパスを、コマンドラインの上限 4000 文字で 3 回以上に分けて呼んだ(ログの行で確かめた)。
- e2e は 28 件(git の更新の 3 件を含む)。git の 1 件(確認 → 確認の画面 → 早送り → バックアップから取り消し)は約 10 秒。

### 残る弱点

| 弱点 | 状態 |
|---|---|
| 計画のときの取得 | 確認より前に `.git/objects` へオブジェクトを書く(利用者が「git で更新する」を押した時点。ボタンの下と確認の画面で予告する)。途中で止まると `tmp_pack_*` が残りうる |
| 時間切れ | 早送りや取り消しを時間切れで止めると、作業ツリーが途中の状態のままで `index.lock` が残りうる。acm は消さず、何も直さない(リポジトリの場所と状態を出す) |
| `index.lock` の扱い | 適用の直前に `index.lock` があると、`stale` ではなく `git_locked`(422)で断る。「確かめ直す」は出ない(ほかの git が終わってから、もう一度押す) |
| 取り消しの「触られた」ファイル | 中身が同じで更新日時だけが変わったファイルは、`reset --keep` が止めるので先に断る。`status` には出ないので、利用者には分かりにくい(作業ツリーで `git status` をすると解ける、と文に書いた) |
| 取り消しの断る理由のファイル | 取り消しの `git_dirty` などは、ファイルの名前を文の中に並べる(`Problem.paths` には入れない。`WriteError::Refused` がパスを持たないため。分けるなら engine.rs の変更が要る) |
| 取り消しの後の一覧 | 「未確認」になる(記録は更新した後のコミットについてのもの)。もう一度確かめると「更新あり」に戻る |
| 失敗した記録の範囲 | git が止めた更新のバックアップの記録にも、計画した範囲(前..後)が出る(状態は「失敗」で、HEAD は動いていない) |
| 手元がリモートより先 | 計画は `git_ahead` ではなく `git_diverged`(履歴が分かれているため、早送りできません)で断る。一覧が「最新」なので、画面からは計画を求めない |
| 英語の検査 | `reset_blocked`(取り消しを git が止めた)は、文の単体の検査だけで、HTTP の英語の検査(`english.rs`)では通していない(適用の直前の検査の後に「触る」必要があるため) |
| 画面の失敗の描き分けのテストの本文 | `ui/scripts/test-problem.mjs` の git の本文(symlink・filter・lfs・gitlink・shallow・git の verify_failed と stale)は手で書いた形で、acm.exe から取り直していない |
| 時間に依る既存のテスト | `crates/app/tests/server.rs` の `authenticated_requests_postpone_idle_shutdown`(600ms のアイドル、200ms ごとの要求)が、負荷の高いときに 1 回落ちた。余裕を広げるかは未定 |
| 実 HOME の git の更新 | 実 HOME での「更新を確認」と git の更新のカナリアは、通信して利用者のリポジトリを書き換えるので、利用者の許可を得てから別に行う(まだしていない) |
| 画面の点検 | `/impeccable audit` と web-design-guidelines の照合は、段 2 の審査で行う |

## P5: 更新(段 3、2026-11)

段 3(P5d)は、Claude Code と Copilot のプラグインを公式の CLI の `plugin update` に更新させる。acm は設定ファイルを書かない。計画では、CLI が書き換えると予想するもの・新しい版が持ち込みうるもの・接続先・acm では戻せないことを見せ、実行の後に記録を確かめ、巻き戻さない(段 1 の「ユーザーの判断」の表の、プラグインの更新の行)。確度の書き方は段 1 と同じ。

### 実装の要点

- **計画**(`update/plugins.rs` の `plan`。ファイルを読むだけで、通信も CLI の起動もしない): 条件は、CLI が見つかり書く場所が acm の読む場所であること(`CliState::Ready`。`CLAUDE_CONFIG_DIR`・`COPILOT_HOME` で動いていれば断る)・user の範囲・marketplace から入れた(Copilot は直接導入と directory の marketplace を除く)・キーが `valid_plugin_key` に通る・入っている版が分かる(無ければ新しい理由 `reason::plugin_no_version`)。`Plan.commands = [plugin update]`、`changes = []`、`kept` は Claude Code が `installed_plugins.json` と `settings.json`、Copilot が `settings.json` とそのプラグインの `plugin.json`。`Expect::PluginUpdate` は計画のときの記録の指紋(`record`。Claude Code は user の項目の JSON、Copilot は `plugin.json` のバイト列の SHA-256)を持つ。引数は `claude plugin update <名前@mkt> --scope user --json` と `copilot plugin update <名前@mkt>` で、`-y` も `--accept-command` も付けない(段 1 の「ユーザーの判断」で推奨を採ったもの)。作業フォルダーは `~/.acm/run`、時間切れは 300 秒。
- **確認の画面の形**(`UpdatePlanView.plugin`): `{harness, key, predicted: Text[], brings: {known, hooks, mcpServers, mcpUnnamed?, lspServers, lspUnnamed?, dependencies, bin}, copySame?, settings, cleanupMarkets: string[], cleanup: string[], cleanupMore?, cleanupEntries: string[], cleanupEntriesMore?}`(`copySame` 以降は審査の後に足した。下の「審査の後に直したこと」)。`brings` は手元の marketplace の写しの中のプラグインのフォルダー(manifest の `hooks`・`mcpServers`・`lspServers`・`dependencies`・`bin` と、既定の置き場所のファイル)から読み、写しに無ければ `known: false`。`cleanup` は Copilot の `installed-plugins` の、directory の marketplace の写し(フォルダーの事実から作る)。`to` は写しの版が手元と違うときだけ入れ、それ以外は空(画面は「CLI が決めます」)。`network` は marketplace の取得元のホスト(npm の取得元なら registry)、Claude Code は `api.anthropic.com`、Copilot は `github.com`。読めない取得元は、中身の注意に「acm はその接続先を読めませんでした」と出す。
- **直前の確かめ**(`precheck`): コマンドが acm の作った形のままか(プログラム・引数・作業フォルダー・設定ファイルの場所)、CLI の書く場所が変わっていないか、`~/.acm/run` が acm の空のフォルダーか(無ければ作る。リンクだったり中身があったりすれば CLI を起動しない)、記録の指紋が計画のときと同じか(違えば `stale`)。Copilot では、その marketplace が directory になっていないかも見る。
- **実行の後**(`verify`): Claude Code は出力の最後の行の JSON を読む。`shownCommand` があれば `cli_refused_command`(422)、`outcome: failed` は `failureCode` を文に入れた `cli_failed`、JSON が無い・知らない答えは `cli_unexpected`。`updated` は `installed_plugins.json` のその項目の版が答えの新しい版になり、`installPath` のフォルダーがあることを確かめ、ほかの項目・ほかの範囲の記録・`enabledPlugins` が変わっていれば `cli_unexpected`。`up_to_date` と `skipped`(理由は補足。URL とユーザーのフォルダーは伏せる)は成功。Copilot は JSON で答えないので、終了コード 0・`plugin.json` の版・`enabledPlugins`(directory の marketplace の項目が外れたのは注意)を確かめ、「already at latest」の文で「すでに最新」を見分ける。directory の marketplace の写しが消えていれば注意、ほかのプラグインの写しが消えていても注意。どれも巻き戻さない。`~/.acm/run` にファイルが残っていれば注意。
- **環境**: acm が起動する `claude` には `DISABLE_TELEMETRY=1` と `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` を付ける(切り替えにも。`update::env_for` と `update::CLAUDE_ENV`。後者は審査の後に親が決めて足した)。偽 HOME では `GH_CONFIG_DIR` も偽 HOME に向ける(Copilot が `gh` を起動するため)。
- **サーバー**: ほかの更新と同じ経路を通る(更新の計画の保持は 2 件・書き込みのロック・接続が切れても最後まで動く・成功したら `updates.json` に CLI の答えの記録)。`GET /api/backups` に `kept`(記録のためだけの写し。`files` は空)を足した。CLI の更新のバックアップは `restorable: false` と理由で、戻す計画は 422 `not_restorable`。
- **画面**: 詳細は、CLI に更新させられるプラグインなら最初から「CLI で更新する」(普通のボタン)と、「確認の画面で、実行するコマンドと、持ち込まれうるもの・接続先を先に見せます。」(確かめていなければ「すでに最新なら、CLI は何も変えません。」も)。確認の画面の CLI の段は DESIGN.md のとおり。結果は「更新した(版の前 → 後)」「すでに最新でした」「CLI は更新しませんでした(理由は補足)」を描き分け、「元に戻す」は出さない。失敗の写しの場所と結果の状態の文は「CLI が書き換える前のファイルの写しは {dir} にあります(acm ではこの更新を戻せません)。」。`cli_refused_command` には「acm はそのコマンドを承認しません。中身を確かめてから、ターミナルで自分で更新してください。」を足す。バックアップの一覧は `kept` を見出し付きで並べ、「この変更の前に戻す」を押せない形にして理由を出す。

### 確かめた事実(Claude Code 2.1.310、Copilot CLI 1.0.114(npm のローダーは 1.0.18)。`crates/core/tests/cli_real.rs` を `ACM_TEST_REAL_CLI=1` で、偽 HOME とこの PC のフォルダーの marketplace で動かした実測。測ったのは段 3 の P2 の単位)

- 測り方: テストのプロセスの木(親のプロセス ID)の TCP の表を約 15ms ごとに読む道具で、cli_real の通しの 3 回と単体の実行の間を見た。偽 HOME はどれも新しい一時フォルダーの下。gh は「呼ばれたことを記録して何も返さない」代役を `PATH` の先頭に置き、本物の gh のフォルダーは `PATH` から外した(外せなければテストを飛ばす)。偽 HOME 全体のハッシュを前後で取った。
- Claude Code の `plugin update --scope user --json` は、何も付けない・`DISABLE_TELEMETRY=1`・`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` の 3 通りで 3 回ずつ、どれも終了コード 0 で通った。`plugin disable`・`plugin enable`(`--json`)も 3 通りとも通り、`enabledPlugins` が変わった。1 つのコマンドは 0.2〜0.5 秒、acm の計画・直前の確かめ・CLI・確かめ・記録の全体は 0.3 秒。
- Claude Code の答え(代役に写した): 更新したときは `{"command":"update","outcome":"ok","plugin":…,"pluginId":…,"scope":"user","message":…,"updateOutcome":"updated","oldVersion":"1.0.0","newVersion":"1.1.0"}` と終了コード 0。すでに最新のときは同じ形で `oldVersion` と `newVersion` が同じで終了コード 0。入っていないプラグインは `"outcome":"failed","failureCode":"not_found"` と終了コード 1、標準エラーに `× Failed to update plugin …`。
- Claude Code の通信: `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` を付けない `claude` の 50 回中 49 回(`DISABLE_TELEMETRY=1` を付けた回はすべて)で、160.79.104.10:443 か [2607:6bc0::10]:443 への TCP が見えた。付けた 9 回では 0 回。DNS のキャッシュにこのアドレスの名前は無かった(`api.anthropic.com` のアドレスと見ているのは推測)。`claude.exe` は `reg.exe` も起動した(最後の通しで 11 回。CLI がレジストリを読むもの)。
- Claude Code が書いたもの: 更新は `plugins/cache/<mkt>/<name>/<新しい版>/**`・前の版の `.orphaned_at`・`installed_plugins.json` だけ。`disable` は `settings.json`、`enable` は `settings.json` と `~/.claude/.claude.json`。準備の `marketplace add` は `.claude.json`・`backups/.claude.json.backup.<日時>`・`known_marketplaces.json`・`marketplaces/`・`settings.json`(「user の設定で宣言した」の記録)、`install` は `cache/**`・`installed_plugins.json`・`.claude.json`・`settings.json`。どの変更も `~/.claude` の下(と acm 自身の `~/.acm/backups`)で、`~/.acm/run` は空のままだった。偽 HOME を git の作業ツリーにしても、記録の範囲は user のままで、`.claude/settings.local.json` はできなかった。
- Copilot: 最初の起動で、自分のパッケージ(367 個のパス)を偽 HOME の `%LOCALAPPDATA%/copilot/pkg/win32-x64/1.0.114` に展開した(1.1〜2.8 秒。TCP は見えなかった)。その後のコマンドは 0.5〜0.9 秒、acm の更新は 1.0〜1.2 秒。`plugin marketplace add file:///…` は通らない(作業フォルダーの下のパスとして読む)。手で書いた git の marketplace の記録(`{"source":"git","url":"file:///…"}`)では、入れることも更新もできた。
- Copilot の出力: `Plugin "probe-plugin@gitmkt" updated successfully (v0.1.0 → v0.2.0).` と終了コード 0、すでに最新は `(v0.2.0, already at latest).` と終了コード 0、入っていないものは終了コード 1 と標準エラーの `Failed to update plugin: Plugin "nope@gitmkt" is not installed`。directory の marketplace から入れると「その場で読み込み、何も写さない」と言い、`settings.json` だけを書いた。
- Copilot の更新が書いたもの: `installed-plugins/<m>/<p>/plugin.json`、`~/.copilot/config.json`、偽 HOME の `%LOCALAPPDATA%/copilot/marketplaces/url+gitmkt-<ハッシュ>/**` への git の取得(objects・FETCH_HEAD・HEAD・index・logs・marketplace のファイル)、`marketplaces/freshness.json`、`~/.copilot/logs/**`、`TEMP` の `node-compile-cache/**`。切り替えは `config.json` と `settings.json`。どの変更も `~/.copilot`・偽 HOME の `%LOCALAPPDATA%/copilot`・テストの `TEMP`・gh の代役の記録の中だった。
- Copilot が起動したもの: `git.exe`・`sh.exe`・`git-upload-pack.exe`(file:// のため)と、`gh auth token --hostname github.com`(本体のテストで 31 回、git の作業ツリーのテストで 12 回)。gh にトークンの変数は届かず、`GH_CONFIG_DIR` は偽 HOME の中だった。GitHub にサインインしていない偽 HOME では、copilot・node・gh・git のどのプロセスからも TCP は見えなかった(3 回)。サインインしているときは測っていない。
- url の取得元のプラグイン(Claude Code。審査の後に足した `real_claude_cli_updates_a_plugin_from_a_git_url` を、段 3 の審査の後に親が 1 回走らせた): marketplace の項目が `{"source":"url","url":"file:///<一時の git リポジトリ>"}` のプラグインを入れ、上流にコミットを足して `plugin update --scope user --json` を動かすと、`"updateOutcome":"updated","oldVersion":"1.0.0","newVersion":"1.1.0"` と終了コード 0 で、`installed_plugins.json` の記録は `version` が `1.1.0`、`installPath` が `cache/urlmkt/gdemo/1.1.0`、`gitCommitSha` が新しいコミットになった(記録の版は `newVersion` と同じ)。続けて acm の計画と適用で `1.1.0` → `1.2.0` に更新でき、もう一度動かすと「すでに最新」(`up_to_date`)だった。どの実行も `DISABLE_TELEMETRY=1` と `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` 付きで、1 回 0.8〜0.9 秒。
- Copilot の片付け: `installed-plugins/dirmkt/dplug` に手で置いた写し(`config.json` に記録の無いもの)は、`copilot plugin list --json`・`plugin update`・acm の更新・切り替えのどれでも消えなかった(1.0.114)。段 1 の報告(どのコマンドでも片付ける)は、この条件では再現しなかった。acm は確認の画面の予告を「片付けることがあります」にし、消えたときの注意は残した。

### 決めたこと

- **遠隔計測**(親が決めたこと): acm が起動する `claude` には、P4b の切り替えと段 3 の更新の両方で `DISABLE_TELEMETRY=1` を付けた(段 M も同じ関数を通す)。cli_real で、切り替えと更新のどのコマンドも付けたまま通ったので、外したコマンドは無い。段 M の `marketplace add`・`remove` は段 M で測った(下の「段 M」)。付けても Anthropic への接続は止まらなかった(上の実測)。
- **`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`**(段 1 の「ユーザーの判断」で「測ってから決める」としたもの): 測った。更新・`enable`・`disable` はどれも通り、9 回とも接続が見えなかった。この実測を受けて、審査の後に親が「付ける」と決めた(下の「審査の後に直したこと」)。
- **画面とサーバーの形のつなぎ**(段 3 の取り込み):
  - 持ち込みうるもの(`brings`)と Copilot が片付けうる写し(`cleanup`)は、画面が `plugin` から言う。サーバーの中身の注意からは同じ内容の文(写しで読んだ持ち込むもの・前もって分からない・持ち込むものが無い・片付けうる写し・片付けうる写しが無い、とその部品)を外した(二重に出ていた)。中身の注意に残るのは、承認を求められたら止めること(Claude Code)と、取得元を読めなかったこと。
  - 画面の「-y も --accept-command も付けず、承認しない」の注記(実行するコマンドの段)は外し、サーバーの中身の注意の 1 文にまとめた。
  - CLI の失敗のコード: サーバーは `failureCode` を行の文に入れる(「claude が更新に失敗しました(failureCode: not_found)」)。画面が別の欄として読む案(U3 が先に作った `Problem.failureCode` とその辞書の項目)は、サーバーが送らないので外した。
  - サーバーが `plugin` や `network` を送らないときの画面の一般の文(予備)は外した(段 3 のサーバーは必ず送る)。開発サーバーの `?mode=pluginbare` も外した。
  - バックアップの一覧は、サーバーの `kept` を並べる(U3 は `files` を読んでいた)。
  - `reason::copilot_directory` を「片付けることがあります」/ “may clear” に弱めた(段 3 の実測で再現しなかったため)。

### 互換(変わった文)

- 新しい理由(計画を断るときと一覧の詳細): 「入っているプラグインの版が分からず、更新の結果を確かめられないため、acm では更新できません」/ “acm cannot update it because the installed plugin has no version, so acm could not check the result”(`reason::plugin_no_version`)。
- 一覧の詳細(プラグイン): 段 1 の「この方法の更新には、acm はまだ対応していません」/ “acm does not support updates of this kind yet” の代わりに、本当の理由を出す。fixture では「acm cannot update it because the Claude Code CLI (claude) was not found」/「… the Copilot CLI (copilot) was not found」。CLI が見つかれば、理由も手で実行するコマンドも出さない。
- 一覧の詳細(Copilot の directory の marketplace のプラグイン)の理由: 「(Copilot の CLI は、どのコマンドでもこの種のプラグインの写しを片付けます)」/ “(Copilot’s CLI clears the copies of such plugins on every command)” → 「(… 片付けることがあります)」/ “(Copilot’s CLI may clear the copies of such plugins on any command)”。
- 新しいサーバーの文(`text::update::plugin_plan`。日本語と英語):
  - 計画を断る: 記録が無い(`no_record`)・ほかのハーネス(`other_harness`)・記録を読めない(`record_unreadable`)・user の範囲の記録が無い(`record_missing`)・`~/.acm/run` が acm の空のフォルダーでない(`run_dir_unusable`)。
  - 中身の注意: 承認を求められたら止める(`stops_for_command`)・取得元を読めない(`source_unknown`)。
  - CLI が書き換えると予想するもの: Claude Code の記録(`claude_record`)・キャッシュのフォルダーと `.orphaned_at`(`claude_cache`)・marketplace の写し(`claude_copy`)、Copilot のプラグインのファイル(`copilot_files`)・git で取り直す marketplace の写し(`copilot_copy`)・`config.json`(`copilot_config`)。
  - 接続先(`NetworkUse.what`): 取得する(`fetches`)・npm のパッケージ(`npm`)・Anthropic(`anthropic`)・gh で GitHub(`copilot_github`)。
  - 実行の後: JSON が読めない(`no_answer`)・知らない答え(`unknown_answer`)・承認が要る(`refused_command`。仕様の文のまま)・失敗(`failed` と `failed_no_code`)・終了コード(`exit_code` と `exit_none`)・版が記録されていない(`not_recorded`)・`installPath` が無い(`install_path_missing`)・ほかの記録が変わった(`others_changed`)・`enabledPlugins` が変わった(`enabled_changed`)・`plugin.json` を読めない(`manifest_gone`)・版が無い(`no_version_after`)・見送った(`skipped` と `skipped_no_reason`)・Copilot が写しを片付けた(`cleared_directory`)・`enabledPlugins` の項目を外した(`cleared_enabled`)・ほかの写しが消えた(`copies_gone`)・`~/.acm/run` にファイルが残った(`run_dir_left`)。
- 線の上の形: `UpdatePlanView` に省略可能な `plugin` を足した(上の「実装の要点」)。`GET /api/backups` に省略可能な `kept` を足した。
- 画面の辞書(`ui/src/lib/i18n.svelte.ts`。日本語と英語を同時に直した):
  - `help.upd.undoBody`: 「プラグインは、acm ではまだ更新しません(詳細に、手で実行するコマンドを出します)」/ “acm does not update plugins yet; the details show a command to run yourself.” → 「公式の CLI で更新したプラグインは、acm では戻せません(CLI が自分の記録を持つため。バックアップの一覧に、戻せない理由を出します)」/ “acm cannot restore a plugin updated by its official CLI (the CLI keeps its own records); Backups says why.”
  - `help.upd.netBody`: 末尾に「プラグインを CLI で更新するときは、CLI が marketplace とプラグインの取得元などへ接続します(これも許可リストの外です)」/ “When a plugin is updated with the CLI, the CLI connects to where the marketplace and the plugin come from, among others (also outside the allow list).” を足した。
  - `cf.upd.undoNone`: 「…ここへは、CLI が書き換える設定ファイルを写すだけです。」/ “… Only the settings files the CLI changes are copied here.” → 「…ここへは、CLI が書き換えるファイルの写しを記録のために残すだけです。」/ “… Only copies of the files the CLI rewrites are kept here, for the record.”(Copilot の `plugin.json` は設定ファイルではないため)
  - 新しい項目(30 個): `detail.updateNoteCli`・`detail.cliNoop`・`cf.loadingCliUpdate`・`cf.runningCliUpdate`・`cf.doneCli`・`cf.upd.toFromCopy`・`cf.upd.toUnknown`・`cf.upd.toCli`・`cf.upd.cwdRun`・`cf.upd.cliWrites`・`cf.upd.cleanup`・`cf.upd.netCli`・`cf.upd.bringsHead`・`cf.upd.bringsCopy`・`cf.upd.bringsNone`・`cf.upd.bringsUnknown`・`cf.upd.bHooks`・`cf.upd.bMcp`・`cf.upd.bLsp`・`cf.upd.bDeps`・`cf.upd.bBin`・`cf.upd.bringsStart`・`cf.upd.bringsUnchecked`・`cf.err.cliRefusedHint`・`cf.err.cliFailed`・`cf.err.cliUnexpected`・`cf.err.cliTimeout`・`bk.copiesOnly`・`help.upd.cli`・`help.upd.cliBody`。辞書は 495 → 525 項目。
- 画面の振る舞い: CLI に更新させられるプラグインの詳細のボタンが、「更新を確認」から最初から「CLI で更新する」に変わった(そのプラグインだけを確かめるボタンは無い。全体の「更新を確認」で写しと比べる)。「見方」の「更新」の段は 6 項目から 7 項目(「CLI で更新するとき」)になった。

### 審査の後に直したこと(2026-11-29)

段 3 の独立の審査の指摘(P1 が 2 件・P2 が 14 件)と、実装の単位が報告していた項目を直した。どれも戻せる局所の変更で、戻すときはこの段のコミットを戻す。

- **Copilot の「すでに最新」でも中身が入れ替わる**(P1。段 1 の調査で、Copilot の update は版が同じでも中身を入れ替えると測っていた): `precheck` で Copilot のプラグインのフォルダーの中身(パスごとの SHA-256。リンクはたどらない。4000 項目・64MiB・深さ 16 まで)を取り、「already at latest」のときは `verify` で取り直して比べる。変わっていれば `updated`(版の前と後は同じ)にして、変わったファイルの名前と「次に Copilot を起動したときから使われます」を注意に出す(`contents_replaced`)。同じなら `upToDate` に「中身は前後で同じでした」(`contents_same`)、比べられなければ `upToDate` に「入れ替わったかもしれない」注意(`contents_unknown`)。画面は、Copilot には「すでに最新なら何も変えません」と言わない(確認の画面の版の段と詳細は「版が同じでも、Copilot の CLI はプラグインの中身を入れ替えることがあります」。結果は「Copilot の CLI は、すでに最新だと答えました。」、版の変わらない更新は「起動し直すと、入れ替わった中身が使われます。」)。代役の CLI に `samelatest`(「already at latest」と答えて、フックとスクリプトを足す)を足した。
- **Copilot が `enabledPlugins` から外しうる項目を予告する**(P1。決定 §4 と判断 8): 計画で、Copilot の設定にある directory の marketplace の名前(`cleanupMarkets`)と、その marketplace のプラグインの `enabledPlugins` の項目(`cleanupEntries`。設定ファイルは `settings`)を送り、画面は写しが無くても(1.0.114 は写しを作らない)錆色の注意に並べる(acm では戻せないことも)。どちらも無く marketplace だけがあれば、錆色にせずに「いま片付けられうるものはありません」。`Expect::PluginUpdate` に予告した項目(`cleanup`)を持たせて承認の指紋に入れ、`precheck` は予告に無い項目が増えていれば `stale`、`verify` は予告した項目が外れたときだけ注意にし、ほかの変化は `cli_unexpected` にする。
- **`updated` なのに `newVersion` が無い・記録が前のまま**(P2): `newVersion` が無ければ `cli_unexpected`(`no_new_version`)、記録のその項目が実行の前と同じなら `cli_failed`(`record_unchanged`)。どちらも記録(updates.json)に「最新」を書かない。代役に `nonew` と `unchanged` を足した。
- **通信の段**(P2): 行は「ホストと理由」ごとに 1 行にした(GitHub の marketplace の Copilot のプラグインで、`gh` の行が消えていた)。写しの版が依存のパッケージを持てば `registry.npmjs.org` の行(npm と Bun の既定の registry)を足し、持ち込みうるものが分からない Claude Code のプラグインには、依存の取得先へも接続しうる注意(`dependencies_unknown`)を足した。`directory`・`local`・`file` の取得元のパス(と `file://` の URL)が共有フォルダー(UNC・`file://server/…`・ネットワークドライブ)なら、そのサーバーの行(`share`)を足した(判定は git のリモートと同じ `remote_host`)。手元の写しが無い・写しにそのプラグインの項目が無いときは、プラグインの取得元が分からないとして中身の注意を出す(`source_unknown` の文を、marketplace とプラグインの両方の取得元の話に直した)。
- **写しの版が入っている版と同じとき**(P2): 写しの中身は入っているものなので、持ち込みうるものとして並べない(`brings.known` を偽にし、`copySame` を立てる)。画面は「手元の marketplace の写しにあるのは、入っている版と同じ版です(写しが古いこともあります)。入れる版は CLI が決めます。」と、前もって分からない理由をその形で出す。
- **「新しい版」と言わない**(P2。決定 §4): 写しの版は、入っている版より古いこともあるので、確認の画面の文を「矢印の先の版は、手元の marketplace の写しにある版(入っている版とは違う版)です。」にした(DESIGN.md も)。
- **画面の文**(P2): 英語の `cf.doneCli` と `bk.copiesOnly` を時制に寄らない形にした(CLI が何も書かなかった失敗やすでに最新のときにも出るため)。`cf.upd.bringsUnknown` と `help.upd.cliBody` に LSP サーバーを足した。公式の CLI の計画の「中身の注意」と結果の「補足」では、サーバーの文に句点を足して、画面の文と揃えた(`text.ts` の `sentence`)。
- **`mask_urls_in` の括弧**(P2): アドレスの前の `( [ <` と後ろの `) ] > , . ; :` は伏せ字の外に残す(閉じ括弧は、アドレスの中に開き括弧が無いときだけ)。
- **cli_real の隔離の確かめ**(P2。段 M の決定の P1-7): `Real::run`・`switch`・`update_with_acm` が書いてよい場所の一覧を受け取り、自分で確かめるようにした。準備・ヘルプ・2 度目の更新・入っていないプラグインの更新を含めて、確かめを飛ばす実行は無い。
- **P4b の切り替えの作業フォルダー**(実装の単位の提案): 切り替えも `~/.acm/run` で CLI を起動する(`toggle.rs` が `cwd` を付け、エンジンは起動の前に acm の空のフォルダーかを確かめる。違えば `unsupported` で CLI を起動しない。残したファイルは結果の注意に出す)。確認の画面のコマンドの段に作業フォルダーとその理由が出る。
- **`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`**(決定 10 の親の決定): 段 3 の実測(Claude Code 2.1.310。付けたときは 9 回中 0 回の接続で、更新・`enable`・`disable` はどれも通った。`DISABLE_TELEMETRY=1` だけでは 50 回中 49 回接続した)を受けて、親が「acm が起動するすべての `claude` に、`DISABLE_TELEMETRY=1` に加えて付ける」と決めた(P4b の切り替えと P5d の更新。段 M も同じ `update::env_for` を通す)。確認の画面の Anthropic の行は「接続することがあります(…付けたときの実測では接続しませんでした)」にした。**戻し方**: `crates/core/src/update/mod.rs` の `CLAUDE_ENV` から `("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")` の 1 行を消す(あわせて `text::update::plugin_plan::anthropic` の文と、テストの期待値を戻す)。
- **バックアップの一覧の「写したファイルはありません」**(実装の単位の報告): 取り込みのときに直っていた(`kept` があれば、それを見出し付きで並べる。e2e で確かめている)。この段では変えていない。
- **url の取得元のプラグイン**(P2。仕様 10 章): 上の「残る弱点」のとおり、テストを足したが、まだ走らせていない。

互換(変わった文と形):

- サーバーの文: `anthropic`・`source_unknown` を書き直し、`dependencies`・`share`・`dependencies_unknown`・`no_new_version`・`record_unchanged`・`contents_same`・`contents_replaced`・`contents_unknown` を足した。
- 線の上の形: `UpdatePlanView.plugin` に `copySame?`・`settings`・`cleanupMarkets`・`cleanupEntries`・`cleanupEntriesMore?` を足した。通信の段には、同じホストの行が理由ごとに並ぶことがある。切り替えの計画のコマンドに `cwd`(`~/.acm/run`)が付く。
- 画面の辞書: `cf.upd.toFromCopy`・`cf.upd.toUnknown`(「すでに最新なら…」を外して `cf.upd.noopClaude` に分けた)・`cf.upd.cleanup`(`{names}` を持つ文に)・`cf.upd.bringsUnknown`・`help.upd.cliBody` を書き直し、英語の `cf.doneCli`・`bk.copiesOnly` を書き直した。足した項目: `detail.cliNoopCopilot`・`cf.upd.toCopySame`・`cf.upd.noopClaude`・`cf.upd.sameCopilot`・`cf.upd.cleanupCopies`・`cf.upd.cleanupEntries`・`cf.upd.cleanupNone`・`cf.upd.bringsUnknownSame`・`cf.doneUpToDateCopilot`・`cf.doneRestartSame`。
- 確認の画面の作業フォルダーの注記(`cf.upd.cwdRun`)は、プラグインの切り替えの計画にも出る。

### 測った数字(2026-11-29、この PC、実測)

- 段 3 の P2・A3 の単位: `update_api.rs` は 23 passed・1 ignored(手で走らせる常駐メモリの計測)、`english.rs` は 9 件で約 29 秒(プラグインの 1 件は単体で 2.6 秒)。`the_record_of_an_update_waits_for_the_check` は、時間を測るテストを CLI を動かす適用と同時に走らせると 3 回中 3 回落ちた(適用が 4.003・4.011・4.007 秒で、上限は 3 秒)。単体では通った(4.23 秒)。`TIMED` の守りを入れた後は、`update_api` を 3 回とも通した(30.1・33.3・32.4 秒)。
- 取り込みの後: `cargo test --workspace` は 38 個のテスト結果で 631 passed・0 failed・3 ignored。e2e は 32 件(プラグインの更新の 4 件を含む)が 1.9 分で通った。プラグインの日本語の 3 件は 5.8 秒、英語の 1 件は 3.1 秒。`npm --prefix ui run check` は test-problem 28 件・check-i18n の合成データの文 157 個。UI のビルドは `index-*.js` 252.07 kB(gzip 76.08 kB)。
- 審査の後に直したとき: `cargo test --workspace` は 38 個のテスト結果で 638 passed・0 failed・3 ignored(`cli_real.rs` の 6 件は `ACM_TEST_REAL_CLI` が無いので飛ばした)。e2e は 32 件が 1.8 分で通った。`npm --prefix ui run check` は辞書 535 項目・合成データの文 160 個。UI のビルドは `index-*.js` 256.94 kB(gzip 77.36 kB)。`impeccable detect --json ui/src` は 0 件。

### 残る弱点

| 弱点 | 状態 |
|---|---|
| 承認の要るコマンド | `shownCommand` のある更新は acm ではしない(2 段の承認は後の版)。出口はターミナルで自分で更新すること |
| Claude Code の Anthropic への接続 | `DISABLE_TELEMETRY=1` だけではほぼ毎回接続した(実測)。審査の後、`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` も付けた(付けたときの実測では 9 回中 0 回)。接続先を決めるのは CLI なので、確認の画面には「接続することがあります」と出す |
| 持ち込みうるものの読み方 | 手元の marketplace の写しで読む。CLI が取ってくる版は写しと違いうる(画面に書いた)。写しに無いもの(GitHub・npm などの取得元)は前もって分からない |
| Copilot の「すでに最新」 | Copilot は JSON で答えないので、「already at latest」の文で見分ける。文が変われば、版の変わらない更新を「更新した」と出しうる(版の前と後は `plugin.json` から出すので、同じ版が並ぶ)。審査の後、「already at latest」のときはプラグインのフォルダーの中身を前後で比べるようにした(上限を超えると比べられず、そう注意する) |
| Copilot の片付け | 段 3 の実測では再現しなかった。予告(確認の画面)と注意(結果)は残した |
| サインインした Copilot の通信 | 測っていない(偽 HOME は GitHub にサインインしていない) |
| 失敗の全文 | 画面は写しの場所の文を言い換えるが、サーバーの `message`(全文)は「書き換える前の設定は {dir} にあります」のまま |
| 見送った理由の括弧 | 審査の後に直した(`mask_urls_in` は、アドレスの前後の括弧と句読点を伏せ字の外に残す) |
| P4b の切り替えの作業フォルダー | 審査の後に直した(切り替えも `~/.acm/run` で起動する) |
| url の取得元のプラグイン(Claude Code) | 仕様の 10 章の「プラグインを一時の git リポジトリに置き、marketplace が `{"source":"url","url":"file:///…"}` で指す」場合は、段 3 の測定に入っていなかった(測ったのは marketplace のフォルダーの中のプラグインだけ)。審査の後に `cli_real.rs` の `real_claude_cli_updates_a_plugin_from_a_git_url` として足し、親が 1 回走らせて通った(記録の版は `newVersion` と同じ。結果は上の「確かめた事実」)。測ったのはこの PC の file:// の git リポジトリだけで、GitHub などの遠いリポジトリは測っていない |
| 適用のロック | エンジンの `APPLY_LOCK` はプロセスで 1 つなので、同じテストのバイナリの中の適用は 1 件ずつになる。`crates/app/tests` に時間を測るテストを足すときは、`update_api.rs` の `TIMED` の形にする |
| 実 HOME のカナリア | 実 HOME での CLI の更新は、利用者の許可を得てから行う(まだしていない) |
| 画面の点検 | `/impeccable audit` と web-design-guidelines の照合は、段 3 の審査で行う(取り込みの後の `impeccable detect --json ui/src` は 0 件) |

## 段 M: marketplace の一覧と追加・削除(2026-12)

Claude Code・Copilot・Codex の marketplace の登録を、ハーネスごとに一覧にし、追加と削除を各ハーネスの公式の CLI に任せる。acm は設定ファイルを書かない。形は段 3 と同じで、計画 → 確認の画面(コマンド・書き換えうるもの・接続先・戻せないこと)→ 適用 → 値での確かめ。巻き戻さない。確度の書き方は段 1 と同じ(「公式」「公式ソース」「実測」「既報」「推測」)。

### 実装の要点

- **読み取り**(`market/catalogs.rs`。通信も起動もしない): 行は名前・取得元・状態・プラグイン数・導入数・所有者・最終取得とその根拠・自動更新・既定と組み込みの印・削除できるか(できなければ理由と手で打つコマンド)。`GET /api/market` の応答の、プラグインの掲載元ごとの `markets` に載せる(別の経路は作らない)。状態は `ok`・`stale`・`notFetched`・`inaccessible`・`missing`・`invalid`・`unsupported`・`networkPath`・`off`。探索の掲載もこの読み取りを通る。
- **入力の検査**(`market/manage/source.rs`。サーバーが正で、画面は軽い先読みだけ): `owner/repo`(`#ref` も)、`https://` の URL、この PC の絶対パス(Claude Code は `marketplace.json` の形の `.json` ファイルも)。ssh・scp の形、`file://`、ユーザー情報やクエリのある URL、ネットワーク上の場所、`#` を含む手元のパスは断る。入力の検査は CLI や設定を見るより先に行う(取得元にトークンがあれば、ほかの失敗があってもフォームで断り、確認の画面の見出しには入力を出さない)。ブランチ・タグの誤りは別のコード(`market_ref_invalid`)で、画面はその欄の下に出す。手元の取得元は manifest を読み、名前の規則・予約名・登録済みかを確かめる。
- **計画と適用**(`market/manage/{claude,copilot,codex}.rs` と `write/engine.rs`): `POST /api/market/plans {harness, action: add | remove | list}` → `POST /api/plans/{id}/apply`。コマンドはシェルを通さず 1 引数ずつ、作業フォルダー `~/.acm/run`(実行の前に、実のフォルダーで、リンクでなく、空であることを確かめる。後で空でなければ注意にする)で、環境は `Paths::market_cli_env`。時間切れは追加 180 秒・削除 90 秒・一覧 45 秒。適用の直前に行を読み直し、違えば何も起動せずに `stale`。
- **記録と戻せないこと**: 適用の前に `kept`(記録のための写し)を `~/.acm/backups/<id>/` に写す。Claude Code の追加は `settings.json` と `known_marketplaces.json`、削除はさらに `installed_plugins.json`。Copilot は `settings.json`、Codex は `config.toml`。戻すことは断り(`not_restorable`。段 1 の定義を使う)、結果の画面が逆の操作を出す。「追加を取り消す」は、計画のときにその名前の行が無く(Copilot は問い合わせの結果にも無く。大文字小文字は区別せず、宣言だけの行や Codex の個人の marketplace も数える)、実行の後にできたときだけ(それ以外は結果に行の id を付けない)。「もう一度追加する」は、記録した取得元が入力の検査を通るときだけで、通らない削除の確認の画面は、逆の操作を勧めずに取得元を控えるよう言う。
- **Copilot の一覧の問い合わせ**: `copilot plugin marketplace list --json` も計画にする。結果はメモリに 10 分持ち(`COPILOT_LIST_TTL`)、Copilot の行に重ねる。Copilot の CLI を動かしたすべての適用(切り替え・更新を含む)の後に捨てる。一覧にだけある行(`cliOnly`)の削除は、下の条件のときだけ出す。
- **画面**: 探索の Plugins の「marketplace を管理」と、掲載元の行の「管理」から開くパネル。行から「掲載を見る」でその marketplace の掲載だけに絞る(0 件ならボタンを出さない)。細部は `DESIGN.md`。

### 確かめた事実

版: Claude Code 2.1.310、Copilot CLI 1.0.118(追加の記録の形は 1.0.114 でも)、Git 2.53.0.windows.2。実測は `crates/core/tests/cli_real.rs` を `ACM_TEST_REAL_CLI=1` で、毎回新しい偽 HOME、作業フォルダー `<偽 HOME>/.acm/run`、gh の代役を `PATH` の先頭に置いて(本物の gh のフォルダーは外す)、偽 HOME 全体のハッシュを前後で取って行った。

| 事実 | 確度 |
|---|---|
| Claude Code: フォルダーの追加と削除は成功する。acm を通して各約 0.3 秒で、変わったのは `known_marketplaces.json` と `settings.json` だけ(新しい HOME では、偽の設定フォルダーに `.claude.json` とその控えもできる)。記録は `source=directory` と `path`。`marketplace list --json` のキーは `name`・`source`・`path`・`installLocation`。settings の宣言を消してから追加し直すと、宣言は書き戻される | 実測 |
| Claude Code: プラグインを入れた marketplace を削除すると、`installed_plugins.json` の記録と `enabledPlugins` が消える(`cache` の下には `.orphaned_at` が増える) | 実測 |
| Claude Code: acm の claude 用の変数(`DISABLE_TELEMETRY=1` と `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`)を付けた追加・一覧・追加し直し・削除では、手元の代理(何も通さない)への接続の要求が 0 件。変数を外した対照では `CONNECT api.anthropic.com:443` が出た。見えるのは代理の設定に従う通信だけで、ssh は見ていない | 実測 |
| Copilot: フォルダーの追加(2.3 秒。一覧の確かめのコマンドは実行しなかった)で `settings.json` に増えたのは `extraKnownMarketplaces.<名前>.source` だけ | 実測 |
| Copilot: 一覧の問い合わせは、追加した名前(default でない)と `awesome-copilot`(default)を返し、書いたのは新しいログだけ。フォルダーの marketplace から入れたプラグインは `installed-plugins` に写しを作らない | 実測 |
| Copilot: プラグインがある marketplace の削除は、`--force` なしだと終了コード 1(`Cannot remove marketplace`)で、出力から名前を読み取れた。acm の計画(`plugin list --json`、次に `remove --force`)では 1.1 秒で削除できた | 実測 |
| Copilot の写しの片付け(下の表の P0-1): 1.0.118 では起きなかった。手で置いた写しと本物の CLI の記録、CLI が作った git の marketplace の写し、その記録を `directory` に書き換えたものの 3 通りで、`marketplace list --json`・`add`・`remove`・`plugin list --json` の前後に、写しと `enabledPlugins` は変わらなかった。`list` と `plugin list` が書いたのは `~/.copilot/logs` の新しいログだけで、`add` と `remove` は `settings.json` も書いた | 実測 |
| Claude Code の宣言は Copilot の一覧に出ない(`cliOnly` の削除の条件の 4 番目): 偽 HOME を git の作業ツリーにし、`~/.claude/settings.json` に directory の marketplace を宣言して、`copilot plugin marketplace list --json` を HOME(ceiling なし)、`~/.acm/run`(ceiling なし)、`~/.acm/run`(acm の環境)から実行した。どれにも出なかった。限界: 作業ツリーの側の `.github/copilot/settings.json` に置いた対照の宣言も出なかったので、Copilot がプロジェクトの設定を読まないだけなのかは区別できない | 実測 |
| gh: Copilot 1.0.114 は代役の gh を起動したが、1.0.118 はどの実行でも起動しなかった(ログの `gh auth token` の行はすべて、プログラムのパスが空の失敗)。陽性の対照(代役が呼ばれること)は、gh の呼び出しではなく別の方法に直した | 実測 |
| git の作業ツリーである偽 HOME: `~/.acm/run` からの git は、`GIT_CEILING_DIRECTORIES` があれば作業ツリーを見つけず、無ければ偽 HOME を見つけた。Claude Code と Copilot の追加と削除は成功し、`settings.local.json` はできなかった | 実測 |
| Codex: `marketplace add`・`remove` の引数・終了コード・出力と、`config.toml` の書き方は、`openai/codex` の `marketplace_add.rs`・`marketplace_add/`・`marketplace_remove.rs`・`config/src/marketplace_edit.rs`・`cli/src/marketplace_cmd.rs`(2026-12-06 に読んだ) | 公式ソース。**CLI は実測していない**(この PC の `PATH` に無い) |

### 決めたこと

利用者の答えは「表示と追加・削除」。残りは親が安全側で決めた。

| 番号 | 決めたこと | 戻し方 |
|---|---|---|
| M1 | Codex の CLI は `PATH` のものだけ。無ければ理由と、手で打つコマンドを出す。同梱の `codex.exe` を指す `ACM_TEST_CODEX_DIR` はテスト(`cli_real.rs`)だけが読み、製品のコードは読まない | CLI の解決に別の場所を足す(`cli.rs` と `market/manage/codex.rs`) |
| M2 | 押したときだけ Copilot に問い合わせる。問い合わせも計画にする(確認の画面を通す。S5: 結果は 10 分持つ) | 専用の経路にする(`server.rs` と `market/manage/copilot.rs`)。持つ時間は `COPILOT_LIST_TTL` |
| M3 | `cliOnly` の削除は、次の全部を満たすときだけ出す: 10 分以内の問い合わせで確かめた/ファイルから分かる依存が 0 件(`--force` を付けない)/名前が Claude Code の `extraKnownMarketplaces` と `known_marketplaces.json` のどのキーとも一致しない(大文字小文字を区別しない)/上の実測(Claude Code の宣言が Copilot の一覧に出ない)が通る | `market/manage/copilot.rs` の `cliOnly` の判定を、常に断る形にする |
| M4 | project か local の範囲で入れたプラグインがある Claude Code の削除は断り、手で打つコマンドを出す(書き込みはユーザーレベルだけ) | `market/catalogs.rs` の削除の判定を外し、確認の画面の警告にする |
| M5 | Claude Code の組み込みの Anthropic Directory は表示だけ(オン・オフは手で打つコマンド) | `market/manage/claude.rs` に remove と add の計画を足す |
| M6 | 宣言だけの Claude Code の marketplace は、理由と手で直す場所を出す | P4a の部分編集で宣言を外す計画を足す(CLI でない書き込みになる) |
| M7 | 実 HOME のカナリアは、利用者の許可を得てから | 読み取りだけは 2026-12-06 に行った(結果は「実 HOME での marketplace の読み取りのカナリア」)。追加・削除と Copilot への問い合わせは行っていない |
| S1 | パネルは探索の中に置く。探索を開くと、これまでと同じ 3 つのホストへ通信する。通信なしの別の入口は作らない | 入口を一覧の側へ移す(`MarketSources.svelte`・`MarketplacesPanel.svelte`) |
| S2 | acm が起動する `claude` には、切り替え・更新・marketplace のすべてで `DISABLE_TELEMETRY=1` を付ける。段 3 の審査の後の決定で `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` も付く。どちらを付けても全部のコマンドが通ったので、外したものは無い | `update::CLAUDE_ENV` の項目を消す |
| S3 | 本物の HOME でも `GIT_TERMINAL_PROMPT=0`・`GCM_INTERACTIVE=never`・`SSH_ASKPASS_REQUIRE=never`。サインインの窓が出ずに失敗したときの文に、ターミナルでサインインする手を書く | `Paths::market_cli_env` |
| S4 | Copilot の `settings.json` にコメントがあっても断らない。CLI が書き直すと消えることを確認の画面に出し、元の写しの場所を結果にも出す | `market/manage/copilot.rs` の計画で、コメントがあれば断る |
| S6 | `claude-plugins-official` の削除は認め、「対話のセッションを開くと Claude Code が足し直すことがあります」と注意する | `market/manage/claude.rs` でその名前を断る |
| S7 | 削除の前の注意のために、ほかのプロジェクトの設定を 200 件まで読む(読み取りだけ。手元のドライブだけ。SafeFs) | `market/manage/claude.rs` の `other_projects` を外す |
| S8 | 写しだけ(登録は不明)の marketplace の掲載は、探索に出し続ける | `market/plugins.rs` で除く |
| S9 | 掲載元の表の「時点」は今のまま(最も古い更新日時)。行の最終取得だけを `lastUpdated` などの記録にする | `market/plugins.rs` の時点の作り方 |
| S10 | M3 の条件のとおり | M3 と同じ |
| S11 | Codex が改行コードを LF にし BOM を消すことは、注意だけで受け入れる(コメントと値は残る。実測) | 確認の前に断る(`market/manage/codex.rs`) |
| S12 | Copilot が依存を理由に断った後、acm から `--force` を付け直さない | `market/manage/copilot.rs` に、断られた後の `--force` の計画を足す |
| S13 | 入口は 2 つ | 画面の入口を減らす |

点検から直したことのうち、決定として残るもの:

- **Copilot の写しの片付け(P0-1)**: Copilot のどのコマンドも directory の marketplace のプラグインの写しを片付けうる、という段階の実測を受けて、一覧の問い合わせも計画にした。確認の画面に対象の写しを並べ、確かめでは、その写しと対応する `enabledPlugins` の項目が消えても失敗にせず注意にする。1.0.118 で起きなかった後も、この形は変えない(版で変わりうるため)。
- **`--force` の前の確かめ**: 確認の後、削除の前に `plugin list --json` を実行し、その marketplace のプラグインが確認の画面に出した集合と違えば、削除を走らせずに `stale`。
- **Copilot の追加の確かめ**: 終了コード 0 で `settings.json` に新しいキーが無ければ、`marketplace list --json` で名前か取得元を確かめる。一致すれば成功にして「Copilot は acm の読まない config.json に記録しました」と添える。新しいキーが 2 つ以上なら、取得元が一致する 1 つを選び、ほかは注意にする(0 件か 2 件以上の一致は `cli_unexpected`)。
- **名前**: CLI に渡す名前は `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` で `..` を含まないもの(Codex は `.` も不可)。合わなければ削除できない理由にする。Claude Code には `--` を付ける。大文字小文字だけ違う 2 つのキーは、両方とも削除不可。
- **失敗の後**: 時間切れで残りうるもの(Codex の `.tmp/marketplaces/.staging` と `.staging.lock`、Copilot の `.copilot-clone-*` と `*.lock`)の場所を失敗の文に出す。
- **伏せ字**: CLI の出力の要約・失敗の文・`list --json` の `source` は、画面・manifest・ログに出す前に `mask_url` を通す。

### 審査の指摘を直した後に変えたこと

- 同じ名前がもともとあった追加(宣言だけ・別の取得元からの置き換え・個人の marketplace)は、結果に行の id を付けず、「追加を取り消す」を出さない。
- Copilot の確認の画面は、片付けうる写しに加えて、`enabledPlugins` の外れうる項目も並べる(削除で外れる分は「外れるプラグイン」の側)。
- acm の入力の検査が受け付けない取得元の削除は、確認の画面に追加し直せないことと、元の記録のあるファイルを出す。結果の画面の「外れたプラグインは戻りません」は、追加し直せるかに関係なく出す。
- 削除できない行は、理由 → 手で外す手順かコマンド → コマンドの注意、の順に 1 つの箱に出す(`byHand`・`caution` の欄)。
- 行が 0 件の群は、同じ注記を 2 回出さず、ハーネスの注記があれば「登録された marketplace はありません」を重ねない。manifest を読んでいない行は、所有者と件数を「読んでいないため」と言う。
- Copilot が依存を理由に断った失敗は、名前を一覧に 1 回だけ出し、計画の「外れるプラグイン」の段は出さない。
- `--force` の前の数え直しで止めた失敗には、「何も書いていません」を足さない(コマンドを実行し、写しも作った後のため)。
- バックアップの id の末尾 6 桁の先頭 3 桁を秒の中のミリ秒にした(形は同じ。同じ秒の記録も時刻の順に並ぶ)。
- app の経路のテストの接続の中断(Windows の 10053)は、本文を読まない経路にテストが本文を送っていたのが原因で、画面と同じく本文なしで送る形に直した。

### 手で打つコマンドの形・予約名

- Claude Code(削除): `New-Item -ItemType Directory -Force $HOME\.acm\run | Out-Null; Push-Location $HOME\.acm\run -ErrorAction Stop; claude plugin marketplace remove -- <名前>; Pop-Location`。「プロジェクトのフォルダーの中で打つと、そのプロジェクトの設定も消えます」と添える。
- Claude Code の組み込みの Directory: 同じ形で、オフは `claude plugin marketplace remove anthropic-plugin-directory`、オンは `claude plugin marketplace add anthropic-plugin-directory`(**オンの形は公式の文書で確かめられていない**)。
- Copilot: `copilot plugin marketplace remove --force <名前>`。Codex: `codex plugin marketplace add <取得元> [--ref <ref>]` と `codex plugin marketplace remove <名前>`。
- 予約名(手元の取得元の追加で、先に断る): Claude Code は code.claude.com/docs/en/plugins/marketplace-reference の "Reserved names" の表(2026-12-05 に読んだ。JavaScript のオブジェクトのメンバー名と `claudeai-` で始まる名前も)、Codex は `openai/codex` の `codex-rs/core-plugins/src` の `marketplace_policy.rs`・`lib.rs`・`remote.rs`(2026-12-05)と手元の curated の名前、Copilot は `awesome-copilot`。GitHub などの遠くの取得元の名前は CLI が判断し、acm は実行の後に確かめる。

### 互換(変わった文)

- 掲載元の `messages`(探索の注記):
  - Claude Code の読めない種類に、「{名前}: 種類「{ty}」の marketplace は、acm では読みません」を足した(前は注記が無かった)。
  - Codex: 「(手元のフォルダーのものだけ対応)」→「(手元のフォルダーと git のものだけ対応)」。git の marketplace には注記が出なくなった。
  - Copilot の読めない種類: 「{別名}: この種類の marketplace は読めません」を 2 つに分けた。`npm` の項目は「Copilot が受け付けない種類の項目(「{name}」)があります。このままだと、Copilot は settings.json で足した marketplace をすべて読みません」。ほかの知らない種類は「この種類の marketplace は読めません(Copilot が受け付けるか、acm は確かめていません)」。
  - 足した文: 取りに行けなかった(非公開か存在しない)、手元に写しが無い、写しの中のリンクを通るので読まない。
  - Copilot と Codex の manifest の候補はそれぞれ 4 つになった。
- 追加した文と、置き場所の移った文:
  - `declaration_added`: 「設定(settings.json)の extraKnownMarketplaces に「{name}」の宣言が足されました」/ “A declaration of “{name}” was added to extraKnownMarketplaces in the settings (settings.json)”
  - Codex の CLI が無いとき: 「codex の CLI が見つからないため、acm からは追加できません。codex が PATH にあれば、ターミナルで codex plugin marketplace add を使って追加できます」/ “acm cannot add it because the codex CLI was not found. With codex on PATH, you can add it from a terminal with codex plugin marketplace add”
  - 「Codex が失敗を返しました: {message}」/ “Codex reported a failure: {message}”
  - 「codex の実行後に {file} を読めませんでした」/ “Could not read {file} after running codex”
  - 確認の画面の `cf.mkt.checkIfNeeded`: 「追加を設定ファイルで確かめられないときだけ、確かめのために実行します」/ “Runs as a check, only if the settings file does not show the addition”
  - `cf.mkt.alreadyNoted`: 「すでに登録されていました。」/ “It was already registered.”
  - 成功の後の注意に、既存の `result::original_kept`(「{p} の元の写しは {backup} にあります」/ “The original of {p} is kept in {backup}”)を足した。
  - Claude Code の追加の成功では「追加しました」の注意を出さなくした(画面が成功の文を出すため)。
  - Codex の 3 文と `declaration_added` は `market/manage/words.rs` に移した。

用語は「サーバーの文の 2 言語化と設定の保存」の表に足した。

### 自分で決めたこと(実装の中)

| 決めたこと | 戻し方 | 採らなかった案 |
|---|---|---|
| debug ビルドの acm.exe が `ACM_TEST_GITHUB_BASE` を受け付けたら、探索の掲載元も外へ問い合わせない(e2e が外へ通信しないように。release では効かない) | `server.rs` の `start` で `Policy::production()` に戻す | e2e がキャッシュを先に置く/掲載元の URL も代役へ向ける |

### 測った数字(2026-12-06、この PC、実測)

- `GET /api/market`(core の fixture の偽 HOME。release の最適化で、通信しないために debug の確かめを有効にして別の場所にビルドし、`ACM_TEST_GITHUB_BASE` で閉じた先へ向けた。`PATH` に CLI が無い状態): 4,979 バイト(掲載 2 件、marketplace の行 3 件。Claude Code は取得済み 1 行、Copilot は失敗 1 行、Codex は 0 件の掲載元と 1 行。MCP Registry と skill のリポジトリは、外へ出ないので失敗)。
- 時間は 3 回の起動で、初回の読み込みが 22.6・21.9・23.1 ms、続く 30 回の平均が 21.6・20.0・19.9 ms(最小 18.6〜18.9、最大 21.3〜25.4 ms)。fixture は小さいので、実際の PC の大きさや、掲載元へ通信する時間は表さない。
- 段 M の単位をそろえた後: `cargo test --workspace` は 48 個のテスト結果で 792 passed・0 failed・3 ignored。e2e は 37 件が 1.6 分で通った。`npm --prefix ui run check` は 0 件の指摘で、画面の辞書は 705 項目。impeccable の `detect`(`ui/src`)は 0 件。
- UI のビルド: `index-*.js` 319.41 kB(gzip 94.09 kB)、css 66.17 kB(gzip 10.81 kB)。段 M の前(段 3 の審査の後のソースを、同じ依存で組み直した)は js 256.94 kB(gzip 77.36 kB)、css 58.46 kB(gzip 9.66 kB)。**「構成」の目安(JS は gzip 後 80KB 以下)を超えた。**

### 残る弱点

| 弱点 | 状態 |
|---|---|
| Codex の CLI を実測していない | この PC の `PATH` に無い。引数・出力・記録の形は公式ソースからで、代役の出力も推測 |
| `claude plugin marketplace list --json` の形 | acm は形に頼らないようにしているが、代役の形は推測を含む |
| 組み込みの Directory の「オン」の手で打つコマンド | 公式の文書で書式を確かめられていない |
| サインイン済みの Copilot・非公開の marketplace・本物の GitHub への追加の通信 | 測っていない。確認の画面は「接続することがあります」と書く |
| P4b の切り替えと P5d の更新の写しの片付け | marketplace のコマンドと同じく起こりうる(1.0.118 の測定では起きなかったが、版で変わりうる)。P5d の確認の画面は予告する。P4b の切り替えは予告しない |
| `cliOnly` の削除の条件 4 番目 | 上の実測の限界のとおり、Copilot がプロジェクトの設定を読む場合の振る舞いは区別できていない |
| 取りに行って 404 だった marketplace | 24 時間、取り直さない(「再取得」で捨てる) |
| Copilot と Codex の時間切れの後のロック | 残りうる場所は文に出すが、次の `add` がそこで止まるかは、どちらも未測定 |
| Claude Code の保存した選択肢(`pluginConfigs`) | 削除で消えることがある、と確認の画面に出し、消えても失敗にしない(その marketplace のプラグインの項目だけ)。本物の CLI が消すかと消し方は、`userConfig` を持つプラグインでは測っていない(代役の形は推測。`cli_real.rs` にその場合は無い) |
| Codex の system・managed・project の層、claude.ai から同期した marketplace、Copilot の組織・Team の登録 | 読まない(行や注記で言う) |
| 実 HOME のカナリア(M7) | 読み取りだけ行った(2026-12-06)。追加・削除と Copilot への問い合わせは行っていない(利用者の許可が要る) |
| 通信の代役のテストの時間切れ | `market_http.rs` の `etag_gives_304_not_modified` と `the_cache_reuses_a_list_for_a_while_and_keeps_its_failure` が、まれに「request lacked If-None-Match」で落ちると報告された。単独で 60 回の実行では再現せず、原因は分かっていない |
| ~~画面の `/impeccable audit` と web-design-guidelines の照合~~ | 2026-12-07 に行った(18/20)。指摘 3 件を直した(下の「段 M の audit で直したこと」) |
| ~~JS の大きさの目安~~ | 探索・「見方」・バックアップの一覧を別の JS に分け、最初に読む JS を gzip 後 78.30 kB にした(下の「段 M の audit で直したこと」)。画面の辞書は両方の言語を最初の JS に持ったまま |
| 段 M の前の読み取りの誤り | 段 1 の更新の確認は、Claude Code の url・file・`path` 欄の marketplace の写しを読み損ねていた。段 M の `market::catalogs::locate` で直した |

### 段 M の audit で直したこと(2026-12-07)

`/impeccable audit` と web-design-guidelines の照合を、開発サーバーの見本(`?mode=markets`)で、1440×900 と 375×812、ダークとライト、日本語と英語、キーボードで行った(18/20)。コントラスト・押せる大きさ・焦点の移り方・狭い幅・英語の画面への日本語の混入は問題なし。指摘の 3 件を直した。

- **サーバーの文の句点**: marketplace のパネルの行の注記・理由・手順・注意と、確認の画面の「注意」「補足」とバックアップの段の文は、サーバーの文(句点の無い 1 節)のまま、句点で終わる画面の文と並んでいた。プラグインの更新の確認の画面と同じく `sentence()` で句点を足す(確認の画面の `said` は marketplace の計画にも効かせ、`plan.notes` も通す)。
- **確認の画面の項目名の折れ方**: 112px の列で「書き換えるもの(予 / 想)」と語の途中で折れていた。項目名に `word-break: auto-phrase`(Chrome・Edge。文節の境目で折る)と、使えないブラウザーのための `keep-all`、列に入らない語のための `overflow-wrap: anywhere` を付けた。
- **JS の大きさ**: 探索の画面(marketplace の管理を含む)・「見方」・バックアップの一覧を動的な import にし、起動した後の空き時間(`requestIdleCallback`、遅くとも 2 秒)に 127.0.0.1 から読む。読み終わる前に開いたら、そのときに読む。最初に読む JS は gzip 後 94.87 kB → 78.30 kB(Browse 15.70 kB・Help 2.98 kB・Backups 2.10 kB は別)。外への通信は増えない(探索の掲載元への問い合わせは、これまでどおり探索を開いたときだけ)。

## 納品(2026-12)

- README: 英語版 `README.en.md` を足し、日本語の `README.md` と互いにリンクした。英語版は利用者向けの内容(目的・ビルドと起動・各機能・どこへ通信するか・書かないもの)を縮めて訳したもので、開発者向けの細目(開発サーバーの mode・代役の CLI・本物の CLI のテスト)は日本語版と PLAN にだけ置く。機能を変えたら両方を直す。
- LICENSE: MIT(`Cargo.toml` の `license` と同じ。著作権者の名前はほかのリポジトリと同じ表記)。
- release ビルド: `build.bat` と同じ手順(`--remap-path-prefix`)で作った `acm.exe` は 3,531,776 B。exe の中にこの PC の利用者名やフォルダーのパスが無いことを確かめた(実測)。
- 性能(実測、2026-12-07、実 HOME で読み取りだけ、3 回): 起動から URL まで 16〜17 ms、最初の走査 約 50 ms(ビルド直後の 1 回目 348 ms。資産 95 件)、2 回目以降の `GET /api/assets` 平均 44.6〜44.9 ms、探索(24 時間以内の取得分、1,179 件)97 ms(1 回目 564 ms)、ワーキングセット 走査の後 9.5〜11.9MB・探索の後 14.0〜16.7MB(ピーク 17.8〜20.1MB)。目標(exe 15MB・常駐 30MB・走査 500 ms)はすべて内側。README の「性能」に載せた。
  - 測った操作は起動・`GET /api/assets`・`GET /api/market`・`POST /api/shutdown` だけで、書いたのは acm 自身の `~/.acm`(`server.json`・ログ)。探索の取得分は前日のもので、通信はしなかった(`~/.acm/cache` の更新時刻が変わらない)。
  - 未測定: 探索の一覧と最大の更新の計画 2 件を同時に持ったときの常駐(P5 段 1 の「未解決」のまま)。

## 専用ウィンドウ・インストーラー・自動更新(2026-12)

ユーザーの判断: 専用のウィンドウ(Tauri)にする、NSIS のインストーラーで配る、GitHub の Releases から自動で更新する、見た目を一般的なアプリの形にする。

- **作り**: Tauri は bin(`crates/app/src/desktop.rs`)だけが使い、サーバー(lib)は変えない。ウィンドウはサーバーの URL を開くだけで、画面へ Tauri のコマンドを許可しない(呼んでも ACL で断られることを実測)。`--no-browser` はウィンドウを出さない従来の動き(テストと開発用。30 分で止まる)。
- **終わり方**: ウィンドウを閉じると、画面に `pagehide` を伝えて設定を保存させ、書き込みが済むのを待ってサーバーを止める。その後に、準備のできた版があれば入れる。
- **更新**: `tauri-plugin-updater`。`latest.json` は `releases/latest/download/`。署名に記録した版と `latest.json` の版が合わなければ捨てる(`requireSignedVersion`)。「再起動して更新」はプラグインの導入(済むと開き直す)、閉じたときは同じインストーラーを `/S /UPDATE` で動かす(開き直さない)。隣に `uninstall.exe` がある exe だけが更新を確かめる。
- **採らなかった案**: ブラウザのタブのまま exe だけを配る(ユーザーが専用ウィンドウを選んだ)。MSI(NSIS だけで足り、自動更新の経路が 1 つで済む)。コード署名の証明書(有料。SmartScreen の警告は残る)。
- **確かめたこと**(実測、2026-12-29、別名で作った debug ビルドの 0.1.0 → 0.1.1 と手元のサーバー): 1 バイト変えたインストーラーは署名の検証で捨てる。閉じると 0.1.1 に替わり、開き直さない。「再起動して更新」で 0.1.1 に替わって開き直す。次の起動で更新のファイルが消える。release のインストーラーは `scripts/check-installer.mjs` で、導入・起動・二重起動・終了・削除を確かめた。
- **まだ確かめていないこと**: GitHub Actions でのリリースと、公開した Releases からの更新。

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
- 更新(P5 の段 1。`cargo test`):
  - `update/gitobj.rs`(単体): 空の blob と空の tree の id、git の tree の並び順(フォルダーは名前の後ろに `/` があるものとして並べる)、隔離した git の `hash-object` と `mktree` との突き合わせ。
  - `update_lock.rs`(代役の Fetch): 更新あり・最新・フォルダーが無い・truncated・5MB 超え・404・403 と 429(以後は戻る時刻まで問い合わせない)・304・5 分の使い回し。断るもの(リンク・サブモジュール・安全でない名前・予約名・大文字小文字だけの重なりと変更・`.env.example`・LFS のポインター・上限超え)。計画を作らないもの(skillName・copy・ルート・版 2・sourceType 無し・ロックがリンク・正本がリンク・`.git` がある・`/` を含む ref)。blob の不一致、新しい下位フォルダー、`metadata.json`、手元の変更の注意、利用者のファイル、CRLF の写し、ロックファイルの 3 つの値と書式、適用 → 確かめ → 戻すでバイト単位の一致、途中の失敗、計画の後のロックの書き換え。
  - `update_engine.rs`: `dir_roots`(根がリンクなら拒む)、`Expect::Switch` で P4b の振る舞いがそのままであること、更新の manifest を以前の版の定義で読めること。
  - `update_git.rs`(本物の git。偽 HOME の中のリポジトリ、空にした環境、git が無ければ飛ばす): 同じ・遅れ・先行・分岐・分離 HEAD・追跡先なし・手元の枝・枝が消えた・未コミット・index.lock・浅いクローン・認証(127.0.0.1 の 401)・接続できない・黙るサーバーの時間切れ・git なし・出力の切れ・停止、確認の前後で `.git` の一覧が変わらないこと、fsmonitor と uploadpack とフックが動かないこと、上へ探さないこと、本物の HOME の形で呼び出し元の変数が届かないこと。
  - `update_method.rs`: 方法の判定、git の探索が本物のプロフィールに届かないこと(探索した場所を記録して確かめる)、記録の重ね方。`update_plugins.rs`: 写しとの比較。`update_restore.rs`: 3 つの値の戻し・ほかの skill の記録・×2 と ×3。`i18n_update.rs`: 更新のエラーと文の両言語。
  - app の `update_api.rs`: 確認(1 件・全体・止める)・計画・適用・バックアップと戻す計画・通信なし・回数の上限・計画の数の上限と期限・接続を切ったとき・debug ビルドの代役。`english.rs` に更新の経路を足した。
- 更新(P5 の段 2。`cargo test`。本物の git を、偽 HOME の中のリポジトリと file:// の bare リモートに対して、空にした環境で動かす):
  - `update_git.rs`: 計画(fetch がオブジェクトだけを書く・未コミット・分岐・index.lock・LFS・gitlink・シンボリックリンク・filter・出力の切れ・`check-attr` の分け方)、早送り(HEAD とファイル、フックと fsmonitor が動かない、手で git を使えば動く)、無視したファイルを上書きしない、計画の後に HEAD が変わったら `stale`、確認の画面の注意(名前の変更・消える skill・実行できる印・設定の名前で、値は出さない)、`reset --keep` の取り消し。
  - `update_restore.rs`: 取り消しとやり直し(×2・×3)、断る理由(その後のコミット・ほかへの移動・枝の違い・コミットが無い・履歴の書き換え・未コミット・触られた・追跡していないファイル・LFS と filter)。
  - app の `update_api.rs`: 確認 → 計画 → 早送り → 記録 → バックアップの一覧(`git` の欄)→ 取り消し(`outcome`)→ やり直し、計画と適用と取り消しを断るコードと HTTP の状態。`english.rs`: git の更新の確認・一覧・計画・適用・失敗・バックアップ・取り消しに日本語が出ないこと。
  - e2e の `update.spec.ts`: 1 件の確認(`ls-remote` だけで `.git` に書かない)→ 詳細 → 確認の画面(計画の fetch は `.git/objects` の外を変えない。枝・範囲・コミット・作業ツリーのファイル・同じ作業ツリーの資産・中身の注意)→ 早送り(フックと fsmonitor に置いた印が書かれない)→ バックアップの一覧の git の記録 → `reset --keep` で取り消す → 手で git を使えば印が書かれる。未コミットの変更で断ってファイルを並べること、無視したファイルを上書きする早送りを git が止めること。`english.spec.ts` で同じ流れに日本語が出ないこと。
- 更新(P5 の段 3。`cargo test` と e2e は代役の CLI。本物の CLI は `ACM_TEST_REAL_CLI=1` のときの `cli_real.rs` だけ):
  - `cli_update.rs`(代役の CLI): 計画(書かない・CLI を起動しない・コマンドと作業フォルダー・`kept`・予想・持ち込みうるもの・接続先・Copilot の片付けうる写し)、断るもの、直前の確かめ(記録の変化・起動先の変化・`~/.acm/run` の中身)、CLI の答えごとの結果(更新した・すでに最新・見送った・失敗・承認が要る・JSON が無い・何も書かない・ほかの記録や `enabledPlugins` も変えた・版の無い `plugin.json`・片付け)、時間切れ、巻き戻さないこと。
  - `cli_real.rs`(選んだときだけ): 偽 HOME・`~/.acm/run`・gh の代役(呼ばれたこと、トークンが届かないこと)・偽 HOME 全体のハッシュの前後で、本物の CLI の更新と切り替え(偽 HOME を git の作業ツリーにした版も)。
  - app の `update_api.rs`: Claude Code と Copilot の通しの流れ(一覧と確認は CLI を起動しない → 計画 → 適用 → 記録 → バックアップの `kept` と `restorable: false` → 戻す計画は 422)、CLI の答えごとのコードと HTTP の状態、起動の前に止まるもの、接続が切れても最後まで動くこと、保持する計画の数。`english.rs`: プラグインの更新の計画・適用・失敗・バックアップ・戻す計画の英文。`i18n_update.rs`: `UpdatePlanView.plugin` の鍵が types.ts と両向きで一致すること。
  - e2e の `update.spec.ts`: 全体の確認 → 写しの違う版 → 詳細 → 確認の画面の段(コマンドと作業フォルダー・予想・通信・持ち込みうるもの・戻せないこと)→ キーボードで適用 → 更新した(代役は 1 回だけ、`~/.acm/run` で、`DISABLE_TELEMETRY=1` で起動された)→ バックアップの一覧の戻せない記録。すでに最新・承認の要るコマンド(acm は承認せず、出口を言う)・CLI の失敗と出力。Copilot の片付けうる写しの注意と、片付けた写しの注意。一覧・詳細・確認の画面を開いただけでは CLI を 1 回も起動しない。`english.spec.ts` で同じ流れに日本語が出ないこと。
- marketplace(段 M。`cargo test` と e2e は代役の CLI。本物の CLI は `ACM_TEST_REAL_CLI=1` のときの `cli_real.rs` だけ):
  - `market_source.rs`(入力の検査)、`market_rows.rs`(3 ハーネスの種類・層・状態・時刻・件数、Copilot の一覧の重ね合わせ、写しの中のリンク)、`market_manage_engine.rs`(書き込みのエンジン・戻せないバックアップ・以前の版との互換・子の環境)、`market_manage_{claude,copilot,codex}.rs`(各ハーネスの計画と確かめ)、`cli_market.rs`(通しの流れ・失敗の文・時間切れ・巻き戻さないこと・起動の場所と環境)、`cli_stub_market.rs`(代役そのもの)、`i18n_market_manage.rs`(両言語)。
  - app の `market_manage_api.rs`: 応答の欄、`POST /api/market/plans`、適用、コードと HTTP の状態、戻せないバックアップ、一覧の問い合わせの保持と破棄、接続が切れても最後まで動くこと。
  - `cli_real.rs`: 3 ハーネスの追加と削除(偽 HOME・gh の代役・git の作業ツリーの版)。Codex は `PATH` に無ければ飛ばす。
  - e2e の `marketplaces.spec.ts`(キーボードで、管理のパネル → 群と行 → フォルダーの追加 → 確認の段 → 適用 → 行に焦点 → 追加を取り消す → 依存のある削除 → バックアップの理由 → 「掲載を見る」。入力の誤り、Copilot の問い合わせと依存の拒否、Codex が無いとき。パネルと確認の画面を開いただけでは CLI を起動しない)。`english.spec.ts` で同じ流れに日本語が出ないこと。
- Playwright e2e(偽 HOME):
  - 更新(`update.spec.ts`。GitHub は 127.0.0.1 の代役で、acm には `ACM_TEST_GITHUB_BASE` で向ける。git の作業ツリーは偽 HOME の中の file:// の bare リポジトリで、準備の git は空にした環境・一時の HOME・`GIT_CONFIG_NOSYSTEM=1`・一時の `GIT_CONFIG_GLOBAL` で動かす。acm が起動した git は、偽 HOME の `.gitconfig` の trace2 で数える): 起動して一覧・詳細・「見方」・確認の画面・バックアップを開いただけでは GitHub にも git にも問い合わせず、CLI も起動せず、`updates.json` も作らない。全体の確認 → 黄色の札と説明 → 詳細の表 → 確認の画面(手元で書き換えたファイルの錆色の注意・残すファイル・ロックの 3 つのキー)→ 適用 → ファイルとロックの中身 → バックアップから戻す(バイト単位)→ 戻す操作を戻す(×2 の題名)。git の作業ツリーの skill の確認(`ls-remote`、`.git` が変わらない、出所の「git: …」、手で実行するコマンド)。1 件の確認(焦点がボタンに残る、Enter と Esc)と、全体の確認を止める。回数の上限(通知・戻る時刻・その時刻まで問い合わせない)。接続できないとき(確認と計画)と、計画のときの上限。acm の子が受け取った `PATH` が「代役・node・Git の cmd」だけで、本物の claude と copilot が見つからないこと(代役が子の環境を書き出す)。
  - 英語の画面(`english.spec.ts`)にも、同じ更新の流れと、上限・接続の失敗を足した(どの段階でも日本語が出ない)。
  - 日本語の画面(`toggle.spec.ts`): 一覧の表示、無効化の差分確認 → 適用 → 復元、元に戻す、検索で種類を移る、キー操作(数字・R・検索欄と確認の画面では効かない・「見方」、重ねた画面の見出しからの Shift+Tab、背景を押した後の Esc)、代役の CLI の失敗(見出し・サーバーの行・state・写しの場所・CLI の出力・「バックアップを開く」・設定が変わらない)、広い幅(1100px・1280px)で長い名前を 1 行で省き、行の高さが 1 種類であること。
  - 英語の画面(`english.spec.ts`): ASCII だけの偽 HOME で、切り替え・元に戻す・バックアップから戻す・計画の後の変更・代役の CLI のプラグイン(成功と失敗)を通し、`body` の下の文字すべてと title・aria-label・placeholder・alt の値に日本語が出ないこと。読み取りエラーの通知と「How to read」も描かせる。通知のために壊すのは `~/.codex/config.toml`(`~/.copilot` を作ると Copilot が検出されて `~/.claude/skills` を共有として読み、計画とバックアップの題名が変わるので、Copilot のファイルは使わない。段 3 のプラグインの更新の 1 件だけは、そのテストの中で Copilot のプラグインを置く)。
  - 設定(`prefs.spec.ts`): EN・種類タブ・並べ替えが終了と起動し直しの後も最初の描画から戻る、PATCH の本文は変えたキーだけ、2 つのページで別のキーを消し合わない、変えた直後の終了と再読み込みでも保存される、起動しただけでは PATCH も `prefs.json` も無い、狭い幅(375px)で選んだ種類タブが帯の見える位置に出る(手で送った帯は検索の入力と読み直しで戻らない)、「見方」のスイッチで 1 文字キーの近道を止めると `/`・2・r が何もせず再読み込みの後も止まったまま(入れ直すと効く)、CSP の違反が無い。
- UI の目視: built-in browser で起動し、各画面を操作して確かめる。mobile 幅、ダーク/ライト、キーボード操作も見る。
- 実 HOME カナリア: 読み取り系の API を全部叩き、`~/.claude.json` などのハッシュが変わらないことを確認する。
  - P5 の 2 つ目のカナリア(「更新を確認」を押す): 通信して git も起動するので、利用者の許可を得てから別に行う。設定ファイルとリンク先のリポジトリの `.git` が変わらないこと、書くのが `~/.acm/cache` だけであることを確かめ、GitHub への問い合わせの回数を記録する。
- 性能: release ビルドで常駐メモリ・exe サイズ・走査時間を実測し、README に記録する。(納品で実施。「納品(2026-12)」)
