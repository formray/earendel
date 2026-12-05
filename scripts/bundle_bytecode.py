"""Compile and check the bytecode shipped inside Earendel.app.

Run by build-mac-app.sh with the bundled interpreter, after every copy and before signing:
    python3 -I -B bundle_bytecode.py [--check] <Resources> <lib folder relative to Resources>
The launchers run Python with -B, so nothing is written at run time and the sealed app keeps
whatever the build put there (-B here too: a timestamp .pyc of compileall itself would otherwise
be written first and kept). unchecked-hash bytecode is never re-validated against its source,
so the check refuses any host module or standard-library module whose .pyc is missing, not
unchecked-hash, built by another Python, or built from different source bytes.
"""
import compileall
import importlib.util
import py_compile
import sys
from pathlib import Path

# Test suites and site-packages (only pip, 5.8 MiB of bytecode). The rest is compiled: a chat command at the
# open level makes a venv (ensurepip) and runs the person's scripts with this Python (live f36f87c2a).
SKIPPED = {'test', 'tests', 'site-packages'}
UNCHECKED_HASH = 0b01


def sources(resources, lib):
    """Host modules beside the scripts (not subfolders: seeded helpers run in projects) and the stdlib."""
    resources = Path(resources)
    yield from sorted(resources.glob('*.py'))
    root = resources / lib
    for path in sorted(root.rglob('*.py')):
        parts = path.relative_to(root).parts
        if '__pycache__' not in parts and not SKIPPED.intersection(parts[:-1]):
            yield path


def compile_bundle(resources, lib):
    for path in sources(resources, lib):
        compileall.compile_file(str(path), force=True, quiet=1, legacy=False,
                                stripdir=str(resources), prependdir="/Earendel/Contents/Resources",
                                invalidation_mode=py_compile.PycInvalidationMode.UNCHECKED_HASH)


def problems(resources, lib):
    found = []
    for path in sources(resources, lib):
        rel = path.relative_to(resources).as_posix()
        cached = Path(importlib.util.cache_from_source(str(path)))
        if not cached.is_file():
            found.append(f'missing: {rel}')
            continue
        header = cached.read_bytes()[:16]
        if header[:4] != importlib.util.MAGIC_NUMBER:
            found.append(f'other Python: {rel}')
        elif int.from_bytes(header[4:8], 'little') != UNCHECKED_HASH:
            found.append(f'not unchecked-hash: {rel}')
        elif header[8:16] != importlib.util.source_hash(path.read_bytes()):
            found.append(f'stale: {rel}')
    return found


def main(argv):
    check_only = argv[:1] == ['--check']
    resources, lib = argv[1:] if check_only else argv
    if not check_only:
        compile_bundle(resources, lib)
    found = problems(resources, lib)
    for line in found[:20]:
        print(f'Bytecode {line}', file=sys.stderr)
    if len(found) > 20:
        print(f'… and {len(found) - 20} more', file=sys.stderr)
    return 1 if found else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
