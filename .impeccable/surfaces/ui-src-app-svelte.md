---
version: 1
slug: "ui-src-app-svelte"
primary_target: "ui/src/App.svelte"
related_targets: []
---

# 導入済み一覧(Installed)

## Scope and mode

- 対象: アプリの最初の画面。導入済みの skills / MCP / agents / commands / plugins を、5 つのハーネス横断で一覧し、詳細・有効/無効・更新を行う。「探索」(マーケット閲覧)は同じ骨組みの別面。
- Mode: Operate。毎日 1〜2 分、開いて目的の行を見つけて操作する。
- 並べて違和感のない水準(クラフトの基準): Claude デスクトップの「カスタマイズ」画面、GitHub Copilot アプリの Browse / Installed 画面。

## Direction contract

THESIS: 定番の拡張機能マネージャーを、ふざけず丁寧に作る。拒むのは、設定ファイルのパスを並べた一覧と、余白ばかりで情報の少ない一覧。1 行 1 件に「名前・何をするか・誰が読むか・状態」をそろえる。

OWN-WORLD: 濃い灰色の地(#1B1B1D)、一段明るい面(#2A2A2E)、文字 #E6E6E6、補助文字は灰、青 #4C8DF6 は選択・主ボタン・スイッチの オン・更新ありだけに使う。角丸 6px の行と入力、1px の境界線。ライトテーマは同じ役割を白地に置き換える。書体は Segoe UI / Yu Gothic UI、数字は等幅。

STORY: 利用者は、どの資産をどのハーネスが読んでいるかを 1 行で理解し、同じ実体を複数が読んでいると信じ、無効化や更新を差分を見てから実行する。

FIRST VIEWPORT: 上端に製品名・自分のもの/探索・検索・言語・終了。その下に件数付きの種類タブ、範囲・ハーネス・状態の絞り込みと並べ替え。左に 38px 前後の行が 14 行以上見える密な一覧(名前・説明・出所・C/P/O/X/S の読み込み表示・範囲・更新日・状態・スイッチ)。右 384px に選択行の詳細(読んでいるハーネス、実体は 1 つ、更新元、無効にする/更新を確認)。最下段に状態の要約 1 行。主操作は詳細ペインの「更新を確認」。

FORM: canon(定番の拡張機能マネージャー。順位付きの候補表には無い標準の選択肢を利用者が選んだ), seed:e17ea081691a366d

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Constraints

- ハーネスが一部しか入っていない PC が前提。未検出は破線と「未検出」の文字で示し、薄い灰色だけで状態を表さない。
- 秘密は既定で伏せる(MCP の env・headers の値、args、URL のクエリ)。
- 文言は辞書(ja / en)から出す。
- システムフォントのみ。JS は gzip 後 80KB 以下。

## Unresolved

- プロジェクト / ローカル範囲への書き込みを初版で扱うか(現状は読み取りだけ)。
