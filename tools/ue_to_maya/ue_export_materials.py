"""マテリアルの名前と BaseColor を JSON に書き出す（UE 5.7）。使い方は README.md を参照。

形式は Arkitekt のマテリアルカタログ（catalog_version 1）に合わせてある。元ファイルがこの PC にない
テクスチャは、JSON の隣の textures/ に PNG で書き出す。

- UE の「ファイル > Python スクリプトを実行」：コンテンツブラウザで選んだものを materials.json に書き出す
- 環境変数 CLIOTHECA_EXPORT_ALL=1（ue_export_all.ps1 が設定する）：/Game 以下のすべてを
  all_materials.json に書き出す。UE の画面なしで動く
"""
import json
import os
import re
import time

import unreal

CATALOG_VERSION = 1
BASE_COLOR_KEY = "base_color"  # カタログの中での BaseColor の名前。マテリアルごとのパラメータ名の違いをなくす
TILING_PARAM = "Tiling"

# テクスチャと単色を切り替えるマテリアルのパラメータ名（Arkitekt の既定と同じ）。スイッチがオフなら単色とみなす。
TEXTURE_SWITCH_PARAM = "Use Basecolor Texture"
COLOR_PARAM = "Basecolor"

# このフォルダのテクスチャは仮のもの。パラメータに入っていても、BaseColor とみなさない。
PLACEHOLDER_FOLDER = "/__PLACEHOLDER/"

# BaseColor が仮テクスチャのとき、代わりに単色として使う色のパラメータ名（葉や草など、色で作るマテリアル用）。
# 親の Material の既定値から変えてあるもののうち、先にあるものを使う。
TINT_PARAMS = ["Leaf Color", "Grass Color"]

# BaseColor とみなすテクスチャパラメータ名（先にあるものを優先）。
# 比較するときは大文字小文字・空白・記号と、末尾の Texture / Tex / Map を無視する。
BASE_COLOR_PARAMS = ["BaseColor", "Albedo", "Diffuse", "BC", "Color", "Trunk BaseColor"]

# パラメータ名で決まらないときに見る、テクスチャ名の末尾（先にあるものを優先）。
BASE_COLOR_SUFFIXES = ["_BaseColor", "_BC", "_Albedo", "_Diffuse", "_Color", "_D"]


def normalize(name):
    key = re.sub(r"[^a-z0-9]", "", str(name).lower())
    return re.sub(r"(texture|tex|map)$", "", key)


def parameter_value(material, kind, name):
    """kind は texture / scalar / vector / static_switch。"""
    owner = "instance" if isinstance(material, unreal.MaterialInstanceConstant) else "default"
    getter = "get_material_{}_{}_parameter_value".format(owner, kind)
    return getattr(unreal.MaterialEditingLibrary, getter)(material, name)


def parameter_values(material, kind):
    names = getattr(unreal.MaterialEditingLibrary, "get_{}_parameter_names".format(kind))(material)
    return {str(name): parameter_value(material, kind, name) for name in sorted(names, key=str)}


def parameter_texture(material, name):
    return parameter_value(material, "texture", name)


def rgba(color):
    return [color.r, color.g, color.b, color.a]


def is_placeholder(texture):
    return PLACEHOLDER_FOLDER in texture.get_path_name()


def solid_color(switches, vectors):
    """単色に切り替えてあるマテリアルなら、その色（リニアの RGBA）を返す。"""
    return vectors.get(COLOR_PARAM) if switches.get(TEXTURE_SWITCH_PARAM) is False else None


def tint_color(material, vectors):
    """葉や草の色。親の Material の既定値のままなら、使っていないとみなして None。"""
    base = material.get_base_material()
    for name in TINT_PARAMS:
        if name in vectors and vectors[name] != rgba(parameter_value(base, "vector", name)):
            return vectors[name]
    return None


def find_base_color(material):
    """BaseColor のテクスチャを返す。見つからなければ None。仮テクスチャしかなければ、それを返す。"""
    lib = unreal.MaterialEditingLibrary
    names = sorted(lib.get_texture_parameter_names(material), key=str)

    # 1. パラメータ名
    placeholder = None
    for wanted in BASE_COLOR_PARAMS:
        for name in names:
            if normalize(name) == normalize(wanted):
                texture = parameter_texture(material, name)
                if texture and not is_placeholder(texture):
                    return texture
                placeholder = placeholder or texture
    if placeholder:
        return placeholder  # 名前の末尾で探すと、ほかの用途のテクスチャを拾ってしまう

    # 2. テクスチャ名の末尾。パラメータになっていないテクスチャは、親の Material から探す。
    #    親のパラメータの既定値は、インスタンスで差し替えられていることがあるので除く
    base = material.get_base_material()
    defaults = [parameter_texture(base, name) for name in lib.get_texture_parameter_names(base)]
    fixed = [t for t in lib.get_used_textures(base) if t not in defaults]
    for textures in ([parameter_texture(material, name) for name in names], fixed):
        for suffix in BASE_COLOR_SUFFIXES:
            for texture in textures:
                if texture and not is_placeholder(texture) and texture.get_name().lower().endswith(suffix.lower()):
                    return texture
    return None


