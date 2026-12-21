#!/usr/bin/env python3
"""Install the identified original TBA Toshiba pack by unpacking its files.

Clickteam 2.0 record layout adapted from William Engelmann's cicdec (BSD-3-Clause):
https://github.com/Bioruebe/cicdec ; see docs/licenses/cicdec-BSD-3-Clause.txt.
The original installer and every extracted resource remain byte-identical.
Only Diego Rivera's identified TrenSim release is accepted by this helper.
"""
import argparse
import bz2
import hashlib
import json
from pathlib import Path, PureWindowsPath
import struct
import zlib

SOURCE_SHA256 = "fd668d5de502ae79983440bac9db2f5e9ea3fcf5a51916455870164505850f71"
MAX_FILE = 64 * 1024 * 1024
MAX_TOTAL = 256 * 1024 * 1024


def safe_name(name):
    windows = PureWindowsPath(name)
    if windows.drive or windows.root or any(p in ("..", "") for p in windows.parts):
        raise ValueError("Unsafe installer path")
    return Path(*windows.parts)


def decompress(raw, method, expected):
    if not 0 <= expected <= MAX_FILE:
        raise ValueError("Expanded file exceeds budget")
    if method == 0:
        data = raw[:expected]
    elif method == 1:
        decoder = zlib.decompressobj(-15)
        data = decoder.decompress(raw[2:], expected + 1)
        if not decoder.eof:
            raise ValueError("Incomplete deflate file")
    elif method == 2:
        decoder = bz2.BZ2Decompressor()
        data = decoder.decompress(raw, max_length=expected + 1)
        if not decoder.eof:
            raise ValueError("Incomplete bzip2 file")
    else:
        raise ValueError("Unsupported compression")
    if len(data) != expected:
        raise ValueError("Expanded size differs from installer metadata")
    return data


def extract(source, destination):
    if source.stat().st_size > 16 * 1024 * 1024:
        raise ValueError("Unexpected installer size")
    data = source.read_bytes()
    if hashlib.sha256(data).hexdigest() != SOURCE_SHA256:
        raise ValueError("Expected the original identified TBA Toshiba TrenSim release")
    if destination.exists():
        raise ValueError("Use a new installation directory")
    cursor = data.index(b"wwgT)H") + 6
    table = None
    body = None
    while cursor + 8 <= len(data):
        kind, _, size = struct.unpack_from("<HHI", data, cursor)
        cursor += 8
        if cursor + size > len(data):
            raise ValueError("Truncated installer block")
        if kind == 0x143A:
            expected = struct.unpack_from("<I", data, cursor)[0]
            table = decompress(data[cursor + 5:cursor + size], data[cursor + 4], expected)
        if kind == 0x7F7F:
            body = cursor
            break
        cursor += size
    if table is None or body is None:
        raise ValueError("Missing file table or payload")
    count = struct.unpack_from("<H", table)[0]
    if not 1 <= count <= 1024:
        raise ValueError("Unexpected file count")
    files, cursor, total = {}, 4, 0
    for _ in range(count):
        size, kind = struct.unpack_from("<IH", table, cursor)
        if not 56 <= size <= 4096 or cursor + size > len(table) or kind != 0:
            raise ValueError("Unsupported Clickteam file record")
        expected, offset, compressed = struct.unpack_from("<III", table, cursor + 20)
        name = safe_name(table[cursor + 56:cursor + size].split(b"\0", 1)[0].decode("cp1252"))
        if name in files or not name.parts or name.parts[0].upper() != "TRAINS":
            raise ValueError("Ambiguous or unexpected resource path")
        position = body + offset + 4
        if position >= len(data) or compressed > len(data) - position + 4:
            raise ValueError("Invalid resource offset")
        payload = decompress(data[position + 1:], data[position], expected)
        total += len(payload)
        if total > MAX_TOTAL:
            raise ValueError("Installation exceeds expanded budget")
        files[name] = payload
        cursor += size
    destination.mkdir(parents=True)
    hashes = {}
    for name, payload in files.items():
        target = destination / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(payload)
        hashes[str(name)] = hashlib.sha256(payload).hexdigest()
    receipt = {"source_sha256": SOURCE_SHA256, "author": "Diego Rivera", "files": hashes,
               "expanded_bytes": total, "installer_executed": False,
               "dependency": "MSTS TRAINS/TRAINSET/SERIES2000; not included in this release"}
    (destination / "openrailsrs-extraction.json").write_text(json.dumps(receipt, indent=2) + "\n")
    return receipt


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("installer", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    print(json.dumps(extract(args.installer, args.destination), indent=2))
