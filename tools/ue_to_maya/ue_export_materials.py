"""マテリアルの名前と BaseColor を JSON に書き出す（UE 5.7）。使い方は README.md を参照。

- UE の「ファイル > Python スクリプトを実行」：コンテンツブラウザで選んだものを materials.json に書き出す
- 環境変数 CLIOTHECA_EXPORT_ALL=1（ue_export_all.ps1 が設定する）：/Game 以下のすべてを
  all_materials.json に書き出す。UE の画面なしで動く
"""
import json
import os
import re
import time

import unreal

FORMAT_VERSION = 1

# BaseColor とみなすテクスチャパラメータ名（先にあるものを優先）。
# 比較するときは大文字小文字・空白・記号と、末尾の Texture / Tex / Map を無視する。
BASE_COLOR_PARAMS = ["BaseColor", "Albedo", "Diffuse", "BC", "Color"]

# パラメータ名で決まらないときに見る、テクスチャ名の末尾（先にあるものを優先）。
BASE_COLOR_SUFFIXES = ["_BaseColor", "_BC", "_Albedo", "_Diffuse", "_Color", "_D"]


def normalize(name):
    key = re.sub(r"[^a-z0-9]", "", str(name).lower())
    return re.sub(r"(texture|tex|map)$", "", key)


def parameter_texture(material, name):
    lib = unreal.MaterialEditingLibrary
    if isinstance(material, unreal.MaterialInstanceConstant):
        return lib.get_material_instance_texture_parameter_value(material, name)
    return lib.get_material_default_texture_parameter_value(material, name)


def find_base_color(material):
    """BaseColor のテクスチャを返す。見つからなければ None。"""
    lib = unreal.MaterialEditingLibrary
    names = sorted(lib.get_texture_parameter_names(material), key=str)

    # 1. パラメータ名
    for wanted in BASE_COLOR_PARAMS:
        for name in names:
            if normalize(name) == normalize(wanted):
                texture = parameter_texture(material, name)
                if texture:
                    return texture

    # 2. テクスチャ名の末尾。パラメータになっていないテクスチャは、親の Material から探す。
    #    親のパラメータの既定値は、インスタンスで差し替えられていることがあるので除く
    base = material.get_base_material()
    defaults = [parameter_texture(base, name) for name in lib.get_texture_parameter_names(base)]
    fixed = [t for t in lib.get_used_textures(base) if t not in defaults]
    for textures in ([parameter_texture(material, name) for name in names], fixed):
        for suffix in BASE_COLOR_SUFFIXES:
            for texture in textures:
                if texture and texture.get_name().lower().endswith(suffix.lower()):
                    return texture
    return None


def source_file(texture):
    """テクスチャの取り込み元ファイル。この PC にあるときだけ返す。"""
    import_data = texture.get_editor_property("asset_import_data")
    path = import_data.get_first_filename() if import_data else ""
    return path.replace("\\", "/") if path and os.path.isfile(path) else None


def describe(material):
    # parameters は、BaseColor を正しく見つけられなかったときに原因を調べるためのもの
    names = unreal.MaterialEditingLibrary.get_texture_parameter_names(material)
    parameters = {str(name): parameter_texture(material, name) for name in names}
    entry = {"name": material.get_name(), "ue_path": material.get_path_name(), "textures": {},
             "parameters": {k: t.get_path_name() if t else None for k, t in sorted(parameters.items())}}
    texture = find_base_color(material)
    if texture is None:
        unreal.log_warning("{}: BaseColor が見つかりません。名前だけ書き出します".format(entry["name"]))
        return entry
    path = source_file(texture)
    if path is None:
        unreal.log_warning("{}: {} の元ファイルがこの PC にありません".format(entry["name"], texture.get_name()))
    entry["textures"]["base_color"] = {"ue_path": texture.get_path_name(), "file": path}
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


def write_json(path, materials, started):
    data = {"version": FORMAT_VERSION, "seconds": round(time.time() - started, 1), "materials": materials}
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    unreal.log("{} 個のマテリアルを書き出しました: {}".format(len(materials), path))
    return path


def main():
    started = time.time()
    if os.environ.get("CLIOTHECA_EXPORT_ALL") == "1":
        return write_json(output_path("all_materials.json"), [describe(m) for m in all_materials()], started)
    materials = selected_materials()
    if not materials:
        unreal.log_error("マテリアルかマテリアルインスタンスを、コンテンツブラウザで選んでから実行してください")
        return None
    return write_json(output_path("materials.json"), [describe(m) for m in materials], started)


if __name__ == "__main__":
    main()
