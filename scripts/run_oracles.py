#!/usr/bin/env python3
"""Verify the immutable Open Rails reference, then run its acceptance suite."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib

from verify_chiltern_service_capture import BASELINE, verify_capture

ROOT = Path(__file__).resolve().parents[1]


def verify_files(files, root, archive=None):
    """Pin public camera reports even when privately held images are unavailable."""
    pinned = {Path(entry["path"]): entry["sha256"] for entry in files}
    if len(pinned) != len(files):
        raise ValueError("Duplicate reference path")
    private = 0
    for name, expected in pinned.items():
        path = root / name
        if (name.suffix == ".png" and name.parent in {
                Path("docs/fixtures/visual/or_reference/chiltern_local"),
                Path("docs/fixtures/visual/or_reference/chiltern_station_views")}):
            sidecar = name.with_suffix(".json")
            if sidecar not in pinned or json.loads((root / sidecar).read_text()).get("image_sha256") != expected:
                raise ValueError(f"Camera evidence does not match image {name}")
            if path.exists():
                raise ValueError(f"Move the original capture outside Git: {name}")
            private += 1
            if archive is None:
                continue
            path = archive / name
            if path.is_symlink() or not path.resolve().is_relative_to(archive.resolve()):
                raise ValueError(f"Invalid image path {name}")
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Reference changed: {name}, recapture and review explicitly")
    if private:
        scope = "images and camera reports verified" if archive else "camera reports verified, images kept offline"
        print(f"Open Rails visual references ({private}): {scope}", flush=True)


def verify(pin, source_root=None, installation_root=None, *, recapture=None):
    private = os.environ.get("OPENRAILSRS_PRIVATE_VISUALS")
    verify_files(pin["files"], ROOT, Path(private).expanduser() if private else None)
    from test_cab_reference import CabReference
    from test_signal_reference import SignalReference
    from test_parser_reference import ParserReference
    from test_activity_parameters import ActivityParametersReference
    if recapture != "cab": CabReference().test_pinned_original_dll_capture()
    if recapture != "signals": SignalReference().test_pinned_original_dll_capture()
    if recapture != "parser": ParserReference().test_pinned_original_dll_capture()
    if recapture != "activity_parameters": ActivityParametersReference().test_pinned_original_dll_capture()
    verify_capture(BASELINE)
    from verify_formation_capture import BASELINE as FORMATION_BASELINE, verify_capture as verify_formation
    verify_formation(FORMATION_BASELINE, pin)
    log = (ROOT / pin["version_evidence"]).read_text()
    if f"Version    = {pin['version']}" not in log:
        raise ValueError("Capture log does not match the pinned Open Rails version")
    if source_root is not None:
        commit = subprocess.check_output(
            ["git", "-C", str(source_root), "-c", "core.fsmonitor=false", "rev-parse", "HEAD"], text=True
        ).strip()
        if commit != pin["commit"]:
            raise ValueError(f"Open Rails checkout is {commit}, expected {pin['commit']}")
        dirty = subprocess.check_output(
            ["git", "-C", str(source_root), "-c", "core.fsmonitor=false", "diff", "HEAD", "--", "Source"], text=True
        )
        if dirty:
            raise ValueError("Open Rails reference source has uncommitted modifications")
    if installation_root is not None:
        for entry in [*pin["binaries"], *pin.get("scenery_binaries", [])]:
            path = installation_root / entry["name"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
                raise ValueError(f"Installed Open Rails binary differs: {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-root", type=Path)
    parser.add_argument("--installation-root", type=Path)
    parser.add_argument("--verify-only", action="store_true")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/openrailsrs")
    parser.add_argument("--out-dir", type=Path, default=ROOT / "tmp/oracles")
    parser.add_argument("--suite", choices=("acceptance", "service", "class47"), default="acceptance",
        help="Run the four short acceptance cases or the full native three-station service or Class 47 formation")
    args = parser.parse_args()
    pin = tomllib.loads((ROOT / "oracles/openrails-reference.toml").read_text())
    source = args.source_root
    if source is None and (ROOT.parent / "openrails/Source").is_dir():
        source = ROOT.parent / "openrails"
    verify(pin, source, args.installation_root)
    print(f"Reference OK: Open Rails {pin['version']} · {pin['commit']}", flush=True)
    if args.verify_only:
        return 0
    return subprocess.run([
        str(args.binary.resolve()), "oracle-suite", "--manifest",
        str(ROOT / "oracles" / {"service": "chiltern-service.toml", "class47": "class47.toml", "acceptance": "chiltern.toml"}[args.suite]),
        "--out-dir", str(args.out_dir.resolve()),
    ], cwd=ROOT).returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f"Oracle reference rejected: {error}", file=sys.stderr)
        sys.exit(1)