def source_file(texture):
    """テクスチャの取り込み元ファイル。この PC にあるときだけ返す。"""
    import_data = texture.get_editor_property("asset_import_data")
    path = import_data.get_first_filename() if import_data else ""
    return path.replace("\\", "/") if path and os.path.isfile(path) else None


def export_png(texture, folder):
    """テクスチャを folder の textures/ に PNG で書き出し、folder からの相対パスを返す。失敗したら None。"""
    relative = "textures/" + texture.get_path_name().split(".")[0].strip("/").replace("/", "__") + ".png"
    path = os.path.join(folder, relative).replace("\\", "/")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if os.path.exists(path):
        os.remove(path)  # 書き出しに失敗したとき、古い画像を使わないように
    task = unreal.AssetExportTask()
    task.object, task.filename = texture, path
    task.automated, task.prompt, task.replace_identical = True, False, True
    unreal.Exporter.run_asset_export_task(task)
    return relative if os.path.isfile(path) else None


def describe(material, folder, exported):
    """カタログの 1 件。exported は、書き出し済みの PNG（同じテクスチャを何度も書き出さないため）。"""
    vectors = {k: rgba(v) for k, v in parameter_values(material, "vector").items()}
    switches = parameter_values(material, "static_switch")
    # parameters と switches は、BaseColor を正しく見つけられなかったときに原因を調べるためのもの（Arkitekt は使わない）
    entry = {"path": material.get_path_name().split(".")[0], "name": material.get_name(),
             "class": type(material).__name__, "textures": {},
             "scalars": parameter_values(material, "scalar"), "vectors": vectors, "switches": switches,
             "parameters": {k: t.get_path_name() if t else None
                            for k, t in parameter_values(material, "texture").items()}}
    color = solid_color(switches, vectors)
    texture = find_base_color(material) if color is None else None
    if texture and is_placeholder(texture):
        color, texture = tint_color(material, vectors), None
    if color is not None:
        entry.update(use_texture=False, base_color=color)
        return entry
    if texture is None:
        unreal.log_warning("{}: BaseColor が見つかりません。名前だけ書き出します".format(entry["name"]))
        return entry
    key = texture.get_path_name()
    entry["textures"][BASE_COLOR_KEY] = key
    path = source_file(texture)
    if path:
        entry["source_info"] = {BASE_COLOR_KEY: {"first": path}}
        return entry
    if key not in exported:
        exported[key] = export_png(texture, folder)
    if exported[key]:
        entry["texture_files"] = {BASE_COLOR_KEY: exported[key]}
    else:
        unreal.log_warning("{}: {} は元ファイルがなく、PNG にも書き出せませんでした".format(
            entry["name"], texture.get_name()))
    return entry


def output_path(filename):
    saved = unreal.Paths.convert_relative_path_to_full(unreal.Paths.project_saved_dir())
    return os.path.join(saved, "Cliotheca", filename).replace("\\", "/")


def selected_materials():
    return [a for a in unreal.EditorUtilityLibrary.get_selected_assets()
            if isinstance(a, unreal.MaterialInterface)]


def all_materials():
    """/Game 以下のマテリアルとマテリアルインスタンスを 1 つずつ読み込んで返す。"""
    registry = unreal.AssetRegistryHelpers.get_asset_registry()
    registry.search_all_assets(True)  # 画面なしの起動では、一覧がまだできていないことがある
    assets = registry.get_assets(unreal.ARFilter(
        package_paths=["/Game"], recursive_paths=True,
        class_paths=[unreal.TopLevelAssetPath("/Script/Engine", name)
                     for name in ("Material", "MaterialInstanceConstant")]))
    for asset in sorted(assets, key=lambda a: str(a.package_name)):
        material = asset.get_asset()
        if material:
            yield material
        else:
            unreal.log_warning("読み込めませんでした: {}".format(asset.package_name))


def write_catalog(path, materials, started):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    exported = {}
    entries = [describe(m, os.path.dirname(path), exported) for m in materials]
    # meshes（モデルのスロットごとの既定マテリアル）は Arkitekt の FBX ルートがないと作れないので、空にしておく
    data = {"catalog_version": CATALOG_VERSION, "seconds": round(time.time() - started, 1),
            "preview": {"texture_param": BASE_COLOR_KEY, "tiling_param": TILING_PARAM},
            "materials": entries, "meshes": {}}
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    os.replace(path + ".tmp", path)  # 途中で失敗しても、前の結果を壊さない
    unreal.log("{} 個のマテリアルを書き出しました: {}".format(len(entries), path))
    return path


def main():
    started = time.time()
    if os.environ.get("CLIOTHECA_EXPORT_ALL") == "1":
        return write_catalog(output_path("all_materials.json"), all_materials(), started)
    materials = selected_materials()
    if not materials:
        unreal.log_error("マテリアルかマテリアルインスタンスを、コンテンツブラウザで選んでから実行してください")
        return None
    return write_catalog(output_path("materials.json"), materials, started)


if __name__ == "__main__":
    main()
