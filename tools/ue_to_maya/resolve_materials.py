"""UE から取ったままの情報に設定を当てはめて、Maya と Arkitekt が読むカタログを作る（Python 標準機能だけ）。

設定は <UE プロジェクト>/loom_materials.json。親マテリアルごとに、BaseColor に使うパラメータ名を書く。
書き方は README.md を参照。設定を変えたときは apply_settings.bat で作り直す（UE は動かない）。
"""
import json
import os
import re
import sys

import material_graph

CATALOG_VERSION = 1
RAW_VERSION = 1
SETTINGS_VERSION = 1
SETTINGS_NAME = "loom_materials.json"
OLD_SETTINGS_NAME = "cliotheca_materials.json"  # 2026 年末までの名前
PARENTS_NAME = "parents.txt"
BASE_COLOR_KEY = "base_color"  # カタログの中での BaseColor の名前。マテリアルごとのパラメータ名の違いをなくす
TILING_PARAM = "Tiling"
RULE_KEYS = {"texture", "color", "texture_switch"}

# 設定のない親マテリアルでは、つながりをたどって決める（by_graph）。いくつも混ざるときと、つながりを
# 読めないときは、BaseColor とみなすテクスチャのパラメータ名で選ぶ（先にあるものを優先）。
# 比較するときは大文字小文字・空白・記号と、末尾の Texture / Tex / Map を無視する。
BASE_COLOR_PARAMS = ["BaseColor", "Albedo", "Diffuse", "BC", "Color"]
SOLID_COLOR_NAMES = {"basecolor", "albedo", "diffuse"}

# それでも決まらないときに見る、テクスチャ名の末尾（先にあるものを優先）。
BASE_COLOR_SUFFIXES = ["_BaseColor", "_BC", "_Albedo", "_Diffuse", "_Color", "_D"]


def normalize(name):
    key = re.sub(r"[^a-z0-9]", "", name.lower())
    return re.sub(r"(texture|tex|map)$", "", key)


# --- 設定 ---
def use_name(folder, name, old):
    """folder の中の name。前の名前のものだけがあれば、名前を変える。変えられなければ、そのまま使う。"""
    new, was = os.path.join(folder, name), os.path.join(folder, old)
    if os.path.exists(new) or not os.path.exists(was):
        return new
    if os.path.isfile(was) and not os.access(was, os.W_OK):
        return was
    try:
        os.rename(was, new)
        return new
    except OSError:
        return was


def strings(value, where):
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise ValueError("{} は、名前を [\"...\"] の形で並べてください".format(where))
    return value


def load_settings(path):
    if not os.path.isfile(path):
        return {"parents": {}, "materials": {}, "placeholder_folders": []}
    with open(path, encoding="utf-8-sig") as f:
        try:
            data = json.load(f)
        except ValueError as e:
            raise ValueError("{} を読めません: {}".format(path, e))
    if data.get("version") != SETTINGS_VERSION:
        raise ValueError("{} の version は {} にしてください".format(path, SETTINGS_VERSION))
    for parent, rule in data.get("parents", {}).items():
        unknown = set(rule) - RULE_KEYS
        if unknown:
            raise ValueError("{} に知らない項目があります: {}".format(parent, ", ".join(sorted(unknown))))
        strings(rule.get("texture", []), parent + " の texture")
        strings(rule.get("color", []), parent + " の color")
    for path, rule in data.get("materials", {}).items():
        if len(rule) != 1 or not set(rule) <= {"texture", "color"} or not all(isinstance(v, str) for v in rule.values()):
            raise ValueError('{} は、{{"texture": "名前"}} か {{"color": "名前"}} の形で書いてください'.format(path))
    folders = strings(data.get("placeholder_folders", []), "placeholder_folders")
    return {"parents": data.get("parents", {}), "materials": data.get("materials", {}),
            "placeholder_folders": [f.rstrip("/") + "/" for f in folders]}


def check_settings(raw, settings):
    """設定に書いた名前が、実際にあるかを調べる。"""
    warnings = []
    for path, rule in settings["parents"].items():
        parent = raw["parents"].get(path)
        if parent is None:
            warnings.append("設定の親マテリアルが見つかりません: " + path)
            continue
        wanted = [(n, "textures") for n in rule.get("texture", [])] + [(n, "vectors") for n in rule.get("color", [])]
        if rule.get("texture_switch"):
            wanted.append((rule["texture_switch"], "switches"))
        warnings += ["{} に、設定のパラメータがありません: {}".format(path, name)
                     for name, kind in wanted if name not in parent[kind]]
    paths = {m["path"] for m in raw["materials"]}
    warnings += ["設定のマテリアルが見つかりません: " + path for path in settings["materials"] if path not in paths]
    return warnings


