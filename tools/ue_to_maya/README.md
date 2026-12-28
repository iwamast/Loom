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
Maya 2025 以降（PySide6）で動く。

1. 初回だけ：`maya_import_materials.py` と `maya_material_window.py` を同じフォルダに置く。ボタンを置きたいシェルフを開き、`maya_import_materials.py` を Maya のビューポートにドロップする。シェルフに「UE」のボタンができる
   - ボタンはファイルの場所を覚えるので、後から移動したらもう一度ドロップする
   - 以前の版のボタンがあるときも、もう一度ドロップすると新しいボタンに置き換わる
2. ボタンを押すとウィンドウが開く。「JSON を選ぶ...」で、1 でできた JSON を選ぶ。次からは同じ JSON を自動で読む
3. 作るものを決めて、下のボタンを押す
   - **チェックした N 個を生成・更新**：一覧でチェックしたものだけ。複数の行を選んでからチェックすると、まとめて切り替わる。絞り込みで隠れているチェックも含む
   - **条件に合う N 個を生成・更新**：絞り込みで表示中のものすべて。チェックは関係ない

名前の絞り込みは、カンマで区切ると「どれかに合うもの」、空白で区切ると「すべて含むもの」になる。`Bld, Prop wood` なら、`Bld` を含むものと、`Prop` と `wood` の両方を含むもの。

絞り込みの条件は、名前、UE のフォルダ（下の階層も含む）、BaseColor（あり／単色／ファイルなし／なし）、Maya のシーンにあるか（未作成／作成済み）。
ボタンの右クリックメニューからは、ウィンドウを開かずに JSON のマテリアルをすべて作成・更新できる。

## UE を開かずに全マテリアルを書き出す（試作）
UE を画面なしで裏で動かし、`/Game` 以下のマテリアルをすべて書き出す。Cliotheca に組み込む前に、かかる時間を測るためのもの。

1. Python Editor Script Plugin を有効にしたプロジェクトで使う。`ue_export_all.bat`、`ue_export_all.ps1`、`ue_export_materials.py` を、パスに空白を含まない同じフォルダに置く
2. `.uproject` を `ue_export_all.bat` にドラッグする
3. 終わると、マテリアルの数とかかった時間が表示される

出力は `<UE プロジェクト>/Saved/Cliotheca/all_materials.json`、ログは同じ場所の `export_all.log`。
プロジェクトのアセットは変更しない。UE が見つからないときは、PowerShell から `-Engine` で UE のフォルダを指定する。

`all_materials.json` を Maya のウィンドウで開けば、必要なものだけを選んで作れる。

## 動作
- シェーダー（`standardSurface`）を UE のマテリアルと同名にする。シェーディンググループは `<シェーダー名>SG`
- BaseColor は、テクスチャのパラメータ名、テクスチャ名の末尾の順に探す。候補は `ue_export_materials.py` の先頭で変えられる
- 元ファイルがこの PC にないテクスチャは、UE から JSON の隣の `textures/` に PNG で書き出して使う
- テクスチャと単色をスイッチで切り替えるマテリアルは、スイッチがオフなら単色にする。スイッチと色のパラメータ名も `ue_export_materials.py` の先頭で変えられる
- `__PLACEHOLDER` フォルダの仮テクスチャは BaseColor とみなさない。代わりに、葉や草の色（`Leaf Color`、`Grass Color`）が親の Material の既定値から変えてあれば、その色の単色にする
- BaseColor や画像が見つからないときは、テクスチャなしで同名のシェーダーだけ作る
- 同名のシェーダーがすでにあれば作り直さず、BaseColor の画像だけ差し替える。手で組んだノードがつながっているときは触らない
- 次のものは作らずに知らせる
  - Maya のノード名に使えない文字（日本語、`-` など）を含む名前
  - 別フォルダにある同名マテリアルの 2 個目以降
  - シェーダー以外のノードが同じ名前を使っている場合

Normal と ORM は未対応（将来の候補）。JSON の `textures` に項目を足せる形にしてある。

## JSON の形式
Arkitekt のマテリアルカタログ（`catalog_version` 1）に合わせてある。Maya のウィンドウは、Arkitekt が書き出した `catalog.json` も読める。
Arkitekt でも読めるが、モデルのスロットごとの既定マテリアル（`meshes`）は空なので、Arkitekt で使うには Arkitekt 側の対応が必要。
以前の形式（`version` 1）の JSON は読めない。UE からもう一度書き出す。

## テスト
`python -m unittest discover -s tests`

UE と Maya の API を模した環境で動かすテスト。ウィンドウのテストは PySide6 があるときだけ動く。UE と Maya 本体での動作は、これでは確認できない。
