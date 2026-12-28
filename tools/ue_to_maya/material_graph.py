"""UE のマテリアルのつながりを読み、インスタンスごとに、実際に BaseColor に使われるパラメータを調べる（Python 標準機能だけ）。

UE の書き出し形式 T3D（文字）を parse_t3d() で小さな表にし、BaseColor から入力側へたどる。
スイッチは、マテリアルインスタンスの値で選ばれる側だけをたどる。
"""
import re

BASE_COLOR_GUID = "69B8D33616ED4D499AA497292F050F7A"  # UE の MaterialAttributeDefinitionMap.cpp にある BaseColor の ID
PREFIX = "MaterialExpression"

# 色ではなく、位置・混ぜる割合・比較に使う入力。たどらない（Texture で始まるノードは、TextureObject だけをたどる）
SKIP_INPUTS = {"LinearInterpolate": {"Alpha"}, "BlendMaterialAttributes": {"Alpha"}, "If": {"A", "B"},
               "Desaturation": {"Fraction"}, "Power": {"Exponent"}, "Clamp": {"Min", "Max"}}
# 結果が色にならないノード
NOT_COLOR = {"Fresnel", "DotProduct", "Distance", "Length", "Noise", "DepthFade", "SphereMask"}
KEPT_VALUES = {"ParameterName", "DefaultValue", "Value", "Texture", "MaterialFunction", "Declaration", "Id",
               "bUsePreviewValueAsDefault", "PreviewValue", "R", "G", "B", "A"}
KEPT_TOP_VALUES = {"ShadingModel", "bUseMaterialAttributes", "Parent"}

LINK = re.compile(r'\bExpression="([^"]*)"(?:,OutputIndex=(\d+))?')
INDEXED = re.compile(r"^(\w+)\((\d+)\)$")


def unquote(value):
    if len(value) > 1 and value[0] == value[-1] == '"':
        return re.sub(r"\\(.)", r"\1", value[1:-1])
    return value


def object_path(value):
    """「クラス'パス'」からパスだけを取り出す。"""
    value = unquote(value)
    return value.split("'")[1].strip('"') if "'" in value else value


def object_name(value):
    return re.split(r"[.:]", object_path(value))[-1]


def parse_t3d(text):
    """{"top": 本体の値, "root": 出力ピンのつながり, "nodes": {名前: ノード}} を返す。"""
    graph, stack = {"top": {}, "root": {}, "nodes": {}}, []
    classes = {}
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("Begin Object"):
            name = re.search(r'Name="([^"]*)"', line).group(1)
            cls = re.search(r"Class=(\S+)", line)
            if cls:  # 同じ名前の宣言（Class あり）と中身（Class なし）が、別々に出る
                classes[name] = cls.group(1).split(".")[-1]
            stack.append(name)
            continue
        if line.startswith("End Object"):
            stack.pop()
            continue
        key, separator, value = line.partition("=")
        if not separator or not stack:
            continue
        cls = classes.get(stack[-1], "")
        if cls.startswith(PREFIX):
            node = graph["nodes"].setdefault(stack[-1], {"type": cls[len(PREFIX):], "values": {}, "inputs": {}})
            if key == "Declaration":
                node["inputs"][key] = [object_name(value), 0]
            read_value(node, key, value)
        elif cls.endswith("EditorOnlyData"):
            link = LINK.search(value)
            if link:
                graph["root"][key] = [object_name(link.group(1)), int(link.group(2) or 0)]
        elif len(stack) == 1 and key in KEPT_TOP_VALUES:
            graph["top"][key] = object_path(value)
    return graph


def read_value(node, key, value):
    link, indexed = LINK.search(value), INDEXED.match(key)
    if link and key != "ReroutePins":
        node["inputs"][key] = [object_name(link.group(1)), int(link.group(2) or 0)]
    if indexed and indexed.group(1) in ("FunctionInputs", "FunctionOutputs"):
        guid = re.search(r"Expression(?:In|Out)putId=(\w+)", value)
        if guid:
            node["values"][key] = guid.group(1)
    elif indexed and indexed.group(1) in ("AttributeSetTypes", "AttributeGetTypes"):
        node["values"][key] = value
    elif key in KEPT_VALUES and not link:
        is_object = key in ("Texture", "MaterialFunction")
        node["values"][key] = object_path(value) if is_object else unquote(value)


