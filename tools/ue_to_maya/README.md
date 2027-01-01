# UE のマテリアルと同名のシェーダーを Maya に作る

Maya から FBX を UE に取り込んだときに、既存のマテリアルがすぐ割り当てられるようにするための試作スクリプト。
Maya 側では見た目の確認用に BaseColor だけをつなぐ。

## 使い方

### 1. UE（5.7）
1. プラグインの Python Editor Script Plugin を有効にする
2. コンテンツブラウザで、マテリアルかマテリアルインスタンスを選ぶ（複数可）
3. 「ファイル > Python スクリプトを実行」で `ue_export_materials.py` を選ぶ
4. `<UE プロジェクト>/Saved/Loom/materials.json` ができる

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
UE を画面なしで裏で動かし、`/Game` 以下のマテリアルをすべて書き出す。Loom に組み込む前に、かかる時間を測るためのもの。

1. Python Editor Script Plugin を有効にしたプロジェクトで使う。このフォルダのファイルをすべて、パスに空白を含まないフォルダに置く
2. `.uproject` を `ue_export_all.bat` にドラッグする
3. 終わると、マテリアルの数とかかった時間が表示される

出力は `<UE プロジェクト>/Saved/Loom/all_materials.json`、ログは同じ場所の `export_all.log`。
前の名前の `Saved/Cliotheca` と `cliotheca_materials.json` があれば、書き出すときに `Saved/Loom` と `loom_materials.json` に名前を変える。場所を覚えている Maya と Arkitekt では、JSON を選び直す。
取ったままの情報は `all_materials_raw.json` に入る。プロジェクトのアセットは変更しない。UE が見つからないときは、PowerShell から `-Engine` で UE のフォルダを指定する。

`all_materials.json` を Maya のウィンドウで開けば、必要なものだけを選んで作れる。

## BaseColor に使うパラメータを指定する
何も指定しなければ、親マテリアルのノードを BaseColor から逆にたどり、マテリアルインスタンスごとに、スイッチの値で実際に使われるテクスチャか色を選ぶ（`material_graph.py`）。

- マテリアル関数、Named Reroute、Material Attributes の中もたどる。Unlit のマテリアルは Emissive Color をたどる
- Lerp の Alpha や UV につながるもの、R だけなど 1 色分だけ使うテクスチャは、マスクとみなして後回しにする
- 使われるテクスチャがいくつも混ざるときは、名前が BaseColor らしいもの、なければ最初につながるものを選ぶ。混ざった結果の見た目は再現しない
- テクスチャがなければ、つながっている色のパラメータを単色として使う
- パラメータになっていないテクスチャ（映り込みなど）だけのときは、`Base Color` という名前の色があれば、そちらを選ぶ
- マテリアルレイヤーなど、たどれないものがあって決まらないときは、よくあるパラメータ名（`BaseColor`、`Albedo` など）から探す

それで合わない親マテリアルだけ、設定ファイルに書く。設定は自動より優先する。親マテリアルに書けば、そのインスタンスすべてに効く。

1. 一度 `ue_export_all.bat` で書き出す。`Saved/Loom/parents.txt` に、親マテリアルのパスと、使えるパラメータ名の一覧ができる
2. `.uproject` と同じ場所に `loom_materials.json` を作る（文字コードは UTF-8）

```json
{
  "version": 1,
  "placeholder_folders": ["/Game/Texture/Placeholder"],
  "parents": {
    "/Game/Material/M_Foliage": {
      "texture": ["Trunk Basecolor"],
      "color": ["Leaf Color", "Grass Color"]
    },
    "/Game/Material/M_Prop": {
      "texture": ["Basecolor Texture"],
      "color": ["Basecolor"],
      "texture_switch": "Use Basecolor Texture"
    }
  }
}
```

3. `.uproject` を `apply_settings.bat` にドラッグする。UE を動かさずに、`all_materials.json` を作り直す（UE に付属の Python を使う）
4. Maya のウィンドウで「読み直す」を押す

マテリアル 1 個だけを直すときは、`materials` に書く。親マテリアルの設定より優先する。選べるのは、そのマテリアルで実際に使われているもの（`all_materials.json` の `base_color_options`）だけで、使われていないものの指定は無視して知らせる。

```json
"materials": {
  "/Game/Material/MI_Grass": {"color": "Grass Color"},
  "/Game/Material/MI_Cliff": {"texture": "Basecolor"}
}
```

パラメータになっていないテクスチャは、名前の代わりに `/Game/Texture/T_Rock.T_Rock` のようにパスを書く。

