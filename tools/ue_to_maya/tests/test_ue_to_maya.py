import importlib.util
import json
import os
import sys
import tempfile
import types
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load(filename, modules):
    spec = importlib.util.spec_from_file_location(filename[:-3], os.path.join(ROOT, filename))
    module = importlib.util.module_from_spec(spec)
    with mock.patch.dict(sys.modules, modules):
        spec.loader.exec_module(module)
    return module


# --- UE の代役 ---------------------------------------------------------------
class Asset:
    def __init__(self, name):
        self.name = name

    def get_name(self):
        return self.name

    def get_path_name(self):
        return "/Game/{0}.{0}".format(self.name)


class Texture(Asset):
    def __init__(self, name, file=""):
        super().__init__(name)
        self.file = file

    def get_editor_property(self, _):
        return types.SimpleNamespace(get_first_filename=lambda: self.file)


class MaterialInterface(Asset):
    pass


class Material(MaterialInterface):
    def __init__(self, name, params=None, used=()):
        super().__init__(name)
        self.params, self.used = params or {}, used

    def get_base_material(self):
        return self


class MaterialInstanceConstant(MaterialInterface):
    def __init__(self, name, parent, params=None):
        super().__init__(name)
        self.parent, self.params = parent, dict(parent.params, **(params or {}))

    def get_base_material(self):
        return self.parent


class MaterialEditingLibrary:
    @staticmethod
    def get_texture_parameter_names(m):
        return list(m.params)

    @staticmethod
    def get_material_instance_texture_parameter_value(m, n):
        assert isinstance(m, MaterialInstanceConstant)
        return m.params[n]

    @staticmethod
    def get_material_default_texture_parameter_value(m, n):
        assert isinstance(m, Material)
        return m.params[n]

    @staticmethod
    def get_used_textures(m):
        assert isinstance(m, Material)
        return m.used


def fake_unreal(selected, saved, everything=()):
    u = types.ModuleType("unreal")
    u.MaterialInterface, u.MaterialInstanceConstant = MaterialInterface, MaterialInstanceConstant
    u.MaterialEditingLibrary = MaterialEditingLibrary
    u.EditorUtilityLibrary = types.SimpleNamespace(get_selected_assets=lambda: selected)
    u.Paths = types.SimpleNamespace(project_saved_dir=lambda: saved, convert_relative_path_to_full=lambda p: p)
    assets = [types.SimpleNamespace(package_name="/Game/" + str(i), get_asset=lambda a=a: a)
              for i, a in enumerate(everything)]
    registry = types.SimpleNamespace(search_all_assets=lambda sync: None, get_assets=lambda f: assets)
    u.AssetRegistryHelpers = types.SimpleNamespace(get_asset_registry=lambda: registry)
    u.ARFilter = lambda **k: k
    u.TopLevelAssetPath = lambda *a: a
    u.log = u.log_warning = u.log_error = lambda *_: None
    return u


# --- Maya の代役 -------------------------------------------------------------
class FakeCmds(types.ModuleType):
    SHADERS = {"standardSurface": ["baseColor"], "lambert": ["color"]}

    def __init__(self):
        super().__init__("cmds")
        self.nodes, self.attrs, self.inputs, self.warnings = {}, {}, {}, []
        self.options, self.buttons, self.chosen, self.dialogs = {}, {}, None, 0

    def add(self, name, kind):
        assert name not in self.nodes, name
        self.nodes[name] = kind
        return name

    def shadingNode(self, kind, name, **_):
        return self.add(name, kind)

    def sets(self, name, **_):
        return self.add(name, "shadingEngine")

    def connectAttr(self, src, dst, force=False):
        for plug in (src, dst):
            assert plug.split(".")[0] in self.nodes, plug
        self.inputs[dst] = src

    def setAttr(self, plug, value, type=None):
        self.attrs[plug] = value

    def objExists(self, name):
        return name in self.nodes

    def ls(self, name, materials):
        return [name] if self.nodes.get(name) in self.SHADERS else []

    def nodeType(self, name):
        return self.nodes[name]

    def attributeQuery(self, attr, node, exists):
        return attr in self.SHADERS[self.nodes[node]]

    def listConnections(self, plug, **_):
        return [self.inputs[plug].split(".")[0]] if plug in self.inputs else None

    def optionVar(self, query=None, exists=None, stringValue=None):
        if stringValue:
            self.options[stringValue[0]] = stringValue[1]
        return exists in self.options if exists else self.options.get(query)

    def fileDialog2(self, **_):
        self.dialogs += 1
        return self.chosen

    def inViewMessage(self, **_):
        pass

    def tabLayout(self, top, **_):
        return "Custom"

    def shelfLayout(self, shelf, **_):
        return list(self.buttons)

    def deleteUI(self, name):
        del self.buttons[name]

    def shelfButton(self, name=None, exists=False, query=False, **flags):
        if exists:
            return name in self.buttons
        if query:
            return self.buttons[name]["label"]
        self.buttons["b%d" % len(self.buttons)] = flags

    def colorManagementPrefs(self, **_):
        return ["Raw", "sRGB"]

    def undoInfo(self, **_):
        pass

    def warning(self, text):
        self.warnings.append(text)


