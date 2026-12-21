import bz2
from pathlib import Path
import tempfile
import tomllib
import unittest

from extract_toshiba import MAX_FILE, decompress, extract, safe_name
from prepare_mitre_service import service_text

ROOT = Path(__file__).resolve().parents[1]


class MitrePreparationTests(unittest.TestCase):
    def test_extractor_rejects_traversal_expansion_and_unknown_source_before_writing(self):
        for name in ("../escape", "TRAINS/../../escape", "C:\\escape", "\\escape"):
            with self.assertRaises(ValueError):
                safe_name(name)
        with self.assertRaises(ValueError):
            decompress(bz2.compress(b"too long"), 2, 3)
        with self.assertRaises(ValueError):
            decompress(b"", 0, MAX_FILE + 1)
        with tempfile.TemporaryDirectory() as temp:
            source = Path(temp) / "unknown.exe"
            source.write_bytes(b"not the author's installer")
            destination = Path(temp) / "output"
            with self.assertRaises(ValueError):
                extract(source, destination)
            self.assertFalse(destination.exists())

    def test_correct_corridor_visits_all_seventeen_stations_in_order(self):
        scenario = tomllib.loads((ROOT / "examples/routes/mitre/scenario_retiro_tigre.toml").read_text())
        graph = tomllib.loads((ROOT / "examples/routes/mitre/retiro_tigre/track.toml").read_text())
        forward = {edge["from"]: edge for edge in graph["edges"] if not edge["id"].endswith("_return")}
        path, distance = [scenario["route"]["start"]], 0.0
        while path[-1] != scenario["route"]["destination"]:
            edge = forward[path[-1]]
            self.assertNotIn(edge["to"], path)
            path.append(edge["to"])
            distance += edge["length_m"]
        stops = [stop["node"] for stop in scenario["route"]["stops"]]
        self.assertEqual(len(stops), 17)
        self.assertEqual(stops, [node for node in path if node in stops])
        self.assertAlmostEqual(distance, 27925.931, places=3)
        self.assertFalse({"n_talar", "n_delta", "n2151813707"}.intersection(path))
        self.assertEqual(scenario["route"]["electric_supply"]["kind"], "third_rail")
        self.assertIn("Formacion 14 (Tigre).con", scenario["train"]["consist"])
        # Absolute paths with spaces/quotes remain TOML values, never shell text.
        prepared = tomllib.loads(service_text(
            (ROOT / "examples/routes/mitre/scenario_retiro_tigre.toml").read_text(),
            Path('/tmp/route with "quotes"'), Path("/tmp/stock with spaces/train.con")))
        self.assertEqual(prepared["route"]["path"], '/tmp/route with "quotes"')


if __name__ == "__main__":
    unittest.main()
