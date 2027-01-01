"""The outside of a part as closed solids, from its STEP; take.py runs it inside FreeCAD.

What a design touches is the outside, and what is inside is slow to measure and,
of Kode's housings, nobody's business. So each body of a part in parts.toml is one
solid with nothing in it:

    parts    the parts of renders-3d's sheet that make it, joined; its plates too
    steps    the first solid of a STEP of renders-3d that is in no sheet
    cables   the sheet's cables that go in it
    fill     solids, in mm, that take the room behind the walls
    keep     what of that room they leave: a hole that goes right through
    add      the same, for what is outside and the STEP does not have
    above    nothing under that Z stays
    tight    small faces that do not reach their edges, made anew: see `tight`
    beside   a body before it, which keeps the room that both would take

A solid is `box` = [x0, x1, y0, y1, z0, z1], `plate` = the same and the radius of
its corners, `rod` = [x, y, z, x, y, z, r], `along` = [x0, x1, [[y, z], ...]], an
outline drawn out along X, or `up` = [z0, z1, [[x, y], ...]], one along Z.

What renders-3d has with no STEP is not drawn here either: `round`, `stub`, `nut`,
`drawn`, `blocks` or `rolled` = the part of the GLB that its shape is read off (`read`
in take.py says how). With `into` it goes on that far, in mm, behind what is seen of
it (`drawn`, towards its low end).

It writes <out>/<Body>.step, each with its one solid, in the frame of the model, and
<out>/looks.json: of each body, a point on each face that is not seen as the rest.
"""
import json
import math
import os
import pathlib
import tomllib

import FreeCAD as App
import Part

MATCH_MM = 0.5
SPECK_MM = 0.005
LOOSE_MM = 0.0075
JOB = json.loads(os.environ["KODE_CLOSE_JOB"])
RENDERS = pathlib.Path(JOB["renders"])


def stop(why):
    """FreeCAD swallows the message of a SystemExit, and what was printed before it."""
    print(f"close: {why}", flush=True)
    os._exit(1)


def centre(solid):
    b = solid.BoundBox
    return (b.XMin + b.XMax) / 2, (b.YMin + b.YMax) / 2, (b.ZMin + b.ZMax) / 2


def placed(shape, at):
    """@shape where the sheet puts it: `origin`, and where its axes point."""
    if "origin" not in at:
        return shape
    x, y, z, o = at["x"], at["y"], at["z"], at["origin"]
    m = App.Matrix(x[0], y[0], z[0], o[0], x[1], y[1], z[1], o[1], x[2], y[2], z[2], o[2], 0, 0, 0, 1)
    return shape.transformed(m)


def model_frame(sheet):
    """From the frame of a product's STEP to that of its model (step_frame in renders-3d's build_product.py)."""
    if sheet.get("build", "build_product") != "build_product":
        return App.Matrix()
    if "pose" not in sheet:
        return App.Matrix(1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1)
    up, front = (App.Vector(*sheet["pose"][k]).normalize() for k in ("up", "front"))
    back = (up * front.dot(up) - front).normalize()
    r = back.cross(up)
    return App.Matrix(r.x, r.y, r.z, 0, back.x, back.y, back.z, 0, up.x, up.y, up.z, 0, 0, 0, 0, 1)


def solids(sheet, wanted):
    """{name of the part: its solid}, by its centre, as renders-3d's split_step.py finds them."""
    out = {}
    for piece in sheet.get("components", []):
        inner = tomllib.loads((RENDERS / piece["blend"]).with_suffix(".toml").read_text())
        if wanted & {p["name"] for p in inner.get("parts", [])}:
            out |= {name: placed(s, piece) for name, s in solids(inner, wanted).items()}
    named = [p for p in sheet.get("parts", []) if "center" in p]
    if not wanted & {p["name"] for p in named}:
        return out
    found = []
    for source in sheet["sources"]:
        shape = Part.Shape()
        shape.read(str(RENDERS / source["step"]))
        found += [placed(s, source) for s in shape.Solids]
    used, turn = set(), model_frame(sheet)
    for part in named:
        off = [math.dist(centre(s), part["center"]) for s in found]
        # two with one centre, a ring in another, go in the order of the sheet
        best = min((i for i in range(len(found)) if i not in used), key=off.__getitem__)
        used.add(best)
        if part["name"] in wanted:
            if off[best] > MATCH_MM:
                stop(f"no solid for {part['name']} (the nearest is {off[best]:.2f} mm away)")
            out[part["name"]] = mended(found[best]).transformed(turn)
    return out


