# Agent Customize Manager

複数のコーディングエージェント(Claude Code・GitHub Copilot・OpenCode・Codex・Strata)に入れた skills / MCP サーバー / agents / commands / plugins を、1 つのブラウザ画面で一覧・確認するための Windows 向けツールです。どのハーネスがどの資産を読んでいるかを 1 行で見られます。

> いまは開発の初期段階です。画面と起動の仕組みはできていますが、実際の資産の読み取り・有効/無効・更新・マーケットプレイスの閲覧は、これから順に追加します(計画は `docs/PLAN.md`)。

## 使い方

1. `build.bat` をダブルクリックしてビルドします(初回だけ。下の「必要なもの」を参照)。
2. できた `target\release\acm.exe` をダブルクリックします。既定のブラウザで画面が開きます。
3. 使い終わったら、画面右上の「終了」を押します。30 分操作が無いときも自動で止まります。

- もう一度 `acm.exe` を起動すると、新しく立ち上げずに、動いている画面を開き直します。
- 画面は `127.0.0.1` だけで待ち受け、起動のたびに発行される使い捨てのコードで開きます。ほかの PC やほかのサイトからは使えません。
- 画面の言語は右上で日本語と英語を切り替えられます。配色は Windows のダーク/ライト設定に従います。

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
- 設定や状態の置き場所は `~/.acm/` です。環境変数 `ACM_HOME` でホームの場所を差し替えられます(テストで使います)。

## 構成

- `crates/core`: 資産モデルと各ハーネスの置き場所、CLI の解決
- `crates/app`: HTTP サーバー(axum)、守り、単一インスタンス、起動
- `ui/`: 画面(Svelte 5 + Vite)。ビルド結果は exe に内蔵されます
- `PRODUCT.md` / `DESIGN.md`: 製品と画面の設計の記録
