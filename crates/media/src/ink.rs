//! Which parts of a text have a colour. The language is told by the end of the name; the text is
//! read once, without understanding it any further.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    /// Words of the language itself.
    Word,
    /// Kinds of values.
    Type,
    /// Functions and commands.
    Name,
    Text,
    Number,
    Note,
    /// Names of values in data, tags and headings.
    Key,
}

#[derive(Clone, Copy, PartialEq)]
enum Lead {
    None,
    /// A statement may begin with the name of a command.
    Command,
    /// So does every line.
    LineCommand,
    /// The first word of a line names what follows.
    Key,
    /// A word is a name if `=` or `:` follows.
    Assign,
}

#[derive(Clone, Copy)]
struct Lang {
    name: &'static str,
    note: &'static [&'static str],
    /// A remark begins only after a space, or at the beginning of a line.
    apart: bool,
    /// A remark takes the whole line.
    whole: bool,
    block: &'static [(&'static str, &'static str)],
    /// These can go over several lines.
    long: &'static [(&'static str, &'static str)],
    quotes: &'static str,
    escape: char,
    words: &'static [&'static str],
    types: &'static str,
    any_case: bool,
    lead: Lead,
    /// `#include` and the like.
    hash: bool,
    /// What is called has `(` behind it.
    calls: bool,
}

const C: Lang = Lang {
    name: "", note: &["//"], apart: false, whole: false, block: &[("/*", "*/")], long: &[], quotes: "\"'", escape: '\\', words: &[FLOW], types: "", any_case: false, lead: Lead::None, hash: true, calls: true,
};
const DATA: Lang = Lang { note: &["#"], apart: true, block: &[], quotes: "\"'", words: &["true false null yes no on off"], hash: false, calls: false, ..C };

const FLOW: &str = "if else for while do switch case default break continue return true false";
const CPP: &str = "alignas auto catch class concept const consteval constexpr const_cast co_await co_return co_yield decltype delete dynamic_cast enum explicit export extern final friend goto inline mutable namespace new noexcept nullptr operator override private protected public register reinterpret_cast requires sizeof static static_assert static_cast struct template this throw try typedef typeid typename union using virtual volatile";
const CPP_TYPES: &str = "bool char char8_t char16_t char32_t double float int long short signed unsigned void wchar_t size_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t int8 int16 int32 int64 uint8 uint16 uint32 uint64 TCHAR FString FName FText FVector FVector2D FVector4 FRotator FTransform FQuat FLinearColor FColor TArray TMap TSet TObjectPtr TSubclassOf";
const CS: &str = "abstract as async await base catch checked class const delegate enum event explicit extern finally fixed foreach get goto implicit in init interface internal is lock namespace new null operator out override params partial private protected public readonly record ref sealed set sizeof stackalloc static struct this throw try typeof unchecked unsafe using value var virtual volatile when where with yield";
const CS_TYPES: &str = "bool byte char decimal double dynamic float int long nint nuint object sbyte short string uint ulong ushort void";
const JS: &str = "async await catch class const debugger delete export extends finally from function get import in instanceof interface let new null of set static super this throw try type typeof undefined var void with yield enum implements private protected public readonly as";
const PY: &str = "and as assert async await class def del elif except finally from global import in is lambda match nonlocal not or pass raise try with yield True False None self";
const PY_TYPES: &str = "bool bytes dict float frozenset int list object set str tuple";
const SHADE: &str = "cbuffer centroid class const discard extern globallycoherent groupshared in inline inout interface linear namespace nointerpolation noperspective out packoffset precise register row_major column_major sample shared snorm static struct tbuffer template technique technique11 pass this typedef typename uniform unorm unroll branch flatten loop numthreads volatile";
const GLSL: &str = "attribute buffer centroid coherent const discard flat highp in inout invariant layout lowp mediump noperspective out patch precise precision readonly restrict sample shared smooth struct subroutine uniform varying volatile writeonly";
const UNITY: &str = "Shader Properties SubShader Pass Tags LOD Blend ZWrite ZTest Cull Offset ColorMask Stencil Fallback FallBack CustomEditor UsePass GrabPass Name CGPROGRAM ENDCG CGINCLUDE HLSLPROGRAM ENDHLSL HLSLINCLUDE Category On Off";