def drawn_out(outline, by):
    return Part.Face(Part.makePolygon([App.Vector(*p) for p in outline + outline[:1]])).extrude(App.Vector(*by))


def plate(cfg, turn):
    """A sheet or a foam that the sheet gives by its outline (rounded_outline in build_product.py)."""
    (w0, w1), r = cfg["widths"], cfg["radius"]
    half = cfg["length"] / 2 - r
    side = math.atan2((w0 - w1) / 2, 2 * half)
    ax, ay, origin = (App.Vector(*cfg[k]) for k in ("x", "y", "origin"))
    ax.normalize(), ay.normalize()
    az = ax.cross(ay)

    def at(x, y, a):
        return origin + ax * (x + r * math.cos(a)) + ay * (y + r * math.sin(a)) + az * cfg.get("z", 0)

    corners = [(w1 / 2 - r, half, side, math.pi / 2), (r - w1 / 2, half, math.pi / 2, math.pi - side),
               (r - w0 / 2, -half, math.pi - side, 1.5 * math.pi), (w0 / 2 - r, -half, 1.5 * math.pi, 2 * math.pi + side)]
    edges = []
    for (x, y, a, b), after in zip(corners, corners[1:] + corners[:1]):
        edges += [Part.Arc(at(x, y, a), at(x, y, (a + b) / 2), at(x, y, b)).toShape(), Part.makeLine(at(x, y, b), at(*after[:3]))]
    return Part.Face(Part.Wire(edges)).extrude(az * cfg["thickness"]).transformed(turn)


def primitive(spec):
    (kind, n), = ((k, v) for k, v in spec.items() if k != "look")
    if kind == "seen":
        return Part.makeCompound([as_seen(shape) for shape in n])
    if kind in ("box", "plate"):
        x0, x1, y0, y1, z0, z1 = n[:6]
        body = Part.makeBox(x1 - x0, y1 - y0, z1 - z0, App.Vector(x0, y0, z0))
        upright = [e for e in body.Edges if abs(e.tangentAt(e.FirstParameter).z) > 0.99]
        return body.makeFillet(n[6], upright) if kind == "plate" else body
    if kind == "rod":
        a, b = App.Vector(*n[:3]), App.Vector(*n[3:6])
        return Part.makeCylinder(n[6], (b - a).Length, a, b - a)
    if kind == "up":
        return drawn_out([(x, y, n[0]) for x, y in n[2]], (0, 0, n[1] - n[0]))
    if kind == "along":
        return drawn_out([(n[0], y, z) for y, z in n[2]], (n[1] - n[0], 0, 0))
    stop(f"{kind}? See the top of close.py for what a solid may be")


