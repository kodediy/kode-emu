#!/usr/bin/env python3
"""A SolidCraft design (.sc) without its cache: the same design, a fraction of it.

    python tools/slim_sc.py PROJECT/hardware/design/NAME.sc

SolidCraft keeps in the file the shapes it has worked out, and works them out
again when they are missing: only the first opening takes longer. `kode push`
leaves out what is over 10 MB, so without this a design may not travel.
"""
import os
import sys
import zipfile

DROPPED = ("cache/bodies.bin", "cache/model.json")

for path in sys.argv[1:] or sys.exit(__doc__):
    new = path + ".new"
    with zipfile.ZipFile(path) as old, zipfile.ZipFile(new, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        if "document.json" not in old.namelist():
            sys.exit(f"{path} is not a SolidCraft design")
        for f in old.infolist():
            if f.filename not in DROPPED:
                out.writestr(f, old.read(f), zipfile.ZIP_DEFLATED)
    before = os.path.getsize(path)
    os.replace(new, path)
    print(f"{path}: {before / 1e6:.1f} MB, now {os.path.getsize(path) / 1e6:.1f}")
