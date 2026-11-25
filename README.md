# Agent Customize Manager

複数のコーディングエージェント(Claude Code・GitHub Copilot・OpenCode・Codex・Strata)に入れた skills / MCP サーバー / agents / commands / plugins を、1 つのブラウザ画面で一覧・確認するための Windows 向けツールです。どのハーネスがどの資産を読んでいるかを 1 行で見られます。

> いまは開発の初期段階です。5 つのハーネスの資産を一覧で読み取り、ハーネスごとに有効・無効を切り替えられます(書き込む前に差分を見せて確認を取り、バックアップを残します。Claude Code と Copilot のプラグインは公式の CLI で切り替えます)。マーケットプレイスは閲覧だけできます(導入はできません)。更新と、Strata の切り替えは、これから追加します(計画は `docs/PLAN.md`)。

## 使い方

1. `build.bat` をダブルクリックしてビルドします(初回だけ。下の「必要なもの」を参照)。
2. できた `target\release\acm.exe` をダブルクリックします。既定のブラウザで画面が開きます。
3. 使い終わったら、画面右上の「終了」を押します。30 分操作が無いときも自動で止まります。

- もう一度 `acm.exe` を起動すると、新しく立ち上げずに、動いている画面を開き直します。
- 画面は `127.0.0.1` だけで待ち受け、起動のたびに発行される使い捨てのコードで開きます。ほかの PC やほかのサイトからは使えません。
- 画面の言語は右上で日本語と英語を切り替えられます。配色は Windows のダーク/ライト設定に従います。

### 画面の見方

- 上の帯で「自分のもの」(導入済みの一覧)と「探索」(マーケットプレイスの閲覧)を切り替えます。`/` キーで検索欄へ移れます。検索語は画面ごとに別々に残ります。
- タブで種類(Skills・MCP・Agents・Commands・Plugins)を選び、その下の「状態」「範囲」「ハーネス」「並べ替え」で絞り込みます。「更新あり」と「無効」には件数が付くので、片付ける対象をすぐ見つけられます。
- 一覧の「C P O X S」の列は、Claude Code・Copilot・OpenCode・Codex・Strata がその資産を読んでいるかを記号で示します(● 直接、○ リンク経由、◎ 共有の置き場所、▲ プラグイン経由、· 読まない、/ 未検出)。凡例は一覧の下にあります。
- 行を選ぶと(矢印キーでも選べます)、右側に詳細が出ます。読み込みの経路、置き場所、MCP の接続の要約(値は伏せたまま)、更新元、`SKILL.md` などの中身を確かめられます。狭い幅では詳細が全面に重なり、Esc で一覧に戻ります。
- 一覧の右端のスイッチは、その資産を読んでいるハーネスをまとめて切り替えます。一部のハーネスだけで無効なものは、つまみが中央に来て「一部で無効」と出ます。詳細の「読み込み」欄では、ハーネスごとに切り替えられます。切り替えられないハーネスには、理由が出ます。
- 更新の操作は次の版で使えるようになります。

### 有効・無効の切り替え

スイッチを押しても、すぐには書き込みません。確認の画面で次を見せてから、「適用」を押したときだけ書き込みます。

- 影響するハーネス(有効 → 無効など)と、切り替えないハーネスとその理由
- 書き換えるファイルと、変わるキーの前後の値(MCP の `env`・`headers` の値、`args`、URL のクエリなどは `••••` で伏せます)
- バックアップの置き場所

確認した後にほかのプログラム(動いている Claude Code など)がファイルを書き換えていたら、何も書かずに止めて「作り直す」を出します。書いた後に読み直して計画と違えば、すべて元に戻します。認証情報のファイルと `.env` には書き込みません。書くファイルやその途中のフォルダーがリンクなら、リンク先を書き換えることになるので書きません。

ハーネスごとに、そのハーネス自身の無効の印を書きます(詳細と確かめた根拠は `docs/PLAN.md` の「P4a で確かめた無効の印」)。