# --- BaseColor を決める ---
def choose_color(material, parent, names):
    """親の既定値から変えてある色のうち、先にあるもの。どれも変えていなければ、1 つ目の色。"""
    names = [n for n in names if n in material["vectors"]]
    changed = [n for n in names if material["vectors"][n] != parent["vectors"].get(n)]
    return material["vectors"][(changed or names)[0]] if names else None


def by_rule(material, parent, rule, usable):
    if material["switches"].get(rule.get("texture_switch")) is not False:
        for name in rule.get("texture", []):
            if usable(material["textures"].get(name)):
                return material["textures"][name], None
    return None, choose_color(material, parent, rule.get("color", []))


def used_options(raw, material, usable):
    """スイッチの値に従って、実際に BaseColor につながるもの。(一覧, すべて読めたか) を返す。

    一覧の parameter は、パラメータになっていないテクスチャでは None。mask は、R だけなど 1 色分だけ使うもの。
    """
    found, complete = material_graph.trace(raw.get("graphs", {}), material)
    options = []
    for (kind, name, default), is_color in found.items():
        texture = None if kind == "vector" else material["textures"].get(name, default)
        if kind == "vector" and name in material["vectors"]:
            options.append({"parameter": name, "color": material["vectors"][name], "mask": not is_color})
        elif usable(texture) and texture in raw["textures"]:
            options.append({"parameter": name, "texture": texture, "mask": not is_color})
    return options, complete


def by_graph(options, complete, material, parent, usable):
    """使われているものから 1 つを選ぶ。(テクスチャ, 色, 決まったか) を返す。"""
    textures = {o["parameter"] or o["texture"]: o["texture"] for o in options if "texture" in o and not o["mask"]}
    masks = [o["texture"] for o in options if "texture" in o and o["mask"]]
    colors = [o["parameter"] for o in options if "color" in o and not o["mask"]]
    fixed = not any(o["parameter"] for o in options if "texture" in o and not o["mask"])
    named = [n for n in colors if normalize(n) in SOLID_COLOR_NAMES]
    if named and complete and fixed:  # 環境の映り込みなどより、Base Color という名前の色を選ぶ
        return None, choose_color(material, parent, named), True
    if textures:  # いくつも混ざるときは、BaseColor らしい名前のもの、なければ最初につながるもの
        return by_name(dict(material, textures=textures), {"fixed_textures": []}, usable) or \
            next(iter(textures.values())), None, True
    color = choose_color(material, parent, colors) if complete else None
    if color is not None:
        return None, color, True
    return next(iter(masks), None), None, complete


def by_name(material, parent, usable):
    names = sorted(material["textures"])
    for wanted in BASE_COLOR_PARAMS:
        for name in names:
            if normalize(name) == normalize(wanted) and usable(material["textures"][name]):
                return material["textures"][name]
    for textures in ([material["textures"][n] for n in names], parent["fixed_textures"]):
        for suffix in BASE_COLOR_SUFFIXES:
            for texture in textures:
                if usable(texture) and texture.lower().endswith(suffix.lower()):
                    return texture
    return None


def by_material(options, rule):
    """マテリアル 1 個だけの指定に合うもの。使われなくなっていたら None。"""
    for kind, name in rule.items():
        for option in options:
            if kind in option and name == (option["parameter"] or option.get("texture")):
                return option
    return None


def resolve(raw, settings):
    """マテリアルごとに、BaseColor に使うものを決める。

    texture と color のどちらか（どちらもなければ BaseColor なし）、by は決め方（material / parent / auto）、
    options は実際に使われているもの。優先順は、マテリアル 1 個の指定、親マテリアルの設定、自動。
    """
    def usable(texture):
        return bool(texture) and not texture.startswith(tuple(settings["placeholder_folders"]))

    result = []
    for material in raw["materials"]:
        parent, rule = raw["parents"][material["parent"]], settings["parents"].get(material["parent"])
        options, complete = used_options(raw, material, usable)
        by = "auto"
        if rule:
            by, (texture, color) = "parent", by_rule(material, parent, rule, usable)
        else:
            texture, color, decided = by_graph(options, complete, material, parent, usable)
            named = None if decided else by_name(material, parent, usable)
            texture, color = (named, None) if named else (texture, color)
        initial = next((o for o in options if o.get("texture") == texture and o.get("color") == color), None)
        chosen = by_material(options, settings["materials"].get(material["path"], {}))
        if chosen:
            by, texture, color = "material", chosen.get("texture"), chosen.get("color")
        for option in options:  # initial は、マテリアル 1 個の指定がないときに選ばれるもの
            option.update(initial=option is initial, selected=option is (chosen or initial))
        result.append({"texture": texture, "color": color, "by": by, "options": options})
    return result


