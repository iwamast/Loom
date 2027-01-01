import importlib.util
import json
import os
import subprocess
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
    t3d = None  # ノードのつながり。None なら読み出しに失敗する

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
    def __init__(self, name, params=None, used=(), **others):
        super().__init__(name)
        self.params, self.used, self.others = params or {}, used, others

    def get_base_material(self):
        return self


class MaterialInstanceConstant(MaterialInterface):
    def __init__(self, name, parent, params=None, **others):
        super().__init__(name)
        self.parent, self.params = parent, dict(parent.params, **(params or {}))
        self.others = dict(parent.others, **others)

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


class StaticMesh(Asset):
    """slots は (スロット名, 取り込み時の名前, マテリアル)。None なら読み込みに失敗する。"""
    def __init__(self, name, slots):
        super().__init__(name)
        self.slots = slots

    def get_editor_property(self, name):
        assert name == "static_materials"
        return [types.SimpleNamespace(material_slot_name=slot, material_interface=material,
                                      get_editor_property=lambda _, imported=imported: imported)
                for slot, imported, material in self.slots]


def add_getters(kind):
    """scalar などの取得関数。インスタンス用と親用を取り違えたら失敗する。"""
    def getter(cls):
        def get(m, n):
            assert isinstance(m, cls)
            return m.others[kind][n]
        return staticmethod(get)
    lib = MaterialEditingLibrary
    setattr(lib, "get_%s_parameter_names" % kind, staticmethod(lambda m: list(m.others.get(kind, {}))))
    setattr(lib, "get_material_instance_%s_parameter_value" % kind, getter(MaterialInstanceConstant))
    setattr(lib, "get_material_default_%s_parameter_value" % kind, getter(Material))


for _kind in ("scalar", "vector", "static_switch"):
    add_getters(_kind)


def color(*rgba):
    return types.SimpleNamespace(**dict(zip("rgba", rgba)))


def fake_unreal(selected, project, everything=(), loadable=()):
    u = types.ModuleType("unreal")
    u.MaterialInterface, u.MaterialInstanceConstant = MaterialInterface, MaterialInstanceConstant
    u.MaterialEditingLibrary = MaterialEditingLibrary
    u.EditorUtilityLibrary = types.SimpleNamespace(get_selected_assets=lambda: selected)
    u.Paths = types.SimpleNamespace(project_saved_dir=lambda: os.path.join(project, "Saved"),
                                    project_dir=lambda: project, convert_relative_path_to_full=lambda p: p)
    def get_assets(asset_filter):
        wanted = {path[1] for path in asset_filter["class_paths"]}
        return [types.SimpleNamespace(package_name=a.get_path_name().split(".")[0] if a else "/Game/Broken",
                                      get_asset=lambda a=a: a)
                for a in everything if a is None or type(a).__name__ in wanted]
    registry = types.SimpleNamespace(search_all_assets=lambda sync: None, get_assets=get_assets)
    u.AssetRegistryHelpers = types.SimpleNamespace(get_asset_registry=lambda: registry)
    u.ARFilter = lambda **k: k
    u.TopLevelAssetPath = lambda *a: a
    u.exported = []

    u.load_asset = lambda path: next((a for a in loadable if path in (a.get_path_name(), a.get_path_name().split(".")[0])), None)

    def run_task(task):
        if task.filename.endswith(".t3d"):
            if task.object.t3d:
                with open(task.filename, "w", encoding="utf-16") as f:
                    f.write(task.object.t3d)
            return
        u.exported.append(task.object.name)
        if not task.object.name.startswith("Bad"):
            open(task.filename, "w").close()
    u.AssetExportTask = types.SimpleNamespace
    u.Exporter = types.SimpleNamespace(run_asset_export_task=run_task)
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

    def disconnectAttr(self, src, dst):
        assert self.inputs[dst] == src
        del self.inputs[dst]

    def setAttr(self, plug, *value, type=None):
        self.attrs[plug] = value[0] if len(value) == 1 else value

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


