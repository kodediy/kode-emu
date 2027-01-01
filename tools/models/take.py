#!/usr/bin/env python3
"""Kode's models, brought from the repository renders-3d, where each part has one:
its STEP, and the GLB that is seen, made from it. Nothing of theirs is drawn or mended
here.

    python3 tools/models/take.py PIECE...       brings those, and makes all that comes of them
    python3 tools/models/take.py --all
    python3 tools/models/take.py --check [PIECE...]   brings nothing: fails if one is old

    web/models/PIECE.glb, .pins.json    as they are there
    library/PART.sc                     made from its STEP, for a design to be measured with
    web/models/PIECE.shade, .astc.gz    made from the GLB (shade.mjs, pack_boards.py)
    web/models/from.json                what each came from, by its hash; the tests go by it

parts.toml says which pieces there are, and what each .sc is made of. renders-3d is
private and is looked for in RENDERS_3D (default ../renders-3d), and FreeCAD, which reads
a STEP, in FREECAD. It needs besides:

    tools/get_cad.sh; pip install -r tools/models/requirements.txt; and node with playwright

A piece is not brought if

- it is a whole one and parts.toml does not say it may be;
- its .sc is not what is seen: each point of it within 0.15 mm of the GLB (or the `within`
  of its body), and each point of the GLB inside it or as near. A skin has shallower
  openings than the GLB: 95 % of it has to be that near, and its size the same;
- a body does not cut its own hollow out of a block, exact to 0.1 %: SolidCraft refuses
  some shapes that FreeCAD takes, and it is seen only on using them;
- it is a skin and something inside shows: a face of the .sc that no straight line from
  outside reaches. No .sc has a closed hollow, nor the name of a part or a file of renders-3d.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import tomllib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
EMU = HERE.parents[1]
MODELS, LIBRARY, RECORD = EMU / "web/models", EMU / "library", EMU / "web/models/from.json"
RENDERS = pathlib.Path(os.environ.get("RENDERS_3D", EMU.parent / "renders-3d")).expanduser().resolve()
FREECAD = os.environ.get("FREECAD", "/Applications/FreeCAD.app/Contents/Resources/bin/freecadcmd")
PARTS = tomllib.loads((HERE / "parts.toml").read_text())

WITHIN_MM = 0.15
TOUCHING_MM = 0.1
GAP_MM = 0.6
SUNK_MM = 1.6
CORNER_MM = 0.1
SAME_SKIN = 0.95
CHORD_MM = 0.01
SAME_MM = 0.002
TREAD_MM = 0.05
ROWS = 120
POINTS = 1500
WAYS = 400
READ = ("round", "screw", "stub", "nut", "drawn", "blocks", "rolled", "mesh", "socket")


def stop(why):
    raise SystemExit(f"take: {why}")


def digest(*files):
    h = hashlib.sha256()
    for f in files:
        h.update(f.read_bytes() if isinstance(f, pathlib.Path) else json.dumps(f, sort_keys=True).encode())
    return h.hexdigest()[:16]


def sheet_of(piece):
    found = list(RENDERS.glob(f"assets/*/{piece}.toml"))
    if len(found) != 1:
        stop(f"{len(found)} sheets of {piece} in {RENDERS} (RENDERS_3D=... says where renders-3d is)")
    return found[0]


def part_file(piece):
    """The .sc of the part whose model it is."""
    found = [p for p in sorted(LIBRARY.glob("*.json")) if json.loads(p.read_text()).get("model") == f"{piece}.glb"]
    if len(found) != 1:
        stop(f"{len(found)} parts in library/ have the model {piece}.glb: write its .json first")
    return found[0].with_suffix(".sc")


def steps(sheet, names):
    """The STEPs of a sheet that have one of those parts, and of the pieces it is assembled from."""
    spec, out = tomllib.loads(sheet.read_text()), []
    if names & {p["name"] for p in spec.get("parts", [])}:
        out += [RENDERS / s["step"] for s in spec.get("sources", [])]
    for piece in spec.get("components", []):
        out += steps((RENDERS / piece["blend"]).with_suffix(".toml"), names)
    return out


def sources(piece):
    """{what it is here: the hash of what it is made from}, as renders-3d is now."""
    sheet, bodies = sheet_of(piece), PARTS[piece].get("body")
    out = {what: digest(sheet.with_suffix(f".{what}")) for what in ("glb", "pins.json")}
    if bodies:
        out["step"] = digest(bodies, *steps(sheet, {p for b in bodies.values() for p in b.get("parts", [])}))
    return out


def nodes(glb):
    data = glb.read_bytes()
    about = json.loads(data[20:20 + struct.unpack_from("<I", data, 12)[0]])
    return {n.get("name", "") for n in about["nodes"]}


def allowed(piece):
    """A whole model goes only if parts.toml says so. A skin is filled with black: with no FILL it is none."""
    if PARTS[piece].get("whole"):
        return
    sheet = sheet_of(piece)
    if not tomllib.loads(sheet.read_text())["web"].get("skin") or "FILL" not in nodes(sheet.with_suffix(".glb")):
        stop(f"{piece}.glb is not its skin alone: it shows how it is made inside, and this repository is public")


# --- the .sc ------------------------------------------------------------------


def seen(glb):
    """The parts of the model in mm, in the frame of the .sc: Z up, and glTF has Y."""
    import numpy as np
    import trimesh
    scene, parts = trimesh.load(glb), {}
    for node in scene.graph.nodes_geometry:
        at, name = scene.graph[node]
        if name == "FILL":
            continue
        mesh = scene.geometry[name].copy()
        mesh.apply_transform(at)
        v = mesh.vertices * 1000
        parts[node] = trimesh.Trimesh(np.c_[v[:, 0], -v[:, 2], v[:, 1]], mesh.faces, process=False)
    return parts


def lines(mesh, axis, height, up, beyond=float("-inf")):
    """What a plane across @axis cuts of it: lines of points, with their places along @up,
    of which the first is past @beyond."""
    import numpy as np
    import trimesh
    normal, origin = np.eye(3)[axis], np.zeros(3)
    origin[axis] = height
    left = trimesh.intersections.mesh_plane(mesh, normal, origin)[:, :, up]
    left = left[left[:, :, 0].max(axis=1) > beyond]
    for a, b in ((0, 1), (1, 0)):
        out = np.flatnonzero(left[:, a, 0] < beyond)
        p, q = left[out, a], left[out, b]
        left[out, a] = p + (q - p) * ((beyond - p[:, 0]) / (q[:, 0] - p[:, 0]))[:, None]
    left = left[np.linalg.norm(left[:, 0] - left[:, 1], axis=1) > 0]
    out = []
    while len(left):
        line, left = [left[0, 0], left[0, 1]], left[1:]
        for end in (-1, 0):
            while len(left):
                off = np.linalg.norm(left - line[end], axis=2)
                i, k = np.unravel_index(off.argmin(), off.shape)
                if off[i, k] > SAME_MM:
                    break
                line.insert(len(line) if end else 0, left[i, 1 - k])
                left = np.delete(left, i, axis=0)
        out.append(np.array(line))
    return out


def thinned(line, by=CHORD_MM):
    """The same line with no point that it can do without."""
    import numpy as np
    if len(line) < 3:
        return line
    way = line[-1] - line[0]
    if (size := np.linalg.norm(way)) < SAME_MM:
        off = np.linalg.norm(line - line[0], axis=1)
    else:
        off = np.abs((line[:, 0] - line[0, 0]) * way[1] - (line[:, 1] - line[0, 1]) * way[0]) / size
    k = int(off.argmax())
    return np.r_[thinned(line[: k + 1], by)[:-1], thinned(line[k:], by)] if off[k] > by else line[[0, -1]]


def widest(found):
    import numpy as np
    return max(found, key=lambda line: np.ptp(line, axis=0).prod())


def shut(mesh, axis, on=0.0):
    """A @mesh with its openings shut, and no more points than its shape needs. An opening that is
    flat has its lid there, and one that is not, or with @on, past its rim along @axis."""
    import manifold3d
    import numpy as np
    import trimesh
    points, faces, middle = mesh.vertices.copy(), mesh.faces.tolist(), mesh.centroid[axis]
    edges = mesh.edges[trimesh.grouping.group_rows(mesh.edges_sorted, require_count=1)]
    after = {int(b): int(a) for a, b in edges}
    while after:
        rim = [next(iter(after))]
        while (to := after.pop(rim[-1], None)) is not None and to != rim[0]:
            rim.append(to)
        if on:
            # clear of the skin that it is cut from: level with it, it leaves slivers
            points[rim, axis] += math.copysign(2 * CHORD_MM, points[rim, axis].mean() - middle)
        at = points[rim]
        if on or np.ptp(at, axis=0).min() > SAME_MM:
            past = at.copy()
            past[:, axis] = at[:, axis].max() + on if at[:, axis].mean() > middle else at[:, axis].min() - on
            # what is already in that plane goes no further
            new = [old if abs(q[axis] - p[axis]) < 1e-9 else len(points) + i for i, (old, p, q) in enumerate(zip(rim, at, past))]
            points = np.r_[points, past]
            # and a rim that goes straight that way gets there at one point
            first = {}
            new = [first.setdefault(tuple(points[i].round(4)), i) for i in new]
            for a, b, c, d in zip(rim, rim[1:] + rim[:1], new[1:] + new[:1], new):
                faces += [f for f in ([a, b, c], [a, c, d]) if len(set(f)) == 3]
            rim = [i for i, before in zip(new, new[-1:] + new[:-1]) if i != before]
        across = int(np.ptp(points[rim], axis=0).argmin())
        flat = points[rim][:, [(across + 1) % 3, (across + 2) % 3]]
        x, y = flat.T
        turn = 1 if x @ np.roll(y, -1) > y @ np.roll(x, -1) else -1
        lid = manifold3d.triangulate([flat[::turn]])
        faces += np.array(rim)[::turn][lid][:, ::turn].tolist()
    closed = trimesh.Trimesh(points, faces, process=False)
    if not closed.is_watertight:
        stop("a part taken flat by flat could not be closed")
    trimesh.repair.fix_normals(closed)
    if len(edges):
        skin = manifold3d.Mesh(closed.vertices.astype("f4"), closed.faces.astype("u4"))
        few = manifold3d.Manifold(skin).simplify(CHORD_MM).to_mesh()
        closed = trimesh.Trimesh(few.vert_properties.astype(float).round(5), few.tri_verts)
    return [closed.vertices.tolist(), closed.faces.tolist()]


def recess(mesh, axis):
    """What a driver goes in, of a screw's head: closed, and out past the head."""
    import numpy as np
    import trimesh
    deep = np.flatnonzero((far(mesh.convex_hull, mesh.vertices)[mesh.faces] > CHORD_MM).any(axis=1))
    for part in mesh.submesh([deep], append=True, repair=False).split(only_watertight=False):
        rim = part.vertices[np.unique(part.edges[trimesh.grouping.group_rows(part.edges_sorted, require_count=1)])]
        if far(mesh.convex_hull, rim).max() < CHORD_MM:
            return shut(part, axis, 1.0)
    stop("a part taken as `screw` has no recess")


