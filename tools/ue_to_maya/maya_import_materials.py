"""ue_export_materials.py の JSON から、UE と同名のシェーダーを作る（Maya、Python 3）。

シェーダーを UE のマテリアルと同名にする。シェーディンググループは Maya の標準どおり「シェーダー名 + SG」。
このファイルを Maya のビューポートにドロップすると、シェルフにボタンができる。使い方は README.md を参照。
"""
import json
import os
import re

from maya import cmds, mel

CATALOG_VERSION = 1
LAST_PATH_KEY = "cliothecaUeMaterialsJson"
BUTTON_LABEL = "UE Materials"

# 既存のシェーダーに BaseColor をつなぐときの入力名
COLOR_ATTRS = ["baseColor", "color"]
FILE_SUFFIX = "_BaseColor"  # このスクリプトが作る file ノードの名前の末尾

# ウィンドウの一覧に出す状態
HAS_FILE, SOLID, NO_FILE, NO_TEXTURE = "あり", "単色", "ファイルなし", "なし"
IN_SCENE, NOT_IN_SCENE, CONFLICT, INVALID = "作成済み", "未作成", "名前が重複", "使えない名前"


def base_color_state(entry):
    if entry["color"]:
        return SOLID
    if not entry["texture"]:
        return NO_TEXTURE
    return HAS_FILE if entry["file"] else NO_FILE


def scene_state(name):
    if not re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", name):
        return INVALID
    if not cmds.objExists(name):
        return NOT_IN_SCENE
    return IN_SCENE if cmds.ls(name, materials=True) else CONFLICT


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
        node = shader + FILE_SUFFIX
        if not (cmds.objExists(node) and cmds.nodeType(node) == "file"):
            node = create_file_node(node)
        cmds.connectAttr(node + ".outColor", plug, force=True)
    cmds.setAttr(node + ".fileTextureName", path, type="string")
    space = srgb_space()
    if space:
        cmds.setAttr(node + ".colorSpace", space, type="string")
    return True


def set_solid_color(shader, color):
    """単色を入れる。このスクリプトが作った file ノードは外す。ほかのノードがつながっているときは触らない。"""
    for attr in COLOR_ATTRS:
        if cmds.attributeQuery(attr, node=shader, exists=True):
            plug = shader + "." + attr
            source = cmds.listConnections(plug, source=True, destination=False)
            if source:
                if source[0] != shader + FILE_SUFFIX:
                    return False
                cmds.disconnectAttr(source[0] + ".outColor", plug)
            cmds.setAttr(plug, *color, type="double3")
            return True
    return False


def import_material(entry):
    """1 個分を作る。(状態, 説明) を返す。状態は created / updated / skipped。"""
    name = entry["name"]
    state = scene_state(name)
    if state == INVALID:
        return "skipped", "Maya のノード名に使えない文字が含まれています"
    if state == CONFLICT:
        return "skipped", "シェーダー以外に同じ名前のノードがあります"
    if state == IN_SCENE:
        shader, status = name, "updated"
    else:
        shader, status = create_shader(name), "created"

    if entry["color"]:
        done = set_solid_color(shader, entry["color"])
        return status, "単色" if done else "BaseColor に別のノードがあるため、色を変えませんでした"
    if not entry["texture"]:
        return status, "BaseColor なし（名前だけ）"
    if not entry["file"]:
        return status, "BaseColor のファイルがありません（名前だけ）: " + entry["texture"]
    if not set_base_color(shader, entry["file"]):
        return status, "BaseColor の入力に別のノードがあるため、つなぎませんでした"
    return status, ""


def read_entry(material, texture_params, folder):
    """カタログの 1 件から、シェーダーを作るのに使うものだけを取り出す。"""
    textures = material.get("textures") or {}
    param = next((p for p in texture_params if textures.get(p)), None)
    solid = material.get("use_texture") is False and material.get("base_color")
    entry = {"name": material["path"].rsplit("/", 1)[-1], "ue_path": material["path"], "file": None,
             "texture": None if solid else textures.get(param), "color": solid[:3] if solid else None}
    if entry["texture"]:
        source = ((material.get("source_info") or {}).get(param) or {}).get("first")
        exported = (material.get("texture_files") or {}).get(param)
        files = [source, exported and os.path.join(folder, exported)]
        entry["file"] = next((f.replace("\\", "/") for f in files if f and os.path.isfile(f)), None)
    return entry


