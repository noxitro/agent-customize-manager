---
name: Agent Customize Manager
description: 導入済みの skill・MCP・agent・command・plugin を、包装とラベルの見た目で一覧する
colors:
  package-green: "#1d573c"
  package-green-deep: "#164530"
  package-ink: "#f4f2e9"
  package-ink-soft: "#c4d8cb"
  label-white: "#ffffff"
  label-tint: "#f4f3ee"
  ink: "#131614"
  ink-soft: "#4a524d"
  ink-faint: "#6b726d"
  hairline: "#cfd1c8"
  selection-green: "#e3eee7"
  update-yellow: "#f5c400"
  warning-rust: "#9d2a12"
  warning-wash: "#fbeee8"
  focus-blue: "#1f6fd1"
typography:
  headline:
    fontFamily: "Yu Gothic UI, Segoe UI, Meiryo, system-ui, sans-serif"
    fontSize: "1.5rem"
    fontWeight: 900
    lineHeight: 1.15
    letterSpacing: "-0.01em"
  title:
    fontFamily: "Yu Gothic UI, Segoe UI, Meiryo, system-ui, sans-serif"
    fontSize: "1rem"
    fontWeight: 800
    lineHeight: 1.4
  body:
    fontFamily: "Yu Gothic UI, Segoe UI, Meiryo, system-ui, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "Yu Gothic UI, Segoe UI, Meiryo, system-ui, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 800
    lineHeight: 1.5
  mono:
    fontFamily: "Cascadia Mono, Consolas, BIZ UDGothic, monospace"
    fontSize: "0.75rem"
    fontWeight: 400
    lineHeight: 1.6
rounded:
  none: "0px"
  switch: "7px"
spacing:
  row: "6px"
  gutter: "24px"
  gap: "16px"
  label-pad: "18px"
components:
  button-quit:
    backgroundColor: "{colors.package-green}"
    textColor: "{colors.package-ink}"
    rounded: "{rounded.none}"
    padding: "4px 14px"
  button-quit-hover:
    backgroundColor: "{colors.package-ink}"
    textColor: "{colors.package-green}"
  button-plain:
    backgroundColor: "{colors.label-white}"
    textColor: "{colors.ink}"
    rounded: "{rounded.none}"
    padding: "5px 14px"
  button-plain-hover:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.label-white}"
  button-not-yet:
    backgroundColor: "{colors.label-white}"
    textColor: "{colors.ink-faint}"
    rounded: "{rounded.none}"
    padding: "7px 10px"
  chip-filter:
    backgroundColor: "{colors.label-white}"
    textColor: "{colors.ink}"
    typography: "{typography.label}"
    rounded: "{rounded.none}"
    padding: "2px 9px"
  chip-filter-selected:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.label-white}"
  tag-update:
    backgroundColor: "{colors.update-yellow}"
    textColor: "{colors.ink}"
    typography: "{typography.label}"
    padding: "0 6px"
  input-search:
    backgroundColor: "{colors.label-white}"
    textColor: "{colors.ink}"
    rounded: "{rounded.none}"
    height: "34px"
  tab-kind-selected:
    backgroundColor: "{colors.label-white}"
    textColor: "{colors.ink}"
    padding: "9px 16px 10px"
  row-selected:
    backgroundColor: "{colors.selection-green}"
    textColor: "{colors.ink}"
---

# Design System: Agent Customize Manager

## Overview

**Creative North Star: "包装と一括表示のラベル"**

画面全体は 1 つの包装で、外枠(上部の帯と種類タブ)が深い緑の包み、作業面がそこに貼られた白いラベルです。食品の一括表示のように、項目名と値を罫線の枠で区切り、階層は線の太さだけで作ります。影・角丸のカード・グラデーション・丸い札は使いません。

密度を優先します。全画面に近い幅で 20 行以上が一度に見え、片付ける対象(更新あり・無効・状態不明)をすぐに見つけられることが目的です。右側の詳細は、選んだ資産の「一括表示」です。どのハーネスがどこから読んでいるか、何を伏せているか、何がまだ操作できないかを、1 枚のラベルで答えます。

ダークでは、包装は夜の深緑、ラベルは墨色、罫線は生成りになります。構造と記号はライトと同じです。