| ハーネス | 書き込むファイル | 書くもの |
|---|---|---|
| Claude Code | `~/.claude/settings.json` | skill と command は `skillOverrides` の `"off"`、agent は `permissions.deny` の `Agent(<名前>)` |
| Claude Code | `~/.claude.json` | local と `.mcp.json` の MCP は、そのプロジェクトの `disabledMcpServers`(`/mcp` の切り替えと同じ場所)。user の MCP は無効の印が無いので、項目を外して台帳へ移す。プロジェクトの設定ファイル(`.claude/settings.local.json` など)で拒否されている `.mcp.json` のサーバーは、プロジェクトのファイルを書き換えないため切り替えません |
| Copilot | `~/.copilot/settings.json`、`~/.copilot/mcp-config.json` | skill は `disabledSkills`。MCP は項目を外して台帳へ移す。agent はファイルを退避する |
| OpenCode | `~/.config/opencode/opencode.json(c)` | MCP は `enabled: false`(V2 は `disabled: true`)、agent は `agent.<名前>.disable`、skill は `permission.skill` の `"deny"`。変える項目だけを書き換え、コメント・インデント・改行コードは残します。command はファイルを退避する |
| Codex | `~/.codex/config.toml` | MCP は `enabled = false`、skill は `[[skills.config]]`、プラグインは `[plugins."名前@marketplace"] enabled`。コメント・CRLF・BOM は残します(CRLF と LF が混ざったファイルは書き換えません)。agent と custom prompt はファイルを退避する |
| Strata | (書きません) | アプリが動いている間に設定を書き戻すため、まだ切り替えられません |

- 有効に戻すと、無効にしたときの印を取り除くので、多くの場合はファイルが元のバイト列に戻ります。戻らない例外(元からあった `name-only` や `ask` の規則が消える、コメントの無い `enabled = true` の行が消える、など)は `docs/PLAN.md` の「P4a で確かめた無効の印」にすべて書いています。確認の画面にも注意を出します。
- ハーネスが読めない設定ファイル(先頭に BOM がある JSON など)は、切り替えません。
- 無効の印が無いもの(上の「台帳へ移す」「退避する」)は `~/.acm/disabled/` へ移し、`~/.acm/disabled/ledger.json` に元の場所を記録します。一覧では「無効(acm が退避)」と出て、スイッチで元の場所へ戻せます。リンクは、リンクだけを外して種類とリンク先を記録します(リンク先には触れません)。台帳には MCP の設定の値も入るので、ほかの人に渡さないでください。
- Claude Code と Copilot のプラグインは、acm が設定ファイルを書かず、公式の CLI(`claude plugin disable|enable <名前@marketplace> --scope user` と `copilot plugin disable|enable <名前@marketplace>`)を実行して切り替えます。確認の画面に、実行するコマンドと予想される設定の変化を出します。
  - CLI は許可したものだけを、シェルを介さずに起動します。90 秒で止め、出力は一定量までしか取り込みません。確認の画面には、実際に起動するファイルの場所も出します(`PATH` の先頭に別のものがあったときに気づけるように)。
  - Copilot の CLI は、プラグインの切り替えでも外部(GitHub)へ通信します(実測)。
  - 環境変数 `CLAUDE_CONFIG_DIR` や `COPILOT_HOME` が設定されていると、CLI が書く場所と acm が読む場所が食い違うため、そのハーネスのプラグインは切り替えられません。
  - 実行の後に設定を読み直し、狙った状態になったか、ほかの設定が変わっていないかを確かめます。うまくいかなかったときは CLI の出力の要約とバックアップの場所を出し、acm は元に戻しません(CLI が acm の読まない状態も変えうるため)。戻すときは「バックアップ」から選んでください。戻すときは CLI を使わず設定ファイルを直接書き戻すため、CLI が自分で持っている記録と食い違うことがあります(確認の画面にも出します)。
  - CLI が見つからないとき、project・local の範囲のプラグイン、Copilot で marketplace を通さずに入れたプラグイン(状態が acm の読まない `config.json` にあるため)は、切り替えられません。

### バックアップと元に戻す

