"""マテリアルの情報を UE（5.7）から取り、Maya と Arkitekt が読む JSON を書き出す。使い方は README.md を参照。

ここでは全パラメータをそのまま取る（*_raw.json）。どれを BaseColor に使うかは resolve_materials.py が決める。
元ファイルがこの PC にない BaseColor は、JSON の隣の textures/ に PNG で書き出す。

- UE の「ファイル > Python スクリプトを実行」：コンテンツブラウザで選んだものを materials.json に書き出す
- 環境変数 LOOM_EXPORT_ALL=1（ue_export_all.ps1 が設定する）：/Game 以下のすべてを
  all_materials.json に書き出す。UE の画面なしで動く
"""
import importlib
import json
import os
import sys
import time

import unreal

_folder = os.environ.get("LOOM_TOOL_DIR") or os.path.dirname(os.path.abspath(__file__))
if _folder not in sys.path:
    sys.path.insert(0, _folder)
import material_graph  # noqa: E402
import resolve_materials  # noqa: E402

importlib.reload(material_graph)
importlib.reload(resolve_materials)  # UE を開いたまま更新しても、新しい方を使う


def parameter_value(material, kind, name):
    """kind は texture / scalar / vector / static_switch。"""
    owner = "instance" if isinstance(material, unreal.MaterialInstanceConstant) else "default"
    getter = "get_material_{}_{}_parameter_value".format(owner, kind)
    return getattr(unreal.MaterialEditingLibrary, getter)(material, name)


def parameter_values(material, kind):
    names = getattr(unreal.MaterialEditingLibrary, "get_{}_parameter_names".format(kind))(material)
    return {str(name): parameter_value(material, kind, name) for name in sorted(names, key=str)}


def package_path(asset):
    return asset.get_path_name().split(".")[0]


def source_file(texture):
    """テクスチャの取り込み元ファイル。この PC にあるときだけ返す。"""
    try:
        import_data = texture.get_editor_property("asset_import_data")
    except Exception:  # RenderTarget など、取り込んだものではないテクスチャにはない
        return None
    path = import_data.get_first_filename() if import_data else ""
    return path.replace("\\", "/") if path and os.path.isfile(path) else None


def export_png(texture, folder):
    """テクスチャを folder の textures/ に PNG で書き出し、folder からの相対パスを返す。失敗したら None。"""
    relative = "textures/" + package_path(texture).strip("/").replace("/", "__") + ".png"
    path = os.path.join(folder, relative).replace("\\", "/")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if os.path.exists(path):
        os.remove(path)  # 書き出しに失敗したとき、古い画像を使わないように
    task = unreal.AssetExportTask()
    task.object, task.filename = texture, path
    task.automated, task.prompt, task.replace_identical = True, False, True
    unreal.Exporter.run_asset_export_task(task)
    return relative if os.path.isfile(path) else None


def read_graph(asset, folder):
    """マテリアル（関数）のノードのつながり。読めなければ None。"""
    path = os.path.join(folder, "_graph.t3d").replace("\\", "/")
    task = unreal.AssetExportTask()
    task.object, task.filename = asset, path
    task.automated, task.prompt, task.replace_identical = True, False, True
    try:
        unreal.Exporter.run_asset_export_task(task)
        with open(path, "rb") as f:
            data = f.read()
        utf16 = data.startswith((b"\xff\xfe", b"\xfe\xff"))
        return material_graph.parse_t3d(data.decode("utf-16" if utf16 else "utf-8-sig", errors="replace"))
    except Exception as error:  # つながりを読めなくても、名前で選べる
        unreal.log_warning("ノードのつながりを読めませんでした: {}（{}）".format(asset.get_path_name(), error))
        return None
    finally:
        if os.path.exists(path):
            os.remove(path)


def collect_graph(asset, folder, graphs):
    """asset と、その中で使われているマテリアル関数のつながりを graphs に加える。"""
    path = package_path(asset)
    if path in graphs:
        return
    graphs[path] = read_graph(asset, folder)
    for function in material_graph.functions(graphs[path]) if graphs[path] else []:
        loaded = unreal.load_asset(function)
        if loaded:
            collect_graph(loaded, folder, graphs)


def collect(materials, folder):
    """マテリアルの情報をそのまま集める。(情報, {パス: テクスチャ}) を返す。"""
    textures, parents, entries, graphs = {}, {}, [], {}

    def reference(texture):
        if texture is None:
            return None
        textures[texture.get_path_name()] = texture
        return texture.get_path_name()

    def values(material):
        return {"textures": {k: reference(t) for k, t in parameter_values(material, "texture").items()},
                "scalars": parameter_values(material, "scalar"),
                "vectors": {k: [v.r, v.g, v.b, v.a] for k, v in parameter_values(material, "vector").items()},
                "switches": parameter_values(material, "static_switch")}

    for material in materials:
        base = material.get_base_material()
        parent = package_path(base)
        if parent not in parents:
            parents[parent] = values(base)
            # パラメータになっていないテクスチャ。パラメータの既定値は、インスタンスで差し替えられていることがあるので除く
            used = [reference(t) for t in unreal.MaterialEditingLibrary.get_used_textures(base) if t]
            defaults = parents[parent]["textures"].values()
            parents[parent]["fixed_textures"] = [t for t in used if t not in defaults]
            collect_graph(base, folder, graphs)
        entries.append(dict(values(material), path=package_path(material), name=material.get_name(),
                            parent=parent, **{"class": type(material).__name__}))
    for graph in filter(None, graphs.values()):  # パラメータになっていないテクスチャも、BaseColor に選ばれることがある
        for path in material_graph.textures(graph):
            if path not in textures:
                reference(unreal.load_asset(path))
    info = {path: {"source": source_file(texture)} for path, texture in textures.items()}
    return {"parents": parents, "textures": info, "materials": entries, "graphs": graphs}, textures


