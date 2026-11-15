# Agent Customize Manager

複数のコーディングエージェント(Claude Code・GitHub Copilot・OpenCode・Codex・Strata)に入れた skills / MCP サーバー / agents / commands / plugins を、1 つのブラウザ画面で一覧・確認するための Windows 向けツールです。どのハーネスがどの資産を読んでいるかを 1 行で見られます。

> いまは開発の初期段階です。Claude Code・Copilot・共有フォルダー(`~/.agents/skills`)の資産は一覧で読み取れます(読み取りだけで、何も書き換えません)。OpenCode・Codex・Strata は「入っているかどうか」の検出だけです。有効/無効・更新・マーケットプレイスの閲覧は、これから順に追加します(計画は `docs/PLAN.md`)。

## 使い方

1. `build.bat` をダブルクリックしてビルドします(初回だけ。下の「必要なもの」を参照)。
2. できた `target\release\acm.exe` をダブルクリックします。既定のブラウザで画面が開きます。
3. 使い終わったら、画面右上の「終了」を押します。30 分操作が無いときも自動で止まります。

- もう一度 `acm.exe` を起動すると、新しく立ち上げずに、動いている画面を開き直します。
- 画面は `127.0.0.1` だけで待ち受け、起動のたびに発行される使い捨てのコードで開きます。ほかの PC やほかのサイトからは使えません。
- 画面の言語は右上で日本語と英語を切り替えられます。配色は Windows のダーク/ライト設定に従います。

### 画面の見方

- 上の帯で「自分のもの」(導入済みの一覧)と「探索」(マーケットプレイスの閲覧。準備中)を切り替えます。`/` キーで検索欄へ移れます。
- タブで種類(Skills・MCP・Agents・Commands・Plugins)を選び、その下の「状態」「範囲」「ハーネス」「並べ替え」で絞り込みます。「更新あり」と「無効」には件数が付くので、片付ける対象をすぐ見つけられます。
- 一覧の「C P O X S」の列は、Claude Code・Copilot・OpenCode・Codex・Strata がその資産を読んでいるかを記号で示します(● 直接、○ リンク経由、◎ 共有の置き場所、▲ プラグイン経由、· 読まない、/ 未検出)。凡例は一覧の下にあります。
- 行を選ぶと(矢印キーでも選べます)、右側に詳細が出ます。読み込みの経路、置き場所、MCP の接続の要約(値は伏せたまま)、更新元、`SKILL.md` などの中身を確かめられます。狭い幅では詳細が全面に重なり、Esc で一覧に戻ります。
- 有効・無効の切り替えと更新は次の版で使えるようになります。いまはスイッチとボタンを押せない形で表示しています。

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

- 開発サーバーでは `?mode=empty` と `?mode=error` で空と失敗の表示、`?theme=dark` / `?theme=light` で配色を確かめられます。
- 設定や状態の置き場所は `~/.acm/` です。環境変数 `ACM_HOME` でホームの場所を差し替えられます(テストで使います)。`ACM_HOME` を指定したときは、VS Code の設定(`%APPDATA%`)と Strata の置き場所(`$DSH_HOME`)も `ACM_HOME` の下(`AppData/Roaming`・`.dsh`)を見ます。
- 走査の結果を手元で確かめるには `cargo run --release -p acm-core --example scan_summary` を実行します(件数・所要時間・各資産の 1 行要約を表示します。MCP は伏せ字の要約だけ)。
- 認証情報のファイル(`~/.claude/.credentials.json`・`~/.codex/auth.json`・`$DSH_HOME/.credentials.yaml`・`~/.copilot/config.json`・`.env`)の中身は読みません(リンクや別名で指されていないかを確かめるため、ファイルの属性だけは参照します)。

## 構成

- `crates/core`: 資産モデルと各ハーネスの置き場所、CLI の解決
- `crates/app`: HTTP サーバー(axum)、守り、単一インスタンス、起動
- `ui/`: 画面(Svelte 5 + Vite)。ビルド結果は exe に内蔵されます
- `PRODUCT.md` / `DESIGN.md`: 製品と画面の設計の記録
