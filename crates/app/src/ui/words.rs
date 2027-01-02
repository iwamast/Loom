//! 3D ビューアと、テクスチャセットの画面に出る言葉は、すべてこのファイルにあります。
//!
//! 直し方
//!   1. 右側の " と " の間だけを書き換えて、保存します。左側の英語の名前は変えません。
//!   2. {} には数や名前が入ります。好きな場所へ動かせます。消すと、その数や名前は出なくなります。
//!   3. \n は改行です。" と \ は、言葉の中では使えません。
//!   4. リポジトリのフォルダで cargo build --release --workspace を実行し、アプリを開き直します。
//!
//! 同じ言葉は 1 か所にしかありません。ボタンの言葉を直すと、「？」の一覧と、マウスを乗せたときの説明も変わります。

// ───── 上の列：面の見せ方 ─────
pub const LIT: &str = "Lit";
pub const TEXTURES: &str = "テクスチャ";
pub const SLOTS: &str = "色分け";
pub const COLORS: &str = "頂点カラー";
/// 幅の狭いウィンドウで
pub const COLORS_SHORT: &str = "頂点色";
pub const UV: &str = "UV";

// ───── 上の列：右側の、重ねるもの ─────
pub const WIRE: &str = "ワイヤー";
pub const BONES: &str = "骨";

// ───── 上の列：右側の、そのほか ─────
/// 何番目のモデルか / 全部でいくつか。幅の狭いウィンドウでは出ません
pub const PLACE: &str = "{} / {}";
pub const BEFORE: &str = "前のモデル";
pub const AFTER: &str = "次のモデル";
pub const HELP: &str = "？";
pub const HELP_TIP: &str = "操作の一覧";
pub const PANEL: &str = "右のパネル";

// ───── マウスを乗せたときの説明 ─────
/// ボタンの言葉（キー）
pub const WITH_KEY: &str = "{}（{}）";
pub const NO_BONES: &str = "骨がありません";
pub const ONLY_BONES: &str = "骨だけのファイルです";
pub const NO_COLORS: &str = "頂点カラーがありません";
pub const NO_SOLIDS: &str = "コリジョンがありません";

// ───── 右のパネル：タブ ─────
pub const TAB_DETAILS: &str = "詳細";
pub const TAB_VIEW: &str = "表示";
pub const TAB_LIGHT: &str = "環境光";
pub const TAB_MATERIALS: &str = "マテリアル";

// ───── 「詳細」：注意が要るもの ─────
pub const MISSING: &str = "見つからないテクスチャ";
pub const UNREADABLE: &str = "読めないテクスチャ";
pub const ONLINE: &str = "オンラインのみのテクスチャ";
pub const OUTSIDE: &str = "プロジェクト外のテクスチャ";
pub const BAD_SOLIDS: &str = "コリジョンの問題";
pub const NO_LENGTH: &str = "長さ 0 の法線";
/// 読めないテクスチャの名前と、その理由
pub const NAME_AND_WHY: &str = "{}（{}）";

// ───── 「詳細」：モデル ─────
pub const MODEL: &str = "モデル";
pub const WIDTH: &str = "幅";
pub const HEIGHT: &str = "高さ";
pub const DEPTH: &str = "奥行";
pub const NO_UNIT: &str = "単位の情報がないので、1 を 1 m として表示しています";
pub const TRIANGLES: &str = "三角形";
/// LOD があるとき。見ている LOD の番号
pub const TRIANGLES_LOD: &str = "三角形（LOD {}）";
pub const CURVES: &str = "カーブ";
/// どの面やカーブにも使われていない点
pub const POINTS: &str = "点";
pub const VERTICES: &str = "頂点";
pub const MATERIALS: &str = "マテリアル";
pub const UV_SETS: &str = "UV セット";
pub const PARTS: &str = "パーツ";
pub const BONE_COUNT: &str = "骨";
pub const SOLID_COUNT: &str = "コリジョン";