def socket(mesh, at):
    """A socket as what is seen in it, and the room that it needs: both closed."""
    import manifold3d
    import numpy as np
    import trimesh
    z = np.array(at["looks"]) / np.linalg.norm(at["looks"])
    x = np.array([1.0, 0, 0])
    turn = np.stack([x, np.cross(z, x), z])
    mesh = trimesh.Trimesh((mesh.vertices @ turn.T).round(4), mesh.faces)

    def drawn(height, low, high, grown=0.0, tongue=False):
        found = lines(mesh, 2, height, [0, 1])
        line = widest(found)
        if tongue:
            line = widest([one for one in found if one is not line])
        a, b = line.T
        line = line if a @ np.roll(b, -1) > b @ np.roll(a, -1) else line[::-1]
        # without what is thinner than twice CORNER_MM: the seam of its sheet
        outline = manifold3d.CrossSection(thinned(line)[:-1]).offset(-CORNER_MM).offset(CORNER_MM).simplify(CORNER_MM if tongue else CHORD_MM)
        if grown:
            outline = outline.offset(grown, manifold3d.JoinType.Round).simplify(CHORD_MM)
        return outline.extrude(high - low).translate([0, 0, low])

    # up to the wall that it looks through, with no gap to see inside by
    front, floor = float(mesh.bounds[1, 2]) + at["gap"], at["floor"]
    room = drawn(at["room"], floor, front + 1)
    hole = drawn(at["room"], floor - 0.5, front + 3, at["wall"] - CORNER_MM)
    body = drawn(at["room"], floor - 1, front, at["wall"]) - room
    for cut, high in at["tongue"]:
        body += drawn(cut, floor - 0.5, high, tongue=True)
    out = []
    for solid in (body, hole):
        # to the last figure: turned, a wall of two triangles is flat only so
        skin = solid.simplify(SAME_MM).to_mesh64()
        out.append([(skin.vert_properties @ turn).tolist(), skin.tri_verts.tolist()])
    return [{"mesh": out[0], "recess": out[1]}]