def package(path):
    return path.split(".")[0]


def functions(graph):
    """このマテリアル（関数）が使っている、マテリアル関数のパス。"""
    found = [n["values"]["MaterialFunction"] for n in graph["nodes"].values() if "MaterialFunction" in n["values"]]
    if "Parent" in graph["top"]:  # マテリアル関数のインスタンス
        found.append(graph["top"]["Parent"])
    return sorted(set(found))


def textures(graph):
    return sorted({n["values"]["Texture"] for n in graph["nodes"].values() if n["values"].get("Texture", "None") != "None"})


class Scope:
    """たどっている場所。マテリアル関数の中では、呼び出し元のノードを覚えておく。"""
    def __init__(self, graph, call=None, outer=None):
        self.graph, self.call, self.outer, self.inner = graph, call, outer, {}


class Tracer:
    def __init__(self, graphs, material):
        self.graphs, self.material = graphs, material
        self.found = []       # 見つけた順の (種類, パラメータ名, テクスチャのパス, 色として使うか)
        self.complete = True  # 読めないところがあったら False
        self.visited = set()

    def run(self):
        graph = self.graphs.get(self.material["parent"])
        if not graph or not graph["nodes"]:
            self.complete = False
            return self
        scope, root = Scope(graph), graph["root"]
        if graph["top"].get("bUseMaterialAttributes") == "True":
            self.follow(scope, root.get("MaterialAttributes"), attributes=True)
        elif graph["top"].get("ShadingModel") == "MSM_Unlit" or not ({"BaseColor", "FrontMaterial"} & set(root)):
            self.follow(scope, root.get("EmissiveColor"))  # Unlit は、BaseColor ではなく Emissive が見た目になる
        elif "BaseColor" in root:
            self.follow(scope, root["BaseColor"])
        else:
            self.follow(scope, root["FrontMaterial"], attributes=True)
        return self

    def follow(self, scope, link, attributes=False, color=True):
        """attributes=True のときは、Material Attributes の中の BaseColor を探している。"""
        if not link:
            return
        name, output = link
        node = scope.graph["nodes"].get(name)
        if node is None:
            self.complete = False
            return
        key = (id(scope), name, output, attributes, color)
        if key not in self.visited:
            self.visited.add(key)
            self.visit(scope, name, node, output, attributes, color)

    def visit(self, scope, name, node, output, attributes, color):
        kind, values, inputs = node["type"], node["values"], node["inputs"]

        def go(link, attributes=attributes, color=color):
            self.follow(scope, link, attributes, color)

        if kind in ("StaticSwitch", "StaticSwitchParameter"):
            chosen = self.switch_value(scope, node)
            if chosen is None:
                self.complete = False
            if chosen is not False:
                go(inputs.get("A"))
            if chosen is not True:
                go(inputs.get("B"))
        elif kind == "MaterialFunctionCall":
            inner, link = self.enter(scope, name, node, output)
            self.follow(inner, link, attributes, color) if inner else None
        elif kind == "FunctionInput":
            outer, link = self.leave(scope, node)
            self.follow(outer, link, attributes, color)
        elif kind.startswith("NamedReroute") or kind == "Reroute":
            go(inputs.get("Declaration") or inputs.get("Input"))
        elif kind.endswith("Switch") and "Default" in inputs:  # 品質や機能レベルで分かれるもの
            go(inputs["Default"])
        elif attributes:
            self.visit_attributes(node, output, go)
        elif kind in ("BreakMaterialAttributes", "GetMaterialAttributes"):
            wanted = output == 0 if kind.startswith("Break") else \
                values.get("AttributeGetTypes({})".format(output - 1)) == BASE_COLOR_GUID
            if wanted:
                go(inputs.get("MaterialAttributes"), attributes=True)
        elif kind == "VectorParameter":
            self.found.append(("vector", values.get("ParameterName"), None, color and output in (0, 5)))
        elif kind.startswith("Texture") and ("Texture" in values or "ParameterName" in values or "TextureObject" in inputs):
            color = color and output in (0, 5)
            if "TextureObject" in inputs:
                go(inputs["TextureObject"], color=color)
            else:
                self.found.append(("texture", values.get("ParameterName"), values.get("Texture"), color))
        elif kind not in NOT_COLOR:
            if kind == "ComponentMask" and [values.get(c) for c in "RGBA"].count("True") == 1:
                color = False
            for key, link in inputs.items():
                if key not in SKIP_INPUTS.get(kind, ()):
                    go(link, color=color)

    def visit_attributes(self, node, output, go):
        kind, values, inputs = node["type"], node["values"], node["inputs"]
        if kind == "SetMaterialAttributes":
            for i in range(len(inputs) + len(values)):
                if values.get("AttributeSetTypes({})".format(i)) == BASE_COLOR_GUID and "Inputs({})".format(i + 1) in inputs:
                    return go(inputs["Inputs({})".format(i + 1)], attributes=False)
            return go(inputs.get("Inputs(0)"))
        for key in ("BaseColor", "DiffuseAlbedo"):  # MakeMaterialAttributes と、Substrate の Slab など
            if key in inputs:
                return go(inputs[key], attributes=False)
        if kind == "MakeMaterialAttributes":
            return None
        if kind == "MaterialAttributeLayers" or not inputs:  # マテリアルレイヤーは未対応
            self.complete = False
        for key, link in inputs.items():
            if key not in SKIP_INPUTS.get(kind, ()):
                go(link)

    def enter(self, scope, name, node, output):
        """マテリアル関数の中の、使われている出力。"""
        graph = self.graphs.get(package(node["values"].get("MaterialFunction", "")))
        while graph and not graph["nodes"] and "Parent" in graph["top"]:
            graph = self.graphs.get(package(graph["top"]["Parent"]))
        wanted = node["values"].get("FunctionOutputs({})".format(output))
        for inner in (graph or {"nodes": {}})["nodes"].values():
            if inner["type"] == "FunctionOutput" and inner["values"].get("Id") == wanted:
                if name not in scope.inner:
                    scope.inner[name] = Scope(graph, node, scope)
                return scope.inner[name], inner["inputs"].get("A")
        self.complete = False
        return None, None

    def leave(self, scope, node):
        """関数の入力につながっているもの。つながっていなければ、関数の中の Preview。"""
        call = scope.call or {"values": {}, "inputs": {}}
        for key, guid in call["values"].items():
            if key.startswith("FunctionInputs") and guid == node["values"].get("Id") and key in call["inputs"]:
                return scope.outer, call["inputs"][key]
        return scope, node["inputs"].get("Preview")

    # --- スイッチ ---
    def switch_value(self, scope, node):
        if node["type"] == "StaticSwitch" and "Value" in node["inputs"]:
            return self.bool_value(scope, node["inputs"]["Value"])
        name = node["values"].get("ParameterName")
        return self.material["switches"].get(name, node["values"].get("DefaultValue") == "True")

    def bool_value(self, scope, link, depth=0):
        """Static Bool のつながりの値。分からなければ None。"""
        node = scope.graph["nodes"].get(link[0]) if link else None
        if node is None or depth > 100:
            return None
        kind, inputs = node["type"], node["inputs"]
        if kind == "StaticBool":
            return node["values"].get("Value") == "True"
        if kind == "StaticBoolParameter":
            return self.switch_value(scope, node)
        if kind in ("StaticSwitch", "StaticSwitchParameter"):
            chosen = self.switch_value(scope, node)
            return None if chosen is None else self.bool_value(scope, inputs.get("A" if chosen else "B"), depth + 1)
        if kind.startswith("NamedReroute") or kind == "Reroute":
            return self.bool_value(scope, inputs.get("Declaration") or inputs.get("Input"), depth + 1)
        if kind == "MaterialFunctionCall":
            inner, inner_link = self.enter(scope, link[0], node, link[1])
            return self.bool_value(inner, inner_link, depth + 1) if inner else None
        if kind == "FunctionInput":
            outer, outer_link = self.leave(scope, node)
            if outer_link:
                return self.bool_value(outer, outer_link, depth + 1)
            preview = re.search(r"X=([-\d.]+)", node["values"].get("PreviewValue", ""))
            return bool(preview and float(preview.group(1)))
        return None


def trace(graphs, material):
    """(見つけたもの, すべて読めたか) を返す。"""
    tracer = Tracer(graphs, material).run()
    return tracer.found, tracer.complete