// ───── 「詳細」とクイックルック：マテリアルの一覧と、画像の情報 ─────
/// 名前のないマテリアル
pub const NO_NAME: &str = "（名前なし）";
pub const NO_MATERIALS: &str = "マテリアルがありません";
pub const SEEN_IN_TEXTURES: &str = "上の「テクスチャ」を選ぶと、この割り当てで表示します";
pub const STRAYS: &str = "末尾の表にない画像です。中身を選ぶと、表示に使えます";
pub const SAY_WHAT: &str = "中身を選ぶ";
/// 中身の名前、使っているほうの画像の末尾
pub const TAKEN_FROM: &str = "{} は {} を使用";
/// 中身の名前
pub const NOT_DRAWN: &str = "{} は、この画面の見た目には使いません";
pub const END: &str = "末尾";
pub const SAVE_END: &str = "表に保存";
pub const UNDO_SAID: &str = "元に戻す";
pub const END_UNFIT: &str = "このファイルの名前の終わりと合わないので、保存できません";
pub const NO_PICTURE: &str = "テクスチャの情報なし";
pub const PIC_MISSING: &str = "見つかりません";
pub const PIC_ONLINE: &str = "オンラインのみのファイルかもしれないので、読みません";
pub const RESOLUTION: &str = "解像度";
/// .ai の1つ目のアートボードの大きさ
pub const PAGE: &str = "アートボード";
pub const PAGE_SIZE: &str = "{} × {} px";
pub const PAGE_BACK: &str = "前のアートボード";
pub const PAGE_NEXT: &str = "次のアートボード";
pub const PAGE_KEYS: &str = ", .　前後のアートボード";
pub const PAGE_COMES: &str = "読み込み中…";
/// テキストのファイル（.py .json など）
pub const TEXT_LANGUAGE: &str = "言語";
pub const TEXT_LINES: &str = "行数";
/// 大きいファイルで、読んだ分だけの行数
pub const TEXT_LINES_MORE: &str = "{} 以上";
pub const TEXT_ENCODING: &str = "文字コード";
pub const TEXT_MORE: &str = "大きいファイルのため、先頭の {} 行だけを表示しています";
pub const TEXT_KEYS: [&str; 5] = ["ドラッグ　文字を選ぶ", "Ctrl+C　選んだ文字をコピー", "Ctrl+A　すべて選ぶ", "↑ ↓ PageUp PageDown　スクロール", "Home End　先頭・末尾"];
/// .pur と .ma .mb、描けなかった .ai
pub const SMALL_PICTURE: &str = "保存されている小さい画像を表示しています";
pub const BIT_DEPTH: &str = "ビット深度";
pub const SPACE: &str = "カラースペース";
/// ファイルにカラースペースの記載がないとき
pub const SPACE_UNSAID: &str = "記載なし";
pub const SPACE_GAMMA: &str = "ガンマ {}";
pub const SPACE_LINEAR: &str = "リニア";
pub const HISTOGRAM: &str = "ヒストグラム";
pub const RANGE: &str = "値の範囲";
/// 1 より明るい画素の割合。float の画像だけに出ます
pub const OVER: &str = "1 を超える画素";

// ───── 「詳細」：ファイル ─────
pub const FILE: &str = "ファイル";
pub const NAME: &str = "名前";
pub const FOLDER: &str = "場所";
pub const SIZE: &str = "サイズ";
pub const CHANGED: &str = "更新日時";