def as_seen(shape):
    """A solid of what take.py read off the GLB (`read` there), of a part with no STEP."""
    def at(axis, height, side, other):
        out = [0, 0, 0]
        out[axis], out[(axis + 1) % 3], out[(axis + 2) % 3] = height, side, other
        return App.Vector(*out)

    def prism(axis, low, high, outline):
        up = [k for k in range(3) if k != axis]
        points = [[p[up.index(k)] if k != axis else low for k in range(3)] for p in outline]
        return drawn_out(points, [high - low if k == axis else 0 for k in range(3)])

    if "box" in shape:
        return primitive({"box": shape["box"]})
    if "prism" in shape:
        return prism(*shape["prism"])
    axis, side, other, line = shape["lathe"]
    if into := shape.get("into"):
        end = 0 if line[0][0] > line[-1][0] else -1
        on = [line[end][0], line[end][1] + math.copysign(into, line[end][1] - line[end - 1 if end else 1][1] or line[0][1] - line[-1][1])]
        line = [on, *line] if end == 0 else [*line, on]
    # out to its axis at both ends
    line = [[0 if r < 0.01 else r, h] for r, h in line]
    if not shape.get("ring"):
        line = [[0, line[0][1]]] * (line[0][0] > 0) + line + [[0, line[-1][1]]] * (line[-1][0] > 0)
    outline = Part.makePolygon([at(axis, h, side + r, other) for r, h in line + line[:1]])
    body = Part.Face(outline).revolve(at(axis, 0, side, other), at(axis, 1, 0, 0), 360)
    return body.common(prism(*shape["flats"])) if "flats" in shape else body


def wires(cable):
    """[(the part that it is seen as, its solid)] of each wire of a cable, along its path, with its bends."""
    if cable["start_apart"] != cable["end_apart"]:
        stop(f"the wires of {cable['name']} do not go side by side")
    names = [f"{cable['name']}_{c.upper()}" for c in cable["wires"]]
    out = []
    for i, name in enumerate(names):
        aside = App.Vector(*cable["start_apart"]) * (i - (len(names) - 1) / 2)
        out.append((name, wire([App.Vector(*p) + aside for p in cable["path"]], cable)))
    return out


def wire(at, cable):
    edges, start = [], at[0]
    for a, b, c in zip(at, at[1:], at[2:]):
        u, v = (a - b).normalize(), (c - b).normalize()
        half = u.getAngle(v) / 2
        back = cable["bend_radius"] / math.tan(half)
        middle = b + (u + v).normalize() * (cable["bend_radius"] / math.sin(half) - cable["bend_radius"])
        edges += [Part.makeLine(start, b + u * back), Part.Arc(b + u * back, middle, b + v * back).toShape()]
        start = b + v * back
    edges.append(Part.makeLine(start, at[-1]))
    around = Part.Wire(Part.makeCircle(cable["diameter"] / 2, at[0], at[1] - at[0]))
    return Part.Wire(edges).makePipeShell([around], True, False)


def mended(shape):
    """With no edge of a few micrometres, as the STEPs of Kode's housings have: SolidCraft
    leaves the faces beside them out."""
    whole = shape
    for _ in range(4):
        if all(e.Degenerated or e.Length > SPECK_MM for e in shape.Edges):
            break
        mend = Part.ShapeFix.Wireframe(shape)
        mend.Precision, mend.ModeDropSmallEdges = SPECK_MM, True
        mend.fixSmallEdges()
        mend.fixWireGaps()
        shape = mend.shape()
    # the point of a cone is an edge of nothing too, and without it there is no cone
    return shape if shape.isValid() or not whole.isValid() else whole


def on(face):
    """A point of it, away from its edges."""
    corners, triangles = face.tessellate(0.05)
    a, b, c = max(([corners[i] for i in t] for t in triangles), key=lambda t: (t[1] - t[0]).cross(t[2] - t[0]).Length)
    return face.distToShape(Part.Vertex((a + b + c) / 3))[1][0][0]


def looks(shape, spec, parts, cables):
    """{part of the GLB: points of the faces that came from it}, of what is not seen as the rest of the body."""
    seen = JOB["seen"]
    most = seen[spec["look"]]
    of = [(p, parts[p]) for p in spec.get("parts", [])]
    of += [(s["look"], primitive(s)) for s in spec.get("add", []) if "look" in s]
    of += [w for c in spec.get("cables", []) for w in wires(cables[c])]
    theirs = []
    for name, s in of:
        for face in s.Faces if seen[name] != most else []:
            room = face.BoundBox
            room.enlarge(SPECK_MM)
            theirs.append((name, face, room))
    out = {}
    for face in shape.Faces if theirs else []:
        point = on(face)
        for name, f, room in theirs:
            if room.isInside(point) and f.distToShape(Part.Vertex(point))[0] < SPECK_MM:
                out.setdefault(name, []).append([round(c, 5) for c in point])
                break
    return out


