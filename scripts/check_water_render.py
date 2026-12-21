"""Render two adjoining water surfaces without using third-party content."""
import argparse
import json
from pathlib import Path
import re
import shutil
import tempfile

import check_player_expansion as expansion
from check_viewer_streaming import run_checkpoint


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--viewer", type=Path, default=Path("target/debug/openrailsrs-viewer3d"))
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--software", action="store_true")
    args = parser.parse_args()
    args.repo = Path(__file__).resolve().parents[1]
    args.viewer = args.viewer.resolve()
    args.out_dir = args.out_dir.resolve()
    args.out_dir.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as temp:
        lab = Path(temp) / "canal"
        shutil.copytree(args.repo / "examples/player_lab", lab,
                        ignore=shutil.ignore_patterns(".openrailsrs"))
        world = next((lab / "route/WORLD").glob("*.w"))
        tiles = "\n".join(
            f' ( HWater ( UiD {uid} ) ( FileName "yard.ace" ) '
            f'( Position {x}.0 0.25 -15.0 ) ( Size 36.0 22.0 ) )'
            for uid, x in [(6, 62), (7, 98)])
        text, count = re.subn(r"(?m)^.*HWater.*$", tiles, world.read_text())
        if count != 1:
            raise ValueError("El laboratorio cambió, revisá los paños de agua")
        # Reuse the lab slab as a narrow footbridge, plus a separate raised
        # reach on the far side of the bank. No downloaded models are involved.
        shapes = lab / "route/SHAPES"
        deck = (shapes / "yard_shed.s").read_text().replace("40.0", "1.8").replace("25.0", "14.0")
        (shapes / "bridge_lab.s").write_text(deck)
        extras = (' ( Static ( UiD 8 ) ( FileName "bridge_lab.s" ) ( Position 94.0 0.4 -15.0 )'
                  ' ( QDirection 0.0 0.0 0.0 1.0 ) )\n'
                  ' ( HWater ( UiD 9 ) ( FileName "yard.ace" ) ( Position 80.0 0.55 -33.0 )'
                  ' ( Size 72.0 8.0 ) )')
        text = text.replace("84.0 0.0 5.0", "94.0 1.4 -6.0")
        world.write_text(text.replace(tiles, tiles + "\n" + extras))
        scenario = lab / "scenario.toml"
        original = scenario.read_text()
        results = {}
        cases = [("low", "day"), ("medium", "day"), ("high", "day"), ("high", "wind"), ("high", "night")]
        for quality, sky in cases:
            if args.software and sky != "night" and quality != "medium":
                continue
            wind = [12., 4.] if sky == "wind" else [0., 0.]
            scenario.write_text(original +
                '\n[simulation.weather_track]\nschema = 1\nseed = 42\n'
                '[[simulation.weather_track.phases]]\nstart_s = 0.0\ntransition_s = 0.0\n'
                f'kind = "clear"\nintensity = 0.0\nwind_mps = {wind}\n')
            run = expansion.options(args, scenario, lab / "route")
            run.weather_profile = "edited"
            if args.software:
                run.software = True
                run.require_hardware = run.headless_wayland = False
                run.weather_execution = run.train_effect_execution = "cpu"
            run.dev_inspector = run.dev_tools = 0
            run.ready_frames = 32 if args.software else 165
            run.camera_yaw = 1.6
            run.camera_pitch = .45
            run.camera_distance = 48
            run.capture_solar_direction = (.6, .35 if sky != "night" else -.3, .7)
            expansion.settings(run, water_quality=quality, weather_profile="edited",
                               quality_limits={"enabled": False})
            name = f"canal-{quality}-{sky}"
            data = run_checkpoint(run, name, 0, pause=True)
            log = (args.out_dir / (name + ".log")).read_text()
            patches = sum(map(int, re.findall(r"(\d+) water patch\(es\)", log)))
            if patches < 3:
                raise RuntimeError("Faltan paños de agua en el render")
            measured = data["weather_state"]["atmosphere"]["wind_mps"]
            if (max(map(abs, measured)) > 5.) != (sky == "wind"):
                raise RuntimeError(f"Viento inesperado en {name} {measured}")
            perf = data["performance"]
            metrics = data.get("dev_diagnostics") or {}
            if not args.software and metrics.get("samples", 0) < 30:
                raise RuntimeError("Faltan muestras posteriores al calentamiento")
            load = re.search(r"\[\s*(\d+(?:\.\d+)?)ms.*entering simulation", log)
            results[name] = dict(renderer=data["renderer"], peak_rss_mib=data["peak_rss_mib"],
                                 vram_mib=data["graphics_memory"].get("peak_process_vram_mib"),
                                 startup_ms=float(load.group(1)) if load else None,
                                 measured_frames=metrics.get("samples"),
                                 gpu_ms=metrics.get("gpu_ms"),
                                 gpu_time_scope=metrics.get("gpu_time_scope"),
                                 frame_ms=metrics.get("frame_ms") if metrics.get("samples")
                                 else dict(p50=perf["frame_p50_ms"], p95=perf["frame_p95_ms"]),
                                 station_lighting=data.get("station_lighting"),
                                 wind_mps=measured, capture_elapsed_s=data["elapsed_s"])
        (args.out_dir / "water.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
