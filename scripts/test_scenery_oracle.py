import unittest
import hashlib
import json
from pathlib import Path
import tempfile

from run_oracles import verify_files

from run_scenery_oracle import differences


class SceneryOracleTests(unittest.TestCase):
    def test_lost_wall_is_rejected_even_when_windows_survive(self):
        expected = {"sub_objects": [[{"prim_state_idx": 1, "triangles": 38},
                                    {"prim_state_idx": 2, "triangles": 22}]]}
        actual = {"sub_objects": [[{"prim_state_idx": 2, "triangles": 22}]]}
        self.assertTrue(differences(expected, actual))

    def test_lod_distance_budget_is_one_millimetre(self):
        self.assertFalse(differences({"selection_m": 260.0}, {"selection_m": 260.0005}))
        self.assertTrue(differences({"selection_m": 260.0}, {"selection_m": 260.01}))

    def test_primitive_ids_are_not_interchangeable(self):
        self.assertTrue(differences({"prim_state_idx": 1}, {"prim_state_idx": 2}))

    def test_extra_native_diagnostics_are_allowed(self):
        self.assertFalse(differences({"triangles": 38}, {"triangles": 38, "file": "house.s"}))


class PrivateReferenceTests(unittest.TestCase):
    def test_report_and_image_are_independently_pinned(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, archive = Path(tmp)/"repo", Path(tmp)/"archive"
            image = Path("docs/fixtures/visual/or_reference/chiltern_local/test.png")
            sidecar = image.with_suffix(".json")
            for base in (root, archive):
                (base / image.parent).mkdir(parents=True)
            pixels = b"private test sample"
            digest = hashlib.sha256(pixels).hexdigest()
            report = json.dumps({"image_sha256": digest}).encode()
            (root/sidecar).write_bytes(report)
            files = [{"path": str(image), "sha256": digest},
                     {"path": str(sidecar), "sha256": hashlib.sha256(report).hexdigest()}]
            verify_files(files, root)
            with self.assertRaises(FileNotFoundError):
                verify_files(files, root, archive)
            (archive/image).write_bytes(pixels)
            verify_files(files, root, archive)
            (archive/image).write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "Reference changed"):
                verify_files(files, root, archive)
            with self.assertRaisesRegex(ValueError, "Camera evidence"):
                verify_files(files[:1], root)
            (root/sidecar).write_bytes(report+b" ")
            with self.assertRaisesRegex(ValueError, "Reference changed"):
                verify_files(files, root)

    def test_unrelated_missing_files_still_fail(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ["docs/other.png", "examples/required.csv"]:
                with self.assertRaises(FileNotFoundError):
                    verify_files([{"path": name, "sha256": "0"*64}], Path(tmp))


if __name__ == "__main__":
    unittest.main()
