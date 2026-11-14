---
name: Agent Customize Manager
description: 複数のコーディングエージェントにまたがる skill・MCP・agent・command・プラグインを、1 行 1 件で見渡して整える拡張機能マネージャー
colors:
  bg: "#1b1b1d"
  surface: "#202023"
  field: "#202023"
  raised: "#2a2a2e"
  hover: "#232327"
  selected: "#232d40"
  tile-sel: "#2c3b57"
  border: "#3a3a40"
  border-strong: "#4a4a52"
  text: "#e6e6e6"
  muted: "#a0a0a8"
  faint: "#8b8b94"
  badge: "#34343a"
  badge-border: "#4a4a52"
  badge-on: "#d4d4da"
  badge-on-text: "#1b1b1d"
  knob-off: "#a0a0a8"
  accent: "#4c8df6"
  accent-text: "#8db6fa"
  focus: "#6ea2f8"
  danger: "#f1707f"
  shadow: "rgb(0 0 0 / 0.35)"
  scroll: "#4a4a52"
  on-accent: "#ffffff"
  bg-light: "#f7f7f8"
  surface-light: "#ffffff"
  field-light: "#ffffff"
  raised-light: "#ececef"
  hover-light: "#efeff2"
  selected-light: "#e7eefc"
  tile-sel-light: "#d6e2fa"
  border-light: "#dcdce1"
  border-strong-light: "#c4c4cc"
  text-light: "#1b1b1d"
  muted-light: "#5d5d66"
  faint-light: "#6b6b74"
  badge-light: "#e2e2e7"
  badge-border-light: "#b9b9c2"
  badge-on-light: "#3a3a40"
  badge-on-text-light: "#ffffff"
  knob-off-light: "#ffffff"
  accent-light: "#2f6fe4"
  accent-text-light: "#2459c2"
  focus-light: "#2f6fe4"
  danger-light: "#c4314b"
  shadow-light: "rgb(0 0 0 / 0.08)"
  scroll-light: "#c4c4cc"
typography:
  brand:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 600
    lineHeight: 1.4
  title:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: "22px"
  body:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  body-strong:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 600
    lineHeight: 1.4
  label:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
  label-strong:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 600
    lineHeight: 1.4
  figures:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
    fontFeature: "'tnum' 1"
  caption:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 400
    lineHeight: "18px"
  badge:
    fontFamily: "'Segoe UI Variable Text', 'Segoe UI', 'Yu Gothic UI', 'BIZ UDPGothic', system-ui, sans-serif"
    fontSize: "10px"
    fontWeight: 600
    lineHeight: 1
  mono:
    fontFamily: "'Cascadia Mono', Consolas, ui-monospace, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
rounded:
  badge: "4px"
  control: "6px"
  tile-lg: "8px"
  pill: "9px"
  tab: "15px"
  round: "50%"
spacing:
  xxs: "2px"
  xs: "4px"
  sm: "6px"
  md: "8px"
  ml: "10px"
  lg: "12px"
  xl: "16px"
  xxl: "20px"