def catalog(rows):
    """rows は (名前, フォルダ, 元ファイル)。元ファイルが None なら BaseColor なし。"""
    return {"catalog_version": 1, "preview": {"texture_param": "base_color"}, "materials": [
        {"path": folder + "/" + n, "textures": {"base_color": "/Game/T.T"} if file else {},
         "source_info": {"base_color": {"first": file}}} for n, folder, file in rows]}


class ExportBase(Base):
    def settings(self, parents, placeholder_folders=(), materials=None):
        with open(os.path.join(self.dir, "loom_materials.json"), "w", encoding="utf-8") as f:
            json.dump({"version": 1, "parents": parents, "materials": materials or {},
                       "placeholder_folders": list(placeholder_folders)}, f)

    def export(self, *selected, loadable=()):
        self.unreal = fake_unreal(list(selected), self.dir, loadable=loadable)
        module = load("ue_export_materials.py", {"unreal": self.unreal})
        path = module.main()
        if path is None:
            return None
        self.path = path
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        self.warnings = data["warnings"]
        return data["materials"]


class ExportTest(ExportBase):
    def test_instance_override_wins_over_parent(self):
        parent = Material("M_Master", {"Base Color Texture": Texture("T_Default", self.image("d.png"))})
        rock = self.image("rock.png")
        out = self.export(MaterialInstanceConstant("MI_Rock", parent, {"Base Color Texture": Texture("T_Rock", rock)}))
        self.assertEqual(out[0]["name"], "MI_Rock")
        self.assertEqual(out[0]["source_info"]["base_color"]["first"], rock)
        self.assertEqual(out[0]["path"], "/Game/MI_Rock")

    def test_parameter_name_priority(self):
        m = Material("M_A", {"Color": Texture("T_X"), "Albedo": Texture("T_Y"), "Normal": Texture("T_A_BC")})
        self.assertIn("T_Y", self.export(m)[0]["textures"]["base_color"])

    def test_suffix_for_unknown_parameter_and_unparameterized(self):
        a = Material("M_A", {"Tex01": Texture("T_A_N"), "Tex02": Texture("T_A_BC")})
        b = Material("M_B", used=[Texture("T_B_ORM"), Texture("T_B_D")])
        out = self.export(a, b)
        self.assertIn("T_A_BC", out[0]["textures"]["base_color"])
        self.assertIn("T_B_D", out[1]["textures"]["base_color"])

    def test_fixed_texture_beside_parameters(self):
        default = Texture("T_Default_BC")
        parent = Material("M_P", {"Tex": default}, used=[default, Texture("T_Fixed_BC")])
        out = self.export(MaterialInstanceConstant("MI_A", parent, {"Tex": Texture("T_A_N")}))
        self.assertIn("T_Fixed_BC", out[0]["textures"]["base_color"])

    def test_overridden_parent_default_is_not_used(self):
        default = Texture("T_Default_BC")
        parent = Material("M_P", {"Tex": default}, used=[default])
        out = self.export(MaterialInstanceConstant("MI_A", parent, {"Tex": Texture("T_Rock")}))
        self.assertEqual(out[0]["textures"], {})

    def test_missing_texture_or_source_keeps_name(self):
        out = self.export(Material("M_A"), Material("M_B", {"BaseColor": Texture("Bad_B", "Z:/none.png")}))
        self.assertEqual(out[0]["textures"], {})
        self.assertNotIn("source_info", out[1])
        self.assertNotIn("texture_files", out[1])
        self.assertEqual(len(self.warnings), 1)
        self.assertIn("PNG に書き出せない", self.warnings[0])

    def test_png_once_for_texture_without_source(self):
        shared = Texture("T_S")
        out = self.export(Material("M_A", {"BaseColor": shared}), Material("M_B", {"BaseColor": shared}))
        self.assertEqual(self.unreal.exported, ["T_S"])
        for entry in out:
            self.assertTrue(os.path.isfile(os.path.join(self.dir, "Saved", "Loom", entry["texture_files"]["base_color"])))

    def test_rule_with_texture_switch(self):
        parent = Material("M_P", {"Basecolor Texture": Texture("T_Dummy")}, scalar={"Tiling": 2.0},
                          vector={"Tint": color(1, 1, 1, 1)}, static_switch={"Use Texture": True})
        solid = MaterialInstanceConstant("MI_Solid", parent, vector={"Tint": color(0.5, 0.25, 0, 1)},
                                         static_switch={"Use Texture": False})
        self.assertNotIn("use_texture", self.export(solid)[0])  # 設定がなければ、スイッチの意味は分からない
        self.settings({"/Game/M_P": {"texture": ["Basecolor Texture"], "color": ["Tint"], "texture_switch": "Use Texture"}})
        out = self.export(parent, solid)
        self.assertNotIn("use_texture", out[0])
        self.assertEqual(out[0]["scalars"], {"Tiling": 2.0})
        self.assertIs(out[1]["use_texture"], False)
        self.assertEqual(out[1]["base_color"], [0.5, 0.25, 0, 1])

    def test_rule_with_placeholder_and_colors(self):
        class Placeholder(Texture):
            def get_path_name(self):
                return "/Game/PLACEHOLDER/{0}.{0}".format(self.name)

        pht, white, green = Placeholder("_PHT_Basecolor"), color(1, 1, 1, 1), color(0, 1, 0, 1)
        parent = Material("MM_Foliage", {"Basecolor Texture": pht, "Trunk Basecolor": pht, "Blend": Texture("T_Grass_BC")},
                          vector={"Leaf Color": white, "Grass Color": white})
        bark = Texture("T_Bark", self.image("bark.png"))
        self.settings({"/Game/MM_Foliage": {"texture": ["Trunk Basecolor"], "color": ["Leaf Color", "Grass Color"]}},
                      ["/Game/PLACEHOLDER"])
        out = self.export(
            MaterialInstanceConstant("MI_Trunk", parent, {"Trunk Basecolor": bark}, vector={"Leaf Color": green}),
            MaterialInstanceConstant("MI_Leaves", parent, vector={"Leaf Color": green, "Grass Color": color(0, 0, 1, 1)}),
            MaterialInstanceConstant("MI_Grass", parent, vector={"Leaf Color": white, "Grass Color": green}), parent)
        self.assertEqual(out[0]["textures"], {"base_color": "/Game/T_Bark.T_Bark"})
        self.assertEqual([m.get("base_color") for m in out], [None, [0, 1, 0, 1], [0, 1, 0, 1], [1, 1, 1, 1]])
        self.assertEqual(self.unreal.exported, [])

    def test_settings_can_be_applied_again_without_ue(self):
        source, other = self.image("a.png"), Texture("T_NoSource")
        parent = Material("M_P", {"BaseColor": Texture("T_A", source), "Odd": Texture("T_B", source), "Other": other})
        self.export(MaterialInstanceConstant("MI_A", parent))
        settings = os.path.join(self.dir, "loom_materials.json")

        def apply(rule, parent="/Game/M_P"):
            self.settings({parent: rule})
            subprocess.run([sys.executable, os.path.join(ROOT, "resolve_materials.py"), self.path, settings], check=True)
            with open(self.path, encoding="utf-8") as f:
                data = json.load(f)
            return data["materials"][0]["textures"].get("base_color"), data["warnings"]

        self.assertEqual(apply({"texture": ["Odd"]}), ("/Game/T_B.T_B", []))
        texture, warnings = apply({"texture": ["Other"]})  # 元ファイルのないものに変えたら、書き出し直しが必要
        self.assertIn("ue_export_all.bat", warnings[0])
        self.assertIn("Typo", apply({"texture": ["Typo"]})[1][0])
        self.assertIn("/Game/M_X", apply({}, "/Game/M_X")[1][0])
        with open(os.path.join(os.path.dirname(self.path), "parents.txt"), encoding="utf-8") as f:
            self.assertIn('texture: "BaseColor", "Odd", "Other"', f.read())

    def test_old_names_are_renamed(self):
        self.settings({"/Game/M_A": {"texture": ["Odd"]}})
        old = os.path.join(self.dir, "cliotheca_materials.json")
        os.rename(os.path.join(self.dir, "loom_materials.json"), old)
        os.makedirs(os.path.join(self.dir, "Saved", "Cliotheca"))
        open(os.path.join(self.dir, "Saved", "Cliotheca", "kept.txt"), "w").close()
        out = self.export(Material("M_A", {"BaseColor": Texture("T_A"), "Odd": Texture("T_B", self.image("b.png"))}))
        self.assertEqual(out[0]["textures"], {"base_color": "/Game/T_B.T_B"})
        self.assertEqual(sorted(os.listdir(os.path.join(self.dir, "Saved"))), ["Loom"])
        self.assertTrue(os.path.isfile(os.path.join(self.dir, "Saved", "Loom", "kept.txt")))
        self.assertFalse(os.path.exists(old))

    def test_wrong_settings_keep_the_raw_data(self):
        self.settings({"/Game/M_A": {"textures": ["BaseColor"]}})
        with self.assertRaisesRegex(ValueError, "textures"):
            self.export(Material("M_A", {"BaseColor": Texture("T_A")}))
        self.assertTrue(os.path.isfile(os.path.join(self.dir, "Saved", "Loom", "materials_raw.json")))

    def test_ue_meshes_with_all_materials_only(self):
        wood = Material("M_Wood")
        fake = fake_unreal([wood], self.dir, [wood, StaticMesh("SM_Bad", None),
                                              StaticMesh("SM_A", [("Wood", "Wood_1", wood), ("Metal", "Metal", None)])])
        module = load("ue_export_materials.py", {"unreal": fake})
        with mock.patch.dict(os.environ, LOOM_EXPORT_ALL="1"):
            path = module.main()
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        self.assertEqual(data["ue_meshes"], {"/Game/SM_A": [
            {"slot": "Wood", "imported": "Wood_1", "default": "/Game/M_Wood"},
            {"slot": "Metal", "imported": "Metal", "default": None}]})
        self.assertEqual([m["path"] for m in data["materials"]], ["/Game/M_Wood"])
        self.assertEqual(data["meshes"], {})
        with open(module.main(), encoding="utf-8") as f:
            self.assertNotIn("ue_meshes", json.load(f))

    def test_nothing_selected(self):
        self.assertIsNone(self.export(Texture("T_A")))


