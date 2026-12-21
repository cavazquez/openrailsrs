#!/usr/bin/env python3
"""Prepare a small Snap build tree without downloads or previous build outputs.

Run snapcraft pack --use-lxd in the printed directory. A clean clone can also
run Snapcraft directly; this helper is for a working checkout with native data.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

import public_media

ROOT = Path(__file__).resolve().parents[1]
ADDITIONS = (
    "scripts/content_package.py", "scripts/build_content_package.py", "scripts/test_content_package.py",
    "docs/CONTENT_PACKAGES.md",
    "crates/openrailsrs-bevy-scenery/src/texture_cache.rs",
    "packaging/public-media.json", "scripts/public_media.py",
    "packaging/resources.json", "scripts/package_linux.py", "scripts/package_snap.py",
    "snap/snapcraft.yaml", "snap/local/desktop-launch", "snap/local/display-launch.py",
    "scripts/extract_toshiba.py", "scripts/prepare_mitre_service.py", "scripts/test_mitre_service.py",
    "scripts/capture_steam_extensions_reference.py", "scripts/derive_steam_extensions_fixture.py",
    "tools/openrails-reference/SteamExtensionsReference.cs", "oracles/steam-extensions161-protocol.json",
    "docs/fixtures/compatibility/steam-b1-extensions161/reference.json",
    "docs/fixtures/compatibility/steam-b1-extensions161/provenance.json",
    "docs/fixtures/compatibility/steam-b1-extensions161/sander-lab-comparison.json",
    "docs/FOLLOWUP_3_5_9_10.md", "docs/SCENERY_LAUNCH_ALPHA7.md", "docs/ALPHA8_LOCAL_SERVICES.md", "docs/ALPHA9_NATIVE_ACTIVITY.md",
    "oracles/coupling-rust-followup-20261017.json",
    "docs/fixtures/compatibility/coupling-followup-20261017/receipt.json",
    "docs/fixtures/compatibility/coupling-followup-20261017/depot.json",
)


def prepare(destination, refresh=False):
    destination = destination.resolve()
    if not refresh and destination.exists() and any(destination.iterdir()):
        raise ValueError("Choose an empty source directory")
    paths = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
    # Include newly authored source files before the first commit, while keeping
    # ignored downloads and arbitrary untracked private data out of the tree.
    untracked = subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard", "-z"], cwd=ROOT).decode().split("\0")
    additions = {p for p in untracked if p.startswith("crates/") and Path(p).suffix in (".rs", ".wgsl", ".wesl")}
    additions.update(p for p in untracked if p.startswith("docs/examples/content-packages/")
                     and Path(p).suffix in (".json", ".txt", ".trk", ".tdb", ".w", ".eng", ".wag", ".con", ".s", ".ace"))
    manifest = ROOT / "packaging/resources.json"
    if manifest.is_file():
        additions.update(json.loads(manifest.read_text()))
    count = 0
    hashes = {}
    candidates = sorted(set(filter(None, paths)) | set(ADDITIONS) | additions)
    public_media.check_paths(ROOT, [p for p in candidates if (ROOT / p).is_file()
                                   and Path(p).parts[0] not in ("target", "tmp", "player-data", "official-content", ".git")])
    for relative in candidates:
        path = Path(relative)
        if path.is_absolute() or ".." in path.parts:
            raise ValueError(f"Invalid source path: {relative}")
        if path.parts[0] in ("target", "tmp", "player-data", "official-content", ".git"):
            continue
        source = ROOT / path
        if not source.is_file() or source.is_symlink():
            continue
        if not source.resolve().is_relative_to(ROOT):
            raise ValueError(f"Source escapes the checkout: {relative}")
        target = destination / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
        hashes[relative] = hashlib.sha256(target.read_bytes()).hexdigest()
        count += 1
    if not (destination / "snap/snapcraft.yaml").is_file():
        raise ValueError("Snap recipe is missing")
    try:
        commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT,
                                         text=True, stderr=subprocess.DEVNULL).strip()
        if not isinstance(commit, str) or len(commit) != 40 or any(c not in "0123456789abcdef" for c in commit):
            commit = None
        dirty = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT,
                                             stderr=subprocess.DEVNULL))
    except (OSError, subprocess.CalledProcessError):
        commit, dirty = None, None
    provenance = destination / "packaging/source-build.json"
    provenance.parent.mkdir(parents=True, exist_ok=True)
    provenance.write_text(json.dumps({"version": 1, "source_commit": commit,
        "source_dirty": dirty, "files": hashes}, sort_keys=True) + "\n")
    return count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-dir", type=Path, default=ROOT / "tmp/dist/snap-source")
    parser.add_argument("--refresh", action="store_true", help="refresh the prepared sources for a build retry")
    args = parser.parse_args()
    count = prepare(args.source_dir, args.refresh)
    print(f"{args.source_dir.resolve()} ({count} source files)")


if __name__ == "__main__":
    main()