**Key Characteristics:**
- 深い緑の包装と白いラベルの 2 層だけ
- 太い帯 6px・中線 2px・細線 1px の罫線による階層
- 経路は形の記号(● ○ ◎ ▲ · /)、状態は線の形(破線・点線)と黄色の札
- 角は直角。丸いのはスイッチだけ
- システムフォント 1 系統、数字は等幅

## Colors

包装の深緑 1 色と、ラベルの白・墨の中間色、意味を持つ黄色と錆色だけでできています。

### Primary
- **包装の深緑** (package-green): 上部の帯、種類タブの地、作業面の外側。画面の 3〜4 割を占める「包装」の色です。
- **包装の濃い深緑** (package-green-deep): 包装の上での hover。

### Secondary
- **札の黄色** (update-yellow): 「更新あり」の札と、絞り込みの件数のうち片付ける対象の数。ほかには使いません。

### Neutral
- **ラベルの白** (label-white): 一覧と詳細の作業面、検索欄の地。
- **ラベルの淡い地** (label-tint): 中身の表示(pre)の地。
- **墨** (ink): 本文、罫線、選んだ絞り込みの地。
- **薄墨** (ink-soft): 説明・出所・補足。
- **淡墨** (ink-faint): 読まないハーネス、押せないボタン、無効の手がかり。白の上で 4.5:1 以上。
- **細線の灰** (hairline): 行の区切り。
- **包装の上の生成り** (package-ink / package-ink-soft): 包装の上の文字。淡い方は選んでいないタブや件数の要約。
- **選択の淡緑** (selection-green): 選んだ行の地。2px の深緑の枠と組みます。
- **錆色** (warning-rust / warning-wash): 設定を読めなかったハーネスの通知、資産の警告、失敗のメッセージ。
- **焦点の青** (focus-blue): キーボードの焦点の輪だけ。

### Named Rules
**黄色は片付ける印の規則。** 黄色の札は「更新あり」にだけ使う。強調や装飾に転用しない。

**色だけで言わない規則。** 状態は必ず文字と線の形を伴う。無効は破線の下線、状態不明は点線の下線、未検出は破線の枠か斜線。

## Typography

**Body Font:** Yu Gothic UI(Segoe UI・Meiryo・system-ui に落ちる)
**Label/Mono Font:** Cascadia Mono(Consolas・BIZ UDGothic に落ちる)。パス・キー名・ファイルの中身だけに使う。

**Character:** Web フォントは使わない決まりなので、システムの UI 書体 1 系統を太さで階層づけます。見出しは 900 の極太、ラベルの項目名は 800、本文は 400 です。

### Hierarchy
- **Headline** (900, 1.5rem, 1.15): 詳細ラベルの資産名・掲載名、終了・期限切れの見出し。
- **Title** (800, 1rem): 状態メッセージの見出し、上部の製品名。
- **Body** (400, 0.8125rem, 1.5): 一覧の行、詳細の値。説明文は最大 65ch。
- **Label** (800, 0.75rem): 列見出し、絞り込みの凡例、チップ。
- **Mono** (400, 0.75rem, 1.6): 置き場所、設定ファイル、キー名、中身の表示。

### Named Rules
**数字は揃える規則。** 件数と日付は `font-variant-numeric: tabular-nums`。

## Layout

- 広い幅(1024px 以上)は 2 列: 左に一覧のラベル、右に詳細のラベル(1500px 以上で 440px、1280〜1499px で 400px、1024〜1279px で 360px)。外側の余白は 24px、列の間は 16px。詳細に出すものが無いとき(0 件・失敗・該当なし)は、一覧を全幅にする(包装の色の空きを作らない)。
- 一覧は CSS grid の行で、列は 名前・説明・出所・読み込み(5 つの記号)・範囲・更新日・状態・有効。1440px 未満では出所を、1200px 未満では範囲と更新日もたたむ(どちらも詳細にある)。説明は 1 行で省略し、120px より狭くしない。
- 1023px 以下は 1 列。行は「名前+状態/説明/記号+範囲・日付」の 3 段に組み替え、詳細は全面に重ねる(焦点を見出しへ移し、Esc で閉じて行へ戻す)。絞り込みは「絞り込み」ボタンの下にたたむ。
- 759px 以下では上部の帯を 3 段(製品名と言語・終了/自分のもの・探索/検索)にする。
- 一覧と詳細はそれぞれの中でスクロールし、列見出しは上に貼り付く。

## Elevation & Depth

