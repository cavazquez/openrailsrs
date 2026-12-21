"""Drive a clean bundle's electric practice end to end on a private Weston display."""
import argparse
import json
from pathlib import Path
import re
from types import SimpleNamespace

from check_player_expansion import options, settings
from check_viewer_streaming import run_checkpoint

STATIONS = ["Puerto Chico", "Los Sauces", "Terminal del Río"]


def run(bundle, out):
    shared = bundle / "share/openrailsrs"
    scenario = shared / "examples/electric_supply/scenario_battery.toml"
    out.mkdir(exist_ok=True, parents=True)
    args = SimpleNamespace(out_dir=out, repo=bundle, viewer=bundle / "bin/openrailsrs-viewer3d")
    settings(args, water_quality="high")
    results = {}
    for name in ("salida", "llegada", "noche"):
        path = scenario
        if name == "noche":
            path = out / "evening.toml"
            text = scenario.read_text().replace("[scenario]", "[scenario]\nstart_time_s = 75600.0", 1)
            for rel in ("route", "consists/two_pantographs.con"):
                text = text.replace(f'"{rel}"', json.dumps(str(scenario.parent / rel)))
            path.write_text(text)
        opts = options(args, path, scenario.parent / "route")
        opts.resources_dir = shared
        opts.ready_frames, opts.timeout_s = 45, 110
        opts.camera_yaw, opts.camera_pitch, opts.camera_distance = 2.16, .14, 35
        opts.after_service = name == "llegada"
        if opts.after_service:
            opts.autodrive, opts.speed_mul = .7, 12
            opts.expected_station_names = STATIONS
            opts.camera_yaw, opts.camera_pitch, opts.camera_distance = 4.25, .24, 40
        data = run_checkpoint(opts, name, 980 if opts.after_service else 0, not opts.after_service)
        log = (out / f"{name}.log").read_text()
        match = re.search(r"1 shape / 0 fallback, (\d+) textured part\(s\) / (\d+)", log)
        if not match or int(match[1]) == 0 or match[1] != match[2]:
            raise ValueError("El coche de práctica tiene partes sin textura")
        contacts = data["electric_contacts"]
        if contacts["animated_collectors"] != 2 or contacts["wire_out_of_model_range"]:
            raise ValueError("Comprobá los pantógrafos y la altura de catenaria")
        if name == "noche" and not data["station_lighting"]["active"]:
            raise ValueError("No se encendieron las luces de la estación")
        results[name] = {k: data[k] for k in (
            "renderer", "service_complete", "odometer_m", "station_results", "station_lighting",
            "electric_contacts", "shader_pipelines", "gpu_tiles", "peak_rss_mib")}
        results[name]["textured_parts"] = int(match[1])
    (out / "ribera.json").write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path, help="Directorio del juego con bin y share/openrailsrs")
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    run(args.bundle.resolve(), args.out_dir.resolve())
