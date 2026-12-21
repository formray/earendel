"""Check a packaged Resources tree and the release cargo dependency list against the inventory."""
import argparse
import csv
import gzip
import hashlib
import mmap
import os
from email.parser import BytesParser
from pathlib import Path
import struct
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "docs/third-party/release"
# These are file signatures, independent of executable permissions or filename suffix.
MACH_O = {bytes.fromhex(value) for value in
          ("feedface", "cefaedfe", "feedfacf", "cffaedfe", "cafebabe", "bebafeca",
           "cafebabf", "bfbafeca")}


def read_table(path):
    with path.open(encoding="utf-8", newline="") as source:
        return list(csv.DictReader(source, delimiter="\t"))


def bundle_paths(contents):
    """Catalog all payload paths, including relative symlink targets, without following links."""
    for base, dirs, files in os.walk(contents, followlinks=False):
        parent = Path(base)
        for name in files + [d for d in dirs if (parent / d).is_symlink()]:
            path = parent / name
            label = path.relative_to(contents).as_posix()
            if path.is_symlink():
                label += " -> " + os.readlink(path)
            yield label


def changed_frontend(root, expected):
    errors = []
    for name, digest in expected.items():
        path = root / name
        if not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            errors.append("changed browser payload " + name)
    return errors


def native_code_hash(path):
    """Hash executable sections of the audited 64-bit Mach-O slices, excluding signatures."""
    with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        magic = data[:4].hex()
        offsets = [0]
        if magic in ("cafebabe", "cafebabf"):
            count = struct.unpack_from(">I", data, 4)[0]
            stride, fmt = (20, ">I") if magic == "cafebabe" else (32, ">Q")
            offsets = [struct.unpack_from(fmt, data, 16 + index * stride)[0] for index in range(count)]
        hashes = []
        for offset in offsets:
            if data[offset:offset + 4] != bytes.fromhex("cffaedfe"):
                raise ValueError("unrecognized 64-bit Mach-O slice")
            cpu, subtype = struct.unpack_from("<II", data, offset + 4)
            count = struct.unpack_from("<I", data, offset + 16)[0]
            command = offset + 32
            for _ in range(count):
                tag, length = struct.unpack_from("<II", data, command)
                if length < 8 or command + length > len(data):
                    raise ValueError("invalid Mach-O load command")
                if tag == 0x19:
                    sections = struct.unpack_from("<I", data, command + 64)[0]
                    for index in range(sections):
                        section = command + 72 + 80 * index
                        if data[section:section + 16].rstrip(b"\0") != b"__text":
                            continue
                        size, start = struct.unpack_from("<QI", data, section + 40)
                        start += offset
                        if start + size > len(data):
                            raise ValueError("invalid Mach-O text section")
                        hashes.append(f"{cpu:x}-{subtype:x}:" +
                                      hashlib.sha256(data[start:start + size]).hexdigest())
                command += length
        if not hashes:
            raise ValueError("Mach-O contains no executable section")
        return " ".join(sorted(hashes))


def changed_native(resources, rows):
    errors = []
    for row in rows:
        try:
            actual = native_code_hash(resources / row["path"])
        except (OSError, ValueError, struct.error):
            actual = None
        if actual != row["executable section hashes"]:
            errors.append("changed native payload " + row["path"])
    return errors


def new_bundle_paths(resources, release):
    with gzip.open(release / "bundle-paths.txt.gz", "rt", encoding="utf-8") as stream:
        known = set(stream.read().splitlines())
    known.update("Resources/licenses/release/" + path.relative_to(release).as_posix()
                 for path in release.rglob("*") if path.is_file())
    return ["unregistered bundle file " + path for path in sorted(set(bundle_paths(resources.parent)) - known)]


def missing_packaged_notices(resources, release):
    errors = []
    for source in sorted(release.iterdir()):
        if not source.is_file():
            continue
        copy = resources / "licenses/release" / source.name
        if not copy.is_file() or source.read_bytes() != copy.read_bytes():
            errors.append("missing or altered packaged licence material " + source.name)
    return errors