def off(face, edge):
    """How far an edge of a face is from its surface."""
    a, b = edge.ParameterRange
    along = [edge.valueAt(a + (b - a) * k / 6) for k in range(7)]
    return max((face.Surface.value(*face.Surface.parameter(p)) - p).Length for p in along)


def tight(solid):
    """With the small faces that do not reach their edges made anew from those edges:
    with a fillet that leaves 0.03 mm SolidCraft cuts nothing."""
    faces, loose = [], 0
    for face in solid.Faces:
        if face.Area < 5 and any(off(face, e) > LOOSE_MM for e in face.Edges if not e.Degenerated):
            face, loose = Part.makeFilledFace(face.OuterWire.OrderedEdges).Faces[0], loose + 1
        faces.append(face)
    if not loose:
        return solid
    shell = Part.makeShell(faces)
    shell.sewShape(1e-3)
    return Part.Solid(shell)


def differs(look, spec):
    return look is not None and JOB["seen"][look] != JOB["seen"][spec["look"]]


def closed(name, spec, parts, cables, before):
    fill = [primitive(s) for s in spec.get("fill", [])]
    for hole in spec.get("keep", []):
        fill = [f.cut(primitive(hole)) for f in fill]
    pieces = [(None, f) for f in fill] + [(s.get("look"), primitive(s)) for s in spec.get("add", [])]
    pieces += [(p, parts[p]) for p in spec.get("parts", [])] + [w for c in spec.get("cables", []) for w in wires(cables[c])]
    for step in spec.get("steps", []):
        shape = Part.Shape()
        shape.read(str(RENDERS / step))
        pieces.append((None, shape.Solids[0]))
    # what is seen as another part goes in last, once the faces that were one are one again:
    # a pin that is level with what is round it would be one face with it
    others = [s for look, s in pieces if differs(look, spec)]
    # one after another, what fills first: all at once, a housing lost pieces and was still "valid"
    first, *rest = [s for look, s in pieces if not differs(look, spec)]
    shape = first
    for piece in rest:
        shape = shape.fuse(piece)
    shape = shape.removeSplitter() if rest else shape
    for piece in others:
        shape = shape.fuse(piece)
    if "above" in spec:
        shape = shape.common(Part.makeBox(1e3, 1e3, 1e3, App.Vector(-500, -500, spec["above"])))
    if "beside" in spec:
        shape = shape.cut(before[spec["beside"]])
    shape = mended(shape)
    if len(shape.Solids) != 1 or not shape.isValid():
        where = [f"{s.Volume:.1f} mm3 at {[round(c, 1) for c in centre(s)]}" for s in shape.Solids]
        stop(f"{name} has to be one valid solid (valid: {shape.isValid()}), and is {where}")
    solid = shape.Solids[0]
    # a hollow with no way out
    solid = Part.makeSolid(solid.OuterShell) if len(solid.Shells) > 1 else solid
    return tight(solid) if spec.get("tight") else solid


sheet = tomllib.loads(pathlib.Path(JOB["sheet"]).read_text())
wanted = {p for spec in JOB["bodies"].values() for p in spec.get("parts", [])}
parts = solids(sheet, wanted)
parts |= {p["name"]: plate(p, model_frame(sheet)) for p in sheet.get("plates", []) if p["name"] in wanted}
cables = {c["name"]: c for c in sheet.get("cables", [])}
made, seen_as = {}, {}
for name, spec in JOB["bodies"].items():
    solid = made[name] = closed(name, spec, parts, cables, made)
    solid.exportStep(str(pathlib.Path(JOB["out"]) / f"{name}.step"))
    seen_as[name] = looks(solid, spec, parts, cables)
    print(f"close: {name}: {len(solid.Faces)} faces, {solid.Volume:.1f} mm3", flush=True)
(pathlib.Path(JOB["out"]) / "looks.json").write_text(json.dumps(seen_as))
