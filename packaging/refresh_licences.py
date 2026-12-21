"""Review one locally rebuilt earendel-host before signing. Other payloads need a separate audit."""
import argparse
from pathlib import Path
import subprocess
import tempfile

import licences


def refresh_host(table, libraries, digest):
    rows = [r for r in licences.read_table(table) if r["path"] == "earendel-host"]
    if len(rows) != 1 or rows[0]["distribution"] != "Earendel repository / build-mac-app.sh":
        raise ValueError("expected one first-party earendel-host")
    row = rows[0]
    old = row["executable section hashes"]
    if row["loaded libraries"] != libraries:
        raise ValueError("review changed host linkage before updating the catalogue")
    if [v.split(":")[0] for v in old.split()] != [v.split(":")[0] for v in digest.split()]:
        raise ValueError("review changed host architecture before updating the catalogue")
    line = "\t".join(row.values()) + "\n"
    data = table.read_text()
    if data.count(line) != 1:
        raise ValueError("unexpected host inventory row")
    return data.replace(line, line.replace(old, digest))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--cargo-tree", type=Path, required=True)
    parser.add_argument("--apply", action="store_true", help="write the reviewed host hash")
    args = parser.parse_args()
    if args.host.name != "earendel-host" or args.host.is_symlink() or not args.host.is_file():
        parser.error("expected a regular earendel-host executable")
    graph = args.cargo_tree.read_text().splitlines()
    for package in ("earendel-verify", "earendel-shell"):
        if not any(line.startswith(package + " v") for line in graph):
            parser.error("missing " + package + " in release cargo tree")
    release = licences.RELEASE
    catalog = {(r["kind"], r["component"], r["version"])
               for r in licences.read_table(release / "components.tsv")}
    errors = licences.missing_crates(catalog, graph) + licences.check_notice_archive(release)
    if errors:
        parser.error("\n".join(errors))
    loads = subprocess.check_output(["/usr/bin/otool", "-L", str(args.host.resolve())], text=True)
    paths = [line.strip().split(" (compatibility version")[0] for line in loads.splitlines()[1:]]
    if any(not path.startswith(("/usr/lib/", "/System/Library/Frameworks/")) for path in paths):
        parser.error("review new non-system host dependency")
    libraries = ", ".join(sorted(Path(path).name for path in paths))
    table = release / "macho.tsv"
    digest = licences.native_code_hash(args.host)
    try:
        updated = refresh_host(table, libraries, digest)
    except ValueError as exc:
        parser.error(str(exc))
    print("earendel-host", digest)
    if table.read_text() == updated:
        print("Already current")
    elif args.apply:
        with tempfile.NamedTemporaryFile("w", dir=release, delete=False) as out:
            out.write(updated)
        tmp = Path(out.name)
        tmp.chmod(0o644)
        tmp.replace(table)
        print("Updated the host entry in", table)
    else:
        print("Review the build and use --apply to write its new host hash")


if __name__ == "__main__":
    main()
