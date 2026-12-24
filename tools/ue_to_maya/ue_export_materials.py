"""コンテンツブラウザで選んだマテリアルの名前と BaseColor を JSON に書き出す（UE 5.7）。

UE の「ファイル > Python スクリプトを実行」から実行する。使い方は README.md を参照。
"""
import json
import os
import re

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
    entry = {"name": material.get_name(), "ue_path": material.get_path_name(), "textures": {}}
    texture = find_base_color(material)
    if texture is None:
        unreal.log_warning("{}: BaseColor が見つかりません。名前だけ書き出します".format(entry["name"]))
        return entry
    path = source_file(texture)
    if path is None:
        unreal.log_warning("{}: {} の元ファイルがこの PC にありません".format(entry["name"], texture.get_name()))
    entry["textures"]["base_color"] = {"ue_path": texture.get_path_name(), "file": path}
    return entry


def output_path():
    saved = unreal.Paths.convert_relative_path_to_full(unreal.Paths.project_saved_dir())
    return os.path.join(saved, "Cliotheca", "materials.json").replace("\\", "/")


def main():
    materials = [a for a in unreal.EditorUtilityLibrary.get_selected_assets()
                 if isinstance(a, unreal.MaterialInterface)]
    if not materials:
        unreal.log_error("マテリアルかマテリアルインスタンスを、コンテンツブラウザで選んでから実行してください")
        return None
    data = {"version": FORMAT_VERSION, "materials": [describe(m) for m in materials]}
    path = output_path()
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    unreal.log("{} 個のマテリアルを書き出しました: {}".format(len(materials), path))
    return path


if __name__ == "__main__":
    main()