// ───── 「表示」 ─────
pub const VIEWPOINT: &str = "視点";
pub const PERSP: &str = "パース";
pub const TOP: &str = "上";
pub const FRONT: &str = "前";
pub const SIDE: &str = "横";
pub const FOCUS: &str = "フォーカス";
pub const AIDS: &str = "目安";
pub const GRID: &str = "グリッド";
pub const NUMBERS: &str = "数値";
pub const PERSON: &str = "人型";
pub const CHECKS: &str = "形のチェック";
pub const NORMALS: &str = "法線";
pub const BACKS: &str = "裏面";
pub const PIVOTS: &str = "ピボット";
pub const SOLIDS: &str = "コリジョン";
pub const NORMALS_TIP: &str = "頂点の法線を線で出します";
pub const BACKS_TIP: &str = "裏から見えている面を赤くします";
pub const PIVOTS_TIP: &str = "軸の付いた白い点が原点（UE でのピボット）、ピンクの点が Maya でのピボットです";
pub const SOLIDS_TIP: &str = "コリジョンを重ねます。緑は問題なし、黄は印のあるものです";
/// 頂点カラーのあるモデルだけに出ます。下のどれかを押すと、面の見せ方も頂点カラーになります
pub const CHANNEL: &str = "頂点カラー";
pub const RGB: &str = "RGB";
pub const R: &str = "R";
pub const G: &str = "G";
pub const B: &str = "B";
pub const A: &str = "A";
pub const LODS: &str = "LOD";
/// LOD の番号
pub const LOD: &str = "LOD {}";
/// 三角形の数
pub const LOD_TRIANGLES: &str = "{} 三角形";
pub const SOLID_LIST: &str = "コリジョン";
pub const OPEN: &str = "閉じていない";
pub const DENTED: &str = "凸でない";
pub const LONELY: &str = "相手がない";

// ───── 「環境光」 ─────
pub const NO_IMAGE: &str = "なし";
pub const BROWSE: &str = "選ぶ…";
/// ファイルを選ぶ画面の題
pub const BROWSE_TITLE: &str = "HDRI（hdr・exr）を選ぶ";
pub const TURN: &str = "回転";
pub const BRIGHT: &str = "明るさ";
pub const BACKGROUND: &str = "背景に表示";
pub const REVERT: &str = "元に戻す";
pub const SAVE: &str = "プロジェクトに保存";
pub const IMAGE_LOADING: &str = "読み込み中…";
pub const IMAGE_OUTSIDE: &str = "プロジェクトの外の画像です。ほかの PC では見つからないことがあります";
pub const IMAGE_MISSING: &str = "画像が見つかりません";
pub const IMAGE_ONLINE: &str = "オンラインのみのファイルかもしれないので、読みません";
/// 横 × 縦
pub const IMAGE_SHAPE: &str = "横と縦が 2:1 の画像ではありません（{} × {}）";
pub const IMAGE_UNREADABLE: &str = "hdr・exr の画像として読めません";
pub const BROKEN: &str = "壊れているか、対応していない形式です";
pub const NOT_SAVED: &str = "保存できません: {}";

// ───── 下の帯：アニメーション ─────
pub const FRAME_BACK: &str = "1フレーム戻す";
pub const FRAME_NEXT: &str = "1フレーム進める";
pub const PLAY: &str = "再生";
pub const STOP: &str = "停止";
pub const LOOP: &str = "くり返し";
pub const SPEED: &str = "再生の速さ";
/// 今のフレーム / 最後のフレーム
pub const FRAME: &str = "{} / {}";
pub const FPS: &str = "{} fps";
pub const MOVES: &str = "動くのは {}〜{} フレーム";
pub const TAKES: &str = "アニメーション";
pub const TAKE_FRAMES: &str = "{} フレーム";

// ───── 題名の横に出る知らせ ─────
pub const RELOADING: &str = "読み直しています…";
pub const NOT_RELOADED: &str = "読み直せません: {}";
pub const NO_UV: &str = "このモデルには UV がありません";
/// 読んだ数 / 全部の数
pub const TEXTURES_LOADING: &str = "テクスチャを読み込み中 {} / {}";
pub const FLY_SPEED: &str = "飛ぶ速さ {} m/秒";
pub const GONE: &str = "このファイルは、元の場所に見つかりません";