def read(how, mesh, holes=None, at=None):
    """The shape of a part that is in no STEP, from what is seen of it: what close.py makes a solid of.

    round    turned: the outline that half a plane through its axis cuts
    stub     the same, of what it would be with its hollows filled
    screw    a stub, with the recess for its driver cut in it, flat by flat
    nut      round through a corner, with its flats
    drawn    drawn out along its shortest side: the outline that it has halfway
    blocks   each loose piece, a block
    mesh     itself, flat by flat, shut where it is open
    socket   what a plug goes in: @at, where it looks, its floor, and up to where each outline
             goes that a plane cuts of it, of its room first and then of its tongue
    rolled   round, and its outside what reaches furthest at each height: a tread, as the ring it rolls on
    """
    import numpy as np
    import trimesh
    if how == "socket":
        return socket(mesh, at)
    if how == "mesh":
        mesh = trimesh.Trimesh(mesh.vertices.round(3), mesh.faces)
        mesh.update_faces(mesh.nondegenerate_faces())
        return [{"mesh": shut(m, int(np.ptp(m.bounds, axis=0).argmin()))} for m in mesh.split(only_watertight=False)]
    mesh = trimesh.Trimesh(mesh.vertices.round(4), mesh.faces)
    lo, hi = mesh.bounds
    size, middle = hi - lo, (lo + hi) / 2
    if how == "blocks":
        return [{"box": np.c_[m.bounds[0], m.bounds[1]].ravel().round(4).tolist()} for m in mesh.split(only_watertight=False)]
    if how == "drawn":
        axis = int(size.argmin())
        found = lines(mesh, axis, middle[axis], [k for k in range(3) if k != axis])
        line = widest(found)
        out = {"prism": [axis, float(lo[axis]), float(hi[axis]), thinned(line)[:-1].round(4).tolist()]}
        if holes:
            out["holes"] = []
            for hole in (h for h in found if h is not line and np.ptp(h, axis=0).min() >= holes):
                at = (hole.min(axis=0) + hole.max(axis=0)) / 2
                r = np.linalg.norm(hole - at, axis=1)
                # a round one, or its outline
                out["holes"].append([*at.round(4).tolist(), round(float(r.max()), 4)] if np.ptp(r) < 0.03 else thinned(hole)[:-1].round(4).tolist())
        return [out]
    # the axis is that round which the other two sides are most alike,
    # and in a hexagon one is 1.155 times the other
    sides = [sorted((size[(k + 1) % 3], size[(k + 2) % 3])) for k in range(3)]
    axis = int(np.argmin([abs(b / a - (2 / 3**0.5 if how == "nut" else 1)) for a, b in sides]))
    side, other = (axis + 1) % 3, (axis + 2) % 3
    if how == "rolled":
        line = widest(lines(mesh, other, middle[other] + 1e-3, [side, axis], middle[side])) - [middle[side], 0]
        rows = np.linspace(line[:, 1].min(), line[:, 1].max(), ROWS)[1:-1]
        reach = [max(np.hypot(*(p - middle[[side, other]]).T).max() for p in lines(mesh, axis, h, [side, other])) for h in rows]
        # the way from its lowest point to its highest that is not outside
        line = np.roll(line[:-1], -int(line[:-1, 1].argmin()), axis=0)
        top = int(line[:, 1].argmax())
        ways = line[: top + 1], np.r_[line[top:], line[:1]][::-1]
        within = min(ways, key=lambda w: w[:, 0].mean())
        line = np.r_[thinned(within), thinned(np.c_[reach, rows][::-1], TREAD_MM)]
    elif how == "round":
        line = widest(lines(mesh, other, middle[other] + 1e-3, [side, axis], middle[side]))
        line = thinned(np.c_[np.maximum(line[:, 0] - middle[side], 0), line[:, 1]])
    elif how == "nut":
        # through the corner that is furthest from its axis
        full = mesh.convex_hull
        r = mesh.vertices[:, [side, other]] - middle[[side, other]]
        way = r[np.hypot(*r.T).argmax()]
        turned = mesh.copy()
        turned.vertices[:, [side, other]] = np.c_[r @ way, r @ [-way[1], way[0]]] / np.hypot(*way)
        found = lines(turned, other, 1e-4, [side, axis], 0)
        line = thinned(widest(found))
        # and the collar that goes with it, which is another skin
        more = [thinned(one) for one in found if np.ptp(one[:, 1]) > CORNER_MM and one[:, 0].max() < line[:, 0].max() - CORNER_MM]
    else:
        full = mesh.convex_hull
        r = np.hypot(full.vertices[:, side] - middle[side], full.vertices[:, other] - middle[other])
        both = np.r_[np.c_[r, full.vertices[:, axis]], np.c_[-r, full.vertices[:, axis]]]
        line = both[trimesh.convex.ConvexHull(both).vertices]
        line = line[line[:, 0] > SAME_MM]
        start = int(np.argmin(line[:, 1]))
        line = thinned(np.roll(line, -start, axis=0))
    if how == "nut":
        # its corners touch the round one: that goes on a little past them, as it was going
        top = np.flatnonzero(line[:, 0] > line[:, 0].max() - CHORD_MM)
        a, b = int(top[0]), int(top[-1])
        line[a], line[b] = line[a] + (line[a] - line[a - 1]) * 0.05, line[b] + (line[b] - line[b + 1]) * 0.05
    out = [{"lathe": [axis, float(middle[side]), float(middle[other]), line.round(4).tolist()]}]
    if how == "rolled":
        out[0]["ring"] = True
    if how == "screw":
        out[0]["recess"] = recess(mesh, axis)
    if how == "nut":
        line = widest(lines(full, axis, middle[axis], [k for k in range(3) if k != axis]))
        out += [{"lathe": [axis, float(middle[side]), float(middle[other]), one.round(4).tolist()]} for one in more]
        out[0]["flats"] = [axis, float(lo[axis]), float(hi[axis]), thinned(line)[:-1].round(4).tolist()]
    return out