def t3d(asset, root=(), top=(), **nodes):
    """UE の T3D と同じ書き方の文字を作る。nodes は 名前=(種類, {項目: 値})。値が (ノード, 出力番号) ならつながり。"""
    def link(value):
        if not isinstance(value, tuple):
            return value
        name, index = value
        ref = "\"/Script/Engine.MaterialExpression{}'{}:{}'\"".format(nodes[name][0], asset.name, name)
        return "(Expression={}{})".format(ref, ",OutputIndex={}".format(index) if index else "")
    editor = [asset.name + "EditorOnlyData", "Material", {k: v for k, v in dict(root).items()}]
    out = ["Begin Object Class=/Script/Engine.Material Name=\"{0}\" ExportPath=\"/Script/Engine.Material'/Game/{0}.{0}'\"".format(asset.name)]
    out += ['   Begin Object Class=/Script/Engine.MaterialEditorOnlyData Name="{}"'.format(editor[0]), "   End Object"]
    out += ['   Begin Object Class=/Script/Engine.MaterialExpression{} Name="{}"\n   End Object'.format(kind, name)
            for name, (kind, _) in nodes.items()]
    for name, values in [(name, values) for name, (_, values) in nodes.items()] + [(editor[0], editor[2])]:
        out += ['   Begin Object Name="{}"'.format(name)]
        out += ["      {}={}".format(k, link(v)) for k, v in values.items()] + ["   End Object"]
    asset.t3d = "\r\n".join(out + ["   {}={}".format(k, v) for k, v in dict(top).items()] + ["End Object", ""])