// ───── モデルの代わりに出る文 ─────
pub const LOADING: &str = "読み込み中…";
pub const CANNOT_SHOW: &str = "このモデルを表示できません";
pub const AGAIN: &str = "もう一度開く";
pub const ONLINE_FILE: &str = "オンラインのみのファイルかもしれません。表示するとダウンロードします";
pub const FETCH: &str = "ダウンロードして表示";
pub const BUSY: &str = "ほかのアプリが書き込み中です";
pub const NO_PROCESS: &str = "表示用プロセスを起動できません: {}";
pub const PROCESS_ENDED: &str = "表示用プロセスが終了しました";

// ───── 「？」の一覧（ボタンの言葉は上のものが使われます） ─────
pub const H_VIEWPOINT: &str = "視点";
pub const H_LEFT: &str = "左ドラッグ";
pub const H_LEFT_DOES: &str = "回転";
pub const H_ALT_LEFT: &str = "Alt＋左ドラッグ";
pub const H_MIDDLE: &str = "中ドラッグ";
pub const H_PAN: &str = "パン";
pub const H_WHEEL: &str = "ホイール";
pub const H_WHEEL_DOES: &str = "カーソルの方へズーム";
pub const H_ALT_RIGHT: &str = "Alt＋右ドラッグ";
pub const H_ALT_RIGHT_DOES: &str = "ズーム";
pub const H_SHIFT_RIGHT: &str = "Shift＋右ドラッグ";
pub const H_SHIFT_RIGHT_DOES: &str = "環境光を回す";
pub const H_FLY: &str = "飛んで見る";
pub const H_RIGHT: &str = "右ドラッグ";
pub const H_RIGHT_DOES: &str = "見回す";
pub const H_WASD: &str = "右を押しながら\nW A S D";
pub const H_WASD_DOES: &str = "前・左・後ろ・右へ";
pub const H_QE_DOES: &str = "下・上へ";
pub const H_FLY_WHEEL_DOES: &str = "速さを変える";
pub const H_SHOW: &str = "表示";
/// ボタンの言葉をつなぐ文字
pub const H_AND: &str = "・";
pub const H_FILES: &str = "ファイル";
pub const H_CLOSE: &str = "閉じる";
pub const H_NOTE: &str = "上・前・横では回転できないので、左と右のドラッグもパンになります。数値の単位は m です。人型の高さは 180 cm です。";

// ───── テクスチャセット：一覧 ─────
pub const TEXTURE_SET: &str = "テクスチャセット";
/// ペインの下の列のボタン
pub const GATHER: &str = "テクスチャをセットにまとめる";
pub const UNFOLD: &str = "セットを展開";
pub const FOLD: &str = "セットをたたむ";
/// 画像の枚数
pub const PICTURES: &str = "{} 枚";
/// 検索やフィルタに合ったのが一部だけのとき。合った枚数、全部の枚数
pub const PARTLY: &str = "条件に合うのは {} 枚です。選んで行う操作は {} 枚すべてに及びます";
/// 左下。いくつ選んでいるか
pub const CHOSEN: &str = "{} 個を選択";
/// 左下。セットの数、画像の枚数、ほかに選んでいる数
pub const CHOSEN_SETS: &str = "{} セット・{} 枚を選択";
pub const CHOSEN_BOTH: &str = "{} セット・{} 枚、ほか {} 個を選択";
pub const NO_SET_CHOSEN: &str = "展開するセットを選んでください";

// ───── テクスチャセット：詳細とクイックルック ─────
pub const PICTURE_LIST: &str = "画像";
pub const CHANNELS: &str = "チャンネル";
/// 中身が逆のとき（Smoothness を Roughness として使うなど）
pub const INVERTED: &str = "{}（反転）";
/// 選んだものに含まれるセット。何セット、何枚
pub const SETS_AMONG: &str = "{} セット・{} 枚を含む";

