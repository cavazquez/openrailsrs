"""Check reviewed media before staging a website, runtime or source archive."""
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = "packaging/public-media.json"
EXTENSIONS = frozenset("""
.ace .s .sd .dds .tga .bmp .gif .jpg .jpeg .png .svg .webp .avif .tif .tiff .ktx2
.gltf .glb .obj .fbx .mp4 .webm .mov .wav .mp3 .ogg .flac .ttf .otf .zip .7z .rar
""".split())


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def reviewed(root=ROOT):
    records = json.loads((root / MANIFEST).read_text())
    result = {}
    for group in records:
        if not group["origin"].strip():
            raise ValueError("Falta el origen de los recursos")
        for name, digest in group["files"].items():
            if name in result or Path(name).suffix.lower() not in EXTENSIONS:
                raise ValueError(f"Registro de recurso inválido {name}")
            result[name] = digest
    return result


def check_hashes(files, root=ROOT, *, complete=False):
    media = {k: v for k, v in files.items() if Path(k).suffix.lower() in EXTENSIONS}
    if not media and not complete:
        return
    allowed = reviewed(root)
    for name, digest in media.items():
        if allowed.get(name) != digest:
            raise ValueError(f"Recurso sin revisar o modificado {name}")
    if complete and allowed.keys() != media.keys():
        raise ValueError(f"Faltan recursos registrados {sorted(allowed.keys() - media.keys())}")


def check_paths(root, names, *, complete=False):
    files = {}
    for name in names:
        if Path(name).suffix.lower() not in EXTENSIONS:
            continue
        path = root / name
        if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()):
            raise ValueError(f"Enlace de recurso no permitido {name}")
        files[name] = sha256(path)
    check_hashes(files, root, complete=complete)


if __name__ == "__main__":
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
    check_paths(ROOT, tracked, complete=True)
    print("Medios públicos verificados")