class Base(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = tmp.name

    def image(self, name):
        path = os.path.join(self.dir, name)
        open(path, "w").close()
        return path.replace("\\", "/")


class ExportTest(Base):
    def export(self, *selected):
        module = load("ue_export_materials.py", {"unreal": fake_unreal(list(selected), self.dir)})
        path = module.main()
        if path is None:
            return None
        with open(path, encoding="utf-8") as f:
            return json.load(f)["materials"]

    def test_instance_override_wins_over_parent(self):
        parent = Material("M_Master", {"Base Color Texture": Texture("T_Default", self.image("d.png"))})
        rock = self.image("rock.png")
        out = self.export(MaterialInstanceConstant("MI_Rock", parent, {"Base Color Texture": Texture("T_Rock", rock)}))
        self.assertEqual(out[0]["name"], "MI_Rock")
        self.assertEqual(out[0]["textures"]["base_color"]["file"], rock)

    def test_parameter_name_priority(self):
        m = Material("M_A", {"Color": Texture("T_X"), "Albedo": Texture("T_Y"), "Normal": Texture("T_A_BC")})
        self.assertIn("T_Y", self.export(m)[0]["textures"]["base_color"]["ue_path"])

    def test_suffix_for_unknown_parameter_and_unparameterized(self):
        a = Material("M_A", {"Tex01": Texture("T_A_N"), "Tex02": Texture("T_A_BC")})
        b = Material("M_B", used=[Texture("T_B_ORM"), Texture("T_B_D")])
        out = self.export(a, b)
        self.assertIn("T_A_BC", out[0]["textures"]["base_color"]["ue_path"])
        self.assertIn("T_B_D", out[1]["textures"]["base_color"]["ue_path"])

    def test_fixed_texture_beside_parameters(self):
        default = Texture("T_Default_BC")
        parent = Material("M_P", {"Tex": default}, used=[default, Texture("T_Fixed_BC")])
        out = self.export(MaterialInstanceConstant("MI_A", parent, {"Tex": Texture("T_A_N")}))
        self.assertIn("T_Fixed_BC", out[0]["textures"]["base_color"]["ue_path"])

    def test_overridden_parent_default_is_not_used(self):
        default = Texture("T_Default_BC")
        parent = Material("M_P", {"Tex": default}, used=[default])
        out = self.export(MaterialInstanceConstant("MI_A", parent, {"Tex": Texture("T_Rock")}))
        self.assertEqual(out[0]["textures"], {})

    def test_missing_texture_or_source_keeps_name(self):
        out = self.export(Material("M_A"), Material("M_B", {"BaseColor": Texture("T_B", "Z:/none.png")}))
        self.assertEqual(out[0]["textures"], {})
        self.assertIsNone(out[1]["textures"]["base_color"]["file"])
        self.assertEqual(out[1]["parameters"], {"BaseColor": "/Game/T_B.T_B"})

    def test_export_all_ignores_selection_and_uses_other_file(self):
        fake = fake_unreal([], self.dir, [Material("M_A"), None, Material("M_B")])
        module = load("ue_export_materials.py", {"unreal": fake})
        with mock.patch.dict(os.environ, CLIOTHECA_EXPORT_ALL="1"):
            path = module.main()
        self.assertTrue(path.endswith("Cliotheca/all_materials.json"))
        with open(path, encoding="utf-8") as f:
            self.assertEqual([m["name"] for m in json.load(f)["materials"]], ["M_A", "M_B"])

    def test_nothing_selected(self):
        self.assertIsNone(self.export(Texture("T_A")))


class ImportTest(Base):
    def setUp(self):
        super().setUp()
        self.cmds = FakeCmds()
        maya = types.ModuleType("maya")
        maya.cmds, maya.mel = self.cmds, types.SimpleNamespace(eval=lambda _: "ShelfLayout")
        self.module = load("maya_import_materials.py", {"maya": maya, "maya.cmds": self.cmds})

    def run_import(self, *materials):
        path = os.path.join(self.dir, "m.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "materials": [
                {"name": n, "ue_path": "/Game/" + n, "textures": {"base_color": {"file": file}} if file else {}}
                for n, file in materials]}, f)
        return [r[1] for r in self.module.import_file(path)]

    def test_creates_shader_with_ue_name(self):
        rock = self.image("rock.png")
        self.assertEqual(self.run_import(("M_Rock", rock)), ["created"])
        self.assertEqual(self.cmds.nodes["M_Rock"], "standardSurface")
        self.assertEqual(self.cmds.inputs["M_RockSG.surfaceShader"], "M_Rock.outColor")
        self.assertEqual(self.cmds.inputs["M_Rock.baseColor"], "M_Rock_BaseColor.outColor")
        self.assertEqual(self.cmds.attrs["M_Rock_BaseColor.fileTextureName"], rock)
        self.assertEqual(self.cmds.attrs["M_Rock_BaseColor.colorSpace"], "sRGB")

    def test_name_only_without_texture(self):
        self.assertEqual(self.run_import(("M_A", None), ("M_B", "Z:/none.png")), ["created", "created"])
        self.assertNotIn("M_A.baseColor", self.cmds.inputs)
        self.assertNotIn("M_B.baseColor", self.cmds.inputs)

    def test_second_run_only_swaps_image(self):
        self.run_import(("M_Rock", self.image("a.png")))
        before = dict(self.cmds.nodes)
        b = self.image("b.png")
        self.assertEqual(self.run_import(("M_Rock", b)), ["updated"])
        self.assertEqual(self.cmds.nodes, before)
        self.assertEqual(self.cmds.attrs["M_Rock_BaseColor.fileTextureName"], b)

    def test_existing_lambert_and_custom_network(self):
        self.cmds.add("M_Old", "lambert")
        self.cmds.add("M_Hand", "lambert")
        self.cmds.add("layer", "layeredTexture")
        self.cmds.inputs["M_Hand.color"] = "layer.outColor"
        a = self.image("a.png")
        self.assertEqual(self.run_import(("M_Old", a), ("M_Hand", a)), ["updated", "updated"])
        self.assertEqual(self.cmds.inputs["M_Old.color"], "M_Old_BaseColor.outColor")
        self.assertEqual(self.cmds.inputs["M_Hand.color"], "layer.outColor")

    def test_second_update_does_not_ask_for_the_file(self):
        self.assertIsNone(self.module.update())  # 選択をキャンセル
        path = os.path.join(self.dir, "m.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "materials": [{"name": "M_A", "ue_path": "/Game/M_A", "textures": {}}]}, f)
        self.cmds.chosen = [path]
        self.assertEqual(self.module.update()[0][1], "created")
        self.assertEqual(self.module.update()[0][1], "updated")
        self.assertEqual(self.cmds.dialogs, 2)
        os.remove(path)
        self.cmds.chosen = None
        self.assertIsNone(self.module.update())  # ファイルがなくなったら、また聞く
        self.assertEqual(self.cmds.dialogs, 3)

    def test_install_replaces_button_and_commands_run(self):
        self.module.onMayaDroppedPythonFile()
        self.module.onMayaDroppedPythonFile()
        (button,) = self.cmds.buttons.values()
        self.assertIn("maya_material_window).show()", button["command"])
        maya = types.ModuleType("maya")
        maya.cmds, maya.mel = self.cmds, None
        with mock.patch.dict(sys.modules, {"maya": maya}), mock.patch.object(sys, "path", list(sys.path)):
            exec(button["menuItem"][1], {})
        self.assertEqual(self.cmds.dialogs, 1)

    def test_skips_conflicts(self):
        self.cmds.add("SM_Rock", "transform")
        self.assertEqual(self.run_import(("SM_Rock", None), ("M_岩", None), ("M-A", None), ("M_A", None), ("M_A", None)),
                         ["skipped", "skipped", "skipped", "created", "skipped"])


@unittest.skipUnless(importlib.util.find_spec("PySide6"), "PySide6 がない")
class WindowTest(Base):
    def setUp(self):
        super().setUp()
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        from PySide6 import QtCore, QtWidgets
        self.Qt = QtCore.Qt
        self.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
        self.cmds = FakeCmds()
        maya = types.ModuleType("maya")
        maya.cmds, maya.mel = self.cmds, None
        maya.OpenMayaUI = types.SimpleNamespace(MQtUtil=types.SimpleNamespace(mainWindow=lambda: None))
        for patch in (mock.patch.dict(sys.modules, {"maya": maya}), mock.patch.object(sys, "path", [ROOT] + sys.path)):
            patch.start()
            self.addCleanup(patch.stop)
        sys.modules.pop("maya_import_materials", None)
        module = load("maya_material_window.py", {})
        self.path = os.path.join(self.dir, "m.json")
        self.write([("M_Rock", "/Game/Env/Rock", self.image("rock.png")), ("M_Wood", "/Game/Env/Wood", "Z:/none.png"),
                    ("M_Wood_Old", "/Game/Environment", None), ("M-Bad", "/Game/Env", None)])
        self.cmds.options["cliothecaUeMaterialsJson"] = self.path
        self.window = module.show()
        self.addCleanup(self.window.close)

    def write(self, rows):
        with open(self.path, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "materials": [
                {"name": n, "ue_path": "{0}/{1}.{1}".format(folder, n),
                 "textures": {"base_color": {"file": file}} if file else {}} for n, folder, file in rows]}, f)

    def names(self, items):
        return sorted(i.text(0) for i in items)

    def item(self, name):
        return next(i for i in self.window.items() if i.text(0) == name)

    def test_filters(self):
        w = self.window
        self.assertEqual(self.names(w.visible()), ["M_Rock", "M_Wood", "M_Wood_Old"])  # 使えない名前は対象にしない
        w.name_filter.setText("wood old")
        self.assertEqual(self.names(w.visible()), ["M_Wood_Old"])
        w.name_filter.clear()
        w.folder_filter.setCurrentText("/Game/Env")  # 下の階層は含み、/Game/Environment は含まない
        self.assertEqual(self.names(w.visible()), ["M_Rock", "M_Wood"])
        w.color_filter.setCurrentText("元ファイルなし")
        self.assertEqual(self.names(w.visible()), ["M_Wood"])

    def test_create_checked_only(self):
        w = self.window
        self.item("M_Rock").setCheckState(0, self.Qt.Checked)
        w.name_filter.setText("wood")  # 絞り込みで隠れても、チェックは残る
        w.checked_button.click()
        self.assertIn("M_Rock", self.cmds.nodes)
        self.assertNotIn("M_Wood", self.cmds.nodes)
        self.assertEqual(self.item("M_Rock").text(1), "作成済み")

    def test_create_matching_only(self):
        w = self.window
        self.cmds.add("M_Wood", "standardSurface")
        w.refresh_scene()
        w.scene_filter.setCurrentText("未作成")
        w.name_filter.setText("wood")
        w.visible_button.click()
        self.assertIn("M_Wood_Old", self.cmds.nodes)
        self.assertNotIn("M_Rock", self.cmds.nodes)

    def test_check_applies_to_selected_rows(self):
        self.item("M_Rock").setSelected(True)
        self.item("M_Wood").setSelected(True)
        self.item("M-Bad").setSelected(True)
        self.item("M_Rock").setCheckState(0, self.Qt.Checked)
        self.assertEqual(self.names(self.window.checked()), ["M_Rock", "M_Wood"])

    def test_reload_keeps_checks_and_folder(self):
        w = self.window
        self.item("M_Rock").setCheckState(0, self.Qt.Checked)
        w.folder_filter.setCurrentText("/Game/Env/Rock")
        self.write([("M_Rock", "/Game/Env/Rock", None), ("M_New", "/Game/Env", None)])
        w.reload()
        self.assertEqual(self.names(w.checked()), ["M_Rock"])
        self.assertEqual(self.names(w.visible()), ["M_Rock"])

    def test_broken_json(self):
        with open(self.path, "w") as f:
            f.write("{")
        self.window.reload()
        self.assertEqual(self.window.items(), [])
        self.assertEqual(len(self.cmds.warnings), 1)


if __name__ == "__main__":
    unittest.main()
