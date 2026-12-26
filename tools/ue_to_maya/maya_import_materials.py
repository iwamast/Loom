"""ue_export_materials.py の JSON から、UE と同名のシェーダーを作る（Maya、Python 3）。

シェーダーを UE のマテリアルと同名にする。シェーディンググループは Maya の標準どおり「シェーダー名 + SG」。
このファイルを Maya のビューポートにドロップすると、シェルフにボタンができる。使い方は README.md を参照。
"""
import json
import os
import re

from maya import cmds, mel

FORMAT_VERSION = 1
LAST_PATH_KEY = "cliothecaUeMaterialsJson"
BUTTON_LABEL = "UE Materials"

# 既存のシェーダーに BaseColor をつなぐときの入力名
COLOR_ATTRS = ["baseColor", "color"]


def srgb_space():
    """sRGB テクスチャ用のカラースペース名。Maya の設定によって名前が違う。"""
    names = cmds.colorManagementPrefs(query=True, inputSpaceNames=True) or []
    for wanted in ("sRGB", "sRGB Encoded Rec.709 (sRGB)", "sRGB - Texture"):
        if wanted in names:
            return wanted
    return None


def create_shader(name):
    shader = cmds.shadingNode("standardSurface", asShader=True, name=name)
    group = cmds.sets(renderable=True, noSurfaceShader=True, empty=True, name=name + "SG")
    cmds.connectAttr(shader + ".outColor", group + ".surfaceShader", force=True)
    return shader


def create_file_node(name):
    node = cmds.shadingNode("file", asTexture=True, isColorManaged=True, name=name)
    place = cmds.shadingNode("place2dTexture", asUtility=True, name=name + "_uv")
    for attr in ("coverage", "translateFrame", "rotateFrame", "mirrorU", "mirrorV", "stagger",
                 "wrapU", "wrapV", "repeatUV", "offset", "rotateUV", "noiseUV",
                 "vertexUvOne", "vertexUvTwo", "vertexUvThree", "vertexCameraOne"):
        cmds.connectAttr(place + "." + attr, node + "." + attr, force=True)
    cmds.connectAttr(place + ".outUV", node + ".uv", force=True)
    cmds.connectAttr(place + ".outUvFilterSize", node + ".uvFilterSize", force=True)
    return node


def set_base_color(shader, path):
    """BaseColor をつなぐ。すでに file ノードがつながっていれば、画像だけ差し替える。"""
    attrs = [a for a in COLOR_ATTRS if cmds.attributeQuery(a, node=shader, exists=True)]
    if not attrs:
        return False
    plug = shader + "." + attrs[0]
    source = cmds.listConnections(plug, source=True, destination=False)
    if source and cmds.nodeType(source[0]) != "file":
        return False  # 手で組んだノードは壊さない
    if source:
        node = source[0]
    else:
        node = create_file_node(shader + "_BaseColor")
        cmds.connectAttr(node + ".outColor", plug, force=True)
    cmds.setAttr(node + ".fileTextureName", path, type="string")
    space = srgb_space()
    if space:
        cmds.setAttr(node + ".colorSpace", space, type="string")
    return True


def import_material(entry):
    """1 個分を作る。(状態, 説明) を返す。状態は created / updated / skipped。"""
    name = entry["name"]
    if not re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", name):
        return "skipped", "Maya のノード名に使えない文字が含まれています"
    if cmds.objExists(name):
        if not cmds.ls(name, materials=True):
            return "skipped", "シェーダー以外に同じ名前のノードがあります"
        shader, status = name, "updated"
    else:
        shader, status = create_shader(name), "created"

    base_color = entry["textures"].get("base_color")
    if not base_color:
        return status, "BaseColor なし（名前だけ）"
    path = base_color.get("file")
    if not path:
        return status, "BaseColor の元ファイルがありません（名前だけ）: " + base_color.get("ue_path", "")
    if not os.path.isfile(path):
        return status, "BaseColor のファイルがありません: " + path
    if not set_base_color(shader, path):
        return status, "BaseColor の入力に別のノードがあるため、つなぎませんでした"
    return status, ""


def import_file(json_path):
    with open(json_path, encoding="utf-8") as f:
        data = json.load(f)
    if data.get("version") != FORMAT_VERSION:
        raise RuntimeError("対応していない JSON です: version={}".format(data.get("version")))

    results, seen = [], {}
    cmds.undoInfo(openChunk=True, chunkName="importUeMaterials")
    try:
        for entry in data["materials"]:
            name = entry["name"]
            if name in seen:
                result = ("skipped", "同名のマテリアルが別フォルダにもあります: " + seen[name])
            else:
                seen[name] = entry["ue_path"]
                result = import_material(entry)
            results.append((name,) + result)
    finally:
        cmds.undoInfo(closeChunk=True)

    for name, status, note in results:
        print("{}: {}{}".format(name, status, " - " + note if note else ""))
    return results


def choose():
    """JSON を選び直して読み込む。"""
    last = cmds.optionVar(query=LAST_PATH_KEY) if cmds.optionVar(exists=LAST_PATH_KEY) else ""
    chosen = cmds.fileDialog2(fileMode=1, caption="UE から書き出した JSON を選ぶ",
                              fileFilter="JSON (*.json)", startingDirectory=os.path.dirname(last))
    if not chosen:
        return None
    cmds.optionVar(stringValue=(LAST_PATH_KEY, chosen[0]))
    return update()


def update():
    """前回選んだ JSON を読み込む。まだ選んでいないか、なくなっていれば選んでもらう。"""
    path = cmds.optionVar(query=LAST_PATH_KEY) if cmds.optionVar(exists=LAST_PATH_KEY) else ""
    if not os.path.isfile(path):
        return choose()
    results = import_file(path)
    count = {s: sum(r[1] == s for r in results) for s in ("created", "updated", "skipped")}
    text = "作成 {created} / 更新 {updated} / 見送り {skipped}".format(**count)
    print("{}（{}）".format(text, path))
    cmds.inViewMessage(message=text, position="topCenter", fade=True)
    if count["skipped"]:
        cmds.warning("見送ったマテリアルが {} 個あります。理由はスクリプトエディタを見てください".format(count["skipped"]))
    return results


def install(folder):
    """今開いているシェルフにボタンを作る。クリックで更新、右クリックで JSON を選び直す。"""
    shelf = cmds.tabLayout(mel.eval("$cliothecaTmp = $gShelfTopLevel"), query=True, selectTab=True)
    for child in cmds.shelfLayout(shelf, query=True, childArray=True) or []:
        if cmds.shelfButton(child, exists=True) and cmds.shelfButton(child, query=True, label=True) == BUTTON_LABEL:
            cmds.deleteUI(child)
    run = ("import importlib, sys\n"
           "if {0!r} not in sys.path: sys.path.insert(0, {0!r})\n"
           "import maya_import_materials\n"
           "importlib.reload(maya_import_materials).{1}()")
    folder = folder.replace("\\", "/")
    cmds.shelfButton(parent=shelf, label=BUTTON_LABEL, image="pythonFamily.png", imageOverlayLabel="UE",
                     annotation="UE のマテリアルと同名のシェーダーを作成・更新する（右クリックで JSON を選び直す）",
                     sourceType="python", command=run.format(folder, "update"),
                     menuItem=("JSON を選び直す", run.format(folder, "choose")), menuItemPython=0)
    print("シェルフにボタンを作りました")


def onMayaDroppedPythonFile(*_):
    """ファイルをビューポートにドロップしたときに Maya が呼ぶ。"""
    install(os.path.dirname(os.path.abspath(__file__)))


if __name__ == "__main__":
    update()
