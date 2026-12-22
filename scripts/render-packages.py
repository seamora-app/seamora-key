"""Render local keyboard release manifests from the four final artifacts."""
import argparse
from datetime import date
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile
import re

ROOT = Path(__file__).resolve().parents[1]
TEMPLATES = ROOT / "packaging/cakcak"
ARTIFACTS = {
    "MAC_ARM64": "macos-arm64.dmg",
    "MAC_X86_64": "macos-x86_64.dmg",
    "WIN_X64": "windows-x64.zip",
    "WIN_ARM64": "windows-arm64.zip",
}


def check_machine(exe, key):
    expected = {"WIN_X64": 0x8664, "WIN_ARM64": 0xAA64}[key]
    offset = int.from_bytes(exe[60:64], "little")
    if (exe[:2] != b"MZ" or offset < 64 or exe[offset:offset + 4] != b"PE\0\0"
            or exe[offset + 4:offset + 6] != expected.to_bytes(2, "little")):
        raise ValueError(f"Invalid CakCak.exe or wrong architecture for {key}")


def render(dist, version, released):
    if not re.fullmatch(r"\d{4}\.\d{1,2}\.\d{1,2}", version):
        raise ValueError("Expected a numeric year.month.day release version")
    values = {"VERSION": version, "DATE": released.isoformat()}
    for key, suffix in ARTIFACTS.items():
        path = dist / f"cakcak-{version}-{suffix}"
        if path.suffix == ".zip":
            with ZipFile(path) as package:
                if sorted(package.namelist()) != ["CakCak.exe", "LICENSE"] or package.testzip():
                    raise ValueError(f"Unexpected keyboard archive contents in {path}")
                check_machine(package.read("CakCak.exe"), key)
        if not path.stat().st_size:
            raise ValueError(f"Empty release artifact: {path}")
        values[key] = sha256(path.read_bytes()).hexdigest()

    out = dist / "manifests" / version
    winget = out / "winget/manifests/s/Seamora/CakCak" / version
    for template in sorted(TEMPLATES.rglob("*.in")):
        name = template.stem
        folder = winget if name.endswith(".yaml") else out / (
            "homebrew/Casks" if name.endswith(".rb") else "scoop"
        )
        if name == "cask_renames.json":
            folder = out / "homebrew"
        content = template.read_text(encoding="utf-8")
        content = re.sub(r"@([A-Z0-9_]+)@", lambda m: values[m[1]], content)
        folder.mkdir(parents=True, exist_ok=True)
        (folder / name).write_text(content, encoding="utf-8")
    print(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("release_date", type=date.fromisoformat)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    render(args.dist, args.version, args.release_date)