def mesh_slots(mesh):
    """スロットの一覧（UE のマテリアル番号の順）。default は割り当て済みのマテリアルのパスで、なければ None。"""
    return [{"slot": str(m.material_slot_name),
             "imported": str(m.get_editor_property("imported_material_slot_name")),
             "default": package_path(m.material_interface) if m.material_interface else None}
            for m in mesh.get_editor_property("static_materials")]


def collect_meshes():
    """/Game 以下の StaticMesh を 1 つずつ読み込み、{パス: スロットの一覧} を返す。"""
    meshes = {}
    for path, mesh in load_assets("StaticMesh"):
        try:
            meshes[path] = mesh_slots(mesh)
        except Exception as error:  # 1 個の失敗で、全体を止めない
            unreal.log_warning("メッシュのスロットを読めませんでした: {}（{}）".format(path, error))
    return meshes


def export(path, materials, started, with_meshes=False):
    folder = os.path.dirname(path)
    os.makedirs(folder, exist_ok=True)
    raw, textures = collect(materials, folder)

    def write_raw():
        data = dict(raw_version=resolve_materials.RAW_VERSION, seconds=round(time.time() - started, 1), **raw)
        resolve_materials.write_text(resolve_materials.raw_path(path), json.dumps(data, ensure_ascii=False, indent=1))

    write_raw()  # 設定に間違いがあっても、直したあとに UE を動かし直さなくて済むように、先に書いておく
    project = unreal.Paths.convert_relative_path_to_full(unreal.Paths.project_dir())
    settings_path = resolve_materials.use_name(project, resolve_materials.SETTINGS_NAME, resolve_materials.OLD_SETTINGS_NAME)
    settings = resolve_materials.load_settings(settings_path)
    results = resolve_materials.resolve(raw, settings)
    needed = {r["texture"] for r in results} | {o.get("texture") for r in results for o in r["options"]}
    for key in sorted(needed - {None}):  # あとで選び直せるように、使われているものはすべて書き出す
        if not raw["textures"][key]["source"]:
            raw["textures"][key]["png"] = export_png(textures[key], folder)
    if with_meshes:
        write_raw()
        mesh_started = time.time()
        raw["ue_meshes"] = collect_meshes()
        raw["mesh_seconds"] = round(time.time() - mesh_started, 1)
    write_raw()
    catalog = resolve_materials.apply_settings(path, settings_path)
    for text in catalog["warnings"]:
        unreal.log_warning(text)
    unreal.log("{} 個のマテリアルを書き出しました: {}".format(len(catalog["materials"]), path))
    return path


def output_path(filename):
    saved = unreal.Paths.convert_relative_path_to_full(unreal.Paths.project_saved_dir())
    return os.path.join(resolve_materials.use_name(saved, "Loom", "Cliotheca"), filename).replace("\\", "/")


def selected_materials():
    return [a for a in unreal.EditorUtilityLibrary.get_selected_assets()
            if isinstance(a, unreal.MaterialInterface)]


def load_assets(*class_names):
    """/Game 以下の、指定した種類のアセットを 1 つずつ読み込んで (パス, アセット) を返す。"""
    registry = unreal.AssetRegistryHelpers.get_asset_registry()
    registry.search_all_assets(True)  # 画面なしの起動では、一覧がまだできていないことがある
    assets = registry.get_assets(unreal.ARFilter(
        package_paths=["/Game"], recursive_paths=True,
        class_paths=[unreal.TopLevelAssetPath("/Script/Engine", name)
                     for name in class_names]))
    for asset in sorted(assets, key=lambda a: str(a.package_name)):
        loaded = asset.get_asset()
        if loaded:
            yield str(asset.package_name), loaded
        else:
            unreal.log_warning("読み込めませんでした: {}".format(asset.package_name))


def main():
    started = time.time()
    if os.environ.get("LOOM_EXPORT_ALL") == "1":
        materials = (asset for _, asset in load_assets("Material", "MaterialInstanceConstant"))
        return export(output_path("all_materials.json"), materials, started, with_meshes=True)
    materials = selected_materials()
    if not materials:
        unreal.log_error("マテリアルかマテリアルインスタンスを、コンテンツブラウザで選んでから実行してください")
        return None
    return export(output_path("materials.json"), materials, started)


if __name__ == "__main__":
    main()
