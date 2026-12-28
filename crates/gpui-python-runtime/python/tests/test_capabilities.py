import unittest
import gpui_toolkit


class CapabilityTests(unittest.TestCase):
    def test_capabilities_are_immutable_and_discoverable(self):
        entries = gpui_toolkit.capabilities()
        ids = {entry.id for entry in entries}
        self.assertIsInstance(entries, tuple)
        self.assertIn("gpui-d3rs.scene3d", ids)
        self.assertEqual(
            next(item for item in entries if item.id == "gpui-au.platform").disposition,
            "platform-unavailable",
        )

    def test_all_mesh_scene3d_and_foreign_crates_have_dispositions(self):
        entries = {entry.id: entry for entry in gpui_toolkit.capabilities()}
        expected = {
            "gpui-mesh.dataset": "direct",
            "gpui-mesh.meshplot": "declarative",
            "gpui-dataset-transformation.filters": "direct",
            "gpui-scene3d.scene": "declarative",
            "gpui-scene3d.meshplot": "host-owned",
            "gpui-foreign-parent.embedding-core": "non-consumer",
            "gpui-linux-foreign.platform": "platform-unavailable",
            "gpui-win-foreign.platform": "platform-unavailable",
            "gpui-web-foreign.platform": "platform-unavailable",
            "gpui-macos-platform-view.platform": "platform-unavailable",
            "gpui-audio-kit.auralization": "non-consumer",
        }
        for capability_id, disposition in expected.items():
            self.assertIn(capability_id, entries)
            self.assertEqual(entries[capability_id].disposition, disposition)


if __name__ == "__main__":
    unittest.main()