def load_entries(json_path):
    """カタログを読む。Arkitekt が書き出した catalog.json も同じ形式なので読める。"""
    with open(json_path, encoding="utf-8") as f:
        data = json.load(f)
    if data.get("version") == 1:
        raise RuntimeError("以前の形式の JSON です。UE からもう一度書き出してください")
    if data.get("catalog_version") != CATALOG_VERSION:
        raise RuntimeError("対応していない JSON です: catalog_version={}".format(data.get("catalog_version")))
    preview = data.get("preview") or {}
    params = preview.get("texture_params") or [preview.get("texture_param") or "Basecolor Texture"]
    return [read_entry(m, params, os.path.dirname(json_path)) for m in data["materials"]]


def import_entries(entries):
    """マテリアルをまとめて作る。Maya の元に戻すは 1 回で済む。"""
    results, seen = [], {}
    cmds.undoInfo(openChunk=True, chunkName="importUeMaterials")
    try:
        for entry in entries:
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


def import_file(json_path):
    return import_entries(load_entries(json_path))


def last_path():
    """前回選んだ JSON。まだ選んでいないか、なくなっていれば空。"""
    path = cmds.optionVar(query=LAST_PATH_KEY) if cmds.optionVar(exists=LAST_PATH_KEY) else ""
    return path if os.path.isfile(path) else ""


def ask_path():
    """JSON を選んでもらい、次回のために覚える。キャンセルしたら空。"""
    last = cmds.optionVar(query=LAST_PATH_KEY) if cmds.optionVar(exists=LAST_PATH_KEY) else ""
    chosen = cmds.fileDialog2(fileMode=1, caption="UE から書き出した JSON を選ぶ",
                              fileFilter="JSON (*.json)", startingDirectory=os.path.dirname(last))
    if not chosen:
        return ""
    cmds.optionVar(stringValue=(LAST_PATH_KEY, chosen[0]))
    return chosen[0]


def update():
    """前回選んだ JSON のマテリアルを、すべて作成・更新する。"""
    path = last_path() or ask_path()
    return report(import_file(path)) if path else None


def report(results):
    """結果の個数を画面に出す。"""
    count = {s: sum(r[1] == s for r in results) for s in ("created", "updated", "skipped")}
    text = "作成 {created} / 更新 {updated} / 見送り {skipped}".format(**count)
    print(text)
    cmds.inViewMessage(message=text, position="topCenter", fade=True)
    if count["skipped"]:
        cmds.warning("見送ったマテリアルが {} 個あります。理由はスクリプトエディタを見てください".format(count["skipped"]))
    return results


def install(folder):
    """今開いているシェルフにボタンを作る。クリックでウィンドウを開く。"""
    shelf = cmds.tabLayout(mel.eval("$cliothecaTmp = $gShelfTopLevel"), query=True, selectTab=True)
    for child in cmds.shelfLayout(shelf, query=True, childArray=True) or []:
        if cmds.shelfButton(child, exists=True) and cmds.shelfButton(child, query=True, label=True) == BUTTON_LABEL:
            cmds.deleteUI(child)
    run = ("import importlib, sys\n"
           "if {0!r} not in sys.path: sys.path.insert(0, {0!r})\n"
           "import {1}\n"
           "importlib.reload({1}).{2}()")
    folder = folder.replace("\\", "/")
    cmds.shelfButton(parent=shelf, label=BUTTON_LABEL, image="pythonFamily.png", imageOverlayLabel="UE",
                     annotation="UE のマテリアルを一覧から選んで、同名のシェーダーを作る",
                     sourceType="python", command=run.format(folder, "maya_material_window", "show"),
                     menuItem=("一覧を開かずに、すべて作成・更新", run.format(folder, "maya_import_materials", "update")),
                     menuItemPython=0)
    print("シェルフにボタンを作りました")


def onMayaDroppedPythonFile(*_):
    """ファイルをビューポートにドロップしたときに Maya が呼ぶ。"""
    install(os.path.dirname(os.path.abspath(__file__)))


if __name__ == "__main__":
    update()