# --- 書き出し ---
def build_catalog(raw, settings):
    warnings, entries, missing, failed = check_settings(raw, settings), [], set(), set()
    for material, result in zip(raw["materials"], resolve(raw, settings)):
        texture, color = result["texture"], result["color"]
        if material["path"] in settings["materials"] and result["by"] != "material":
            warnings.append("指定したものが使われていないので、指定を無視しました: " + material["path"])
        entry = {key: material[key] for key in ("path", "name", "class", "parent", "scalars", "vectors")}
        entry["textures"] = {}
        entry["base_color_by"] = result["by"]
        entry["base_color_options"] = [dict(o, **{k: v for k, v in raw["textures"].get(o.get("texture"), {}).items() if v})
                                       for o in result["options"]]
        if color is not None:
            entry.update(use_texture=False, base_color=color)
        elif texture:
            entry["textures"][BASE_COLOR_KEY] = texture
            info = raw["textures"][texture]
            if info.get("source"):
                entry["source_info"] = {BASE_COLOR_KEY: {"first": info["source"]}}
            elif info.get("png"):
                entry["texture_files"] = {BASE_COLOR_KEY: info["png"]}
            else:
                (failed if "png" in info else missing).add(texture)
        entries.append(entry)
    warnings += ["画像がありません。ue_export_all.bat で UE から書き出し直してください: " + t for t in sorted(missing)]
    warnings += ["PNG に書き出せない種類のテクスチャなので、名前だけ作ります: " + t for t in sorted(failed)]
    # meshes は Arkitekt のモジュール ID で引く表で、FBX ルートがないと作れないので空にしておく。
    # 代わりに、UE のパスで引く ue_meshes を渡す（選んだものだけを書き出したときは付かない）
    catalog = {"catalog_version": CATALOG_VERSION, "seconds": raw["seconds"], "warnings": warnings,
            "preview": {"texture_param": BASE_COLOR_KEY, "tiling_param": TILING_PARAM},
            "materials": entries, "meshes": {}}
    catalog.update({key: raw[key] for key in ("ue_meshes", "mesh_seconds") if key in raw})
    return catalog


def describe_parents(raw, settings):
    """設定を書くための一覧。親マテリアルのパスと、指定できるパラメータ名を並べる。"""
    counts = {}
    for material, result in zip(raw["materials"], resolve(raw, settings)):
        texture, color = result["texture"], result["color"]
        count = counts.setdefault(material["parent"], [0, 0, 0])
        count[0] += 1
        count[1] += color is None and texture is not None
        count[2] += color is not None
    lines = ["親マテリアルと、設定（{}）に書けるパラメータ名の一覧".format(SETTINGS_NAME), ""]
    for path, (total, textures, colors) in sorted(counts.items(), key=lambda item: (-item[1][0], item[0])):
        parent = raw["parents"][path]
        lines.append("{}{}".format(path, "（設定あり）" if path in settings["parents"] else ""))
        lines.append("  マテリアル {} 個：テクスチャ {}、単色 {}、BaseColor なし {}".format(
            total, textures, colors, total - textures - colors))
        for label, kind in (("texture", "textures"), ("color", "vectors"), ("texture_switch", "switches")):
            lines.append("  {}: {}".format(label, ", ".join(json.dumps(n, ensure_ascii=False) for n in parent[kind]) or "なし"))
        lines.append("")
    return "\n".join(lines)


def write_text(path, text):
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(path + ".tmp", path)  # 途中で失敗しても、前の結果を壊さない


def raw_path(catalog_path):
    return re.sub(r"\.json$", "_raw.json", catalog_path)


def apply_settings(catalog_path, settings_path):
    """取ったままの情報を読み、設定を当てはめてカタログを書く。"""
    with open(raw_path(catalog_path), encoding="utf-8") as f:
        raw = json.load(f)
    if raw.get("raw_version") != RAW_VERSION:
        raise ValueError("対応していない形式です。UE から書き出し直してください: " + raw_path(catalog_path))
    settings = load_settings(settings_path)
    catalog = build_catalog(raw, settings)
    write_text(os.path.join(os.path.dirname(catalog_path), PARENTS_NAME), describe_parents(raw, settings))
    write_text(catalog_path, json.dumps(catalog, ensure_ascii=False, indent=2))
    return catalog


if __name__ == "__main__":
    apply_settings(sys.argv[1], sys.argv[2])
