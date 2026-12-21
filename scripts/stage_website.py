"""Publish only the generated site and its reviewed media, never the full docs tree."""
import argparse
import json
from pathlib import Path
import shutil

from build_website import ROOT, SITE, render
import public_media


def site_files():
    names = {page.name for page in render()}
    names.update([".nojekyll", "css/style.css", "js/site.js",
                  "assets/mark.svg", "assets/provenance.json"])
    captures = json.loads((SITE / "assets/provenance.json").read_text())
    for name, item in captures.items():
        if Path(name).name != name or not name.endswith(".png"):
            raise ValueError(f"Nombre de captura inválido {name}")
        ref = ROOT / item["source"]
        image = SITE / "assets" / name
        if (ref.is_symlink() or not ref.resolve().is_relative_to(ROOT / "docs/fixtures/compatibility")
                or item["scenario"] != "examples/electric_supply/scenario_battery.toml"
                or not item["description"].strip()
                or public_media.sha256(ref) != item["source_sha256"]
                or public_media.sha256(image) != item["source_sha256"]):
            raise ValueError(f"Procedencia de captura inválida {name}")
        names.add(f"assets/{name}")
    if any("/" in name and not name.startswith(("assets/", "css/", "js/")) for name in names):
        raise ValueError("Ruta de página inválida")
    public_media.check_paths(ROOT, ["website/" + name for name in names])
    return sorted(names)


def stage(destination, sync=False):
    if sync:
        if destination != ROOT / "docs":
            raise ValueError("Solo se puede actualizar docs")
    else:
        destination.mkdir(parents=True, exist_ok=False)
    for name in site_files():
        source = SITE / name
        if source.is_symlink() or not source.resolve().is_relative_to(SITE):
            raise ValueError(f"Archivo de sitio inválido {name}")
        target = destination / name
        if target.is_symlink() or not target.resolve().is_relative_to(destination.resolve()):
            raise ValueError(f"Destino inválido {name}")
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--sync-docs", action="store_true")
    group.add_argument("--output", type=Path)
    args = parser.parse_args()
    stage(ROOT / "docs" if args.sync_docs else args.output, args.sync_docs)