// ───── テクスチャセット：名前の変更と削除 ─────
pub const NEW_NAMES: &str = "変更後のファイル名";
pub const NAME_TAKEN: &str = "同じ名前のファイルがあります";
pub const CANNOT_RENAME: &str = "同じ名前のファイルがあるか、使えない名前なので、セットの名前は変えていません";
/// 何枚の名前を変えるか
pub const RENAMING_SET: &str = "セットの名前の変更（{} 枚）";
pub const DELETE_SET: &str = "テクスチャセットを削除";
/// セットの数、ファイルの数
pub const DELETE_ASK: &str = "{} セットを含む、{} 個のファイルをごみ箱に入れます。";
pub const DELETE_ASK_ONE: &str = "セットの画像 {} 枚を、すべてごみ箱に入れます。";
pub const DELETE_NOTE: &str = "Ctrl+Z で元に戻せます。";
pub const DELETE_PICTURES: &str = "{} 枚を削除";
pub const DELETE_FILES: &str = "{} 個を削除";
pub const CANCEL: &str = "キャンセル";

// ───── テクスチャセット：設定の、末尾の表 ─────
pub const ENDS: &str = "テクスチャの末尾";
pub const ENDS_OF: &str = "末尾（コンマで複数）";
pub const INVERT: &str = "反転";
pub const NEW_ROW: &str = "＋ 行を足す";
pub const DROP_ROW: &str = "この行を消す";
pub const FIRST_TABLE: &str = "初期の表に戻す";
/// 2 行以上にある末尾
pub const DOUBLED: &str = "{} が 2 つ以上の行にあります。1 つの行だけにすると保存できます";
pub const NO_ENDS: &str = "末尾が空の行は、保存すると消えます";
pub const DIRECTX: &str = "DirectX";
pub const OPENGL: &str = "OpenGL";

// ───── チャンネルをパック：入口と画面 ─────
pub const PACK: &str = "チャンネルをパック";
pub const PACK_TYPE: &str = "詰め方";
/// 末尾と、R・G・B・A の中身
pub const PACK_KIND: &str = "{}（{}）";
pub const PACK_FREE: &str = "自由";
/// 「自由」の名前の末尾。末尾の表に型が 1 つもないときだけ使う
pub const PACK_END: &str = "_Packed";
pub const PACK_END_LABEL: &str = "末尾";
pub const PACK_HELP: &[&str] = &[
    "複数の画像を、R・G・B・A の各チャンネルに入れて 1 枚にします。元の画像は変わりません。",
    "画像は、Loom の一覧やシェルフ、エクスプローラーから行へドロップできます。行以外の所へ落とすと、ファイル名の末尾から合う行に入ります。",
    "「詰め方」は、設定の「テクスチャの末尾」の表から作られます。",
    "数値はそのまま移します。UE に取り込んだ後は、テクスチャの sRGB をオフにしてください。",
];
pub const PACK_DROP: &str = "ここに画像をドロップ";
pub const PACK_SWAP: &str = "入れ替える";
pub const PACK_UNUSED: &str = "使わない";
pub const PACK_VALUE_LABEL: &str = "値";
pub const PACK_BROWSE: &str = "画像を選ぶ";
pub const PACK_OUT: &str = "画像を外す";
pub const PACK_USE_A: &str = "A チャンネルを使う";
pub const PACK_TAKES: &str = "元の画像の、どのチャンネルを使うか";
pub const PACK_NO_A: &str = "この画像に A はありません";
/// 幅、高さ、ビット数
pub const PACK_FACTS: &str = "{} × {}　{}bit";
pub const PACK_LOADING: &str = "読み込み中…";
pub const PACK_CUT: &str = "0〜1 の外の値は切れます";
pub const PACK_IDLE: &str = "未使用の画像";
pub const IDLE_UNKNOWN: &str = "中身が分からない";
pub const IDLE_PACKED: &str = "パック済み";
pub const IDLE_FULL: &str = "行が埋まっている";
pub const IDLE_NO_ROW: &str = "合う行がない";
pub const IDLE_OUT: &str = "外した";

