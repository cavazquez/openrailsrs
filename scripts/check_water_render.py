"""Render two adjoining water surfaces without using third-party content."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import check_player_expansion as expansion
from check_viewer_streaming import run_checkpoint


def split_tiles(lab, world, scenario):
    """Place the shared edge at X=1024 m in the MSTS world, next to the train."""
    # Translating the laboratory 944 m puts the original x=80 m on the edge.
    # East positions must then be expressed relative to the next tile centre.
    records = [[], []]
    for line in world.read_text().splitlines():
        match = re.search(r"\( Position ([\d.-]+) ([\d.-]+) ([\d.-]+) \)", line)
        if not match:
            continue
        x, y, z = map(float, match.groups())
        x += 944
        tile = int(x >= 1024)
        local_x = x - tile * 2048
        records[tile].append(line[:match.start()] +
                             f"( Position {local_x:.2f} {y:.2f} {z - 9.44:.2f} )" + line[match.end():])
    for path, items in zip([world, world.with_name("w+000001-000000.w")], records, strict=True):
        path.write_text("SIMISA@@@@@@@@@@JINX0w0t______\n( Tr_Worldfile\n" +
                        "\n".join(items) + "\n)\n")
    # The engine keeps both home tiles for the stationary train, even with a
    # distant free camera. A second canal 8 km away must load, then retire.
    distant = world.with_name("w+000004-000000.w")
    water = "\n".join(line for items in records for line in items if "HWater" in line)
    water = re.sub(r"Position ([\d.-]+)", lambda m: "Position " +
                   str(float(m[1]) % 2048 - 192.), water)
    distant.write_text("SIMISA@@@@@@@@@@JINX0w0t______\n( Tr_Worldfile\n" +
                       water + "\n)\n")
    terrain = lab / "route/TERRAIN"
    for old in terrain.glob("+000000+000000*"):
        for east in ("+000001+000000", "+000004+000000"):
            tile = old.with_name(old.name.replace("+000000+000000", east))
            if old.suffix == ".y":
                tile.write_text(old.read_text().replace("+000000+000000", east))
            else:
                shutil.copy2(old, tile)
    scenario.write_text(scenario.read_text().replace("start_offset_m = 80.0", "start_offset_m = 1024.0"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--viewer", type=Path, default=Path("target/debug/openrailsrs-viewer3d"))
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--software", action="store_true")
    parser.add_argument("--visual-only", action="store_true",
                        help="Validate rendering on the packaged viewer without dev-tools timings")
    parser.add_argument("--stream", action="store_true",
                        help="Check a tile boundary, then travel out and back with the camera")
    args = parser.parse_args()
    if args.stream and (args.software or args.visual_only):
        parser.error("--stream requires hardware and a viewer built with dev-tools")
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
        if args.stream:
            split_tiles(lab, world, scenario)
        original = scenario.read_text()
        results = {}
        cases = [("low", "day"), ("medium", "day"), ("high", "day"), ("high", "wind"), ("high", "night")]
        if args.stream:
            cases = [("high", "before"), ("high", "after")]
        for quality, sky in cases:
            if args.software and sky != "night" and quality != "medium":
                continue
            wind = [12., 4.] if sky == "wind" else [0., 0.]
            scenario.write_text(original +
                '\n[simulation.weather_track]\nschema = 1\nseed = 42\n'
                '[[simulation.weather_track.phases]]\nstart_s = 0.0\ntransition_s = 0.0\n'
                f'kind = "clear"\nintensity = 0.0\nwind_mps = {wind}\n')
            run = expansion.options(args, scenario, lab / "route")
            if sky == "after":
                run.camera_journey = "aba"
            run.weather_profile = "edited"
            if args.software:
                run.software = True
                run.require_hardware = run.headless_wayland = False
                run.weather_execution = run.train_effect_execution = "cpu"
            run.dev_inspector = run.dev_tools = 0
            run.ready_frames = 32 if args.software else 165
            # Keep the return camera west of X=1024 so tile 4 falls outside
            # the three-tile retention window at the end of the journey.
            run.camera_yaw = -1.6 if args.stream else 1.6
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
            if args.stream and "camera_journey" not in data:
                raise RuntimeError("El recorrido de cámara requiere compilar el visor con dev-tools")
            if args.stream and data["gpu_tiles"] < 2:
                raise RuntimeError("Falta una de las dos baldosas visibles")
            if sky == "after" and (not data["camera_journey"]["complete"]
                                   or data["camera_journey"]["distance_m"] < 4096
                                   or patches < 6 or data["gpu_tiles"] != 2
                                   or not re.search(r"unloaded \d+ CPU / [1-9]\d* GPU world", log)):
                raise RuntimeError("Falta cargar y liberar el canal lejano o completar el recorrido")
            measured = data["weather_state"]["atmosphere"]["wind_mps"]
            if (max(map(abs, measured)) > 5.) != (sky == "wind"):
                raise RuntimeError(f"Viento inesperado en {name} {measured}")
            perf = data["performance"]
            metrics = data.get("dev_diagnostics") or {}
            if not args.visual_only and not args.software and metrics.get("samples", 0) < 30:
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
            if args.visual_only:
                for key in ("gpu_ms", "gpu_time_scope", "frame_ms", "measured_frames"):
                    results[name].pop(key)
                results[name]["visual_only"] = True
            if args.stream:
                results[name].update(tiles=data["gpu_tiles"], patches_loaded=patches,
                                     journey=data["camera_journey"],
                                     origin=data["floating_origin_shift"],
                                     clock=data["clock_time_s"])
        if args.stream:
            if results["canal-high-before"]["clock"] != results["canal-high-after"]["clock"]:
                raise RuntimeError("El reloj avanzó durante la prueba en pausa")
            subprocess.run([args.viewer.with_name("openrailsrs-visual-diff"),
                            args.out_dir / "canal-high-after.png",
                            args.out_dir / "canal-high-before.png", "--tol", "16",
                            "--max-hot-pct", "2", "--diff", args.out_dir / "diff.png"], check=True)
        (args.out_dir / "water.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