def drawing(data, about, texture):
    """What most of a picture is: of a board, its mask."""
    import io
    import numpy as np
    from PIL import Image
    view = about["bufferViews"][about["images"][about["textures"][texture["index"]]["source"]]["bufferView"]]
    begin = 28 + struct.unpack("<I", data[12:16])[0] + view.get("byteOffset", 0)
    picture = Image.open(io.BytesIO(data[begin : begin + view["byteLength"]])).convert("RGB")
    return (np.median(np.asarray(picture).reshape(-1, 3), axis=0) / 255).tolist()


def colours(glb):
    """What each part of the model is seen as: {its name: what appearance.assign takes}."""
    data = glb.read_bytes()
    about, out = json.loads(data[20 : 20 + struct.unpack("<I", data[12:16])[0]]), {}
    for node in about["nodes"]:
        if "mesh" not in node:
            continue
        of = [about["materials"][p["material"]].get("pbrMetallicRoughness", {}) for p in about["meshes"][node["mesh"]]["primitives"]]
        # one of several materials is several parts, as trimesh reads it too
        names = {node["name"]: of[0]} | ({f"{node['name']}_{i}": look for i, look in enumerate(of, 1)} if of[1:] else {})
        for name, look in names.items():
            light = drawing(data, about, look["baseColorTexture"]) if "baseColorTexture" in look else [c * 12.92 if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055 for c in look.get("baseColorFactor", [1, 1, 1])[:3]]
            out[name] = {"color": "#" + "".join(f"{round(c * 255):02x}" for c in light)}
            # with a drawing of what is metal, as a board has, the part as a whole is not
            if look.get("metallicFactor", 1) > 0.5 and "metallicRoughnessTexture" not in look:
                out[name]["pbr"] = {"metallic": 1, "roughness": max(look.get("roughnessFactor", 1), 0.3), "dielectric_ior": 1.5}
    return out


