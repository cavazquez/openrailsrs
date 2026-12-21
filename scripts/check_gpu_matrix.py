"""Summarize real GPU runs without copying hostnames or installation paths."""
import argparse
import json
import math
from pathlib import Path
import re

from check_viewer_soak import validate_trace

VENDORS = {"AMD", "Intel", "NVIDIA"}


def vendor(renderer):
    if renderer.get("hardware") is not True or renderer.get("device_type") not in {
        "DiscreteGpu", "IntegratedGpu"
    }:
        raise ValueError("Se requiere una GPU física integrada o dedicada")
    name = renderer["name"].lower()
    for company, tokens in (("AMD", r"amd|radeon|radv"), ("Intel", "intel"),
                            ("NVIDIA", r"nvidia|geforce|nouveau")):
        if re.search(rf"\b({tokens})\b", name):
            return company
    raise ValueError(f"GPU sin clasificar {renderer['name']}")


def memory_peak(samples, section, *keys):
    """Viewer counters can restart on a route change. Keep the whole run's maximum."""
    values = []
    for sample in samples:
        data = sample.get(section) or {}
        for key in keys:
            value = data.get(key)
            if value is None:
                continue
            if (type(value) not in (float, int) or not math.isfinite(value) or value < 0):
                raise ValueError(f"Medición de memoria inválida en {section}.{key}")
            values.append(value)
    return max(values, default=None)


def summarize(directory):
    report = json.loads((directory / "endurance-report.json").read_text())
    rows = [json.loads(line) for line in
            (directory / "endurance.soak.jsonl").read_text().splitlines()]
    checkpoint = report["checkpoint"]
    adapter = checkpoint["renderer"]
    company = vendor(adapter)
    config = report["configuration"]
    if (not config["routes"] or not rows or report["rows"] != len(rows)
            or any(r.get("renderer") != adapter for r in rows)):
        raise ValueError("Se necesita una traza con rutas alternadas y un mismo adaptador")
    trace = report["trace_validation"]
    interval = config.get("route_interval_s")
    if interval is None:
        # Older receipts store only the minimum required count, not the period.
        interval = config["seconds"] / (trace["required_route_changes"] + 1)
    actual = validate_trace(rows, config["seconds"], smoke=not report["endurance"],
                            require_routes=True, route_interval_s=interval)
    if actual != trace or not actual["route_changes"] or not actual["disk_restores"]:
        raise ValueError("No se pudieron confirmar los cambios de ruta y los guardados")
    stats = checkpoint["performance"]
    samples = [*rows, checkpoint]
    return dict(vendor=company, renderer=adapter, window=config["window"],
                water_quality=config["water_quality"], framepace=config["framepace"],
                seconds=round(actual["actual_wall_s"], 2), endurance=actual["endurance"],
                restores=actual["disk_restores"], route_changes=actual["route_changes"],
                peak_rss_mib=memory_peak(samples, "performance", "rss_mib", "peak_rss_mib"),
                peak_vram_mib=memory_peak(samples, "graphics_memory", "process_vram_mib",
                                         "peak_process_vram_mib"),
                gameplay_p95_ms=stats["gameplay_frame_p95_ms"],
                viewer_sha256=report["versions"]["viewer_sha256"])


def matrix(runs):
    if len({r["viewer_sha256"] for r in runs}) != 1:
        raise ValueError("Usá la misma compilación para comparar adaptadores")
    return {"runs": runs, "missing": sorted(VENDORS - {r["vendor"] for r in runs})}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dirs", nargs="+", type=Path)
    parser.add_argument("--require-all", action="store_true")
    result = parser.parse_args()
    report = matrix([summarize(d) for d in result.dirs])
    print(json.dumps(report, indent=2))
    if result.require_all and report["missing"]:
        raise SystemExit("Faltan pruebas físicas en " + ", ".join(report["missing"]))


if __name__ == "__main__":
    main()
