"""Makes the installer of what pack.py has built: python tools/release/installer.py [folder with the programs]

Needs Inno Setup. Writes target/installer/Loom-<version>-setup.exe; the version is the one in Cargo.toml.
"""
import os, re, shutil, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def version():
    return re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text("utf-8"), re.M)[1]


def compiler():
    found = shutil.which("ISCC")
    for base in filter(None, map(os.environ.get, ("ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"))):
        for sub in ("", "Programs"):
            found = found or next(map(str, sorted((Path(base) / sub).glob("Inno Setup */ISCC.exe"), reverse=True)), None)
    return found or sys.exit("Inno Setup is not installed: https://jrsoftware.org/isdl.php")


def main():
    source = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/dist").resolve()
    subprocess.run([compiler(), "/Qp", f"/DVersion={version()}", f"/DSource={source}", f"/O{ROOT / 'target/installer'}", ROOT / "tools/release/loom.iss"], check=True)


if __name__ == "__main__":
    main()
