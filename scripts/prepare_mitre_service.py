#!/usr/bin/env python3
"""Prepare Retiro–Tigre with Diego Rivera's unmodified Toshiba resources.

The author's cab requires MSTS SERIES2000. Missing resources remain explicit
in the audit and prevent player readiness. No replacement cab is installed.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tomllib

from extract_toshiba import extract

ROOT = Path(__file__).resolve().parents[1]
CONSIST = "Formacion 14 (Tigre).con"


def copy_original_tree(source, destination):
    """Copy installed resources with bounded size and an unchanged-file receipt."""
    files = []
    total = 0
    for path in sorted(source.rglob("*")):
        if path.is_symlink():
            raise ValueError("Original resource trees must contain ordinary files")
        if path.is_file():
            total += path.stat().st_size
            if path.stat().st_size > 256 * 1024**2 or total > 512 * 1024**2 or len(files) >= 10000:
                raise ValueError("Original resource tree exceeds the copy budget")
            files.append(path)
    if not files:
        raise ValueError("Original resource tree is empty")
    hashes = {}
    for source_file in files:
        relative = source_file.relative_to(source)
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        before = hashlib.sha256(source_file.read_bytes()).hexdigest()
        shutil.copyfile(source_file, target)
        if hashlib.sha256(target.read_bytes()).hexdigest() != before:
            raise ValueError("Original resource changed while copying")
        hashes[str(relative)] = before
    return hashes


def service_text(template, route, consist):
    lines = template.splitlines()
    # The template has exactly one route path and one formation path.
    replacements = {"path": str(route), "consist": str(consist)}
    seen = set()
    for i, line in enumerate(lines):
        key = line.partition("=")[0].strip()
        if key in replacements:
            if key in seen:
                raise ValueError("Ambiguous template path")
            lines[i] = f"{key} = {json.dumps(replacements[key], ensure_ascii=False)}"
            seen.add(key)
    if seen != set(replacements):
        raise ValueError("Incomplete service template")
    result = "\n".join(lines) + "\n"
    tomllib.loads(result)
    return result


def prepare(installer, output, cli, msts_root=None):
    output = output.resolve()
    if output.exists():
        raise ValueError("Choose a new service directory")
    # Validate the identified installer before creating the service directory.
    receipt = extract(installer, output / "stock")
    copied = {}
    if msts_root:
        trainset = msts_root / "TRAINS/TRAINSET/SERIES2000"
        if not trainset.is_dir():
            raise ValueError("MSTS root must contain TRAINS/TRAINSET/SERIES2000")
        copied["SERIES2000"] = copy_original_tree(
            trainset, output / "stock/TRAINS/TRAINSET/SERIES2000")
        if (msts_root / "SOUND").is_dir():
            copied["SOUND"] = copy_original_tree(msts_root / "SOUND", output / "stock/SOUND")
    route = ROOT / "examples/routes/mitre/retiro_tigre"
    shutil.copytree(route, output / "route")
    consist = output / "stock/TRAINS/CONSISTS" / CONSIST
    template = (ROOT / "examples/routes/mitre/scenario_retiro_tigre.toml").read_text()
    scenario = output / "scenario.toml"
    scenario.write_text(service_text(template, output / "route", consist))
    command = [str(cli.resolve()), "audit-consists", str(consist), "--json"]
    audit = json.loads(subprocess.check_output(command, text=True, cwd=ROOT))
    (output / "audit.json").write_text(json.dumps(audit, indent=2, ensure_ascii=False) + "\n")
    result = {
        "status": "ready" if audit["player_ready"] == 1 else "pending_original_resources",
        "scenario": str(scenario), "audit": str(output / "audit.json"),
        "installer_sha256": receipt["source_sha256"], "original_copies_sha256": copied,
        "cab_dependency": "MSTS TRAINS/TRAINSET/SERIES2000, including CABVIEW and SOUND",
        "scope": "OSM corridor and practice timetable; no native FCGBM scenery or complete physics parity",
    }
    (output / "preparation.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installer", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cli", type=Path, default=ROOT / "target/debug/openrailsrs")
    parser.add_argument("--msts-root", type=Path, help="Installed original MSTS root, when available")
    args = parser.parse_args()
    print(json.dumps(prepare(args.installer, args.output, args.cli, args.msts_root), indent=2))