// ───── チャンネルをパック：保存 ─────
pub const PACK_FILE: &str = "名前";
pub const PACK_PLACE: &str = "場所";
pub const PACK_PICK_PLACE: &str = "保存する場所を選ぶ";
pub const PACK_SIZE: &str = "大きさ";
/// 出力の大きさ。まだ分からないときは空
pub const PACK_LARGEST: &str = "最大の画像に合わせる {}";
pub const PACK_WAS_16: &str = "元は 16bit";
pub const PACK_THERE: &str = "同じ名前あり";
pub const PACK_NUMBER: &str = "番号を付ける";
pub const PACK_REPLACE: &str = "置き換える";
pub const PACK_IS_OWN: &str = "元の画像は置き換えられません";
pub const PACK_SAVE: &str = "保存";
pub const PACK_SAVE_MANY: &str = "{} セットを保存";
pub const PACK_STOP: &str = "中止";
pub const PACK_STOPPING: &str = "中止しています…";
/// 終わった数、全部の数、今の名前
pub const PACK_PROGRESS: &str = "{} / {}　{}";
pub const PACK_REPLACE_TITLE: &str = "ファイルの置き換え";
pub const PACK_REPLACE_ASK: &str = "「{}」を置き換えます。今のファイルはごみ箱に入ります。";
pub const PACK_REPLACE_MANY: &str = "{} 個のファイルを置き換えます。今のファイルはごみ箱に入ります。";
pub const PACK_CLOSE_TITLE: &str = "保存の途中です";
pub const PACK_CLOSE_ASK: &str = "中止して閉じますか？ 保存し終えたファイルは残ります。";
pub const PACK_CLOSE: &str = "中止して閉じる";
pub const PACK_STAY: &str = "続ける";
/// 本体の下の知らせ
pub const PACK_SAVED: &str = "「{}」を保存しました";
pub const PACK_SAVED_MANY: &str = "{} 枚を保存しました";
pub const PACK_SAVED_SOME: &str = "{} 枚を保存しました。保存できなかったもの {}";
pub const PACK_STOPPED: &str = "中止しました。保存したもの {} 枚";

// ───── チャンネルをパック：エラーの欄 ─────
/// R・G・B・A のどれか
pub const PACK_TAKE: &str = "{}：チャンネルを選んでください";
pub const PACK_UNREAD: &str = "{}：画像を読めません";
pub const PACK_SHAPE: &str = "{}：縦横の比が違います";
pub const PACK_VALUE: &str = "{}：値は 0〜1 で入れてください";
pub const PACK_NAME: &str = "名前に使えない文字があります";
pub const PACK_NO_FOLDER: &str = "場所が見つかりません";
pub const PACK_FAILED: &str = "保存できませんでした：{}";
pub const PACK_CHANGED: &str = "同じ名前のファイルが、確認の後に変わりました";
pub const PACK_NOT_PICTURE: &str = "{} は、読めない形式です";
/// 複数のセットのとき。セットの名前と、上の言葉
pub const PACK_OF_SET: &str = "{}：{}";
/// 行の、ファイル名の下
pub const PACK_TAKE_ROW: &str = "チャンネルを選ぶ";
pub const PACK_SHAPE_ROW: &str = "縦横の比が違う {}×{}";
pub const PACK_FIRST_SWITCH: &str = "チャンネルをパックの保存が終わるか、中止してから切り替えてください";
pub const PACK_FIRST_UNLIST: &str = "チャンネルをパックの保存が終わるか、中止してから外してください";
pub const PACK_NO_WINDOW: &str = "チャンネルをパックのウィンドウを開けません";
pub const PACK_BROKEN: &str = "壊れているか、読めない形式です";
pub const PACK_GONE: &str = "ファイルが見つかりません";

// ───── チャンネルをパック：複数のセット ─────
pub const PACK_LACKS: &str = "{} なし";
pub const PACK_NO_PICTURES: &str = "画像がありません";
pub const PACK_NO_NAME: &str = "名前がありません";
pub const PACK_BAD: &str = "作れないもの {}";

// ---- プロジェクトの移動・改名 ----

