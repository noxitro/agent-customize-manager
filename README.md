# Agent Customize Manager

複数のコーディングエージェント(Claude Code・GitHub Copilot・OpenCode・Codex・Strata)に入れた skills / MCP サーバー / agents / commands / plugins を、1 つのブラウザ画面で一覧・確認するための Windows 向けツールです。どのハーネスがどの資産を読んでいるかを 1 行で見られます。

> いまは開発の初期段階です。5 つのハーネスの資産を一覧で読み取れます(読み取りだけで、何も書き換えません)。マーケットプレイスは閲覧だけできます(導入はできません)。有効/無効・更新は、これから順に追加します(計画は `docs/PLAN.md`)。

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
- 有効・無効の切り替えと更新は次の版で使えるようになります。いまはスイッチとボタンを押せない形で表示しています。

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

- 開発サーバーでは `?mode=empty` と `?mode=error` で空と失敗の表示、`?mode=partial` で探索の一部の掲載元だけが失敗した表示、`?theme=dark` / `?theme=light` で配色を確かめられます。開発サーバーの探索は合成データで、実際には通信しません。
- 設定や状態の置き場所は `~/.acm/` です。環境変数 `ACM_HOME` でホームの場所を差し替えられます(テストで使います)。`ACM_HOME` を指定したときは、VS Code の設定(`%APPDATA%`)と Strata の置き場所(`$DSH_HOME`)も `ACM_HOME` の下(`AppData/Roaming`・`.dsh`)を見ます。
- 走査の結果を手元で確かめるには `cargo run --release -p acm-core --example scan_summary` を実行します(件数・所要時間・各資産の 1 行要約を表示します。MCP は伏せ字の要約だけ)。
- 探索の取得を手元で確かめるには `cargo run --release -p acm-core --example market_summary` を実行します(掲載元ごとの状態・件数・取得日時を表示します。`-- --refresh` で 24 時間以内でも取り直し、`--installed` で導入済みと判定したものを並べます)。上の表の接続先に通信し、`~/.acm/cache/` に書きます。
- 認証情報のファイル(`~/.claude/.credentials.json`・`~/.codex/auth.json`・`$DSH_HOME/.credentials.yaml`・`~/.copilot/config.json`・`.env`)の中身は読みません(リンクや別名で指されていないかを確かめるため、ファイルの属性だけは参照します)。

## 構成

- `crates/core`: 資産モデルと各ハーネスの置き場所、CLI の解決、マーケットの取得(`market/`)
- `crates/app`: HTTP サーバー(axum)、守り、単一インスタンス、起動
- `ui/`: 画面(Svelte 5 + Vite)。ビルド結果は exe に内蔵されます
- `PRODUCT.md` / `DESIGN.md`: 製品と画面の設計の記録
