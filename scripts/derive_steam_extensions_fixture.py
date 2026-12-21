#!/usr/bin/env python3
"""Select compact scalar evidence from an immutable OR1.6.1 B1 capture.

No equations, fitted constants, downsampling or observed model-state inputs.
Hardware comes from the direct STF parse; environment uses static position.
"""
import argparse
import hashlib
import json
from pathlib import Path

COMMIT = "d16e670da333d26d2edfc97d5631a19dadf49ce5"
COLUMNS = [
    "tick", "pressure_psi", "boiler_mass_lb", "boiler_heat_btu", "water_fraction",
    "evaporation_lb_s", "steam_usage_lb_s", "water_consumption_lb_s", "fire_burn_kg_s",
    "tender_coal_kg", "combined_tender_water_ukg", "water_lb_per_ukg", "motive_force_n",
    "injector1", "injector2", "injector1_fraction", "injector2_fraction",
]


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load(path):
    return json.loads(path.read_bytes())


def verify_files(root, files):
    for name, digest in files.items():
        path = Path(name)
        if path.is_absolute() or ".." in path.parts or sha(root / path) != digest:
            raise ValueError("Evidence hash differs: " + name)


def derive(capture, measurement, output):
    manifest, receipt = load(capture / "manifest.json"), load(measurement / "receipt.json")
    if (manifest["reference_commit"] != COMMIT or manifest["reference_version"] != "1.6.1"
            or manifest["case"] != "hot_auxiliaries_subsystem"
            or manifest["method"] != "MSTSSteamLocomotive.Update"
            or manifest["status"] != "captured_not_compared"
            or receipt["capture_manifest_sha256"] != sha(capture / "manifest.json")
            or receipt["result"] != "pass"):
        raise ValueError("Expected a genuine passing B1 subsystem comparison")
    verify_files(capture, manifest["files"])
    verify_files(measurement, receipt["outputs"])
    initial, parsed = load(capture / "native/initial.json"), load(measurement / "initial.json")
    reference, programme = load(capture / "native/reference.json"), load(capture / "input.json")
    if (parsed["original"] != initial or reference["input"] != programme
            or len(reference["rows"]) != programme["ticks"] + 1
            or programme["ticks"] != 1600 or programme["tender_attached"] is not True):
        raise ValueError("Capture and direct profile parse disagree")
    expected = []
    for tick, row in enumerate(reference["rows"]):
        if row["tick"] != tick:
            raise ValueError("Incomplete tick sequence")
        expected.append([int(row[name]) if isinstance(row[name], bool) else row[name]
                         for name in COLUMNS] + [row["locomotive"]["BlowdownSteamUsageLBpS"],
                                                 row["locomotive"]["SandingSteamUsageLBpS"]])
    fixture = {
        "schema": 1, "reference_commit": COMMIT, "reference_version": "1.6.1",
        "columns": COLUMNS + ["blowdown_lb_s", "sanding_lb_s"],
        "profile": parsed["profile"], "programme": programme,
        "limits": load(capture / "protocol.json")["native_limits"],
        "environment": {"world_position": initial["world_position"],
            "height_above_sea_level_m": initial["locomotive"]["TrainCar.CarHeightAboveSeaLevelM"],
            "season": "summer", "weather": "clear"},
        "expected": expected,
    }
    output.mkdir(parents=True, exist_ok=False)
    (output / "reference.json").write_text(json.dumps(fixture, allow_nan=False, separators=(",", ":")) + "\n")
    proof = {
        "reference_sha256": sha(output / "reference.json"),
        "raw_manifest_sha256": sha(capture / "manifest.json"),
        "raw_files_sha256": manifest["files"],
        "protocol_sha256": manifest["protocol_sha256"],
        "helper_sha256": manifest["helper_sha256"],
        "original_assets_sha256": {Path(path).name: digest for path, digest in manifest["originals"].items()},
        "original_assemblies_sha256": manifest["assemblies"],
        "original_source_sha256": manifest["source_files"],
        "comparison_receipt_sha256": sha(measurement / "receipt.json"),
        "comparison_source_sha256": receipt["source_sha256"],
        "extractor_sha256": sha(Path(__file__)),
        "original_resources_bundled": False, "observed_model_state_used_as_input": False,
        "scope": "B1 with original adjacent tender; prescribed speed/pipe subsystem, not route-drive parity. B1 air sander consumes no steam.",
    }
    (output / "provenance.json").write_text(json.dumps(proof, indent=2) + "\n")
    print(json.dumps({"rows": len(expected), "reference_sha256": proof["reference_sha256"]}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture", type=Path, required=True)
    parser.add_argument("--measurement", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    derive(args.capture, args.measurement, args.out_dir)
