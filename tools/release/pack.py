"""Builds the programs for others: python tools/release/pack.py

The C runtime is inside the programs, paths of this computer are not, and the person of the 3D viewer is the plain one.
Everything goes to target/dist.
"""
import json, os, re, shutil, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-pc-windows-msvc"
EXES = ["loom.exe", "loom-thumbnailer.exe", "loom-viewer.exe", "loom-helper.exe"]
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def out(*cmd):
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, encoding="utf-8").stdout


def build():
    flags = ["-Ctarget-feature=+crt-static"]
    flags += [f"--remap-path-prefix={a}={b}" for a, b in [(Path.home(), "home"), (ROOT, "loom")]]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    # The same folder names for C, which writes them down where something is asserted.
    env["CFLAGS"] = f"/d1trimfile:{Path.home()}\\"
    subprocess.run(["cargo", "build", "--release", "--locked", "--features", "loom-viewer/plain-person", "--target-dir", "target"], cwd=ROOT, env=env, check=True)


def licenses():
    """Of everything that ends up in the programs, each text once."""
    names = set(out("cargo", "tree", "--workspace", "--locked", "-e", "normal", "--target", TARGET, "--prefix", "none", "--format", "{p}").splitlines())
    used = {tuple(n.split()[:2]) for n in names if n.strip()}
    packages = [p for p in json.loads(out("cargo", "metadata", "--format-version", "1", "--locked"))["packages"] if p["source"] and (p["name"], "v" + p["version"]) in used]
    texts, bare = {}, []
    for p in packages:
        name = f'{p["name"]} {p["version"]} ({p["license"]})'
        found = [f for f in sorted(Path(p["manifest_path"]).parent.iterdir()) if f.is_file() and re.match("(?i)(licen[sc]e|copying|notice|unlicense)", f.name)]
        for f in found:
            texts.setdefault(f.read_text("utf-8", "replace").strip().replace("\r\n", "\n"), []).append(name)
        if not found:
            bare.append(f'{name}\n  {", ".join(p["authors"]) or "its authors"}  {p["repository"] or ""}')
    line = "\n\n" + "=" * 80 + "\n"
    s = "Loom contains the following software of others.\nSQLite (in libsqlite3-sys) is in the public domain.\nThe standard library of Rust: see RUST_LIBRARY_LICENSES.html."
    s += line + "Without a text of their own. Copyright of the authors named here; under the MIT license\nbelow, or the license named, whose text is further down:\n\n" + "\n".join(bare) + "\n\n" + MIT
    for text, who in texts.items():
        s += line + "\n".join(sorted(set(who))) + "\n" + "-" * 80 + "\n" + text
    print(len(packages), "libraries,", len(texts), "texts,", len(bare), "without:", [b.split("\n")[0] for b in bare])
    return s


def main():
    build()
    dist = ROOT / "target/dist"
    dist.mkdir(parents=True, exist_ok=True)
    for e in EXES:
        data = (ROOT / "target/release" / e).read_bytes()
        assert Path.home().name.encode() + b"\\" not in data, f"{e} names a folder of this computer"
        shutil.copy2(ROOT / "target/release" / e, dist / e)
    (dist / "THIRD_PARTY_LICENSES.txt").write_text(licenses(), "utf-8")
    shutil.copy2(ROOT / "LICENSE.txt", dist / "LICENSE.txt")
    shutil.copy2(Path(out("rustc", "--print", "sysroot").strip()) / "share/doc/rust/COPYRIGHT-library.html", dist / "RUST_LIBRARY_LICENSES.html")
    print(dist)


if __name__ == "__main__":
    main()