def tex(name):
    return "TextureSampleParameter2D", {"ParameterName": '"{}"'.format(name)}


def switch(name, a, b):
    return "StaticSwitchParameter", {"A": (a, 0), "B": (b, 0), "ParameterName": '"{}"'.format(name)}


class GraphTest(ExportBase):
    """つながりをたどって、実際に使われるものを選ぶ。"""
    def picked(self, *selected, loadable=()):
        return [(m["textures"].get("base_color", "").split(".")[-1] or None, m.get("base_color"))
                for m in self.export(*selected, loadable=loadable)]

    def test_switch_value_of_each_instance_decides(self):
        parent = Material("M_P", {n: Texture("T_" + n) for n in ("BaseColor", "Leaf", "Normal")},
                          vector={"Grass Color": color(0, 1, 0, 1)}, static_switch={"Plants": False, "Grass (False == Leaves)": False})
        t3d(parent, {"BaseColor": ("S1", 0), "Normal": ("N", 0)}, S1=switch("Plants", "S2", "Mul"),
            S2=switch("Grass (False == Leaves)", "V", "R"), R=("Reroute", {"Input": ("L", 0)}), L=tex("Leaf"), T=tex("BaseColor"),
            Mul=("Multiply", {"A": ("T", 0), "B": ("N", 1)}), N=tex("Normal"),
            V=("VectorParameter", {"ParameterName": '"Grass Color"', "DefaultValue": "(R=0,G=1)"}))
        def instance(**values):
            return MaterialInstanceConstant("MI", parent, static_switch={"Plants": values["p"], "Grass (False == Leaves)": values["g"]})
        self.assertEqual(self.picked(instance(p=False, g=True), instance(p=True, g=False), instance(p=True, g=True)),
                         [("T_BaseColor", None), ("T_Leaf", None), (None, [0, 1, 0, 1])])

    def test_setting_wins_over_graph(self):
        m = Material("M_P", {"A": Texture("T_A"), "B": Texture("T_B")})
        t3d(m, {"BaseColor": ("A", 0)}, A=tex("A"), B=tex("B"))
        self.assertEqual(self.picked(m), [("T_A", None)])
        self.settings({"/Game/M_P": {"texture": ["B"]}})
        self.assertEqual(self.picked(m), [("T_B", None)])

    def test_choose_again_for_one_material(self):
        parent = Material("M_P", {"BaseColor": Texture("T_A"), "Moss": Texture("T_B"), "Unused": Texture("T_C")},
                          vector={"Grass": color(0, 1, 0, 1)})
        t3d(parent, {"BaseColor": ("L1", 0)}, A=tex("BaseColor"), B=tex("Moss"), C=tex("Unused"),
            V=("VectorParameter", {"ParameterName": '"Grass"'}),
            L1=("LinearInterpolate", {"A": ("A", 0), "B": ("L2", 0)}), L2=("LinearInterpolate", {"A": ("V", 0), "B": ("B", 0)}))
        both = [MaterialInstanceConstant(n, parent) for n in ("MI_1", "MI_2")]
        def options(m):
            return [(o["parameter"], o["initial"], o["selected"]) for o in m["base_color_options"]]
        out = self.export(*both)
        self.assertEqual(options(out[0]), [("BaseColor", True, True), ("Grass", False, False), ("Moss", False, False)])
        self.assertEqual(out[0]["base_color_options"][2]["png"], "textures/Game__T_B.png")  # 選び直せるように書き出しておく
        self.assertEqual(self.unreal.exported, ["T_A", "T_B"])
        self.settings({}, materials={"/Game/MI_1": {"color": "Grass"}})
        out = self.export(*both)
        self.assertEqual([m["base_color_by"] for m in out], ["material", "auto"])
        self.assertEqual((out[0]["textures"], out[0]["base_color"]), ({}, [0, 1, 0, 1]))
        self.assertEqual(options(out[0])[:2], [("BaseColor", True, False), ("Grass", False, True)])
        self.settings({"/Game/M_P": {"texture": ["Moss"]}}, materials={"/Game/MI_1": {"texture": "BaseColor"}, "/Game/MI_2": {"texture": "Unused"}})
        self.assertEqual([m["textures"]["base_color"] for m in self.export(*both)], ["/Game/T_A.T_A", "/Game/T_B.T_B"])
        self.assertIn("/Game/MI_2", self.warnings[0])  # 使われていないものの指定は無視する

    def test_masks_and_uv_are_not_base_color(self):
        m = Material("M_P", {n: Texture("T_" + n) for n in ("Mask", "Flow", "Rock", "BaseColor")})
        t3d(m, {"BaseColor": ("Lerp", 0)}, M=tex("Mask"), F=tex("Flow"), U=tex("BaseColor"),
            Lerp=("LinearInterpolate", {"A": ("Mul", 0), "B": ("K", 0), "Alpha": ("M", 0)}), K=("Constant3Vector", {}),
            Mul=("Multiply", {"A": ("M", 1), "B": ("R", 0)}),
            R=("TextureSampleParameter2D", {"ParameterName": '"Rock"', "Coordinates": ("F", 0)}))
        self.assertEqual(self.picked(m), [("T_Rock", None)])  # つながっていない BaseColor は選ばない

    def test_contrast_and_split_channels_are_still_color(self):
        m = Material("M_P", {"Rock": Texture("T_Rock"), "Mask": Texture("T_Mask")}, vector={"Tint": color(1, 1, 1, 1)})
        t3d(m, {"BaseColor": ("Lerp", 0)}, T=tex("Rock"), M=tex("Mask"), V=("VectorParameter", {"ParameterName": '"Tint"'}),
            Contrast=("LinearInterpolate", {"A": ("K", 0), "B": ("K", 0), "Alpha": ("T", 0)}), K=("ScalarParameter", {}),
            R=("ComponentMask", {"Input": ("Contrast", 0), "R": "True"}), G=("ComponentMask", {"Input": ("Contrast", 0), "G": "True"}),
            RG=("AppendVector", {"A": ("R", 0), "B": ("G", 0)}),
            Lerp=("LinearInterpolate", {"A": ("RG", 0), "B": ("V", 0), "Alpha": ("M", 1)}))
        self.assertEqual(self.picked(m), [("T_Rock", None)])

    def test_base_color_parameter_wins_over_fixed_texture(self):
        m, matcap = Material("M_P", vector={"Base Color": color(1, 0, 0, 1)}), Texture("T_Matcap")
        t3d(m, {"BaseColor": ("Add", 0)}, V=("VectorParameter", {"ParameterName": '"Base Color"'}),
            T=("TextureSample", {"Texture": "\"/Script/Engine.Texture2D'/Game/T_Matcap.T_Matcap'\""}),
            Add=("Add", {"A": ("T", 0), "B": ("V", 0)}))
        self.assertEqual(self.picked(m, loadable=[matcap]), [(None, [1, 0, 0, 1])])

    def test_function_named_reroute_and_texture_without_parameter(self):
        function, fixed = Asset("MF_Tint"), Texture("T_Fixed")
        t3d(function, I=("FunctionInput", {"Id": "AA"}), J=("FunctionInput", {"Id": "BB"}),
            O=("FunctionOutput", {"A": ("I", 0), "Id": "CC"}), P=("FunctionOutput", {"A": ("S", 0), "Id": "DD"}),
            S=("StaticSwitch", {"A": ("I", 0), "B": ("K", 0), "Value": ("J", 0)}), K=("Constant3Vector", {}))
        m = Material("M_P", {"Other": Texture("T_Other")}, static_switch={"On": True})
        t3d(m, {"BaseColor": ("U", 0)}, D=("NamedRerouteDeclaration", {"Input": ("C", 1), "Name": '"Color"'}),
            U=("NamedRerouteUsage", {"Declaration": "\"/Script/Engine.MaterialExpressionNamedRerouteDeclaration'M_P:D'\""}),
            C=("MaterialFunctionCall", {
                "MaterialFunction": "\"/Script/Engine.MaterialFunction'/Game/MF_Tint.MF_Tint'\"",
                "FunctionInputs(0)": '(ExpressionInputId=AA,Input=(Expression="/Script/Engine.X\'M_P:T\'",InputName="In"))',
                "FunctionInputs(1)": '(ExpressionInputId=BB,Input=(Expression="/Script/Engine.X\'M_P:B\'"))',
                "FunctionOutputs(0)": '(ExpressionOutputId=CC,Output=(OutputName="A"))',
                "FunctionOutputs(1)": '(ExpressionOutputId=DD,Output=(OutputName="B"))'}),
            T=("TextureSample", {"Texture": "\"/Script/Engine.Texture2D'/Game/T_Fixed.T_Fixed'\""}),
            B=("StaticBoolParameter", {"ParameterName": '"On"'}))
        off = MaterialInstanceConstant("MI", m, static_switch={"On": False})
        self.assertEqual(self.picked(m, off, loadable=[function, fixed]), [("T_Fixed", None), (None, None)])
        self.assertEqual(self.picked(m), [(None, None)])  # 関数を読めないときも止まらない

    def test_material_attributes_and_unlit(self):
        guid = "69B8D33616ED4D499AA497292F050F7A"
        params = {n: Texture("T_" + n) for n in ("A", "B", "BaseColor")}
        attributes, unlit = Material("M_A", params), Material("M_U", params)
        t3d(attributes, {"MaterialAttributes": ("Set", 0)}, {"bUseMaterialAttributes": "True"},
            Set=("SetMaterialAttributes", {"Inputs(0)": ("Make", 0), "Inputs(1)": ("B", 0), "Inputs(2)": ("A", 0),
                                           "AttributeSetTypes(0)": "FFFF", "AttributeSetTypes(1)": guid}),
            Make=("MakeMaterialAttributes", {"BaseColor": ("B", 0)}), A=tex("A"), B=tex("B"))
        t3d(unlit, {"BaseColor": ("B", 0), "EmissiveColor": ("A", 0)}, {"ShadingModel": "MSM_Unlit"}, A=tex("A"), B=tex("B"))
        self.assertEqual(self.picked(attributes, unlit), [("T_A", None), ("T_A", None)])

    def test_unreadable_part_falls_back_to_names(self):
        m = Material("M_L", {"BaseColor": Texture("T_BaseColor")})
        t3d(m, {"MaterialAttributes": ("L", 0)}, {"bUseMaterialAttributes": "True"}, L=("MaterialAttributeLayers", {}))
        noise = Material("M_N", vector={"Noise": color(1, 1, 0, 1)})  # 一部の色しか読めないときは、単色と決めない
        t3d(noise, {"BaseColor": ("Lerp", 0)}, G=("GetMaterialAttributes", {
            "MaterialAttributes": ("L", 0), "AttributeGetTypes(0)": "69B8D33616ED4D499AA497292F050F7A"}),
            L=("MaterialAttributeLayers", {}), V=("VectorParameter", {"ParameterName": '"Noise"'}),
            Lerp=("LinearInterpolate", {"A": ("G", 1), "B": ("V", 0)}))
        self.assertEqual(self.picked(m, noise), [("T_BaseColor", None), (None, None)])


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
            json.dump(catalog([(n, "/Game", file) for n, file in materials]), f)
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

    def load_data(self, data):
        path = os.path.join(self.dir, "c.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(data, f)
        return self.module.load_entries(path)

    def test_solid_color_keeps_connected_nodes(self):
        solid = {"use_texture": False, "base_color": [0.5, 0.25, 0, 1], "textures": {"base_color": "/Game/T.T"}}
        entries = self.load_data({"catalog_version": 1, "preview": {"texture_param": "base_color"}, "materials": [
            dict(solid, path="/Game/M_New"), dict(solid, path="/Game/M_Hand")]})
        self.cmds.add("M_Hand", "lambert")
        self.cmds.add("layer", "layeredTexture")
        self.cmds.inputs["M_Hand.color"] = "layer.outColor"
        self.module.import_entries(entries)
        self.assertEqual(self.cmds.attrs["M_New.baseColor"], (0.5, 0.25, 0))
        self.assertNotIn("M_Hand.color", self.cmds.attrs)

    def test_texture_and_solid_color_can_be_switched(self):
        def run(**material):
            data = {"catalog_version": 1, "preview": {"texture_param": "base_color"},
                    "materials": [dict(material, path="/Game/M_A")]}
            self.module.import_entries(self.load_data(data))

        texture = {"textures": {"base_color": "/Game/T.T"}, "source_info": {"base_color": {"first": self.image("a.png")}}}
        run(**texture)
        before = dict(self.cmds.nodes)
        run(use_texture=False, base_color=[0, 1, 0, 1])
        self.assertNotIn("M_A.baseColor", self.cmds.inputs)
        self.assertEqual(self.cmds.attrs["M_A.baseColor"], (0, 1, 0))
        run(**texture)
        self.assertEqual(self.cmds.inputs["M_A.baseColor"], "M_A_BaseColor.outColor")
        self.assertEqual(self.cmds.nodes, before)

    def test_arkitekt_catalog_with_exported_png(self):
        png = self.image("t.png")
        (entry,) = self.load_data({"catalog_version": 1, "preview": {"texture_params": ["Other", "Basecolor Texture"]},
                                   "materials": [{"path": "/Game/MI_A", "textures": {"Basecolor Texture": "/Game/T.T"},
                                                  "source_info": {"Basecolor Texture": {"first": "Z:/none.png"}},
                                                  "texture_files": {"Basecolor Texture": "t.png"}}]})
        self.assertEqual((entry["name"], entry["file"]), ("MI_A", png))

    def test_old_format_is_refused(self):
        with self.assertRaises(RuntimeError):
            self.load_data({"version": 1, "materials": []})

    def test_second_update_does_not_ask_for_the_file(self):
        self.assertIsNone(self.module.update())  # 選択をキャンセル
        path = os.path.join(self.dir, "m.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(catalog([("M_A", "/Game", None)]), f)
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
        self.cmds.options["loomUeMaterialsJson"] = self.path
        self.window = module.show()
        self.addCleanup(self.window.close)

    def write(self, rows):
        with open(self.path, "w", encoding="utf-8") as f:
            json.dump(catalog(rows), f)

    def names(self, items):
        return sorted(i.text(0) for i in items)

    def item(self, name):
        return next(i for i in self.window.items() if i.text(0) == name)

    def test_filters(self):
        w = self.window
        self.assertEqual(self.names(w.visible()), ["M_Rock", "M_Wood", "M_Wood_Old"])  # 使えない名前は対象にしない
        w.name_filter.setText("wood old")
        self.assertEqual(self.names(w.visible()), ["M_Wood_Old"])
        w.name_filter.setText("wood old, rock")  # カンマはどれか、空白はすべて
        self.assertEqual(self.names(w.visible()), ["M_Rock", "M_Wood_Old"])
        w.name_filter.setText("rock、")  # 全角の区切りと、入力途中の空の条件
        self.assertEqual(self.names(w.visible()), ["M_Rock"])
        w.name_filter.setText(" , ")
        self.assertEqual(len(w.visible()), 3)
        w.name_filter.clear()
        w.folder_filter.setCurrentText("/Game/Env")  # 下の階層は含み、/Game/Environment は含まない
        self.assertEqual(self.names(w.visible()), ["M_Rock", "M_Wood"])
        w.color_filter.setCurrentText("ファイルなし")
        self.assertEqual(self.names(w.visible()), ["M_Wood"])

    def test_checkbox_comes_back_when_name_becomes_free(self):
        w = self.window
        self.cmds.add("M_Rock", "transform")
        w.refresh_scene()
        self.assertIsNone(self.item("M_Rock").data(0, self.Qt.CheckStateRole))
        del self.cmds.nodes["M_Rock"]
        w.refresh_scene()
        self.item("M_Rock").setCheckState(0, self.Qt.Checked)
        self.assertEqual(self.names(w.checked()), ["M_Rock"])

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
