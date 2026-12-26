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
        maya.cmds = self.cmds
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

    def test_skips_conflicts(self):
        self.cmds.add("SM_Rock", "transform")
        self.assertEqual(self.run_import(("SM_Rock", None), ("M_岩", None), ("M-A", None), ("M_A", None), ("M_A", None)),
                         ["skipped", "skipped", "skipped", "created", "skipped"])


if __name__ == "__main__":
    unittest.main()