components:
  button:
    backgroundColor: "transparent"
    textColor: "{colors.text}"
    typography: "{typography.label}"
    rounded: "{rounded.control}"
    padding: "0 12px"
    height: "28px"
  button-hover:
    backgroundColor: "{colors.hover}"
  button-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.on-accent}"
    typography: "{typography.label-strong}"
    rounded: "{rounded.control}"
    padding: "0 12px"
    height: "28px"
  button-primary-hover:
    backgroundColor: "color-mix(in srgb, #4c8df6 88%, #000)"
  search-field:
    backgroundColor: "{colors.field}"
    textColor: "{colors.text}"
    typography: "{typography.body}"
    rounded: "{rounded.control}"
    padding: "0 10px"
    height: "30px"
    width: "360px"
  segmented:
    backgroundColor: "{colors.field}"
    rounded: "{rounded.control}"
    padding: "2px"
  segmented-option:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
    typography: "{typography.label}"
    rounded: "{rounded.badge}"
    padding: "0 10px"
    height: "24px"
  segmented-option-on:
    backgroundColor: "{colors.raised}"
    textColor: "{colors.text}"
  kind-tab:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
    typography: "{typography.body}"
    rounded: "{rounded.tab}"
    padding: "0 12px"
    height: "30px"
  kind-tab-hover:
    backgroundColor: "{colors.hover}"
    textColor: "{colors.text}"
  kind-tab-selected:
    backgroundColor: "{colors.raised}"
    textColor: "{colors.text}"
    typography: "{typography.body-strong}"
  harness-chip:
    backgroundColor: "transparent"
    textColor: "{colors.text}"
    typography: "{typography.label}"
    rounded: "{rounded.control}"
    padding: "0 8px 0 5px"
    height: "26px"
  harness-chip-on:
    backgroundColor: "{colors.selected}"
  harness-chip-missing:
    textColor: "{colors.muted}"
  list-row:
    backgroundColor: "transparent"
    textColor: "{colors.text}"
    typography: "{typography.body}"
    rounded: "{rounded.control}"
    padding: "0 10px"
    height: "38px"
  list-row-hover:
    backgroundColor: "{colors.hover}"
  list-row-selected:
    backgroundColor: "{colors.selected}"
  monogram-tile:
    backgroundColor: "{colors.raised}"
    textColor: "{colors.text}"
    typography: "{typography.label-strong}"
    rounded: "{rounded.control}"
    size: "24px"
  monogram-tile-selected:
    backgroundColor: "{colors.tile-sel}"
  harness-badge:
    backgroundColor: "transparent"
    textColor: "{colors.faint}"
    typography: "{typography.badge}"
    rounded: "{rounded.badge}"
    size: "16px"
  harness-badge-on:
    backgroundColor: "{colors.badge-on}"
    textColor: "{colors.badge-on-text}"
  status-pill:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
    typography: "{typography.caption}"
    rounded: "{rounded.pill}"
    padding: "0 7px"
  status-pill-update:
    textColor: "{colors.accent-text}"
  switch-off:
    backgroundColor: "{colors.border-strong}"
    rounded: "{rounded.tile-lg}"
    width: "28px"
    height: "16px"
  switch-on:
    backgroundColor: "{colors.accent}"
  detail-pane:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    padding: "20px 20px 24px"
    width: "384px"
  status-bar:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
    typography: "{typography.label}"
    padding: "0 16px"
    height: "28px"
---

# Design System: Agent Customize Manager