影は使いません。奥行きは「包装の上にラベルが貼られている」2 層だけで表し、ラベルの中は罫線の太さで区切ります。重なる要素(狭い幅の詳細)も、影ではなく画面全体を覆うことで前に出します。

### Named Rules
**罫線が階層の規則。** 区切りの強さは 6px の帯 > 2px の中線 > 1px の細線の 3 段だけ。余白や影で区切りを作らない。

## Shapes

すべて直角です。例外は有効のスイッチ(丸い溝と丸いつまみ)だけで、これは「スイッチ」という慣習の形を保つためです。詳細ラベルは 3px の墨の枠で囲みます。

## Components

### Buttons
- **終了(包装の上):** 1.5px の生成りの枠、地は透明。hover で生成りの地に深緑の文字。終了中は破線の枠になり押せない。
- **普通のボタン(ラベルの上):** 1.5px の墨の枠、白い地。hover で墨の地に白の文字。再試行・条件を解除など。
- **次の版で使えるボタン:** 1.5px の破線の淡墨の枠、淡墨の文字、錠の記号、`cursor: not-allowed`。下に必ず「次の版で使えるようになります」を添える。hover しても変わらない。P4a からは「更新を確認」だけに使う。
- **主ボタン(確認の画面の「適用」):** 墨の地に白の文字、1.5px の墨の枠。hover で包装の深緑の地。適用中は破線の枠で押せない。主ボタンは確認の画面にだけ置く。
- **包装の上のボタン(バックアップ):** 1.5px の淡い生成りの枠、地は透明。hover で濃い深緑の地。

### Switches(P4a)
- **有効のスイッチ:** 丸い溝(30×16px、1.5px の枠)と丸いつまみ。押せる範囲は 34×24px。有効は墨で塗った溝・つまみは右。無効は破線の溝・つまみは左。一部のハーネスだけ有効は、つまみを中央で塗る(文字でも「一部で無効」と出す)。分からないは点線の溝・つまみは中央。押せない(acm では切り替えられない、確認中)は淡墨の破線で `cursor: not-allowed`、理由を title と読み上げに添える。押せない有効は溝を塗らず(破線を見せ)、右のつまみだけを塗る。「一部で無効」「状態不明」は読み上げの名前にも添える(`role="switch"` は中間の状態を表せないため)。色だけで状態を言わない。
- **置き場所:** 一覧の右端(読んでいるハーネスをまとめて切り替える)と、詳細の「読み込み」欄の各ハーネスの行(そのハーネスだけ)。一覧のスイッチは選んでいる行だけが Tab で止まる。狭い幅の一覧には出さず、詳細で切り替える。

### 確認の画面とバックアップ(P4a)
- **重ね方:** 影は使わず、画面全体を包装の深緑(88%)で覆い、その上に 3px の墨の枠のラベルを置く(幅 760px まで)。759px 以下ではラベルが全面になる。焦点は箱の中を回り、Esc で閉じ(適用中は閉じない)、閉じたら開いた元のスイッチやボタンへ戻す。
- **確認の画面:** 見出しの下に 6px の帯、項目名と値の 2 列の表(一括表示のラベルと同じ組み方)。「影響するハーネス」は「有効 → 無効」を線の形で、「書き換えるファイル」はパス(等幅)と「設定・書き換え」などの種類、変わるキーの前・後の小さな表(等幅。足される値は選択の淡緑の地)。値は伏せ字のまま。最後に「バックアップ」の置き場所。操作は「適用」(主ボタン)と「やめる」。
- **状態:** 確かめている・適用している(role="status")、適用した(見出しが「適用しました」、バックアップの場所、「変わったこと」の表、「元に戻す」の普通のボタン)、失敗(錆色の通知。ファイルが変わった・期限切れは「確かめ直す」を主ボタンにする。サーバーの文は 1 文ずつに分けて先頭だけを太字にし、CLI の出力は等幅の枠に分ける。「バックアップを開く」を添える)、切り替えられない(見出しが「この切り替えはできません」)。開いたときに焦点を置く見出しには、焦点の輪を出さない(操作できる要素ではないため)。
- **バックアップの一覧:** 同じ重ね方。日時・種類・状態(適用済み以外は破線の下線)・題名・書き換えたファイル・置き場所を細線で区切って並べ、「この変更の前に戻す」(普通のボタン)は確認の画面へ進む(確認の見出しの下に、どの日時のどの変更かを添える。「やめる」は一覧へ戻る)。

