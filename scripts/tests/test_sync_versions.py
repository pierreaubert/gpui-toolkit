import importlib.util
import tempfile
from unittest.mock import patch
import unittest
from pathlib import Path


SCRIPT = Path(__file__).resolve().parents[1] / "sync_versions.py"
SPEC = importlib.util.spec_from_file_location("sync_versions", SCRIPT)
assert SPEC and SPEC.loader
sync_versions = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sync_versions)


class SyncVersionsTests(unittest.TestCase):
    def test_validate_version(self):
        sync_versions.validate_version("1.2.3")
        sync_versions.validate_version("1.2.3-rc.1")
        with self.assertRaises(ValueError):
            sync_versions.validate_version("v1.2.3")

    def test_check_rejects_tag_mismatch(self):
        with self.assertRaises(ValueError):
            sync_versions.check(expected="0.10.15", tag="v0.10.14")

    def test_synchronize_updates_all_manifests(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = (
                root / "Cargo.toml",
                root / "pyproject.toml",
                root / "runtime-pyproject.toml",
                root / "__init__.py",
            )
            paths[0].write_text("[workspace.package]\nversion = \"1.0.0\"\n", encoding="utf-8")
            paths[1].write_text("[project]\nversion = \"1.0.0\"\n", encoding="utf-8")
            paths[2].write_text("[project]\nversion = \"1.0.0\"\n", encoding="utf-8")
            paths[3].write_text('__version__ = "1.0.0"\n', encoding="utf-8")
            metadata = root / "gpui_toolkit.egg-info/PKG-INFO"
            metadata.parent.mkdir()
            metadata.write_text("Name: gpui-toolkit\nVersion: 1.0.0\n", encoding="utf-8")
            lockfile = root / "Cargo.lock"
            lockfile.write_text(
                '[[package]]\nname = "gpui-python-runtime"\nversion = "1.0.0"\n\n'
                '[[package]]\nname = "gpui-toolkit"\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            with (
                patch.object(sync_versions, "FILES", paths),
                patch.object(sync_versions, "ROOT", root),
                patch.object(sync_versions, "GENERATED_METADATA", metadata),
            ):
                sync_versions.synchronize("9.8.7")
                self.assertEqual(sync_versions.check(), "9.8.7")
                self.assertIn("Version: 9.8.7", metadata.read_text(encoding="utf-8"))
                self.assertNotIn('version = "1.0.0"', lockfile.read_text(encoding="utf-8"))



    def test_check_rejects_member_off_workspace_line(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = (
                root / "Cargo.toml",
                root / "pyproject.toml",
                root / "runtime-pyproject.toml",
                root / "__init__.py",
            )
            paths[0].write_text(
                '[workspace]\n'
                'members = ["crates/a", "crates/b", "crates/c"]\n\n'
                '[workspace.package]\nversion = "1.2.3"\n',
                encoding="utf-8",
            )
            paths[1].write_text('[project]\nversion = "1.2.3"\n', encoding="utf-8")
            paths[2].write_text('[project]\nversion = "1.2.3"\n', encoding="utf-8")
            paths[3].write_text('__version__ = "1.2.3"\n', encoding="utf-8")
            for name, version in (("a", "1.2.9"), ("b", "1.3.0")):
                crate = root / "crates" / name
                crate.mkdir(parents=True)
                (crate / "Cargo.toml").write_text(
                    f'[package]\nname = "{name}"\nversion = "{version}"\n',
                    encoding="utf-8",
                )
            inherited = root / "crates" / "c"
            inherited.mkdir(parents=True)
            (inherited / "Cargo.toml").write_text(
                '[package]\nname = "c"\nversion.workspace = true\n', encoding="utf-8"
            )
            metadata = root / "gpui_toolkit.egg-info/PKG-INFO"
            with (
                patch.object(sync_versions, "FILES", paths),
                patch.object(sync_versions, "ROOT", root),
                patch.object(sync_versions, "GENERATED_METADATA", metadata),
            ):
                with self.assertRaises(ValueError):
                    sync_versions.check()
                (root / "crates" / "b" / "Cargo.toml").write_text(
                    '[package]\nname = "b"\nversion = "1.2.0"\n', encoding="utf-8"
                )
                self.assertEqual(sync_versions.check(), "1.2.3")


if __name__ == "__main__":
    unittest.main()
