# UE のマテリアルと同名のシェーダーを Maya に作る

Maya から FBX を UE に取り込んだときに、既存のマテリアルがすぐ割り当てられるようにするための試作スクリプト。
Maya 側では見た目の確認用に BaseColor だけをつなぐ。

## 使い方

### 1. UE（5.7）
1. プラグインの Python Editor Script Plugin を有効にする
2. コンテンツブラウザで、マテリアルかマテリアルインスタンスを選ぶ（複数可）
3. 「ファイル > Python スクリプトを実行」で `ue_export_materials.py` を選ぶ
4. `<UE プロジェクト>/Saved/Cliotheca/materials.json` ができる

### 2. Maya
1. 初回だけ：ボタンを置きたいシェルフを開き、`maya_import_materials.py` を Maya のビューポートにドロップする。シェルフに「UE」のボタンができる
   - ボタンはこのファイルの場所を覚えるので、後から移動したらもう一度ドロップする
2. ボタンを押し、1 でできた `materials.json` を選ぶ
3. 次からは、ボタンを押すだけで同じ JSON を読み直して更新する。別の JSON にするときは、ボタンの右クリックメニューから選び直す

## UE を開かずに全マテリアルを書き出す（試作）
UE を画面なしで裏で動かし、`/Game` 以下のマテリアルをすべて書き出す。Cliotheca に組み込む前に、かかる時間を測るためのもの。

1. Python Editor Script Plugin を有効にしたプロジェクトで使う。`ue_export_all.bat`、`ue_export_all.ps1`、`ue_export_materials.py` を、パスに空白を含まない同じフォルダに置く
2. `.uproject` を `ue_export_all.bat` にドラッグする
3. 終わると、マテリアルの数とかかった時間が表示される

出力は `<UE プロジェクト>/Saved/Cliotheca/all_materials.json`、ログは同じ場所の `export_all.log`。
プロジェクトのアセットは変更しない。UE が見つからないときは、PowerShell から `-Engine` で UE のフォルダを指定する。

`all_materials.json` を Maya で選ぶと、全マテリアル分のシェーダーができるので注意。

## 動作
- シェーダー（`standardSurface`）を UE のマテリアルと同名にする。シェーディンググループは `<シェーダー名>SG`
- BaseColor は、テクスチャのパラメータ名、テクスチャ名の末尾の順に探す。候補は `ue_export_materials.py` の先頭で変えられる
- BaseColor や元ファイルが見つからないときは、テクスチャなしで同名のシェーダーだけ作る
- 同名のシェーダーがすでにあれば作り直さず、BaseColor の画像だけ差し替える。手で組んだノードがつながっているときは触らない
- 次のものは作らずに知らせる
  - Maya のノード名に使えない文字（日本語、`-` など）を含む名前
  - 別フォルダにある同名マテリアルの 2 個目以降
  - シェーダー以外のノードが同じ名前を使っている場合

Normal と ORM は未対応（将来の候補）。JSON の `textures` に項目を足せる形にしてある。

## テスト
`python -m unittest discover -s tests`

UE と Maya の API を模した環境で動かすテスト。UE と Maya 本体での動作は、これでは確認できない。