### Chips
- **絞り込みのチップ:** 1px の墨の枠の直角の札。選ぶと墨の地に白の文字。中身はラジオボタン(状態・範囲)とチェックボックス(ハーネス)。ハーネスは 1 つも選ばないのが既定(絞り込まない)で、選んだものだけを墨で塗る。既定の画面で墨の地になるのは「すべて」の 2 枚だけにして、黄色の件数より重くしない。「状態不明」のチップは、あるときだけ出す。
- **未検出のハーネス:** 破線の枠と淡墨の文字で、押せない。

### Inputs / Fields
- **検索欄:** 包装の上の白い帯(高さ 34px)。焦点で生成りの 2px の輪。`/` で焦点が移り、↓ か Enter で一覧の行へ移る。
- **並べ替え:** 墨の枠の直角の select に、描いた山形の記号。

### Navigation
- **自分のもの / 探索:** 生成りの枠で囲んだ 2 つの押しボタン。選んだ方は生成りの地に深緑の文字。
- **種類タブ:** 包装の上のタブ。選んだタブは白い地で、下のラベルにつながって見える。件数は細字。その種類に「更新あり」があれば、件数の隣に黄色の小さな札で数を出す(黄色の規則の範囲)。検索している間は、件数を検索に一致した数に替える。矢印キー・Home・End で移動。右端に「すべての種類で n 件」(1024px 未満では出さない)と、「再読み込み」(包装の上のボタン。読み直している間は破線の枠)を分けて置く。

### 探索(マーケットの閲覧)
- 自分のものと同じ骨組み: 包装の上に種類タブ(MCP・Plugins・Skills)、左に一覧のラベル、右に一括表示のラベル。
- **掲載元の表:** 一覧のラベルの先頭に、2px の中線から始まる細線の表。掲載元・件数・状態・取得(手元の写し/いま取得/保存した取得分と日時)。「取得できませんでした」は錆色の破線の下線、「前回の取得分」は点線の下線、「登録なし」は薄墨。理由の文は行の下に錆色で添える。右上に「再取得」の普通のボタン(再取得している間は破線の枠)。資産の「更新」と紛れないよう、掲載の取り直しは「再取得」と呼ぶ。
- **手元の印:** 「導入済み」(取得元まで一致)は 2px の実線の下線、「同じ名前あり」(名前だけ一致)は薄墨と点線の下線。黄色は使わない。「非推奨」は破線の下線。凡例を一覧の下に常に出す。
- **外部へのリンク:** 詳細の「リンク」欄だけ。下線付きの太字に外向きの矢印の記号、下に URL を等幅で出す。新しいタブで開く。
- 導入のボタンは「次の版で使えるボタン」の形で、導入するとサードパーティのコードが動くことを理由の文に書く。

### 経路の記号(Signature)
読み込みの経路を 12px の SVG で描く: 直接は黒丸、リンク経由は白丸、共有の置き場所は二重丸、プラグイン経由は黒三角、読まないは小さな点、未検出は斜線。一覧では 5 つのハーネスの位置に固定して並べ、列見出しに C・P・O・X・S の頭文字を置く。一覧の下に凡例を常に出す。

### 一括表示のラベル(Signature)
詳細は 3px の枠の箱。資産名の下に 6px の帯、項目名と値は 1px の罫線の 2 列の表(項目名の列は 96px、右に縦の罫線)。MCP の接続は入れ子の表で、env と headers はキー名だけを等幅の小さな札で並べ、「値は伏せています」を添える。中身は 2px の中線の下に、淡い地の等幅で表示する。

## Do's and Don'ts

### Do:
- **Do** 区切りは 6px・2px・1px の罫線の 3 段で作る。
- **Do** 状態を文字と線の形で示す(無効は破線、状態不明は点線、更新ありは黄色の札)。
- **Do** まだ使えない操作は破線の枠と錠の記号で出し、理由の文を添える。
- **Do** パス・キー名・ファイルの中身だけを等幅にする。

### Don't:
- **Don't** 影・角丸のカード・グラデーション・ガラスの効果を使わない。
- **Don't** 選んだ行や通知の左だけに太い色の線を引かない(選択は全周の 2px の枠)。
- **Don't** 黄色を「更新あり」以外に使わない。
- **Don't** 文字の絵記号(絵文字や記号の文字)をアイコンの代わりにしない。アイコンと経路の記号は SVG で描く。