<!-- 色の呼び名・North Star・Named Rules の言い回しは、ユーザーへの確認を経ていない記録者の案。値と規則の中身はビルド済みのコード(ui/src/app.css と ui/src/App.svelte、ui/src/lib/*.svelte)から取った。 -->

## Overview

**Creative North Star: "静かな台帳(The Quiet Ledger)"**

この画面は、手元に入っている拡張の台帳である。行は 1 件ずつ同じ高さで並び、名前・説明・出所・どのハーネスが読んでいるか・範囲・更新日・状態・スイッチが、決まった列に収まる。見る人は数秒で目的の行を見つけ、右の詳細で中身を確かめてから操作する。台帳に装飾は要らない。濃い灰色の地と 1px の罫線、一段明るい面の重なりだけで構造を作り、青は「いま選んでいる」「押せる」「新しい版がある」場所にだけ置く。

見た目の水準は、Claude デスクトップの「カスタマイズ」画面や GitHub Copilot アプリの Browse / Installed 画面と並べて違和感のない、定番の拡張機能マネージャーである。独自の意匠で驚かせることはせず、定番の型(種類タブ、自分のもの/探索の切り替え、絞り込みの帯、密な一覧と右の詳細、最下段の要約)を、寸法と色の役割をそろえて丁寧に作る。密度は高い。1440×900 のダークテーマで 38px の行が 14 行見え、余白で間を持たせる一覧や、設定ファイルのパスが前面に出る一覧は採らない。

ダークとライトは同じ役割を持つ 2 つの地で、どちらも同じ CSS カスタムプロパティ名(`--bg`、`--accent` など)で引く。既定は OS の配色設定に従い、`data-theme` で固定もできる。書体は OS のものだけを使い、Web フォントは読み込まない。状態の変化には動きを付けず、瞬時に切り替わる。

**Key Characteristics:**
- 1 行 1 件、行の高さ 38px、列の位置は全行で同じ
- 面は罫線(1px)と明度の一段差で分け、影はほぼ使わない
- 青は選択・主ボタン・スイッチのオン・更新あり・焦点にだけ使う
- 未検出は破線と「未検出」の文字で示し、薄い灰色だけに頼らない
- 文字は 13px と 12px の 2 段が中心、最大でも 16px
- ダークとライトは同じ役割名で入れ替わる

## Colors

無彩色に近い灰の段階に、1 色の青を少量だけ差す配色。frontmatter の無印のキーがダークテーマ、`-light` 付きがライトテーマの値で、コードでは両方とも同じカスタムプロパティ名で参照する。

### Primary
- **台帳の青(Ledger Blue)** (`accent`): 選択中の種類タブの下線、主ボタン「更新を確認」の地、スイッチのオン、選択中のハーネス絞り込みチップの枠、絞り込み中を示す小さな点、状態バーの「更新あり」の点、検索欄の焦点枠、文字カーソル。ライトでは一段深い青(`accent-light`)になる。
- **読める青(Readable Blue)** (`accent-text`): 青を文字として使うとき専用。「更新あり」のピルの文字と、詳細ペインの「新しい版があります」。地の上で読める明度に上げて(ダーク)/下げて(ライト)ある。
- **焦点の青(Focus Blue)** (`focus`): キーボード焦点の 2px の輪と、一覧全体に焦点が来たときの内側の輪。ダークでは `accent` より明るい。

### Secondary
- **警告の赤(Alert Rose)** (`danger`): 終了に失敗したときの帯の地にだけ、14% に薄めて使う。文字色や枠には使っていない。

### Neutral
- **墨の地(Ink Ground)** (`bg`): アプリ全体の地。一覧はこの上に直接並ぶ。
- **一段上の面(Raised Panel)** (`surface` / `field`): 詳細ペインの地(`surface`)と、検索欄・セグメントの台(`field`)。両テーマで同じ値だが役割は別。
- **持ち上げの灰(Lift Grey)** (`raised`): 選ばれている種類タブとセグメントの地、頭文字タイルの地。
- **なぞりの灰(Hover Grey)** (`hover`): 行・ボタン・チップ・タブにポインタを載せたときの地。
- **選択の藍(Selection Indigo)** (`selected` / `tile-sel`): 選択中の行の地と、その行の頭文字タイルの地。青を薄く溶かした灰で、青の面積を増やさずに選択を示す。
- **罫線(Rule)** (`border` / `border-strong`): 面の境界、見出し行の下線、セクションの区切りは `border`。ボタン・並べ替え・ピルの枠、スイッチのオフの地は一段強い `border-strong`。
- **本文の白(Paper Text)** (`text`): 名前・値・主な文字。
- **補助の灰(Quiet Text)** (`muted`): 説明・出所・範囲・更新日・列見出し・ラベル・件数・状態バー。
- **奥の灰(Far Text)** (`faint`): 読んでいないハーネスの文字バッジ(C/P/O/X/S)の文字。
- **バッジの地(Badge Ground)** (`badge` / `badge-border` / `badge-on` / `badge-on-text`): ハーネスの文字バッジ。読んでいるときは反転(`badge-on` の地に `badge-on-text` の文字)し、色ではなく明暗の反転で「読んでいる」を示す。
- **つまみ(Knob)** (`knob-off` / `on-accent`): スイッチのつまみ。オフは `knob-off`、オンは白。白は主ボタンの文字にも使う。
- **影とスクロールバー** (`shadow` / `scroll`): セグメントの選択中の項目の下の薄い影と、細いスクロールバーのつまみ。

### Named Rules
**The Blue Means Act Rule.** 青は「いま選ばれている」「これを押す」「新しい版がある」「焦点がここにある」の 4 つの意味にだけ使う。見出し・アイコン・装飾・リンク風の強調には使わない。1 画面の青は、選択中の行の地を除けば数か所の点と線に収まる。

**The Two Grounds Rule.** ダークとライトは同じ役割名の入れ替えで作る。部品は `var(--bg)` のようにカスタムプロパティで色を引き、テーマごとの値を部品側に書かない。

**The Dashed For Missing Rule.** 入っていないハーネスは、破線の枠と「未検出」の文字の両方で示す(絞り込みチップ、一覧の文字バッジ、詳細ペインの読み込み表)。薄い灰色だけで「無い」を表さない。

## Typography

**Display Font:** なし(見出し用の書体は持たない)
**Body Font:** Segoe UI Variable Text(Segoe UI、Yu Gothic UI、BIZ UDPGothic、system-ui へ順に退避)
**Label/Mono Font:** Cascadia Mono(Consolas、ui-monospace へ退避)。ファイルの場所の表示にだけ使う。

**Character:** Windows の UI 書体そのままの、道具としての文字。大きさの差ではなく、太さ(400 と 600)と色(`text` と `muted`)の差で階層を作る。

### Hierarchy
- **Title** (600, 16px, 22px): 詳細ペインの資産名。画面で一番大きい文字。
- **Brand** (600, 14px, 1.4): 上端の製品名。
- **Body** (400, 13px, 1.4): 本文の基準。検索欄の入力、種類タブ、詳細ペインの値。行の名前は同じ大きさの 600(Body Strong)。
- **Label** (400, 12px, 1.4): 説明・出所・範囲・列見出し・ボタン・セグメント・チップ・状態バー。一覧の大半はこの大きさ。詳細ペインのセクション見出しは 600(Label Strong)で `muted` の色。
- **Figures** (400, 12px, `tnum`): 件数と更新日。等幅数字で桁をそろえ、日付は右寄せ。
- **Caption** (400, 11px, 18px): 状態ピル(更新あり・無効・更新元不明)と、チップ内の「未検出」。
- **Badge** (600, 10px, 1): ハーネスの文字バッジ C/P/O/X/S。
- **Mono** (400, 12px): 詳細ペインのファイルの場所。`muted` の色で、折り返しを許す。

### Named Rules
**The Weight Not Size Rule.** 新しい階層が欲しくなったら、大きさを足す前に 600 と `muted` で分ける。運用画面に 16px を超える文字は置かない。

**The Tabular Figures Rule.** 件数・日付など並べて比べる数字には `font-variant-numeric: tabular-nums` を付ける。

## Layout

縦は固定の帯の積み重ねで、上から製品名の帯(52px)、種類タブの帯(48px)、絞り込みの帯(最小 44px、折り返しあり)、一覧と詳細の本体(残り全部)、状態の要約 1 行(28px)。帯の左右の余白は 16px、帯の区切りは `border` の 1px 線。

本体は 2 列のグリッドで、左が一覧(`minmax(0, 1fr)`)、右が詳細ペイン(384px)。一覧は自分の幅を container query で測り、列を順に落とす。900px 以下で出所の列、700px 以下で説明と範囲の列を消して説明を名前の下に回し(行は 50px に伸びる)、480px 以下で列見出し・更新日・状態の列を消して状態ピルを説明の頭に移す。名前と説明は 1 行で省略記号を付けて切り、行の高さを変えない。

ウィンドウ幅では 3 段に変わる。1180px 以下で詳細ペインが 340px、検索欄が 280px に縮む。899px 以下で詳細ペインは一覧の上に重なる全面表示になり、行を開いたときだけ現れて閉じるボタンと Esc で閉じる。上端の帯は折り返して検索欄が 2 行目の全幅に回る。520px 以下で絞り込みは「絞り込み」ボタンの中に畳まれ、種類タブは右端を透明に溶かして横スクロールを示す。

間隔は 2・4・6・8・10・12・16・20px の段で、部品の中は 6〜8px、列の間は 10px、帯の左右と大きな区切りは 16px、詳細ペインの内側は 20px。

### Named Rules
**The Fourteen Rows Rule.** 1440×900 の画面で、一覧は 14 行以上を見せる。行を太らせたり、行の間に余白を挟んだりして、この行数を下回らせない。

## Elevation & Depth

ほぼ平らな世界で、奥行きは影ではなく明度の一段差(`bg` → `surface` / `raised`)と 1px の罫線で作る。詳細ペインは影を持たず、左の罫線と一段明るい地だけで一覧から分かれる。重なりが生じる狭い画面の詳細ペインも、影なしで一覧を覆う。

### Shadow Vocabulary
- **セグメントのつまみ** (`box-shadow: 0 1px 2px var(--shadow)`): セグメントで選ばれている項目の下にだけ付く、ごく薄い影。押し込まれたつまみの質感を出す。
- **検索欄の焦点** (`box-shadow: 0 0 0 1px var(--accent)`): 焦点が入った検索欄の枠を 2px 相当に太らせる。奥行きではなく枠の延長。
- **一覧の焦点** (`box-shadow: inset 0 0 0 2px var(--focus)`): 一覧(listbox)全体に焦点があるときの内側の輪。

### Named Rules
**The Flat Ledger Rule.** 面・行・ペインに落ち影を付けない。影はセグメントのつまみ 1 か所だけで、他は焦点の輪としての box-shadow に限る。

## Shapes

角は小さく、ほぼ 1 種類にそろえる。行・ボタン・入力・チップ・セグメントの台・頭文字タイルは 6px の角丸。その内側に入る小さな部品(セグメントの項目、ハーネスの文字バッジ)は 4px。詳細ペインの 40px の頭文字タイルとスイッチは 8px。丸みが際立つのは 3 つだけで、種類タブ(高さ 30px に対して 15px、両端が半円)、状態ピル(高さ 18px に対して 9px)、状態や絞り込みの小さな点(円)。

枠はすべて 1px の実線で、破線は「未検出」の表現に取っておく。

## Components

部品は標準の型を崩さず、寸法を揃えて静かに並べる。目立たせるのは選択と主操作だけ。

### Buttons
- **Shape:** 小さな角丸(6px)、高さ 28px、左右 12px、アイコンとの間 6px。
- **Default:** 透明の地に `border-strong` の 1px 枠、`text` の 12px。終了・再読み込み・絞り込みの解除などに使う。
- **Primary:** `accent` の地と枠、白の 12px・600。詳細ペインの「更新を確認」だけが主ボタン。
- **Hover / Focus:** 通常は `hover` の地。主ボタンは青に黒を 12% 混ぜて一段沈める。焦点は全体共通の 2px の `focus` の輪(2px 外側)。
- **Disabled:** 不透明度 0.55、カーソルは not-allowed。

### Chips(ハーネスの絞り込み)
- **Style:** 透明の地に `border` の 1px 枠、角丸 6px、高さ 26px。左に 16px の文字バッジ(`badge` の地、`badge-border` の枠)、右にハーネス名。
- **State:** 選択中は枠が `accent`、地が `selected`(`aria-pressed`)。未検出は枠も文字バッジも破線になり、名前は `muted`、後ろに 11px の「未検出」が付き、押せない。

### Segmented controls
- **Style:** `field` の地に `border` の枠を持つ台(角丸 6px、内側 2px)。項目は高さ 24px(小さい版は 22px)、角丸 4px、`muted` の 12px。
- **State:** 選ばれた項目は `raised` の地と `text` の文字、下に薄い影。件数を添えるときは `muted` の等幅数字。自分のもの/探索、言語、範囲、状態の切り替えに使う。

### Kind tabs(種類タブ)
- **Style:** 両端が半円のタブ(高さ 30px)、`muted` の 13px、名前の後ろに `muted` の 12px の件数。
- **State:** なぞると `hover` の地と `text`。選択中は `raised` の地、`text` の 600、下端中央に幅 16px・高さ 2px の青い線。矢印キー・Home・End で移る。

### Inputs / Fields
- **Style:** 検索欄は `field` の地、`border` の 1px 枠、角丸 6px、高さ 30px、左に 14px の虫眼鏡。プレースホルダーは `muted`。
- **Focus:** 枠が `accent` に変わり、外側に 1px の `accent` の輪を足す。文字カーソルも青。
- **Sort select:** 並べ替えは `border-strong` の枠を持つボタン型(高さ 28px)の中にネイティブの select を透明に置き、前後に並べ替えアイコンと下向きの山形を添える。焦点は枠の外の 2px の輪。

### Asset list rows(資産の行)
- **Shape:** 高さ 38px、角丸 6px、左右 10px。列は「頭文字タイル 24px・名前・説明・出所・読み込み・範囲・更新日・状態・スイッチ」で、見出し行と同じグリッドを共有する。
- **Color:** 地は透明。なぞると `hover`、選択中は `selected` の地になり、頭文字タイルの地も `tile-sel` に変わる。名前は 600、それ以外の列は `muted` の 12px。無効の資産は名前も `muted` になる。
- **Behavior:** 一覧全体が 1 つの listbox で、上下矢印・Home・End で選択が動き、Enter / Space で詳細を開く。

### Harness badges(読み込み表示)
- **Style:** 16px 四方、角丸 4px、10px・600 の文字 C/P/O/X/S を 3px 間隔で 5 つ、いつも同じ順に並べる。
- **State:** 読んでいるハーネスは `badge-on` の地に `badge-on-text` の文字で反転する。読んでいないものは `border` の枠に `faint` の文字。未検出は破線の枠。順番を固定しているので、位置で何のハーネスかが分かる。

### Status pills(状態ピル)
- **Style:** 11px、行の高さ 18px、角丸 9px、左右 7px、`border-strong` の 1px 枠、`muted` の文字。
- **Variants:** 「更新あり」だけが青(枠 `accent`、文字 `accent-text`)。「無効」「更新元不明」は灰のまま。有効で最新の資産にはピルを付けない。詳細ペインでは範囲の表示にも同じピルを使う。

### Switches
- **Style:** 28×16px、角丸 8px、12px の丸いつまみ。オフは `border-strong` の地に `knob-off` のつまみ、オンは `accent` の地に白のつまみが右へ寄る。
- **Note:** 現在の版では表示専用で、不透明度 0.6 に落として操作できないことを示している。

### Detail pane(詳細ペイン)
- **Style:** `surface` の地、左に `border` の 1px、内側 20px(下 24px)。頭に 40px の頭文字タイルと 16px の資産名、その下に 12px の説明。
- **Sections:** 「読んでいるハーネス」「実体は 1 つ」(または「場所」)「更新元」「操作」を、`border` の上線と 12px・600・`muted` の見出しで区切る。読み込みの表は 28px の行で、文字バッジ・ハーネス名(104px)・経路(リンク経由など)を並べる。
- **Actions:** 「無効にする」(通常ボタン)と「更新を確認」(主ボタン)を並べ、下に影響範囲の注記(何個のハーネスから消えるか)を 12px の `muted` で添える。

### Navigation and status bar
- **Top bar:** 製品名、自分のもの/探索のセグメント、検索欄、余白、言語のセグメント(小)、終了ボタン。
- **Status bar:** 最下段 28px、`muted` の 12px で「更新あり n 件・無効 n 件・未検出のハーネス」を 1 行で要約する。先頭の 6px の点は、更新があるときだけ青、ないときは `border-strong`。

### Empty and error states
- 一覧の位置の上から 72px 下に、中央寄せで最大 40 文字幅。20px の線のアイコン、600 の 1 行、`muted` の説明、必要なら通常ボタン(再試行・絞り込みの解除)。全画面の状態(探索・終了済み・期限切れ)は 24px のアイコンで同じ型を中央に置く。

### Icons
- 16px 四方の枠に線幅 1.5px・丸い端の線画で描いた SVG。`currentColor` で文字色に従い、ボタンやチップの中では 14px で使う。

## Do's and Don'ts

### Do:
- **Do** 色は必ず `var(--bg)`、`var(--accent)` などのカスタムプロパティで引き、ダークとライトの両方で同じ役割になるようにする。
- **Do** 一覧の行は 38px、角丸 6px、列の位置は全行共通に保ち、1440×900 で 14 行以上を見せる。
- **Do** 状態は文字でも示す(「更新あり」「無効」「更新元不明」「未検出」)。未検出は破線の枠も併せて使う。
- **Do** 青は選択・主ボタン・スイッチのオン・更新あり・焦点に限り、青を文字に使うときは `accent-text` を使う。
- **Do** 件数と日付は等幅数字(`tabular-nums`)でそろえ、日付は右寄せにする。
- **Do** 新しい部品はまず既存の型(6px の角丸、1px の枠、12px の文字、28px のボタン、24px のセグメント項目)に合わせる。
- **Do** ファイルの場所は詳細ペインの中で、等幅・`muted`・12px の補助情報として見せる。

### Don't:
- **Don't** パスや設定キーを一覧の主役にしない。一覧に出すのは名前・説明・出所・読み込み・状態で、パスは詳細ペインに置く。
- **Don't** 行の高さや余白を広げて、1 画面に見える件数を減らさない。
- **Don't** 状態を薄い灰色だけで表さない。
- **Don't** 面・行・ペインに落ち影を付けない。影はセグメントのつまみだけ。
- **Don't** Web フォントを読み込まない。OS の書体だけで表示する。
- **Don't** 青を見出し・アイコン・装飾に広げない。
- **Don't** 部品の中にテーマごとの色の値を直接書かない。
