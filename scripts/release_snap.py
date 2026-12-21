"""Create a clean source archive and check the built Snap against that archive."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile

import package_linux
import public_media

ROOT = Path(__file__).resolve().parents[1]
META = "packaging/source-build.json"


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def digest(stream):
    return hashlib.file_digest(stream, "sha256").hexdigest()


def snapshot(files):
    return hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()


def prepare(directory):
    if git("status", "--porcelain"):
        raise ValueError("La publicación requiere una copia limpia del repositorio")
    commit = git("rev-parse", "HEAD").decode().strip()
    directory.mkdir(parents=True, exist_ok=True)
    source = directory / "source"
    source.mkdir()
    # Use only bytes from the commit. Ignored downloads and untracked files
    # cannot enter either artifact even if the working tree changes mid-build.
    with subprocess.Popen(["git", "archive", "--format=tar", commit], cwd=ROOT,
                          stdout=subprocess.PIPE) as proc:
        with tarfile.open(mode="r|", fileobj=proc.stdout) as tree:
            for member in tree:
                if member.isdir():
                    continue
                if not member.isfile() or member.name == META:
                    raise ValueError(f"Entrada inesperada en las fuentes {member.name}")
                tree.extract(member, source, filter="data")
        proc.stdout.read()  # Consume archive padding before waiting for Git.
        if proc.wait():
            raise RuntimeError("git archive falló")
    files = {}
    for path in sorted(source.rglob("*")):
        if path.is_file():
            with path.open("rb") as data:
                files[path.relative_to(source).as_posix()] = digest(data)
    public_media.check_hashes(files, source, complete=True)
    for name in json.loads((source/"packaging/resources.json").read_text()):
        if name not in files:
            raise ValueError(f"Falta un recurso registrado en el commit {name}")
    (source/META).write_text(json.dumps(dict(version=1, source_commit=commit,
        source_dirty=False, files=files), sort_keys=True) + "\n")
    archive = directory / "openrailsrs-source.tar.gz"
    epoch = int(git("show", "-s", "--format=%ct", commit))
    def normalize(info):
        # The generated inventory and directories inherit the local umask.
        # Match the build runner while preserving executable flags from Git.
        if info.isdir():
            info.mode = 0o755
        elif info.name == "openrailsrs/" + META:
            info.mode = 0o644
        info.mtime = epoch
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        info.pax_headers = {}
        return info
    import gzip
    with archive.open("xb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb",
                                                  mtime=epoch, compresslevel=5) as compressed:
        with tarfile.open(mode="w|", fileobj=compressed) as tar:
            tar.add(source, arcname="openrailsrs", filter=normalize)
    return commit


def check_identity(build, commit, files):
    if (build.get("source_dirty") is not False or build.get("source_commit") != commit
            or build.get("source_snapshot_sha256") != snapshot(files)
            or build.get("downloaded_content_included") is not False):
        raise ValueError("El Snap y las fuentes no corresponden al mismo commit limpio")


def inventory(root):
    return {path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in root.rglob("*") if path.is_file() and not path.is_symlink()}


def verify_resources(snap):
    """Compare the files in the final SquashFS with the same allowlist used by CI."""
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        expected, extracted = root / "expected", root / "extracted"
        package_linux.copy_resources(expected)
        subprocess.run(["unsquashfs", "-no-progress", "-d", extracted, snap,
                        "share/openrailsrs"], check=True, stdout=subprocess.DEVNULL)
        actual = extracted / "share/openrailsrs"
        if (not actual.is_dir() or actual.is_symlink()
                or any(p.is_symlink() for p in actual.rglob("*"))
                or inventory(actual) != inventory(expected)):
            raise ValueError("El contenido jugable del Snap difiere del catálogo de la compilación")
        package_linux.require_private_data_free(actual)


def verify(directory, snap):
    archive = directory / "openrailsrs-source.tar.gz"
    commit = git("rev-parse", "HEAD").decode().strip()
    entries = {}
    metadata = None
    with tarfile.open(archive, mode="r|gz") as tar:
        for item in tar:
            if item.isdir():
                continue
            name = Path(item.name).relative_to("openrailsrs").as_posix()
            if not item.isfile() or name in entries or ".." in Path(name).parts:
                raise ValueError("Archivo de fuentes inválido")
            if name == META:
                if metadata is not None:
                    raise ValueError("Manifiesto duplicado")
                metadata = json.loads(tar.extractfile(item).read())
            else:
                entries[name] = digest(tar.extractfile(item))
    if (not metadata or metadata["files"] != entries or metadata["source_commit"] != commit
            or metadata["source_dirty"] is not False):
        raise ValueError("Las fuentes cambiaron")
    public_media.check_hashes(entries, ROOT, complete=True)
    build = json.loads(subprocess.check_output(["unsquashfs", "-cat", snap, "BUILD.json"]))
    check_identity(build, commit, entries)
    verify_resources(snap)
    receipt = {"commit": commit, "snapshot": snapshot(entries)}
    for artifact in [snap, archive]:
        with artifact.open("rb") as data:
            receipt[artifact.name] = digest(data)
    (directory / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.verify:
        verify(args.directory, args.verify)
    else:
        print(prepare(args.directory))