/// 前の場所
pub const MOVED_TAKEN: &str = "前の {} から、タグなどを引き継ぎました";
/// 前の場所、控えの場所
pub const MOVED_ASIDE: &str = "前の {} から、タグなどを引き継ぎました。ここにあったデータは {} に残しました";
/// 新しい場所
pub const MOVED_FOLLOWED: &str = "プロジェクトの場所が変わったので、{} を開きました";
pub const MOVED_ASK_TITLE: &str = "同じプロジェクトですか？";
pub const MOVED_TAKE_TITLE: &str = "前のデータを引き継ぐ";
pub const MOVED_SAME: &str = "前にあったこのプロジェクトと、同じものですか？";
pub const MOVED_TAKE_THIS: &str = "このプロジェクトのタグなどを引き継ぎます。";
pub const MOVED_BEFORE: &str = "前の場所";
pub const MOVED_NOW: &str = "いまの場所";
/// タグなどを付けた数、見つかった数
pub const MOVED_COUNT: &str = "タグなどを付けた {} 件のうち、{} 件がここにあります";
pub const MOVED_NO_TAGS: &str = "タグなどを付けたファイルはありません";
pub const MOVED_WHAT: &str = "タグ、お気に入り、シェルフ、コレクション、タブなどを写します。前のデータは消しません。";
pub const MOVED_REPLACES: &str = "この場所には、もう個人データがあります。混ぜずに入れ替え、今のデータは別の名前で残します。";
pub const MOVED_TAKE: &str = "引き継ぐ";
pub const MOVED_FRESH: &str = "別のプロジェクトとして開く";
pub const MOVED_CHOOSE: &str = "どのプロジェクトのデータを引き継ぎますか？";
pub const MOVED_GONE: &str = "今はない場所";
pub const MOVED_THERE: &str = "今もある場所";
pub const MOVED_NONE: &str = "引き継げるデータがありません";
pub const MOVED_TAKE_BUTTON: &str = "前のデータを引き継ぐ…";
pub const MOVED_PICK_BUTTON: &str = "移動先を選ぶ…";
pub const MOVED_PICK: &str = "プロジェクトの移動先のフォルダを選ぶ";
pub const MOVED_STRAY_TITLE: &str = "プロジェクトのフォルダが見つかりません";
pub const MOVED_STRAY: &str = "移動したか名前を変えたときは、移動先を選ぶと、タグなどを引き継いで開きます。";
/// 前の場所
pub const MOVED_LOST: &str = "前のフォルダが見つかりません：{}";

// ---- 閉じたとき ----

pub const WAIT_TITLE: &str = "Loom を閉じる";
pub const WAIT_ASK: &str = "最小化して待機しますか？ それとも終了しますか？";
pub const WAIT_WHAT: &str = "最小化すると、画面を消して、タスクバーの右端（通知領域）のアイコンで待機します。アイコンをクリックすると、元の画面に戻ります。";
pub const WAIT_BUSY: &str = "ファイルの処理が終わっていません。最小化なら続きます。終了すると中止し、済んだ分はそのまま残ります。";
pub const WAIT_KEEP: &str = "次から聞かない（設定＞一般で変えられます）";
pub const WAIT_HIDE: &str = "最小化する";
pub const WAIT_QUIT: &str = "Loom を終了";
pub const WAIT_STOP_QUIT: &str = "中止して終了";
pub const WAIT_NO_ICON: &str = "通知領域にアイコンを出せないため、最小化しませんでした";
pub const WAIT_SET: &str = "Loom を閉じたとき";
pub const WAIT_SET_ASK: &str = "毎回聞く";
pub const WAIT_SET_QUIT: &str = "終了する";
pub const WAIT_HELP: [&str; 3] = [
    "「最小化する」では、画面を消して、タスクバーの右端（通知領域）のアイコンで待機します。アイコンをクリックすると元の画面に戻り、右クリックで終了できます。",
    "待機中も、ファイルの処理と、プロジェクトの変更の確認は続けます。3Dビューアとクイックルックは閉じます。",
    "タイトルバーの「—」は、ふつうの最小化です。タスクバーに残ります。",
];