/// Beside `float3`, `int2x2`, `vec4` and the like.
const SHADE_TYPES: &str = "bool half fixed float double int uint dword void matrix vector string min16float min10float min16int min16uint Buffer RWBuffer ByteAddressBuffer RWByteAddressBuffer StructuredBuffer RWStructuredBuffer AppendStructuredBuffer ConsumeStructuredBuffer ConstantBuffer Texture1D Texture1DArray Texture2D Texture2DArray Texture2DMS Texture3D TextureCube TextureCubeArray RWTexture1D RWTexture2D RWTexture2DArray RWTexture3D SamplerState SamplerComparisonState sampler sampler1D sampler2D sampler3D samplerCUBE samplerCube sampler2DArray sampler2DShadow samplerBuffer image2D image3D TriangleStream LineStream PointStream InputPatch OutputPatch FMaterialPixelParameters FMaterialVertexParameters";

fn lang(ext: &str, text: &str) -> Option<Lang> {
    let shade = Lang { name: "HLSL", words: &[FLOW, SHADE], types: SHADE_TYPES, ..C };
    let hscript = Lang { name: "HScript", note: &["#"], apart: true, block: &[], quotes: "\"'`", words: &["if then else endif for foreach end while do break continue exit set"], lead: Lead::Command, hash: false, calls: false, ..C };
    let batch = Lang {
        name: "バッチ", note: &["::", "rem "], whole: true, block: &[], quotes: "\"", escape: '\0', hash: false, calls: false, any_case: true, lead: Lead::LineCommand,
        words: &["if else for in do goto call exit not exist defined errorlevel set setlocal endlocal shift equ neq lss leq gtr geq echo off on pause"], ..C
    };
    Some(match ext {
        "mel" => Lang { name: "MEL", quotes: "\"", words: &[FLOW, "proc global in source on off yes no"], types: "int float string vector matrix", lead: Lead::Command, hash: false, ..C },
        "py" | "pyw" | "pyi" => Lang { name: "Python", note: &["#"], block: &[], long: &[("\"\"\"", "\"\"\""), ("'''", "'''")], words: &["if else for while break continue return", PY], types: PY_TYPES, hash: false, ..C },
        "ms" | "mcr" => Lang {
            name: "MAXScript", note: &["--"], quotes: "\"", any_case: true, hash: false, types: "string integer float point2 point3 point4 color matrix3 name array",
            words: &[FLOW, "about and animate as at attributes by catch collect coordsys exit fn from function global in local macroscript mapped max not of off on or parameters persistent plugin rcmenu rollout set struct then throw to tool try undefined undo utility when where with ok unsupplied"], ..C
        },
        "js" | "jsx" | "jsxinc" | "mjs" | "ts" | "tsx" => Lang { name: if ext.starts_with("ts") { "TypeScript" } else { "JavaScript" }, long: &[("`", "`")], words: &[FLOW, JS], types: "any boolean never number string symbol unknown", hash: false, ..C },
        "lua" => Lang { name: "Lua", note: &["--"], block: &[("--[[", "]]")], long: &[("[[", "]]")], words: &["and break do else elseif end false for function goto if in local nil not or repeat return then true until while self"], hash: false, ..C },
        "cs" => Lang { name: "C#", long: &[("\"\"\"", "\"\"\"")], words: &[FLOW, CS], types: CS_TYPES, ..C },
        "cpp" | "cc" | "cxx" | "c" | "h" | "hpp" | "hh" | "inl" | "mm" => Lang { name: "C / C++", words: &[FLOW, CPP], types: CPP_TYPES, ..C },
        "rs" => Lang { name: "Rust", quotes: "\"", words: &[FLOW, "as async await const crate dyn enum extern fn impl in let loop match mod move mut pub ref self Self static struct super trait type unsafe use where"], types: "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize String Vec Option Result Box", hash: false, ..C },
        "bat" => batch,
        // Of Windows as well as of Houdini.
        "cmd" => {
            let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_ascii_lowercase();
            if first.starts_with('@') || first.starts_with("rem ") || first.starts_with("::") || first.starts_with("echo off") || first.starts_with("setlocal") { batch } else { hscript }
        }
        "hsc" => hscript,
        "ps1" | "psm1" | "psd1" => Lang {
            name: "PowerShell", note: &["#"], apart: true, block: &[("<#", "#>")], escape: '`', any_case: true, hash: false, lead: Lead::Command, types: "",
            words: &["begin break catch class continue do dynamicparam else elseif end enum exit filter finally for foreach from function if in param process return switch throw trap try until using while"], ..C
        },
        "sh" => Lang { name: "シェル", note: &["#"], apart: true, block: &[], words: &["if then elif else fi for in do done while until case esac function return local export set exit break continue"], hash: false, lead: Lead::Command, ..C },
        "hlsl" | "hlsli" | "usf" | "ush" | "fx" | "fxh" | "compute" => shade,
        "shader" | "cginc" | "shadersubgraph" => Lang { name: "ShaderLab / HLSL", words: &[FLOW, SHADE, UNITY], ..shade },
        "glsl" | "vert" | "frag" | "geom" | "comp" | "tesc" | "tese" | "glslv" | "glslf" => Lang { name: "GLSL", words: &[FLOW, GLSL], ..shade },
        "osl" => Lang { name: "OSL", words: &[FLOW, "shader surface displacement volume closure output struct emit illuminance illuminate public"], types: "int float point vector normal color matrix string void", ..C },
        "vfl" | "vex" => Lang {
            name: "VEX", words: &[FLOW, "foreach forpoints const export function struct typedef cvex surface displacement light shadow fog chop pop sop cop2 image3d gather illuminance forwarding"],
            types: "int float vector vector2 vector4 matrix matrix2 matrix3 string void dict bsdf", ..C
        },
        "json" | "json5" | "jsonc" | "uproject" | "uplugin" | "gltf" | "code-workspace" | "sublime-project" => Lang { name: "JSON", note: &["//"], apart: false, block: &[("/*", "*/")], lead: Lead::Assign, ..DATA },
        "ini" | "cfg" | "conf" | "editorconfig" | "gitignore" | "gitattributes" => Lang { name: "INI", note: &[";", "#"], whole: true, quotes: "\"", escape: '\0', any_case: true, lead: Lead::Assign, ..DATA },
        "yaml" | "yml" => Lang { name: "YAML", lead: Lead::Assign, ..DATA },
        "ocio" => Lang { name: "OpenColorIO", lead: Lead::Assign, ..DATA },
        "toml" => Lang { name: "TOML", long: &[("\"\"\"", "\"\"\""), ("'''", "'''")], lead: Lead::Assign, ..DATA },
        "usda" | "usd" => Lang {
            name: "USD", long: &[("\"\"\"", "\"\"\"")], types: "bool uchar int uint int64 uint64 half float double string token asset timecode matrix2d matrix3d matrix4d point3f point3d normal3f normal3d vector3f vector3d color3f color3d color4f color4d texCoord2f texCoord3f quatf quatd quath frame4d rel",
            words: &["true false def over class uniform custom varying prepend append delete add reorder variantSet variantSets variants references payload inherits specializes timeSamples None dictionary"], ..DATA
        },
        "mtl" => Lang { name: "MTL", quotes: "", lead: Lead::Key, ..DATA },
        "ass" => Lang { name: "Arnold", quotes: "\"", lead: Lead::Key, types: "FLOAT INT UINT BYTE BOOL RGB RGBA VECTOR VECTOR2 STRING MATRIX NODE ENUM", ..DATA },
        "nk" | "gizmo" => Lang { name: "Nuke", quotes: "\"", lead: Lead::Key, ..DATA },
        "cube" | "3dl" | "spi1d" | "spi3d" => Lang { name: "LUT", quotes: "\"", lead: Lead::Key, ..DATA },
        _ => return None,
    })
}

