"""Exercise channel rendering with disposable fixtures, never published assets."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile


class Packages(unittest.TestCase):
    def test_render(self):
        version = "2027.1.2"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cmd = [sys.executable, str(Path(__file__).with_name("render-packages.py")),
                   version, "2027-01-02", "--dist", tmp]
            for arch in ("arm64", "x86_64"):
                (root / f"cakcak-{version}-macos-{arch}.dmg").write_bytes(arch.encode())
            for arch in ("x64", "arm64"):
                with zipfile.ZipFile(root / f"cakcak-{version}-windows-{arch}.zip", "w") as z:
                    machine = {"x64": 0x8664, "arm64": 0xAA64}[arch]
                    header = b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0"
                    z.writestr("CakCak.exe", header + machine.to_bytes(2, "little"))
                    z.writestr("LICENSE", "fixture")
            subprocess.run(cmd, check=True)
            out = root / "manifests" / version
            renames = json.loads((out / "homebrew/cask_renames.json").read_text())
            self.assertEqual(renames["seamora-key"], "cakcak")
            cask = (out / "homebrew/Casks/cakcak.rb").read_text()
            self.assertIn('app "CakCak.app"', cask)
            self.assertIn('quit:      "vn.key.seamora.app"', cask)
            for arch in ("arm64", "x86_64"):
                self.assertIn(hashlib.sha256(arch.encode()).hexdigest(), cask)
            scoop = json.loads((out / "scoop/seamora-key.json").read_text())
            self.assertEqual(scoop["bin"], "CakCak.exe")
            self.assertEqual(scoop["persist"], ["config"])
            manifests = list(out.rglob("*.yaml"))
            self.assertEqual(len(manifests), 4)
            for path in manifests:
                self.assertIn("PackageIdentifier: Seamora.CakCak", path.read_text())
            installer = next(out.rglob("*.installer.yaml")).read_text()
            self.assertIn("RelativeFilePath: CakCak.exe", installer)
            for entry in scoop["architecture"].values():
                archive = root / entry["url"].split("/")[-1]
                self.assertEqual(entry["hash"], hashlib.sha256(archive.read_bytes()).hexdigest())
                self.assertIn(entry["url"], installer)
                self.assertIn(entry["hash"], installer)
            arm = root / f"cakcak-{version}-windows-arm64.zip"
            original = arm.read_bytes()
            arm.write_bytes((root / f"cakcak-{version}-windows-x64.zip").read_bytes())
            self.assertIn(b"wrong architecture", subprocess.run(cmd, capture_output=True).stderr)
            arm.write_bytes(original)
            with zipfile.ZipFile(archive, "a") as z:
                z.writestr("extra.exe", "unexpected")
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)


if __name__ == "__main__":
    unittest.main()