- 適用するたびに、書き換える前のファイルを `~/.acm/backups/<日時>-<id>/` に写します(`manifest.json` に、何をどこから写したかを記録します)。
- 画面右上の「バックアップ」で一覧を開き、「この時点に戻す」を押すと、いまの状態との差分と、どの資産がどのハーネスで有効・無効に戻るかを確認してから戻します。戻す操作もバックアップを残すので、戻したことも取り消せます。acm が書いた後にほかのプログラムが変えたファイルには、「その後の変更も消えます」と注意が出ます。
- バックアップは自動では消しません。要らなくなったら `~/.acm/backups/` の中のフォルダーを消してください。

### 探索(マーケットプレイスの閲覧)

- タブで種類(MCP・Plugins・Skills)を選びます。上の「掲載元」の表に、掲載元ごとの件数・状態・取得日時が出ます。取得できなかった掲載元は「取得できませんでした」と理由を出し、ほかの掲載元はそのまま表示します。通信に失敗して前回の取得分を出しているときは「前回の取得分」と、その取得日時を出します。
- 「掲載元」(プラグインはハーネスごと、skill はリポジトリごと)と「手元」(導入済み・未導入)で絞り込み、検索欄で名前・説明・掲載先を探せます。行を選ぶと(矢印キーでも選べます)、右側に説明・版・作者・取得元のリンク・MCP の接続方法が出ます。狭い幅では詳細が全面に重なり、Esc で一覧に戻ります。
- 「手元」の列の「導入済み」は、取得元まで一致したものだけに付けます(プラグインは `名前@marketplace`、skill は `~/.agents/.skill-lock.json` の取得元とパス、MCP は接続先の URL)。名前だけが一致するものは「同じ名前あり」と出し、同じものとは限りません。
- skill の説明は、詳細の「SKILL.md を取得して表示」を押したときに GitHub から取ります。一度取ったものは一覧にも説明が出ます。
- 導入のボタンは押せません(今後の版で使えるようにします)。説明や SKILL.md は外部の文章なので、HTML として描かずに文字のまま出し、外部の画像は読み込みません。リンクは `https` のものだけを、新しいタブで開きます。
- MCP Registry は 2 万件以上あるため、名前順の先頭 5 ページ(500 件)だけを取ります。検索もこの範囲の中だけです。

#### どこへ通信するか

通信するのは「探索」を開いたとき、「更新」を押したとき、skill の SKILL.md を取得したときだけです。起動しただけでは通信しません。

| 接続先 | 何を取るか | いつ |
|---|---|---|
| `registry.modelcontextprotocol.io` | 公式 MCP Registry の一覧(`/v0.1/servers`、100 件ずつ 5 ページ) | 探索を開いたとき・更新 |
| `api.github.com` | skill のリポジトリ(`anthropics/skills`・`vercel-labs/agent-skills`)のファイル一覧。リポジトリごとに 1 回 | 探索を開いたとき・更新 |
| `raw.githubusercontent.com` | skill の `SKILL.md`。手元に写しが無い marketplace の `marketplace.json`(Copilot の既定の `github/awesome-copilot` など) | 詳細で取得したとき・探索を開いたとき・更新 |