const MARKUP: [&str; 9] = ["xml", "mtlx", "html", "htm", "svg", "xaml", "vcxproj", "csproj", "plist"];
const PLAIN: [&str; 6] = ["txt", "csv", "tsv", "log", "srt", "text"];

fn end(p: &Path) -> String {
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // `.gitignore` is all end.
    name.rsplit_once('.').map_or(String::new(), |x| x.1.to_string())
}

pub(crate) fn known(p: &Path) -> bool {
    let e = end(p);
    // Most of these are not text.
    e != "usd" && (e == "md" || PLAIN.contains(&e.as_str()) || MARKUP.contains(&e.as_str()) || lang(&e, "").is_some())
}

/// The name of the language, and everything that is coloured, in order.
pub(crate) fn inks(p: &Path, s: &str) -> (&'static str, Vec<(usize, usize, Ink)>) {
    let e = end(p);
    match e.as_str() {
        "md" => ("Markdown", markdown(s)),
        e if MARKUP.contains(&e) => (if e.starts_with("htm") { "HTML" } else { "XML" }, markup(s)),
        e => lang(e, s).map_or(("", Vec::new()), |l| (l.name, code(&l, s))),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// How far it is to the end of what begins at `at` and ends with `close`.
fn until(s: &str, at: usize, close: &str) -> usize {
    s[at..].find(close).map_or(s.len(), |i| at + i + close.len())
}

fn code(l: &Lang, s: &str) -> Vec<(usize, usize, Ink)> {
    let list = |x: &'static str| x.split(' ').map(|w| if l.any_case { w.to_lowercase() } else { w.to_string() });
    let words: std::collections::HashSet<String> = l.words.iter().flat_map(|w| list(w)).collect();
    let types: std::collections::HashSet<String> = list(l.types).collect();
    let line_end = |at: usize| s[at..].find('\n').map_or(s.len(), |i| at + i);
    let mut v: Vec<(usize, usize, Ink)> = Vec::new();
    let mut at = 0;
    // The last character that is neither space nor a remark, the word before, and whether the line has had anything.
    let (mut last, mut before, mut fresh) = ('\n', "", true);
    // Of the character directly in front.
    let mut prev = '\n';
    while let Some(c) = s[at..].chars().next() {
        let rest = &s[at..];
        macro_rules! step {
            ($to:expr, $ink:expr) => {{
                let (to, ink): (usize, Option<Ink>) = ($to, $ink);
                v.extend(ink.map(|i| (at, to, i)));
                prev = s[at..to].chars().next_back().unwrap_or(' ');
                at = to;
            }};
        }
        if c == '\n' {
            if !matches!(l.lead, Lead::None | Lead::Assign) && matches!(last, '\\') { last = ' ' } else if l.lead == Lead::Command && l.note[0] != "//" { last = '\n' }
            (fresh, before) = (true, "");
            step!(at + 1, None);
            continue;
        }
        if c.is_whitespace() {
            step!(at + c.len_utf8(), None);
            continue;
        }
        if let Some((_, close)) = l.block.iter().find(|b| rest.starts_with(b.0)) {
            let to = until(s, at + 2, close);
            step!(to, Some(Ink::Note));
            continue;
        }
        let may = if l.whole { fresh } else { !l.apart || prev.is_whitespace() || prev == ';' };
        if may && l.note.iter().any(|n| rest.get(..n.len()).is_some_and(|x| x.eq_ignore_ascii_case(n))) {
            let to = line_end(at);
            step!(to, Some(Ink::Note));
            continue;
        }
        let begins = std::mem::take(&mut fresh);
        if let Some((open, close)) = l.long.iter().find(|b| rest.starts_with(b.0)) {
            let to = until(s, at + open.len(), close);
            step!(to, Some(Ink::Text));
            last = '"';
            continue;
        }
        // As in `it's`: nothing begins there.
        if l.quotes.contains(c) && !(c == '\'' && is_word(prev) && !l.calls) {
            let mut to = at + 1;
            let mut skip = false;
            for (i, x) in s[at + 1..].char_indices() {
                to = at + 1 + i;
                if !skip && x == c {
                    to += 1;
                    break;
                }
                if x == '\n' && !skip {
                    break;
                }
                to += x.len_utf8();
                skip = !skip && x == l.escape && l.escape != '\0';
            }
            let named = l.lead == Lead::Assign && s[to..].trim_start_matches([' ', '\t']).starts_with(':');
            step!(to, Some(if named { Ink::Key } else { Ink::Text }));
            last = '"';
            continue;
        }
        // Files and places, which are never in two lines.
        let close = if c == '@' { '@' } else { '>' };
        if l.name == "USD" && matches!(c, '@' | '<') && let Some(n) = rest[1..].find(['@', '<', '>', '\n']).filter(|n| rest[1 + n..].starts_with(close)) {
            step!(at + n + 2, Some(Ink::Text));
            last = '"';
            continue;
        }
        if c == '[' && begins && l.lead == Lead::Assign && matches!(l.name, "INI" | "TOML") {
            let to = at + s[at..line_end(at)].rfind(']').map_or(1, |i| i + 1);
            step!(to, Some(Ink::Key));
            last = ']';
            continue;
        }
        if c == '#' && begins && l.hash {
            let gap = rest[1..].len() - rest[1..].trim_start_matches([' ', '\t']).len();
            let to = at + 1 + gap + rest[1 + gap..].find(|c| !is_word(c)).unwrap_or(rest.len() - 1 - gap);
            let include = s[at..to].ends_with("include");
            step!(to, Some(Ink::Word));
            if include {
                let gap = s[at..].len() - s[at..].trim_start_matches([' ', '\t']).len();
                if s[at + gap..].starts_with('<') && let Some(n) = s[at..line_end(at)].find('>') {
                    v.push((at + gap, at + n + 1, Ink::Text));
                    (at, prev) = (at + n + 1, '>');
                }
            }
            last = '#';
            continue;
        }
        if c.is_ascii_digit() || c == '.' && !is_word(prev) && rest[1..].starts_with(|c: char| c.is_ascii_digit()) {
            let hex = rest.starts_with("0x") || rest.starts_with("0X");
            let mut to = at;
            let mut was = ' ';
            for x in rest.chars() {
                if !(is_word(x) || x == '.' || matches!(x, '+' | '-') && !hex && matches!(was, 'e' | 'E')) {
                    break;
                }
                to += x.len_utf8();
                was = x;
            }
            // `2K_wood` is a name.
            let plain = hex || rest[..to - at].chars().all(|c| c.is_ascii_digit() || ".+-_".contains(c) || "eEfFhHuUlL".contains(c));
            step!(to, plain.then_some(Ink::Number));
            last = '0';
            continue;
        }
        if is_word(c) || c == '$' || c == if l.lead == Lead::LineCommand { '%' } else { '@' } {
            // `$x` and `@P` are never words of the language.
            let own = !is_word(c);
            // Commands of PowerShell have a dash in their middle.
            let dash = |c: char| is_word(c) || c == '-' && (l.name == "PowerShell" || l.lead == Lead::Assign || l.lead == Lead::Key) || c == '.' && matches!(l.name, "INI" | "TOML");
            let n = c.len_utf8() + rest[c.len_utf8()..].find(|c| !dash(c)).unwrap_or(rest.len() - c.len_utf8());
            let word = &rest[..n];
            let low = if l.any_case { word.to_lowercase() } else { word.to_string() };
            let next = rest[n..].trim_start_matches([' ', '\t']);
            // As in `-in`, which is a flag, and `a.in`.
            let part = prev == '-' && matches!(l.lead, Lead::Command | Lead::LineCommand) || prev == '.' && l.calls;
            let starts = match l.lead {
                Lead::Command => matches!(last, '\n' | ';' | '{' | '}' | '`' | '|' | '&') || last == ')' && l.name == "MEL" || matches!(before, "then" | "do" | "else"),
                Lead::LineCommand | Lead::Key => begins || l.lead == Lead::LineCommand && matches!(last, '@' | '&' | '('),
                _ => false,
            };
            let assigned = || {
                let next = next.trim_start_matches(['+', '-', '.', '!']);
                match l.name {
                    "JSON" => next.starts_with(':'),
                    "INI" | "TOML" => begins && next.starts_with('=') || l.name == "INI" && prev == '+' && next.starts_with('='),
                    _ => next.starts_with(": ") || next.starts_with(":\n") || next == ":",
                }
            };
            let ink = if own {
                None
            } else if l.lead == Lead::Assign && assigned() || l.lead == Lead::Key && starts {
                Some(Ink::Key)
            } else if part {
                (l.calls && next.starts_with('(')).then_some(Ink::Name)
            } else if words.contains(&low) {
                Some(Ink::Word)
            } else if types.contains(&low) || sized(&low, &types) {
                Some(Ink::Type)
            } else if l.calls && next.starts_with('(') || starts && !next.starts_with('=') || matches!(before.to_ascii_lowercase().as_str(), "def" | "class" | "struct" | "proc" | "function" | "fn" | "enum" | "interface") {
                Some(Ink::Name)
            } else {
                None
            };
            before = if own { "" } else { word };
            step!(at + n, ink);
            last = 'a';
            continue;
        }
        last = c;
        step!(at + c.len_utf8(), None);
    }
    v
}

/// `float3`, `half4x4` and `vec2`, of which there are too many to list.
fn sized(w: &str, types: &std::collections::HashSet<String>) -> bool {
    let name = w.trim_end_matches(|c: char| c.is_ascii_digit() || c == 'x');
    let size = &w[name.len()..];
    types.contains("Texture2D") && (1..=3).contains(&size.len()) && (types.contains(name) || ["vec", "ivec", "uvec", "bvec", "dvec", "mat"].contains(&name))
}

fn markup(s: &str) -> Vec<(usize, usize, Ink)> {
    let mut v = Vec::new();
    let mut at = 0;
    while let Some(i) = s[at..].find('<') {
        at += i;
        let rest = &s[at..];
        if rest.starts_with("<!--") {
            let to = until(s, at + 4, "-->");
            v.push((at, to, Ink::Note));
            at = to;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let to = until(s, at, "]]>");
            v.push((at, to, Ink::Text));
            at = to;
            continue;
        }
        let name = |s: &str| s.find(|c: char| !(is_word(c) || matches!(c, '-' | ':' | '.'))).unwrap_or(s.len());
        let skip = 1 + usize::from(rest[1..].starts_with(['/', '?', '!']));
        let n = name(&rest[skip..]);
        if n == 0 {
            at += 1;
            continue;
        }
        v.push((at, at + skip + n, Ink::Key));
        at += skip + n;
        // Up to the end of the tag, over as many lines as it takes.
        while let Some(c) = s[at..].chars().next() {
            let to = match c {
                '>' | '<' => break,
                '"' | '\'' => at + 1 + s[at + 1..].find(c).map_or(s.len() - at - 1, |i| i + 1),
                c if is_word(c) => at + name(&s[at..]),
                c => at + c.len_utf8(),
            };
            match c {
                '"' | '\'' => v.push((at, to, Ink::Text)),
                c if is_word(c) => v.push((at, to, Ink::Name)),
                _ => {}
            }
            at = to;
        }
    }
    v
}

fn markdown(s: &str) -> Vec<(usize, usize, Ink)> {
    let mut v = Vec::new();
    let (mut at, mut fence) = (0, "");
    for line in s.split('\n') {
        let (from, to) = (at, at + line.len());
        at = to + 1;
        let t = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| t.starts_with(m)).unwrap_or("");
        if !fence.is_empty() || !mark.is_empty() {
            fence = if fence.is_empty() { mark } else if mark == fence { "" } else { fence };
            if !line.is_empty() {
                v.push((from, to, Ink::Text));
            }
        } else if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            v.push((from, to, Ink::Key));
        } else if t.starts_with('>') {
            v.push((from, to, Ink::Note));
        } else {
            let mut ticks = line.match_indices('`').map(|x| x.0);
            while let (Some(a), Some(b)) = (ticks.next(), ticks.next()) {
                v.push((from + a, from + b + 1, Ink::Text));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use Ink::*;

    fn of(ext: &str, s: &str) -> Vec<(String, Ink)> {
        let v = inks(Path::new(&format!("a.{ext}")), s).1;
        assert!(v.windows(2).all(|w| w[0].1 <= w[1].0) && v.iter().all(|i| i.0 < i.1), "{v:?}");
        v.into_iter().map(|(a, b, i)| (s[a..b].to_string(), i)).collect()
    }

    #[track_caller]
    fn is(ext: &str, s: &str, want: &[(&str, Ink)]) {
        assert_eq!(of(ext, s), want.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>());
    }

    #[test]
    fn scripts() {
        is("mel", "global proc int go(string $in) {\n  setAttr -in 1.5e-3 \"a.\\\"b\"; // 草\n  $x = `ls -sl`;\n}", &[
            ("global", Word), ("proc", Word), ("int", Type), ("go", Name), ("string", Type), ("setAttr", Name), ("1.5e-3", Number), ("\"a.\\\"b\"", Text), ("// 草", Note), ("ls", Name),
        ]);
        is("py", "@deco\nclass A:\n    def f(self, n=0x1F):\n        \"\"\"a\n'b\"\"\"\n        return f'{n}' # it's", &[
            ("class", Word), ("A", Name), ("def", Word), ("f", Name), ("self", Word), ("0x1F", Number), ("\"\"\"a\n'b\"\"\"", Text), ("return", Word), ("'{n}'", Text), ("# it's", Note),
        ]);
        is("ms", "FN go x = ( -- note\n messageBox \"a\" )", &[("FN", Word), ("go", Name), ("-- note", Note), ("\"a\"", Text)]);
        is("lua", "--[[ a\nb ]] local s = [[x\ny]]", &[("--[[ a\nb ]]", Note), ("local", Word), ("[[x\ny]]", Text)]);
        is("ps1", "Get-Item \"a`\"b\" <# c #>\n$x = 1", &[("Get-Item", Name), ("\"a`\"b\"", Text), ("<# c #>", Note), ("1", Number)]);
        let bat = [("echo", Word), ("off", Word), ("REM set it", Note), ("set", Word), ("\"C:\\a\\\"", Text), ("robocopy", Name)];
        for ext in ["bat", "cmd"] {
            is(ext, "@echo off\nREM set it\nset A=\"C:\\a\\\"\nrobocopy x y", &bat);
        }
        is("cmd", "# a\nopparm geo1 tx ( 2 )\nif ( $x ) then\nopset -d on a", &[("# a", Note), ("opparm", Name), ("2", Number), ("if", Word), ("then", Word), ("opset", Name)]);
    }

    #[test]
    fn shaders() {
        is("usf", "#include \"/Engine/Public/Platform.ush\"\n/* a\n*/ float4x4 M; half3 f(in Texture2D t) { return saturate(M.x * .5f); }", &[
            ("#include", Word), ("\"/Engine/Public/Platform.ush\"", Text), ("/* a\n*/", Note), ("float4x4", Type), ("half3", Type), ("f", Name), ("in", Word), ("Texture2D", Type),
            ("return", Word), ("saturate", Name), (".5f", Number),
        ]);
        is("h", "# include <a/b.h>\nint x = 'c';", &[("# include", Word), ("<a/b.h>", Text), ("int", Type), ("'c'", Text)]);
        is("glsl", "uniform vec3 a;", &[("uniform", Word), ("vec3", Type)]);
        is("vfl", "@P.y += noise(@P * 2); // up", &[("noise", Name), ("2", Number), ("// up", Note)]);
    }

    #[test]
    fn data() {
        is("uproject", "{\n\"a\": [1, -2.5, true, \"b\"] }", &[("\"a\"", Key), ("1", Number), ("2.5", Number), ("true", Word), ("\"b\"", Text)]);
        is("ini", "; a\n[/Script/Engine.Renderer]\nr.Lumen=True\n+Maps=(x=\"a\")", &[
            ("; a", Note), ("[/Script/Engine.Renderer]", Key), ("r.Lumen", Key), ("True", Word), ("Maps", Key), ("\"a\"", Text),
        ]);
        is("yaml", "a-b: it's # c\nurl: http://x#y", &[("a-b", Key), ("# c", Note), ("url", Key)]);
        is("toml", "[a]\nb = 'c'", &[("[a]", Key), ("b", Key), ("'c'", Text)]);
        is("usda", "#usda 1.0\ndef Mesh \"a\" {\n  asset x = @./b.usd@\n  rel y = </a/b>\n}", &[
            ("#usda 1.0", Note), ("def", Word), ("Mesh", Name), ("\"a\"", Text), ("asset", Type), ("@./b.usd@", Text), ("rel", Type), ("</a/b>", Text),
        ]);
        is("mtl", "# a\nnewmtl wood\nKd 0.5 1 2", &[("# a", Note), ("newmtl", Key), ("Kd", Key), ("0.5", Number), ("1", Number), ("2", Number)]);
        is("mtlx", "<?xml v=\"1\"?><!-- a\n--><a:b c='d'\n e=\"f\">1</a:b>", &[
            ("<?xml", Key), ("v", Name), ("\"1\"", Text), ("<!-- a\n-->", Note), ("<a:b", Key), ("c", Name), ("'d'", Text), ("e", Name), ("\"f\"", Text), ("</a:b", Key),
        ]);
        is("md", "# a\nb `c` d\n```py\nx\n```\n> e", &[("# a", Key), ("`c`", Text), ("```py", Text), ("x", Text), ("```", Text), ("> e", Note)]);
        is("txt", "if 1 \"a\"", &[]);
    }

    /// Whatever is in them: half a file, or one with another end.
    #[test]
    fn anything_can_be_read() {
        let bits = ["\"", "'", "`", "/*", "#", "<", "@", "[[", "--", "\\", "\n", "草", "1e", "$", "<!--", ".", "a", " ", "rem ", "\"\"\"", "[", ":", "%", "é"];
        let mut n = 7u32;
        for ext in ["mel", "py", "ms", "js", "lua", "cs", "cpp", "rs", "bat", "cmd", "ps1", "sh", "hlsl", "shader", "glsl", "osl", "vfl", "json", "ini", "yaml", "toml", "usda", "mtl", "ass", "nk", "cube", "xml", "md"] {
            assert!(known(Path::new(&format!("a.{ext}"))));
            for _ in 0..300 {
                let s: String = (0..12).map(|_| {
                    n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                    bits[(n >> 16) as usize % bits.len()]
                }).collect();
                of(ext, &s);
            }
        }
    }
}