def file_inventory(resources):
    """Collect native code, browser assets and wheel archives without executing app code."""
    for path in resources.rglob("*"):
        if path.is_symlink() or not path.is_file():
            continue
        if path.suffix.lower() in {".js", ".mjs", ".wasm", ".whl", ".woff", ".woff2", ".ttf", ".otf",
                                   ".svg", ".icns", ".onnx", ".tflite", ".bin"}:
            yield path.relative_to(resources).as_posix()
        else:
            with path.open("rb") as stream:
                if stream.read(4) in MACH_O:
                    yield path.relative_to(resources).as_posix()


def missing_entries(resources, components, files):
    missing = []
    listed_wheels = {key for key in components if key[0] == "wheel"}
    for metadata in resources.rglob("*.dist-info/METADATA"):
        if metadata.is_symlink():
            continue
        with metadata.open("rb") as stream:
            pkg = BytesParser().parse(stream, headersonly=True)
        key = ("wheel", pkg["Name"].lower(), pkg["Version"])
        listed_wheels.discard(key)
        if key not in components:
            missing.append(" ".join(key))
    missing.extend("unshipped " + " ".join(key) for key in listed_wheels)
    missing.extend("file " + path for path in file_inventory(resources) if path not in files)
    return sorted(missing)


def missing_crates(components, packages):
    missing = set()
    for line in packages:
        if not line.strip():
            continue
        name, version, *rest = line.split()
        # Local workspace packages have their source path in cargo tree's {p} field.
        if any(field.startswith("(/") for field in rest):
            continue
        key = ("crate", name, version.removeprefix("v"))
        if key not in components:
            missing.add(" ".join(key))
    return sorted(missing)


def check_notice_archive(release):
    rows = read_table(release / "components.tsv")
    errors = []
    with zipfile.ZipFile(release / "notices.zip") as archive:
        contents = set(archive.namelist())
        for name in contents:
            data = archive.read(name)
            if not data or hashlib.sha256(data).hexdigest() + ".txt" != name:
                errors.append("invalid archived notice " + name)
        for row in rows:
            if not row["notices"].strip():
                errors.append("unresolved notice " + row["component"])
            for name in row["notices"].split():
                if name not in contents:
                    errors.append("missing archived notice for " + row["component"] + " " + name)
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("resources", type=Path)
    parser.add_argument("--cargo-tree", type=Path, required=True)
    parser.add_argument("--planned-notices", action="store_true",
                        help="check repository notices against a previously signed bundle before rebuilding")
    args = parser.parse_args()
    if not (args.resources / "open-webui/MANIFEST.tsv").is_file():
        parser.error("expected Contents/Resources from a packaged Earendel app")
    graph = args.cargo_tree.read_text().splitlines()
    if not any(line.startswith("earendel-verify v") for line in graph):
        parser.error("the supplied cargo tree is missing the shipped host package")
    rows = read_table(RELEASE / "components.tsv")
    components = {(row["kind"], row["component"], row["version"]) for row in rows}
    files = {row["path"] for row in read_table(RELEASE / "files.tsv")}
    errors = (check_notice_archive(RELEASE) + missing_entries(args.resources, components, files)
              + missing_crates(components, graph))
    errors.extend(new_bundle_paths(args.resources, RELEASE))
    errors.extend(changed_native(args.resources, read_table(RELEASE / "macho.tsv")))
    frontend = args.resources / "open-webui/site-packages/open_webui/frontend"
    expected = {row["path"]: row["sha256"] for row in read_table(RELEASE / "browser-payload.tsv")}
    errors.extend(changed_frontend(frontend, expected))
    chat = {row["path"]: row["sha256"] for row in read_table(RELEASE / "chat-ui-payload.tsv")}
    errors.extend(changed_frontend(args.resources / "chat-ui", chat))
    if not args.planned_notices:
        errors.extend(missing_packaged_notices(args.resources, RELEASE))
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