- この 3 つのホスト以外へは接続しません(転送されても、許可したホストの `https` 以外は止めます。転送は 5 回まで)。プロキシは経由せず(環境変数 `HTTPS_PROXY` などは使いません)、相手のホストへ直接つなぎます。応答は 1 回 5MB まで、20 秒で打ち切ります。
- 送るのは汎用の User-Agent(`agent-customize-manager/<版>`)だけです。トークンや cookie は読みも送りもしません(GitHub は未認証で、1 時間に 60 回までの制限があります)。
- 取得した内容は `~/.acm/cache/` に掲載元ごとに保存し、24 時間は通信せずに使います。24 時間を過ぎると ETag などで「変わったかどうか」だけを確かめます。「更新」を押すと 24 時間以内でも確かめ直します。
- Claude Code・Copilot・Codex の marketplace は、各ハーネスが手元に持っている写しを先に読みます(Claude Code は `~/.claude/plugins/marketplaces/` と `plugin-catalog-cache.json`、Copilot は `%LOCALAPPDATA%\copilot\marketplaces\`、Codex は `config.toml` の `[marketplaces.*]` が指すフォルダー)。外部のコマンド(`copilot` など)は起動しません。

## 必要なもの(ビルドするとき)

- Rust(stable、MSVC ツールチェーン)
- Node.js 24 以降と npm

## 開発

| 目的 | コマンド |
|---|---|
| UI の開発サーバー(合成データで表示) | `npm --prefix ui run dev` → http://127.0.0.1:5174/ |
| UI の型検査 | `npm --prefix ui run check` |
| UI のビルド(exe に内蔵される) | `npm --prefix ui run build` |
| Rust の検査 | `cargo fmt --check` / `cargo clippy --workspace --all-targets -- -D warnings` / `cargo test --workspace` |
| デバッグ起動(ブラウザを開かず URL を表示) | `cargo run -p acm-app --bin acm -- --no-browser` |
| 画面の e2e(偽 HOME の acm.exe を、インストール済みの Chrome で操作。プラグインの切り替えは代役の CLI で試す) | `npm --prefix ui run build` → `cargo build -p acm-app` → `npm --prefix e2e ci` → `npm --prefix e2e test` |
| 本物の `claude`・`copilot` を偽 HOME に向けたテスト(選んだときだけ) | 環境変数 `ACM_TEST_REAL_CLI=1` を付けて `cargo test -p acm-core --test cli_real` / `npm --prefix e2e test` |

- 既定の `cargo test` と e2e は、本物の CLI を 1 つも起動しません(代役の `crates/core/tests/cli_stub/` を使います)。本物の CLI のテストは、`ACM_TEST_REAL_CLI=1` で選んだときだけ走ります。ファイルは偽 HOME の中で閉じ、偽 HOME はテストの最後に消しますが、通信は閉じません。Copilot の CLI は、プラグインの切り替えでも外部へ通信します(実測)。

- 開発サーバーでは `?mode=empty` と `?mode=error` で空と失敗の表示、`?mode=partial` で探索の一部の掲載元だけが失敗した表示、`?theme=dark` / `?theme=light` で配色を確かめられます。開発サーバーの探索は合成データで、実際には通信しません。
- 切り替えの確認の画面は、開発サーバーでは合成データで動きます(ファイルには書きません)。`?mode=planfail` で計画を作れない場合、`?mode=stale` で確認の後にファイルが変わった場合、`?mode=applyfail` で書いた後の確認に失敗した場合、`?mode=clifail` でプラグインの CLI が狙った状態にしなかった場合を確かめられます。`?mode=empty` ではバックアップの一覧も空になります。
- 設定や状態の置き場所は `~/.acm/` です。環境変数 `ACM_HOME` でホームの場所を差し替えられます(テストで使います)。`ACM_HOME` を指定したときは、VS Code の設定(`%APPDATA%`)と Strata の置き場所(`$DSH_HOME`)も `ACM_HOME` の下(`AppData/Roaming`・`.dsh`)を見ます。
- 走査の結果を手元で確かめるには `cargo run --release -p acm-core --example scan_summary` を実行します(件数・所要時間・各資産の 1 行要約を表示します。MCP は伏せ字の要約だけ)。
- 探索の取得を手元で確かめるには `cargo run --release -p acm-core --example market_summary` を実行します(掲載元ごとの状態・件数・取得日時を表示します。`-- --refresh` で 24 時間以内でも取り直し、`--installed` で導入済みと判定したものを並べます)。上の表の接続先に通信し、`~/.acm/cache/` に書きます。
- 認証情報のファイル(`~/.claude/.credentials.json`・`~/.codex/auth.json`・`$DSH_HOME/.credentials.yaml`・`~/.copilot/config.json`・`.env`)の中身は読みません(リンクや別名で指されていないかを確かめるため、ファイルの属性だけは参照します)。

## 構成

- `crates/core`: 資産モデルと各ハーネスの置き場所、CLI の解決、マーケットの取得(`market/`)
- `crates/app`: HTTP サーバー(axum)、守り、単一インスタンス、起動
- `ui/`: 画面(Svelte 5 + Vite)。ビルド結果は exe に内蔵されます
- `PRODUCT.md` / `DESIGN.md`: 製品と画面の設計の記録