def far(mesh, at):
    """How far each point is from the skin of @mesh: a few at a time, to spare the memory."""
    import numpy as np
    import trimesh
    if not len(at):
        return np.zeros(0)
    return np.concatenate([trimesh.proximity.closest_point(mesh, p)[1] for p in np.array_split(at, len(at) // 100 + 1)])


def rays(mesh):
    from trimesh.ray.ray_pyembree import RayMeshIntersector
    return RayMeshIntersector(mesh)


def inside(mesh, at):
    """Whether each point is in the closed @mesh: what a slanted line from it goes through."""
    import numpy as np
    way = np.array([0.0137, -0.0291, 1.0])
    lines = rays(mesh).intersects_id(at, np.tile(way / np.linalg.norm(way), (len(at), 1)), multiple_hits=True)[1]
    return np.bincount(lines, minlength=len(at)) % 2 == 1


def hidden(mesh, at, out, above=True):
    """Whether no straight line from outside reaches each point, which looks towards @out."""
    import numpy as np
    k = np.arange(WAYS) + 0.5
    z, turn = 1 - 2 * k / WAYS, k * np.pi * (1 + 5**0.5)
    ways = np.c_[np.sqrt(1 - z * z) * np.cos(turn), np.sqrt(1 - z * z) * np.sin(turn), z]
    line, answer = rays(mesh), np.ones(len(at), bool)
    for way in ways:
        ask = np.flatnonzero(answer & (out @ way > 0.01))
        if len(ask):
            answer[ask[~line.intersects_any(at[ask] + out[ask] * 1e-3, np.tile(way, (len(ask), 1)))]] = False
    # at the foot of a step of less than CORNER_MM, or in a groove of twice that, no way may be
    # open, and nothing is inside there
    if above and (left := np.flatnonzero(answer)).size:
        # nor is one that is already in the wall beside it, being on the edge
        answer[left[inside(mesh, at[left] + out[left] * 1e-3)]] = False
        if not (left := np.flatnonzero(answer)).size:
            return answer
        free = line.intersects_location(at[left] + out[left] * 1e-3, out[left], multiple_hits=False)
        room = np.full(len(left), np.inf)
        room[free[1]] = np.linalg.norm(free[0] - at[left][free[1]], axis=1)
        answer[left[room <= 2 * CORNER_MM]] = False
        left = left[room > 2 * CORNER_MM]
        answer[left] = hidden(mesh, at[left] + out[left] * CORNER_MM, out[left], above=False)
    return answer


def solid(piece, meshes, bodies):
    """Of a skin, nothing but the outside: neither in a body by itself, nor in what they shut in together."""
    import numpy as np
    import trimesh
    whole = trimesh.util.concatenate(meshes)
    for i, (name, mesh) in enumerate(zip(bodies, meshes)):
        p, face = trimesh.sample.sample_surface(mesh, POINTS * 10, seed=2)
        out = mesh.face_normals[face]
        shut = hidden(mesh, p, out)
        if rest := meshes[:i] + meshes[i + 1:]:
            more = np.flatnonzero(hidden(whole, p, out) & ~shut)[::5]
            # beside another it is only the gap between the two
            shut[more[far(trimesh.util.concatenate(rest), p[more]) > GAP_MM]] = True
        if shut.any():
            where = "; ".join(str(q.round(1).tolist()) for q in p[shut][:5])
            stop(f"{piece}: {name} shows what is inside, at {shut.mean():.2%} of it, near {where}")


def tried(piece, meshes, model, bodies):
    """The .sc against what is seen, both ways."""
    import numpy as np
    import trimesh
    whole, skin = trimesh.util.concatenate(meshes), not PARTS[piece].get("whole")
    ours, off, may = [], [], []
    for body, mesh in zip(bodies.values(), meshes):
        p, face = trimesh.sample.sample_surface(mesh, POINTS, seed=1)
        # the floor of a hollow that another body covers is not seen in either
        rest = [m for m in meshes if m is not mesh]
        free = far(trimesh.util.concatenate(rest), p) > TOUCHING_MM if rest else np.ones(len(p), bool)
        p = p[free & ~hidden(whole, p, mesh.face_normals[face])] if skin else p[free]
        ours.append(p)
        off.append(far(model, p))
        may.append(np.full(len(p), body.get("within", WITHIN_MM)))
    ours, off, may = np.concatenate(ours), np.concatenate(off), np.concatenate(may)
    theirs = trimesh.sample.sample_surface(model, POINTS, seed=1)[0]
    out = theirs[~np.any([inside(m, theirs) for m in meshes], axis=0)]
    left, near = far(whole, out), (off <= may).mean()
    print(f"[take] {piece}: from the .sc to what is seen, {off.mean():.3f} mm on average and {off.max():.2f} at most, "
          f"{near:.1%} of it as near as it must; what is seen sticks out {left.max(initial=0):.2f} at most")
    if skin:
        # its openings are shallower than those that are seen: not all of it can be near, but its size is the same
        if (bigger := np.abs(whole.bounds - model.bounds).max()) > WITHIN_MM or near < SAME_SKIN:
            stop(f"{piece}: its .sc is not what is seen: {near:.1%} of it is, and its size is {bigger:.2f} mm away")
        may, allow = np.full(len(off), SUNK_MM), SUNK_MM
    else:
        allow = WITHIN_MM
    for what, d, p, most in ((".sc", off, ours, may), (".glb", left, out, allow)):
        if len(d) and (over := d - most).max() > 0:
            d, p = d[over > 0], p[over > 0]
            stop(f"{piece}: {len(d)} points of its {what} are away from the other, one {d.max():.2f} mm, near {p[d.argmax()].round(1).tolist()}")


def cuts(piece, design, there):
    import numpy as np
    for body, was in there.items():
        lo, hi = np.array(was["bbox"]["min"]) - 2, np.array(was["bbox"]["max"]) + 2
        size, block = [float(s) for s in hi - lo], f"Block of {body}"
        design.call("solid.box", corner=[float(c) for c in lo], length=size[0], width=size[1], height=size[2],
                    operation="new", body_name=block)
        try:
            design.call("solid.combine", target=block, tools=[body], operation="cut", keep_tools=True, name=f"Hollow of {body}")
        except Exception as why:
            stop(f"{piece}: {body} cuts nothing in SolidCraft: {why}")
        left = next(b for b in design.inspect_design(measure=True, sketches=False)["bodies"] if b["name"] == block)
        hollow = float(np.prod(size)) - left["volume_mm3"]
        if abs(hollow - was["volume_mm3"]) > 0.001 * was["volume_mm3"]:
            stop(f"{piece}: the hollow of {body} is {hollow:.1f} mm3 and it has {was['volume_mm3']:.1f}")


def says_nothing(piece, file, sheet):
    """No name of a part of the sheet, nor of a file of renders-3d, is left in the .sc."""
    spec = tomllib.loads(sheet.read_text())
    names = {p["name"] for k in ("parts", "components") for p in spec.get(k, []) if "name" in p and "_" in p["name"]}
    names |= {pathlib.Path(s["step"]).name for s in spec.get("sources", [])} | {str(RENDERS)}
    with zipfile.ZipFile(file) as z:
        text = b"\n".join(z.read(f) for f in z.namelist())
    if told := [n for n in sorted(names) if n.encode() in text]:
        stop(f"{piece}: its .sc says {', '.join(told)}")


def with_shapes(bodies, model, palette):
    """The bodies of parts.toml with what they take from the GLB, and what each is seen as."""
    out = {}
    for name, body in bodies.items():
        out[name] = body = {**body, "add": list(body.get("add", []))}
        for i, spec in enumerate(body["add"]):
            if how := next((h for h in READ if h in spec), None):
                shapes = read(how, model[spec[how]], spec.get("holes"), spec.get("at"))
                if into := spec.get("into"):
                    if how == "drawn":
                        shapes[0]["prism"][1] -= into
                    elif how == "blocks":
                        for shape in shapes:
                            shape["box"][4] -= into
                    else:
                        shapes[0]["into"] = into
                body["add"][i] = {"seen": shapes, "look": spec[how]}
        if "look" not in body:
            body["look"] = body["parts"][0] if body.get("parts") else body["add"][0]["look"]
        if "color" in body:
            # its plastic lets the light through, which a .sc does not say
            like = palette[body["look"]]
            for part in (p for p in body["parts"] if palette[p] == like):
                palette[part] = {"color": body["color"]}
    return out


def measured(piece, sheet, bodies, made):
    """Its .sc, tried."""
    import solidcraft
    import trimesh
    model, palette = seen(sheet.with_suffix(".glb")), colours(sheet.with_suffix(".glb"))
    bodies = with_shapes(bodies, model, palette)
    job = {"renders": str(RENDERS), "sheet": str(sheet), "bodies": bodies, "out": str(made), "seen": palette}
    (made / "job.json").write_text(json.dumps(job))
    run = subprocess.run([FREECAD, str(HERE / "close.py")], capture_output=True, text=True,
                         env={**os.environ, "KODE_CLOSE_JOB": str(made / "job.json")})
    print("\n".join(l[l.index("close:"):] for l in run.stdout.splitlines() if "close:" in l), flush=True)
    if missing := [b for b in bodies if not (made / f"{b}.step").is_file()]:
        stop(f"{piece}: FreeCAD left no {', '.join(missing)}\n{run.stderr[-600:]}")
    # Once through a STEP of its own: a curve that FreeCAD writes within its tolerance and not
    # within SolidCraft's (1e-11 mm in the motor's gearbox) goes in, and then cuts nothing.
    for body in bodies:
        with solidcraft.headless(allow_paths=[str(made)]) as design:
            design.call("file.insert_step", path=str(made / f"{body}.step"), name=body)
            design.call("file.export", path=str(made / f"{body}.own.step"),
                        bodies=[b["name"] for b in design.inspect_design()["bodies"]])
    file, meshes = made / f"{piece}.sc", []
    faces = json.loads((made / "looks.json").read_text())
    with solidcraft.headless(allow_paths=[str(made)]) as design:
        for body in bodies:
            design.call("file.insert_step", path=str(made / f"{body}.own.step"), name=body)
        there = {b["name"]: b for b in design.inspect_design(measure=True, sketches=False)["bodies"]}
        if set(there) != set(bodies):
            stop(f"{piece}: its bodies are {sorted(there)} and not {sorted(bodies)}")
        if open_ones := [b for b in there if not there[b]["closed"]]:
            stop(f"{piece}: SolidCraft left faces of {', '.join(open_ones)} out")
        for body, spec in bodies.items():
            design.call("appearance.assign", bodies=[body], **palette[spec["look"]])
            for part, points in faces[body].items():
                design.call("appearance.assign", body=body, faces=points, **palette[part])
            design.call("file.export", path=str(made / f"{body}.stl"), bodies=[body], chord=CHORD_MM)
            meshes.append(trimesh.load(made / f"{body}.stl"))
        design.call("file.save", path=str(file), cache_level=9)
        if not PARTS[piece].get("whole"):
            solid(piece, meshes, bodies)
        tried(piece, meshes, trimesh.util.concatenate([m for n, m in model.items() if n not in PARTS[piece].get("without", [])]), bodies)
        says_nothing(piece, file, sheet)
        cuts(piece, design, there)
    return file


# --- each piece ---------------------------------------------------------------


def write(piece, came):
    known = json.loads(RECORD.read_text()) if RECORD.is_file() else {}
    known[piece] = came
    RECORD.write_text(json.dumps(known, indent=1, sort_keys=True) + "\n")


def take(piece):
    begun, sheet, about = time.time(), sheet_of(piece), PARTS[piece]
    allowed(piece)
    came, file = sources(piece), None
    with tempfile.TemporaryDirectory() as folder:
        if about.get("body"):
            file = part_file(piece)
            shutil.copyfile(measured(piece, sheet, about["body"], pathlib.Path(folder).resolve()), file)
            came["sc"] = digest(file)
    for what in ("glb", "pins.json"):
        shutil.copyfile(sheet.with_suffix(f".{what}"), MODELS / f"{piece}.{what}")
    write(piece, came)
    if not about.get("bare"):
        subprocess.run(["node", str(HERE / "shade.mjs"), piece], check=True)
        came["shade"] = came["glb"]
    if about.get("boards"):
        subprocess.run([sys.executable, str(HERE / "pack_boards.py"), piece], check=True)
        came["astc"] = came["glb"]
    write(piece, came)
    print(f"[take] {piece}: brought{f', and {file.name} of {file.stat().st_size / 1e6:.2f} MB' if file else ''}, in {time.time() - begun:.0f} s")


def check(pieces):
    known = json.loads(RECORD.read_text())
    old = []
    for piece in pieces:
        now, was = sources(piece), known.get(piece, {})
        old += [f"{piece}: its {what} is another in renders-3d, or in parts.toml" for what in now if now[what] != was.get(what)]
    if old:
        stop("old here:\n  " + "\n  ".join(old))
    print(f"[take] {len(pieces)} pieces, all of what renders-3d has now")


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("pieces", nargs="*", metavar="PIECE", help=", ".join(PARTS))
    ask.add_argument("--all", action="store_true")
    ask.add_argument("--check", action="store_true")
    said = ask.parse_args()
    if strange := set(said.pieces) - set(PARTS):
        stop(f"{', '.join(strange)}? parts.toml has {', '.join(PARTS)}")
    pieces = said.pieces or (list(PARTS) if said.all or said.check else stop("which piece? Or --all"))
    if said.check:
        check(pieces)
        return
    for piece in pieces:
        take(piece)


if __name__ == "__main__":
    main()