`parents` の項目：

| 項目 | 意味 |
| --- | --- |
| `texture` | BaseColor のテクスチャのパラメータ名。先に書いたものを優先する |
| `color` | テクスチャがないときに、単色として使う色のパラメータ名。親の既定値から変えてあるものを優先し、どれも変えていなければ 1 つ目を使う |
| `texture_switch` | テクスチャを使うかどうかのスイッチの名前。オフのマテリアルは `color` の単色にする |
| `placeholder_folders` | 仮テクスチャのフォルダ。この中のテクスチャは、ないものとして扱う |

名前の間違いは、実行したときに「注意」として表示する。元ファイルが PC にないテクスチャを新しく選んだときは、PNG が必要なので `ue_export_all.bat` で書き出し直す。

## 動作
- シェーダー（`standardSurface`）を UE のマテリアルと同名にする。シェーディンググループは `<シェーダー名>SG`
- BaseColor は、設定があればそれに従う。なければ、ノードのつながりをたどって決める。たどれないときは、テクスチャのパラメータ名、テクスチャ名の末尾の順に探す
- 元ファイルがこの PC にないテクスチャは、UE から JSON の隣の `textures/` に PNG で書き出して使う
- BaseColor や画像が見つからないときは、テクスチャなしで同名のシェーダーだけ作る
- 同名のシェーダーがすでにあれば作り直さず、BaseColor の画像だけ差し替える。手で組んだノードがつながっているときは触らない
- 次のものは作らずに知らせる
  - Maya のノード名に使えない文字（日本語、`-` など）を含む名前
  - 別フォルダにある同名マテリアルの 2 個目以降
  - シェーダー以外のノードが同じ名前を使っている場合

Normal と ORM は未対応（将来の候補）。JSON の `textures` に項目を足せる形にしてある。

## JSON の形式
Arkitekt のマテリアルカタログ（`catalog_version` 1）に合わせてある。Maya のウィンドウは、Arkitekt が書き出した `catalog.json` も読める。
`meshes` は Arkitekt のモジュール ID で引く表なので空にし、代わりに UE のパスで引く `ue_meshes` を付ける。Arkitekt で使うには Arkitekt 側の対応が必要。

```json
"ue_meshes": {
  "/Game/Environment/Mesh/SM_Barrel": [
    {"slot": "MI_Prop_Barrel", "imported": "MI_Prop_Barrel", "default": "/Game/Environment/Material/Prop/MI_Prop_Barrel"},
    {"slot": "Metal", "imported": "Metal", "default": null}
  ]
},
"mesh_seconds": 12.3
```

- キーはメッシュのパッケージパス。`default` もパッケージパスで、`materials` の `path` と同じ書き方（`.アセット名` は付かない）
- 値はスロットの一覧で、UE のマテリアル番号の順。`slot` は今のスロット名、`imported` は取り込んだときのスロット名
- `default` は、何も割り当てていなければ `null`。`/Engine/...` など、`materials` にないマテリアルのこともある
- `/Game` 以下のすべての StaticMesh が対象。`ue_export_all.bat` で書き出したときだけ付き、コンテンツブラウザで選んで書き出したときはキー自体がない

マテリアルには、BaseColor の決め方も入る。Arkitekt のカタログにはない項目で、読まなくても使える。

```json
"base_color_by": "auto",
"base_color_options": [
  {"parameter": "Blend Texture", "texture": "/Game/T_Grass.T_Grass", "mask": false, "initial": true, "selected": true, "source": "D:/T_Grass.png"},
  {"parameter": "Grass Color", "color": [0.26, 0.74, 0.05, 1.0], "mask": false, "initial": false, "selected": false}
]
```

- `base_color_by` は、`material`（マテリアル 1 個の指定）、`parent`（親マテリアルの設定）、`auto`（自動）
- `base_color_options` は、実際に使われているテクスチャと色。`mask` は R だけなど 1 色分だけ使うもの、`initial` は 1 個の指定がないときに選ばれるもの、`selected` は今選ばれているもの
- 画像は `source`（元ファイル）か `png`（JSON からの相対パス）。どちらもなければ、画像はない
- 仮テクスチャのフォルダのものと、たどれないものは入らない。`parameter` は、パラメータになっていないテクスチャでは `null`

以前の形式（`version` 1）の JSON は読めない。UE からもう一度書き出す。

## テスト
`python -m unittest discover -s tests`

UE と Maya の API を模した環境で動かすテスト。ウィンドウのテストは PySide6 があるときだけ動く。UE と Maya 本体での動作は、これでは確認できない。
