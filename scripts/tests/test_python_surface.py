import importlib.util
import pathlib
import subprocess
import sys
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("check_python_surface", ROOT / "scripts/check_python_surface.py")
surface = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(surface)


class PythonSurfaceRegistryTests(unittest.TestCase):
    def test_registry_covers_every_first_party_consumer_crate(self):
        data = surface.load_manifest()
        self.assertEqual(surface.validate(data), [])
        inventory = {entry["id"] for entry in data["inventory"]["crate"]}
        self.assertEqual(inventory, surface.first_party_crates())
        self.assertEqual(surface.inventory_without_disposition(data), set())

    def test_v2_surface_has_zero_open_gpui_px_symbols(self):
        result = subprocess.run(
            [sys.executable, str(ROOT / "scripts/check_python_v2_surface.py")],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        import json

        sys.path.insert(0, str(ROOT / "scripts"))
        import check_python_v2_surface as v2

        manifest = surface.load_manifest()
        inventory = json.loads((ROOT / manifest["surface"]["rustdoc_inventory"]).read_text())
        px_only = {
            "crates": [c for c in inventory["crates"] if c["package"] == "gpui-px"]
        }
        px_manifest = {
            "rustdoc_classification": [
                e for e in manifest.get("rustdoc_classification", []) if e["package"] == "gpui-px"
            ],
            "rustdoc_classification_rule": [
                r for r in manifest.get("rustdoc_classification_rule", []) if r["package"] == "gpui-px"
            ],
            "rustdoc_completion_scope": [
                s for s in manifest.get("rustdoc_completion_scope", []) if s["package"] == "gpui-px"
            ],
        }
        errors, classified, open_count = v2.rustdoc_classification_audit(px_manifest, px_only)
        self.assertEqual(errors, [])
        self.assertEqual(open_count, 0)
        self.assertGreater(classified, 0)

    def test_strict_registry_check_blocks_before_full_v2_parity(self):
        self.assertEqual(surface.main([]), 0)
        self.assertEqual(surface.main(["--strict"]), 1)

    def test_declared_paths_resolve_without_eval(self):
        data = surface.load_manifest()
        for capability in data["capability"]:
            self.assertIsNotNone(surface.resolve_python_path(capability["python_path"]))

    def test_design_requirement_matrix_exposes_remaining_scope(self):
        data = surface.load_manifest()
        self.assertNotIn("ui.forms", surface.requirements_without_capability(data))
        self.assertNotIn("platform.adapters", surface.requirements_without_capability(data))

    def test_runtime_capability_descriptors_match_manifest(self):
        data = surface.load_manifest()
        self.assertEqual(surface.capability_descriptor_ids(), {entry["id"] for entry in data["capability"]})

    def test_generated_capability_table_is_current(self):
        result = subprocess.run([sys.executable, str(ROOT / "scripts/generate_python_capabilities.py"), "--check"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
