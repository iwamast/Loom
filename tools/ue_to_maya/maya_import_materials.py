"""ue_export_materials.py の JSON から、UE と同名のシェーダーを作る（Maya、Python 3）。

シェーダーを UE のマテリアルと同名にする。シェーディンググループは Maya の標準どおり「シェーダー名 + SG」。
使い方は README.md を参照。
"""
import json
import os
import re

from maya import cmds

FORMAT_VERSION = 1
LAST_PATH_KEY = "cliothecaUeMaterialsJson"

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

    path = (entry["textures"].get("base_color") or {}).get("file")
    if not path:
        return status, "BaseColor なし（名前だけ）"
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
        line = "{}: {}{}".format(name, status, " - " + note if note else "")
        (cmds.warning if note else print)(line)
    return results


def main():
    last = cmds.optionVar(query=LAST_PATH_KEY) if cmds.optionVar(exists=LAST_PATH_KEY) else ""
    chosen = cmds.fileDialog2(fileMode=1, caption="materials.json を選ぶ",
                              fileFilter="JSON (*.json)", startingDirectory=os.path.dirname(last))
    if not chosen:
        return None
    cmds.optionVar(stringValue=(LAST_PATH_KEY, chosen[0]))
    results = import_file(chosen[0])
    count = {s: sum(r[1] == s for r in results) for s in ("created", "updated", "skipped")}
    cmds.confirmDialog(title="Cliotheca", button=["OK"], message=(
        "作成 {created} / 更新 {updated} / 見送り {skipped}\n詳細はスクリプトエディタを見てください".format(**count)))
    return results


if __name__ == "__main__":
    main()
