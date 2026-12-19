"""Builds the device in Blender and exports it for the app, or renders it.

    blender -b --factory-startup -P model/device.py -- export assets/device/device.glb
    blender -b --factory-startup -P model/device.py -- render out.png [samples]

Every control is one named node, so the app can find it:
``key-<id>``, ``pad-<pad id>``, ``knob-<id>``, ``fader-cap``, ``led-<id>`` (a child of
its key or pad), ``led-meter-<row>-<i>`` and ``screen``. ``controls.json`` says what each does.
"""

import math
import random
import os
import sys

import bmesh
import bpy
import mathutils

HERE = os.path.dirname(os.path.abspath(__file__))
ARGS = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
MODE = ARGS[0] if ARGS else "export"
OUT = ARGS[1] if len(ARGS) > 1 else os.path.join(HERE, "../assets/device/device.glb")
SAMPLES = int(ARGS[2]) if len(ARGS) > 2 else 128
RENDER = MODE == "render"

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
M = 0.01  # centimetres to metres

G = 1.025  # grid step, cm
COLS, ROWS = 22, 22
FRAME = 0.9
FRAME_BOTTOM = 1.7
W = COLS * G + 2 * FRAME
H = ROWS * G + FRAME + FRAME_BOTTOM
LEFT = -W / 2 + FRAME
TOPY = H / 2 - FRAME
FLOOR_Z, RIM_Z, CAP_Z = 1.15, 1.8, 1.86

with open(os.path.join(HERE, "design.json"), encoding="utf-8") as file:
    DESIGN = __import__("json").load(file)
BODY_COLORS = DESIGN["color"]["body"]
NAVY, GREEN, RED = (DESIGN["color"]["accent"][name] for name in ("navy", "green", "red"))
groups: dict[str, list] = {}
children: dict[str, str] = {}
cutters: list = []


def remember(name, obj):
    groups.setdefault(name, []).append(obj)
    return obj


# ---------- materials ----------
def lin(hex_color):
    c = [int(hex_color[i : i + 2], 16) / 255 for i in (1, 3, 5)]
    return [((v + 0.055) / 1.055) ** 2.4 if v > 0.04045 else v / 12.92 for v in c] + [1]


def mat(name, color, rough=0.5, metal=0.0, emit=None, strength=0.0, coat=0.0, bump=0.0):
    existing = bpy.data.materials.get(name)
    if existing:
        return existing
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    p = nt.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = lin(color)
    p.inputs["Roughness"].default_value = rough
    p.inputs["Metallic"].default_value = metal
    if coat:
        p.inputs["Coat Weight"].default_value = coat
        p.inputs["Coat Roughness"].default_value = 0.06
    if emit:
        p.inputs["Emission Color"].default_value = lin(emit)
        p.inputs["Emission Strength"].default_value = strength
    if bump and RENDER:
        tex = nt.nodes.new("ShaderNodeTexNoise")
        tex.inputs["Scale"].default_value = 2500
        tex.inputs["Detail"].default_value = 6
        b = nt.nodes.new("ShaderNodeBump")
        b.inputs["Strength"].default_value = bump
        b.inputs["Distance"].default_value = 0.00004
        nt.links.new(tex.outputs["Fac"], b.inputs["Height"])
        nt.links.new(b.outputs["Normal"], p.inputs["Normal"])
    return m


SHAPE, MATERIAL = DESIGN["shape"], DESIGN["material"]
ALU = mat("aluminium", BODY_COLORS["frame"], rough=MATERIAL["frame"]["roughness"], metal=MATERIAL["frame"]["metalness"], bump=0.15)
POCKET = mat("pocket", BODY_COLORS["pocket"], rough=0.8)
SATIN = mat("satin", BODY_COLORS["frame"], rough=MATERIAL["satin"]["roughness"], metal=MATERIAL["satin"]["metalness"], bump=0.4)
CAP = mat("cap", BODY_COLORS["cap"], rough=MATERIAL["cap"]["roughness"], bump=0.06)  # pads: the brightest parts
KEY = mat("key", BODY_COLORS["key"], rough=MATERIAL["cap"]["roughness"], bump=0.06)  # every other cap, a touch greyer
KEY_ACCENT = mat("key_accent", BODY_COLORS["keyAccent"], rough=MATERIAL["cap"]["roughness"], bump=0.06)  # the one key that matters most
GLASS = mat("glass", BODY_COLORS["glass"], rough=0.35, coat=0.15)
PRINT = mat("print", BODY_COLORS["print"], rough=0.6)
PRINT_DARK = mat("print_dark", BODY_COLORS["printDark"], rough=0.6)
PRINT_SOFT = mat("print_soft", BODY_COLORS["printSoft"], rough=0.6)
PRINT_ON_ACCENT = mat("print_on_accent", BODY_COLORS["printOnAccent"], rough=0.6)
PRINT_ON_METAL = mat("print_on_metal", BODY_COLORS["printOnMetal"], rough=0.6)
ENGRAVE = SHAPE["engrave"]
DISC = mat("knob", BODY_COLORS["knob"], rough=MATERIAL["knob"]["roughness"], coat=MATERIAL["knob"]["coat"])
SLOT = mat("slot", "#fafafa", rough=0.35)
LED = mat("led", DESIGN["color"]["light"]["off"], rough=0.4)  # lit by the app
SCREEN = mat("screen", "#000000", rough=0.55)  # drawn by the app


# ---------- geometry ----------
def rounded_outline(x0, y0, x1, y1, r, seg=10):
    pts = []
    for cx, cy, start in ((x1 - r, y1 - r, 0), (x0 + r, y1 - r, 90), (x0 + r, y0 + r, 180), (x1 - r, y0 + r, 270)):
        for i in range(seg + 1):
            a = math.radians(start + 90 * i / seg)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def prism(name, x0, y0, x1, y1, z0, z1, material, corner=0.25, edge=0.12, edge_segments=6, draft=0.0):
    """A rounded block; with `draft` its top is that much smaller all round, like a moulded cap."""
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    outline = rounded_outline(x0, y0, x1, y1, corner)
    narrow = rounded_outline(x0 + draft, y0 + draft, x1 - draft, y1 - draft, corner - draft)
    bottom = [bm.verts.new((x * M, y * M, z0 * M)) for x, y in outline]
    top = [bm.verts.new((x * M, y * M, z1 * M)) for x, y in narrow]
    n = len(outline)
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((bottom[i], bottom[j], top[j], top[i]))
    bm.faces.new(list(reversed(bottom)))
    bm.faces.new(top)
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(material)
    if edge:
        mod = o.modifiers.new("edge", "BEVEL")
        mod.width = edge * M
        mod.segments = edge_segments
        mod.limit_method = "ANGLE"
        mod.angle_limit = math.radians(50)
        mod.harden_normals = True
    for poly in o.data.polygons:
        poly.use_smooth = True
    return o


def cylinder(name, x, y, r, z0, z1, material, edge=0.05, segments=4, verts=96):
    bpy.ops.mesh.primitive_cylinder_add(vertices=verts, radius=r * M, depth=(z1 - z0) * M, location=(x * M, y * M, (z0 + z1) / 2 * M))
    o = bpy.context.object
    o.name = name
    o.data.materials.append(material)
    if edge:
        mod = o.modifiers.new("edge", "BEVEL")
        mod.width = edge * M
        mod.segments = segments
        mod.limit_method = "ANGLE"
        mod.angle_limit = math.radians(50)
        mod.harden_normals = True
    for poly in o.data.polygons:
        poly.use_smooth = True
    return o


def subtract(target, cutter, overlapping=False, finish=False):
    """Cuts `cutter` out of `target`; with `finish`, the cut's faces take the cutter's own material."""
    mod = target.modifiers.new("cut", "BOOLEAN")
    mod.operation = "DIFFERENCE"
    mod.object = cutter
    if finish:
        mod.material_mode = "TRANSFER"
    # Cutters whose parts touch, like letters, need the slower self-intersecting cut.
    mod.use_self = overlapping
    mod.use_hole_tolerant = overlapping
    cutter.hide_render = True
    cutter.hide_viewport = True
    if cutter not in cutters:
        cutters.append(cutter)
    wn = target.modifiers.new("normals", "WEIGHTED_NORMAL")
    wn.keep_sharp = True
    wn.weight = 100


FONTS: dict = {}


FALLBACK_FONT = os.path.join(HERE, "../assets/fonts/SpaceGrotesk.ttf")
# The device's print is Inter (design.json system.legend.font): Blender's own built-in face.
LEGEND = DESIGN["system"]["legend"]


def font(path):
    """A typeface by path; off a Mac, where the system fonts are missing, the bundled Space Grotesk stands in."""
    if path not in FONTS:
        FONTS[path] = bpy.data.fonts.load(path if os.path.exists(path) else FALLBACK_FONT)
    return FONTS[path]


def text(body, x, y, size, z, material=PRINT, align="CENTER", typeface=None):
    cu = bpy.data.curves.new("t", "FONT")
    if typeface:
        cu.font = font(typeface)
    cu.body = body
    cu.size = size * M
    cu.align_x = align
    cu.align_y = "CENTER"
    cu.extrude = 0.0003
    # Small print needs few points along its curves; the model stays light.
    cu.resolution_u = 4 if size < 0.35 else 8
    o = bpy.data.objects.new("t_" + body, cu)
    bpy.context.collection.objects.link(o)
    o.location = (x * M, y * M, z * M)
    o.data.materials.append(material)
    return o


def solid_text(body, x, y, size, z0, z1, align="CENTER", bold=True, typeface=None):
    """Text as a solid mesh from z0 to z1, for carving."""
    o = text(body, x, y, size, (z0 + z1) / 2, PRINT, align, typeface)
    o.data.extrude = (z1 - z0) / 2 * M
    if bold:  # carved letters read a touch bolder than print
        o.data.offset = size * SHAPE["engraveBold"] * M
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.convert(target="MESH")
    # Font meshes come out as loose faces; weld them into a closed solid so the cut is clean.
    o = bpy.context.object
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-7)
    bm.to_mesh(o.data)
    bm.free()
    return o


def engrave(target, group, shape, fill, top=CAP_Z, depth=ENGRAVE, overlapping=True):
    """Carves shape(z0, z1) into the surface at top and fills the groove with paint up to a thin lip,
    so the cut edge catches the light while the legend stays legible."""
    cutter = shape(top - depth, top + 1)
    paint = shape(top - depth - 0.003, top - SHAPE["engraveLip"])
    for o in (cutter, paint):
        for poly in o.data.polygons:
            poly.use_smooth = False
    subtract(target, cutter, overlapping=overlapping)
    paint.data.materials.clear()
    paint.data.materials.append(fill)
    return remember(group, paint)


DECK = SHAPE["deck"]
PAD_SHAPE = SHAPE["pad"]
DECK_Z = DECK["z"]
# Every cap's outline, for its hole in the deck.
cap_holes: list = []


def cell(c, r, w, h, gap=DECK["keyGap"]):
    x0 = LEFT + c * G + gap / 2
    x1 = LEFT + (c + w) * G - gap / 2
    y1 = TOPY - r * G - gap / 2
    y0 = TOPY - (r + h) * G + gap / 2
    return x0, y0, x1, y1, (x0 + x1) / 2, (y0 + y1) / 2


def cap(c, r, w, h, material=KEY, name="static", pad=False):
    """A cap standing up through the deck. A hard key is cut: its top edge one crisp chamfer.
    A pad is soft rubber: rounder corners and a thick rolled edge, in the pads' own bed."""
    x0, y0, x1, y1, cx, cy = cell(c, r, w, h, gap=PAD_SHAPE["gap"] if pad else DECK["keyGap"])
    if pad:
        corner = PAD_SHAPE["corner"]
        obj = prism(name, x0, y0, x1, y1, FLOOR_Z + 0.05, CAP_Z, material, corner=corner, edge=PAD_SHAPE["edge"], edge_segments=8, draft=SHAPE["capDraft"])
    else:
        corner = min(SHAPE["capCorner"], (x1 - x0) / 4, (y1 - y0) / 4)
        obj = prism(name, x0, y0, x1, y1, FLOOR_Z + 0.05, CAP_Z, material, corner=corner, edge=SHAPE["keyChamfer"], edge_segments=1, draft=SHAPE["capDraft"])
        obj.modifiers["edge"].harden_normals = False
        obj.modifiers["edge"].mark_sharp = True
        cap_holes.append((x0, y0, x1, y1, corner))
    return remember(name, obj), (x0, y0, x1, y1, cx, cy)


def led(owner, name, x, y, r=0.09, seat=None):
    """A status light that moves with its key and is lit by the app: a flat lens set into a drilled seat in
    `seat` (its cap), a hair below the face, so it reads as part of the cap and not a bead stuck on it."""
    if seat is not None:
        hole = cylinder("led_seat", x, y, r + 0.018, CAP_Z - 0.05, CAP_Z + 1, LED, edge=0, verts=48)
        for poly in hole.data.polygons:
            poly.use_smooth = False
        subtract(seat, hole)
    o = cylinder(name, x, y, r, CAP_Z - 0.06, CAP_Z - 0.01, LED, edge=0.006, segments=1, verts=48)
    for poly in o.data.polygons:
        poly.use_smooth = False
    remember(name, o)
    children[name] = owner
    return o


# ---------- frame ----------
# A machined block like a real instrument's: hard edges broken only by a hair, a tall flat wall,
# and a recessed foot that leaves a shadow line where it meets the table.
BOTTOM = RIM_Z - SHAPE["frameHeight"]
WALL_MID = (BOTTOM + SHAPE["basePlate"]["height"] + RIM_Z) / 2  # the middle of the wall's flat face, between the step and the top round
FEET = SHAPE["foot"]


PLATE = SHAPE["basePlate"]
BODY_LOW = BOTTOM + PLATE["height"]


def body(name):
    """The machined body: generous corners, an angled top edge and a small round at the bottom."""
    corner, chamfer, low = SHAPE["frameCorner"], SHAPE["topChamfer"], SHAPE["bottomFillet"]

    def ring(inset, z):
        return (rounded_outline(-W / 2 + inset, -H / 2 + inset, W / 2 - inset, H / 2 - inset, max(corner - inset, 0.02), 10), z)

    step = SHAPE["step"]
    s = step["inset"]
    rings = [ring(s + low - low * math.sin(math.radians(a)), BODY_LOW + low - low * math.cos(math.radians(a))) for a in (0, 30, 60, 90)]
    # The machined step: the lower band sits in by a touch, joined to the wall by a 45° chamfer.
    rings += [ring(s, BODY_LOW + step["height"]), ring(0, BODY_LOW + step["height"] + s)]
    # The top edge cut at an angle: one flat machined facet all round.
    rings += [ring(0, RIM_Z - chamfer["down"]), ring(chamfer["across"], RIM_Z)]
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    loops = [[bm.verts.new((x * M, y * M, z * M)) for x, y in outline] for outline, z in rings]
    n = len(loops[0])
    for ring, (low, high) in enumerate(zip(loops, loops[1:])):
        for i in range(n):
            j = (i + 1) % n
            face = bm.faces.new((low[i], low[j], high[j], high[i]))
    bm.faces.new(list(reversed(loops[0])))
    bm.faces.new(loops[-1])
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(ALU)
    for poly in o.data.polygons:
        poly.use_smooth = True
    return o


FOOT = mat("foot", BODY_COLORS["pocket"], rough=0.92)
BASE = mat("base", BODY_COLORS["keyAccent"], rough=0.45)
NUT = mat("nut", BODY_COLORS["nut"], rough=0.35, metal=1.0)
PRINT_RED = mat("print_red", BODY_COLORS["keyAccent"], rough=0.55)
frame = body("frame")
# The red base plate under the body, a touch inside its outline.
remember("frame", prism("base", -W / 2 + PLATE["inset"], -H / 2 + PLATE["front"], W / 2 - PLATE["inset"], H / 2 - PLATE["inset"], BOTTOM, BODY_LOW + 0.02, BASE, corner=SHAPE["frameCorner"] - PLATE["front"], edge=0.03, edge_segments=3))


def foot(x, y):
    """A rubber foot shaped like a keycap: a soft rounded square, a touch narrower where it meets the table."""
    half = FEET["size"] / 2
    o = prism("foot", x - half, y - half, x + half, y + half, BOTTOM - FEET["height"], BOTTOM + 0.01, FOOT, corner=FEET["corner"], edge=0.07, edge_segments=6)
    low = (BOTTOM - FEET["height"]) * M
    for v in o.data.vertices:
        if abs(v.co.z - low) < 1e-9:
            v.co.x = x * M + (v.co.x - x * M) * FEET["taper"]
            v.co.y = y * M + (v.co.y - y * M) * FEET["taper"]
    # A moulded foot's detail: a shallow round dish in the face that meets the table, so it grips by its rim.
    dish = cylinder("foot_dish", x, y, half * 0.46, BOTTOM - FEET["height"] - 1, BOTTOM - FEET["height"] + 0.04, FOOT, edge=0, verts=48)
    subtract(o, dish)
    return remember("frame", o)


# ---------- finish: apply modifiers, join each control, parent lights ----------
def finalize():
    for c in cutters:
        c.hide_viewport = False
    bpy.ops.object.select_all(action="DESELECT")
    for objs in groups.values():
        for o in objs:
            o.select_set(True)
    bpy.context.view_layer.objects.active = groups["frame"][0]
    bpy.ops.object.convert(target="MESH")
    for c in cutters:
        bpy.data.objects.remove(c, do_unlink=True)
    for name, objs in groups.items():
        bpy.ops.object.select_all(action="DESELECT")
        for o in objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        if len(objs) > 1:
            bpy.ops.object.join()
        joined = bpy.context.view_layer.objects.active
        joined.name = name
        joined.data.name = name
    # The cut-up frame shades by its true faces: flat where flat, so long slivers from the cuts never streak.
    for metal in ("frame", "fader_plate"):
        body = bpy.data.objects.get(metal)
        if body is None:
            continue
        bpy.ops.object.select_all(action="DESELECT")
        body.select_set(True)
        bpy.context.view_layer.objects.active = body
        bpy.ops.mesh.customdata_custom_splitnormals_clear()
        body.data.set_sharp_from_angle(angle=math.radians(35))
    # Only the screen and the signature need texture coordinates; the rest stays light without them.
    for o in bpy.context.scene.objects:
        if o.type == "MESH" and o.name not in ("screen", "signature"):
            while o.data.uv_layers:
                o.data.uv_layers.remove(o.data.uv_layers[0])
    for child, owner in children.items():
        c, p = bpy.data.objects[child], bpy.data.objects[owner]
        c.parent = p
        c.matrix_parent_inverse = p.matrix_world.inverted()


# ---------- underside: a machined cover under the red plate, in one of the design's styles ----------
UNDER = SHAPE["underside"]
TRIM = UNDER["deep"]["redTrim"]
CX0, CY0 = -W / 2 + PLATE["inset"], -H / 2 + PLATE["front"] + TRIM
CX1, CY1 = W / 2 - PLATE["inset"], H / 2 - PLATE["inset"]
CMID = (CY0 + CY1) / 2
COVER_LOW = BOTTOM - UNDER["coverDrop"]
RUBBER = mat("rubber", BODY_COLORS["pocket"], rough=0.95)
SCREW = mat("screw", BODY_COLORS["nut"], rough=0.3, metal=1.0)
LABEL_FONT = SHAPE["back"]["labelFont"]
LOGO_FONT = SHAPE["back"]["logoFont"]
MILLED = mat("milled", BODY_COLORS["panel"], rough=0.55, metal=1.0)
cover = prism("cover", CX0, CY0, CX1, CY1, COVER_LOW, BODY_LOW + 0.02, SATIN, corner=SHAPE["frameCorner"] - PLATE["front"], edge=0.03, edge_segments=3)
remember("frame", cover)
under_cuts = []


def under_text(words, x, y, size, z0, z1, typeface, turn=0.0, bold=False):
    """Text facing down, reading the right way round once the device is turned over onto its back."""
    o = solid_text(words, 0, 0, size, -(z1 - z0) / 2, (z1 - z0) / 2, bold=bold, typeface=typeface)
    o.location = (x * M, y * M, (z0 + z1) / 2 * M)
    o.rotation_euler = (math.pi, 0, math.radians(turn))
    return o


def groove(x0, y0, x1, y1, width, depth):
    """A machined line cut up into the cover from below, round at both ends like an end mill leaves it."""
    w = width / 2
    under_cuts.append(prism("groove", min(x0, x1) - w, min(y0, y1) - w, max(x0, x1) + w, max(y0, y1) + w, COVER_LOW - 1, COVER_LOW + depth, SATIN, corner=w * 0.99, edge=0))


def drill(x, y, r, depth):
    under_cuts.append(cylinder("drill", x, y, r, COVER_LOW - 1, COVER_LOW + depth, SATIN, edge=0, verts=24))


def screw(x, y, floor=COVER_LOW):
    """A button-head hex screw in a shallow counterbore: a thin dark gap round a domed head that stands
    a little proud of the cover, its socket deep enough to read from across the table."""
    under_cuts.append(cylinder("sink", x, y, 0.31, floor - 1, floor + 0.03, SATIN, edge=0, verts=48))
    head = cylinder("screw", x, y, 0.27, floor - 0.06, floor + 0.04, SCREW, edge=0.055, segments=4, verts=48)
    socket = cylinder("socket", x, y, 0.095, floor - 1, floor - 0.005, SCREW, edge=0, verts=6)
    subtract(head, socket)
    remember("frame", head)


# 5 by 7 dots per letter, like the screen's dot type.
GLYPHS = {
    "B": ("11110", "10001", "10001", "11110", "10001", "10001", "11110"),
    "E": ("11111", "10000", "10000", "11110", "10000", "10000", "11111"),
    "A": ("01110", "10001", "10001", "11111", "10001", "10001", "10001"),
    "T": ("11111", "00100", "00100", "00100", "00100", "00100", "00100"),
    "P": ("11110", "10001", "10001", "11110", "10000", "10000", "10000"),
    "D": ("11110", "10001", "10001", "10001", "10001", "10001", "11110"),
    "G": ("01110", "10001", "10000", "10111", "10001", "10001", "01111"),
    "O": ("01110", "10001", "10001", "10001", "10001", "10001", "01110"),
    "R": ("11110", "10001", "10001", "11110", "10100", "10010", "10001"),
    "W": ("10001", "10001", "10001", "10101", "10101", "10101", "01010"),
    "V": ("10001", "10001", "10001", "10001", "10001", "01010", "00100"),
}


def extrude(name, outline, z0, z1, material, edge=0.0, edge_segments=4):
    """A solid from a closed plan outline (cm), from z0 to z1."""
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    low = [bm.verts.new((x * M, y * M, z0 * M)) for x, y in outline]
    high = [bm.verts.new((x * M, y * M, z1 * M)) for x, y in outline]
    n = len(outline)
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((low[i], low[j], high[j], high[i]))
    bm.faces.new(list(reversed(low)))
    bm.faces.new(high)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(material)
    if edge:
        mod = o.modifiers.new("edge", "BEVEL")
        mod.width = edge * M
        mod.segments = edge_segments
        mod.limit_method = "ANGLE"
        mod.angle_limit = math.radians(50)
    return o


def corner_feet():
    for sx in (-1, 1):
        for sy in (-1, 1):
            foot(sx * (W / 2 - FEET["inset"]), sy * (H / 2 - FEET["inset"]))


# A halftone of drilled dots, the sides' dots again, growing from nothing round a clean soft square in the
# middle (the keys' shape) to full size at the rim; the name in the screen's dot type on the clean square.
HALF = UNDER["halftone"]
wall = HALF["wall"]


def soft_square(x, y):
    """How far out a point is, 0 in the middle to 1 at the cover's edge, along rounded-square rings."""
    n = HALF["squareness"]
    return (abs(x / (W / 2)) ** n + abs((y - CMID) / (H / 2)) ** n) ** (1 / n)


pitch = HALF["pitch"]
inner, outer = HALF["clear"], HALF["full"]
foot_zone = FEET["inset"] + FEET["size"] / 2 + HALF["footClear"]
cols, rows = int((CX1 - CX0) / pitch), int((CY1 - CY0) / pitch)
fx0, fy0 = (CX0 + CX1) / 2 - (cols - 1) * pitch / 2, CMID - (rows - 1) * pitch / 2
for c in range(cols):
    for r in range(rows):
        x, y = fx0 + c * pitch, fy0 + r * pitch
        if x < CX0 + wall or x > CX1 - wall or y < CY0 + wall + 0.4 or y > CY1 - wall:
            continue
        if abs(x) > W / 2 - foot_zone and abs(y) > H / 2 - foot_zone:
            continue  # the feet and their screws keep the corners
        grow = min(1.0, max(0.0, (soft_square(x, y) - inner) / (outer - inner)))
        if grow < HALF["smallest"]:
            continue
        under_cuts.append(cylinder("half_dot", x, y, HALF["radius"] * grow, COVER_LOW - 1, COVER_LOW + HALF["depth"], POCKET, edge=0, verts=16))

# The name in 5 by 7 dots, filled light like the print on the walls; the model under it.
dot_p, dot_r = HALF["namePitch"], HALF["nameDot"]
word = "GEORGWAV"
wx = -(len(word) * 6 - 1) * dot_p / 2
for i, ch in enumerate(word):
    for ry, row in enumerate(GLYPHS[ch]):
        for rx, bit in enumerate(row):
            if bit == "1":
                under_cuts.append(cylinder("name_dot", wx + (i * 6 + rx) * dot_p, CMID - 0.2 + (ry - 3) * dot_p, dot_r, COVER_LOW - 1, COVER_LOW + 0.04, PRINT_ON_METAL, edge=0, verts=16))
model_cut = under_text("SAMPLER MPC", 0, CMID - 0.2 + 3 * dot_p + 0.75, 0.32, COVER_LOW - 1, COVER_LOW + 0.04, LABEL_FONT)
model_cut.data.materials.clear()
model_cut.data.materials.append(PRINT_ON_METAL)
under_cuts.append(model_cut)
# A screw in each corner, inside the foot.
for sx in (-1, 1):
    for sy in (-1, 1):
        screw(sx * (W / 2 - FEET["inset"] - 1.55), sy * (H / 2 - FEET["inset"] - 1.55))
# The name, small, along the front edge.
name_cut = under_text("GEORGWAV SAMPLER MPC", 0, CY0 + wall / 2, 0.3, COVER_LOW - 1, COVER_LOW + 0.04, LABEL_FONT)
# Its cut is filled light, so it reads on the dark metal.
name_cut.data.materials.clear()
name_cut.data.materials.append(PRINT_ON_METAL)
under_cuts.append(name_cut)
corner_feet()
GROUND = BOTTOM - FEET["height"]

if under_cuts:
    for o in under_cuts:
        for poly in o.data.polygons:
            poly.use_smooth = False
    bpy.ops.object.select_all(action="DESELECT")
    for o in under_cuts:
        o.select_set(True)
    bpy.context.view_layer.objects.active = under_cuts[0]
    bpy.ops.object.join()
    joined_cuts = bpy.context.object
    subtract(cover, joined_cuts, overlapping=True, finish=True)
    # Only a sliver of red stays, along the front, where it shows from the front too.
    subtract(groups["frame"][0], prism("plate_hole", CX0 - 1, CY0, CX1 + 1, CY1 + 1, BOTTOM - 1, BODY_LOW + 0.03, BASE, corner=0.01, edge=0))
remember("frame", frame)
pocket = prism("pocket_cut", LEFT - 0.02, TOPY - ROWS * G - 0.02, LEFT + COLS * G + 0.02, TOPY + 0.02, FLOOR_Z, RIM_Z + 1, ALU, corner=0.36, edge=0)
subtract(frame, pocket)
remember("frame", prism("pocket", LEFT, TOPY - ROWS * G, LEFT + COLS * G, TOPY, FLOOR_Z - 0.01, FLOOR_Z + 0.01, POCKET, corner=0.3, edge=0))
LOGO_RIGHT, LOGO_Y, LOGO_SIZE = W / 2 - FRAME - 0.1, -H / 2 + FRAME_BOTTOM / 2, 0.42
engrave(frame, "frame", lambda z0, z1: solid_text("SAMPLER MPC", LOGO_RIGHT, LOGO_Y, LOGO_SIZE, z0, z1, align="RIGHT"), PRINT_ON_METAL, top=RIM_Z)


def rim_mark(words, y, down, ink):
    """An arrow and a word on the rim, pointing over the edge to the wall a click there leads to."""
    size = SHAPE["rimMark"]
    x = LEFT + 0.3

    def arrow(z0, z1):
        tip = -1 if down else 1
        half = size * 0.45
        return extrude("arrow", [(x - half, y - tip * half * 0.6), (x + half, y - tip * half * 0.6), (x, y + tip * half * 0.8)], z0, z1, PRINT)

    engrave(frame, "frame", arrow, ink, top=RIM_Z)
    engrave(frame, "frame", lambda z0, z1: solid_text(words, x + size * 0.7, y, size, z0, z1, align="LEFT"), ink, top=RIM_Z)


# Light on the front band, which faces away from the lamps; dark on the back band, which faces them.
rim_mark("SETTINGS", LOGO_Y, down=True, ink=PRINT_ON_METAL)
rim_mark("PORTS", TOPY + (FRAME - SHAPE["topChamfer"]["across"]) / 2, down=False, ink=PRINT)


def top_screw(x, y):
    """A flat-head hex screw in each corner of the rim, a hair under the face in a 45° countersink:
    the top held down the way a real one is, a bright chamfer ringing a dark head."""
    bpy.ops.mesh.primitive_cone_add(vertices=48, radius1=0.12 * M, radius2=0.24 * M, depth=0.12 * M, location=(x * M, y * M, (RIM_Z - 0.01) * M))
    sink = bpy.context.object
    for poly in sink.data.polygons:
        poly.use_smooth = False
    subtract(frame, sink)
    subtract(frame, cylinder("top_hole", x, y, 0.12, RIM_Z - 0.3, RIM_Z - 0.06, ALU, edge=0, verts=48))
    head = cylinder("top_screw", x, y, 0.135, RIM_Z - 0.1, RIM_Z - 0.02, SCREW, edge=0.01, segments=2, verts=48)
    subtract(head, cylinder("top_socket", x, y, 0.05, RIM_Z - 0.065, RIM_Z + 1, SCREW, edge=0, verts=6))
    remember("frame", head)


for sx in (-1, 1):
    for sy in (-1, 1):
        top_screw(sx * (W / 2 - 0.64), sy * (H / 2 - 0.64))


def signature():
    """The maker's signature, left of the logo and sitting on its baseline: a thin decal of the drawn engraving."""
    spec = SHAPE["signature"]
    probe = text("SAMPLER MPC", 0, 0, LOGO_SIZE, 0)
    bpy.context.view_layer.update()
    logo_w, cap = probe.dimensions.x / M, probe.dimensions.y / M
    bpy.data.objects.remove(probe, do_unlink=True)
    w = spec["width"]
    h = w * spec["aspect"]
    x1 = LOGO_RIGHT - logo_w - spec["gap"]
    x0 = x1 - w
    top = (LOGO_Y - cap / 2) + spec["baseline"] * h
    z = RIM_Z + 0.004
    mesh = bpy.data.meshes.new("signature")
    bm = bmesh.new()
    corners = [bm.verts.new((x * M, y * M, z * M)) for x, y in ((x0, top - h), (x1, top - h), (x1, top), (x0, top))]
    face = bm.faces.new(corners)
    uv = bm.loops.layers.uv.new("UVMap")
    for loop, coords in zip(face.loops, ((0, 0), (1, 0), (1, 1), (0, 1))):
        loop[uv].uv = coords
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new("signature", mesh)
    bpy.context.collection.objects.link(o)
    m = bpy.data.materials.new("signature")
    m.use_nodes = True
    nodes = m.node_tree.nodes
    bsdf = nodes["Principled BSDF"]
    image = nodes.new("ShaderNodeTexImage")
    image.image = bpy.data.images.load(os.path.join(HERE, spec["image"]))
    m.node_tree.links.new(image.outputs["Color"], bsdf.inputs["Base Color"])
    m.node_tree.links.new(image.outputs["Alpha"], bsdf.inputs["Alpha"])
    bsdf.inputs["Roughness"].default_value = 0.6
    m.surface_render_method = "BLENDED"
    o.data.materials.append(m)
    return remember("signature", o)


signature()


def knurl(name, cx, cy, r, z0, z1, material, ridges=72, depth=0.03):
    """A knob body with fine vertical grip ridges."""
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    n = ridges * 2
    rings = []
    for z in (z0, z1):
        rings.append([bm.verts.new(((cx + r * (1 - (depth if i % 2 else 0)) * math.cos(2 * math.pi * i / n)) * M, (cy + r * (1 - (depth if i % 2 else 0)) * math.sin(2 * math.pi * i / n)) * M, z * M)) for i in range(n)])
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((rings[0][i], rings[0][j], rings[1][j], rings[1][i]))
    bm.faces.new(list(reversed(rings[0])))
    bm.faces.new(rings[1])
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(material)
    mod = o.modifiers.new("b", "BEVEL")
    mod.width = 0.04 * M
    mod.segments = 3
    for poly in o.data.polygons:
        poly.use_smooth = True
    return o


# ---------- settings edge: five accent knobs at the right, a speaker at the left ----------
FRONT = -H / 2
with open(os.path.join(HERE, "controls.json"), encoding="utf-8") as file:
    SETTINGS = {k: v for k, v in __import__("json").load(file)["settings"].items() if not k.startswith("$")}
SETTING = SHAPE["settings"]
SWITCH_FONT = SHAPE["back"]["labelFont"]


def on_wall(o, x, z=WALL_MID):
    """Stands something built flat around the origin on the front wall; its +Z points out of the wall."""
    bpy.context.view_layer.update()
    o.matrix_world = mathutils.Matrix.Translation((x * M, FRONT * M, z * M)) @ mathutils.Matrix.Rotation(math.radians(90), 4, "X") @ o.matrix_world
    return o


def wall_block(name, x, w, h, inward, outward, material, corner, edge=0.0):
    """A rounded block on the front wall: w by h across its face, from `inward` behind the wall to `outward` in front."""
    o = prism(name, -w / 2, -h / 2, w / 2, h / 2, -inward, outward, material, corner=corner, edge=edge, edge_segments=8)
    return on_wall(o, x)


# Five accent knobs packed towards the right end, turned by a click: a tall grip bar across its face,
# a ring of dots round it that light up as it turns, its name beside it and what its ends mean below.
KNOB_R, KNOB_OUT = SETTING["radius"], SETTING["out"]
DOTS, DOT_R, DOT_REACH, DOT_SWEEP = SETTING["dots"], SETTING["dotRadius"], SETTING["dotReach"], SETTING["sweep"]
ACCENT_KNOB = mat("accent_knob", BODY_COLORS["keyAccent"], rough=0.38, coat=0.25)
DOT_DARK = mat("dot", BODY_COLORS["pocket"], rough=0.6)


def face_cut(target, group, shape, fill, x, top, depth):
    """Carves shape(z0, z1), built flat around the origin, into a face on the wall and fills it."""
    cutter = on_wall(shape(top - depth, top + 1), x)
    paint = on_wall(shape(top - depth - 0.003, top - SHAPE["engraveLip"] * 0.5), x)
    for o in (cutter, paint):
        for poly in o.data.polygons:
            poly.use_smooth = False
    subtract(target, cutter, overlapping=True)
    paint.data.materials.clear()
    paint.data.materials.append(fill)
    return remember(group, paint)


def ridge_knob(name):
    """A short accent cylinder with a soft bar across the middle of its face, built around the origin."""
    body = cylinder(name, 0, 0, KNOB_R, -SETTING["recess"] + 0.02, KNOB_OUT, ACCENT_KNOB, edge=SETTING["edge"], segments=6, verts=96)
    half, bar = KNOB_R * 0.94, SETTING["ridge"]
    ridge = prism(f"{name}-ridge", -half, -bar / 2, half, bar / 2, KNOB_OUT - 0.05, KNOB_OUT + SETTING["ridgeHeight"], ACCENT_KNOB, corner=bar / 2 * 0.98, edge=bar * 0.45, edge_segments=6)
    return body, ridge


for i, (ident, spec) in enumerate(SETTINGS.items()):
    name = f"setting-{ident}"
    x = LEFT + (SETTING["firstColumn"] + SETTING["spacing"] * i + 1.5) * G + SETTING["knobShift"]
    # A round well for the knob, deep enough that only its face stands out of the wall; its floor dark.
    seat, recess = SETTING["seat"], SETTING["recess"]
    subtract(frame, on_wall(cylinder(f"seat-{ident}", 0, 0, KNOB_R + seat, -recess, 1, ALU, edge=0, verts=96), x), overlapping=True)
    remember("frame", on_wall(cylinder(f"seat_floor-{ident}", 0, 0, KNOB_R + seat, -recess - 0.02, -recess + 0.01, POCKET, edge=0, verts=96), x))
    for part in ridge_knob(name):
        remember(name, on_wall(part, x))
    # Dots on an arc from the lowest left to the lowest right, lit up to where the bar points.
    for k in range(DOTS):
        a = math.radians(-DOT_SWEEP / 2 + DOT_SWEEP * k / (DOTS - 1))
        dx, dy = math.sin(a) * DOT_REACH, math.cos(a) * DOT_REACH
        light = f"led-setting-{ident}-{k}"
        remember(light, on_wall(cylinder(light, dx, dy, DOT_R, -0.03, 0.012, DOT_DARK, edge=0.008, segments=2, verts=24), x))
    face_cut(frame, "frame", lambda z0, z1, spec=spec, x=x: solid_text(spec["label"], 0, 0.02, SETTING["nameSize"], z0, z1, align="LEFT"), PRINT_ON_METAL, x + SETTING["nameFrom"], 0, ENGRAVE * 0.6)
    # Below the name, what the knob's two ends mean: left end / right end.
    ends = " / ".join(spec["ends"])
    face_cut(frame, "frame", lambda z0, z1, ends=ends: solid_text(ends, 0, -0.2, SETTING["endsSize"], z0, z1, align="LEFT"), PRINT_ON_METAL, x + SETTING["nameFrom"], 0, ENGRAVE * 0.5)


# The speaker on the left: a pill of drilled holes, widest in the middle and finer towards its ends.
SPEAKER = SHAPE["speaker"]
SPX = LEFT + SPEAKER["x"] * G
half_w, half_h, pitch = SPEAKER["width"] / 2, SPEAKER["height"] / 2, SPEAKER["pitch"]


def inside(x, y, margin):
    """How far a point lies inside the pill, less `margin`; negative outside."""
    reach = max(abs(x) - (half_w - half_h), 0.0)
    return half_h - math.hypot(reach, y) - margin


holes = []
rows = int(half_h / (pitch * 0.866))
for row in range(-rows, rows + 1):
    y = row * pitch * 0.866
    shift = pitch / 2 if row % 2 else 0.0
    for col in range(-int(half_w / pitch) - 1, int(half_w / pitch) + 2):
        x = col * pitch + shift
        r = SPEAKER["hole"] * (0.4 + 0.6 * math.cos(math.pi / 2 * min(abs(x) / half_w, 1.0)))
        if r >= 0.018 and inside(x, y, r) >= 0:
            holes.append(cylinder("hole", x, y, r, -0.3, 1, ALU, edge=0, verts=14))
bpy.ops.object.select_all(action="DESELECT")
for o in holes:
    o.select_set(True)
bpy.context.view_layer.objects.active = holes[0]
bpy.ops.object.join()
subtract(frame, on_wall(bpy.context.object, SPX), overlapping=True)
remember("frame", on_wall(prism("speaker_floor", -half_w, -half_h, half_w, half_h, -0.32, -0.29, POCKET, corner=half_h * 0.98, edge=0), SPX))


# ---------- back panel: jacks, USB-C and power on the wall, named in red on the top edge ----------
BACK = H / 2
BACK_SPEC = SHAPE["back"]
FLAT_LOW, FLAT_HIGH = BODY_LOW + SHAPE["bottomFillet"], RIM_Z - SHAPE["topChamfer"]["down"]
PORT_Z = WALL_MID
LABEL_FONT, LOGO_FONT = BACK_SPEC["labelFont"], BACK_SPEC["logoFont"]


def on_back(shape, x, z, out=0.0):
    """Stands a flat shape built around the origin on the back wall, reading the right way round from behind."""

    def placed(z0, z1):
        o = shape(z0, z1)
        bpy.context.view_layer.update()
        o.matrix_world = mathutils.Matrix.Translation((x * M, (BACK + out) * M, z * M)) @ mathutils.Matrix.Rotation(math.pi, 4, "Z") @ mathutils.Matrix.Rotation(math.radians(90), 4, "X") @ o.matrix_world
        return o

    return placed


def back_disc(name, x, r, inward, outward, material, edge=0.0, verts=64):
    """A disc whose axis points out of the back wall, from `inward` inside it to `outward` beyond it."""
    o = cylinder(name, 0, 0, r, -inward, outward, material, edge=edge, segments=3, verts=verts)
    o.rotation_euler = (math.radians(-90), 0, 0)
    # The cylinder is built centred on its own middle; set that middle where it belongs along the wall's normal.
    o.location = (x * M, (BACK + (outward - inward) / 2) * M, PORT_Z * M)
    return o


def back_slot(name, x, w, h, inward, outward, material, edge=0.0):
    o = prism(name, -w / 2, -h / 2, w / 2, h / 2, -inward, outward, material, corner=h / 2 * 0.96, edge=edge, edge_segments=3)
    o.rotation_euler = (math.radians(-90), 0, 0)
    o.location = (x * M, BACK * M, PORT_Z * M)
    return o


FLAT_H = FLAT_HIGH - (BODY_LOW + SHAPE["step"]["height"] + SHAPE["step"]["inset"])
FLAT_MID = FLAT_HIGH - FLAT_H / 2
panel = BACK_SPEC["panel"]
depth = panel["depth"]
LABEL_Z, PORT_Z = FLAT_MID + BACK_SPEC["labelUp"], FLAT_MID - BACK_SPEC["portDown"]


def back_print(words, x, z, size, typeface, align="CENTER"):
    shape = on_back(lambda z0, z1: solid_text(words, 0, 0, size, z0, z1, align=align, bold=False, typeface=typeface), x, z, out=-depth)
    back_cuts.append(shape(-ENGRAVE * 0.6, 1))
    paint = shape(-ENGRAVE * 0.6 - 0.003, -SHAPE["engraveLip"] * 0.3)
    paint.data.materials.clear()
    paint.data.materials.append(PRINT_RED)
    remember("frame", paint)


back_cuts = []
# One long white plate set into the metal, like the keys on top, that holds every connection and its name in red.
half_w, half_h = panel["width"] / 2, (FLAT_H - panel["margin"]) / 2
recess = prism("panel_cut", -half_w, -half_h, half_w, half_h, -depth, 1, KEY, corner=panel["corner"], edge=0)
recess.rotation_euler = (math.radians(-90), 0, 0)
recess.location = (0, BACK * M, FLAT_MID * M)
subtract(frame, recess, finish=True)
BLACK = mat("port", BODY_COLORS["pocket"], rough=0.32, coat=0.3)


def port_disc(name, x, r, inward, outward, material, edge=0.0, verts=64):
    """A disc on the plate, at the ports' row."""
    o = back_disc(name, x, r, inward + depth, outward - depth, material, edge=edge, verts=verts)
    o.location.z = PORT_Z * M
    return o


for port in BACK_SPEC["ports"]:
    x = -port["x"]  # seen from behind, left is +x
    r = port.get("r", 0)
    group = "port-" + port["label"].lower().replace(" ", "-")
    if port["kind"] == "jack":
        # A hex nut on a thin washer round a black bushing, its socket deep and dark, as a panel jack is fixed.
        washer = remember(group, port_disc("washer", x, r * 1.08, 0.02, 0.035, NUT, edge=0.008))
        subtract(washer, port_disc("washer_hole", x, r * 0.8, 0.5, 0.5, NUT))
        collar = remember(group, port_disc("collar", x, r * 0.98, 0.0, 0.1, NUT, edge=0.02, verts=6))
        subtract(collar, port_disc("collar_hole", x, r * 0.8, 0.5, 0.5, NUT))
        bushing = remember(group, port_disc("bushing", x, r * 0.8, 0.02, 0.045, BLACK, edge=0.012))
        subtract(bushing, port_disc("bushing_hole", x, r * 0.48, 0.6, 0.5, BLACK))
        back_cuts.append(port_disc("socket", x, r * 0.48, 0.6, 0.3, POCKET, verts=48))
        remember(group, port_disc("socket_floor", x, r * 0.5, 0.56, -0.53, POCKET, verts=32))
    elif port["kind"] == "knob":
        # A black knurled knob with a white line, built on the axis it turns round.
        knob_part = port_disc("port-gain", x, r * 0.9, 0.0, 0.62, BLACK, edge=0.05)
        remember("port-gain", knob_part)
        grip = knurl("gain_grip", 0, 0, r, 0.06, 0.4, BLACK, ridges=36, depth=0.05)
        grip.rotation_euler = (math.radians(-90), 0, 0)
        grip.location = (x * M, (BACK - depth) * M, PORT_Z * M)
        remember("port-gain", grip)
        line = prism("gain_line", -0.022, r * 0.2, 0.022, r * 0.8, 0.619, 0.626, PRINT_ON_ACCENT, corner=0.01, edge=0)
        line.rotation_euler = (math.radians(90), 0, math.pi)
        line.location = (x * M, (BACK - depth) * M, PORT_Z * M)
        remember("port-gain", line)
    elif port["kind"] == "usb":
        rim = back_slot("usb_rim", x, 1.06, 0.46, 0.02 + depth, 0.05 - depth, NUT, edge=0.015)
        hole = back_slot("usb_hole", x, 0.9, 0.31, 0.6, 0.5, NUT)
        rim.location.z = hole.location.z = PORT_Z * M
        subtract(rim, hole)
        remember("port-usb", rim)
        slot = back_slot("usb", x, 0.9, 0.31, 0.6, 0.2, POCKET)
        slot.location.z = PORT_Z * M
        back_cuts.append(slot)
        # Inside, the receptacle as a real one reads: a bright drawn-steel shell lining the opening, and a
        # black tongue in its middle with a row of contacts on its face.
        for part, (w, h, inward, outward, material) in {"usb_floor": (0.92, 0.33, 0.56, -0.53, POCKET), "usb_shell": (0.86, 0.27, 0.5, -0.06, MILLED), "usb_tongue": (0.6, 0.07, 0.42, -0.14, BLACK)}.items():
            o = back_slot(part, x, w, h, inward, outward, material)
            o.location.z = PORT_Z * M
            if part == "usb_shell":
                inner = back_slot("usb_shell_in", x, 0.8, 0.21, 0.6, 0.5, MILLED)
                inner.location.z = PORT_Z * M
                subtract(o, inner)
            remember("port-usb", o)
        for k in range(12):
            pin = prism("usb_pin", -0.011, -0.037, 0.011, 0.037, -0.4, -0.17, NUT, corner=0.004, edge=0)
            pin.rotation_euler = (math.radians(-90), 0, 0)
            pin.location = ((x - 0.25 + k * (0.5 / 11)) * M, BACK * M, PORT_Z * M)
            remember("port-usb", pin)
    else:
        # The power button: a soft black cap standing in a metal ring.
        ring = remember("port-power", port_disc("power_ring", x, r, 0.02, 0.06, NUT, edge=0.02))
        subtract(ring, port_disc("power_hole", x, r * 0.82, 0.5, 0.5, NUT))
        remember("port-power", port_disc("port-power", x, r * 0.78, 0.0, 0.2, BLACK, edge=0.07))
    back_print(port["label"], x, LABEL_Z, BACK_SPEC["labelSize"], LABEL_FONT)
# The name at the left and what it is at the right, large and red.
logo, model = BACK_SPEC["logo"], BACK_SPEC["model"]
back_print(logo["words"], -logo["x"], FLAT_MID, logo["size"], LOGO_FONT, align="LEFT")
back_print(model["words"], -model["x"], FLAT_MID, model["size"], LOGO_FONT, align="RIGHT")


# ---------- sides: a beat drawn in drilled dots, like the screen's dot matrix ----------
DOTS = SHAPE["sideDots"]
rng = __import__("random").Random(DOTS["seed"])


def beat(columns):
    """A short beat's loudness per column, 0 to 1: kicks and snares that ring out, hats between."""
    level = []
    for c in range(columns):
        step = c % 16
        hit = 1.0 if step == 0 else 0.8 if step == 8 else 0.45 if step % 4 == 2 else 0.0
        level.append(hit)
    out, ring = [], 0.0
    for hit in level:
        ring = max(hit, ring * 0.72)
        out.append(min(1.0, ring * (0.85 + 0.3 * rng.random())))
    return out


dot_cuts = []
for side in (-1, 1):
    wall_x = side * W / 2
    span = DOTS["columns"] * DOTS["pitch"]
    half_rows = DOTS["rows"] // 2
    for c, loud in enumerate(beat(DOTS["columns"])):
        y = -span / 2 + c * DOTS["pitch"]
        reach = round(loud * half_rows)
        for r in range(-reach, reach + 1):
            # The middle row runs the whole way: a quiet line of dots between the hits.
            z = FLAT_MID + r * DOTS["pitch"]
            dot = cylinder("dot", 0, 0, DOTS["radius"], -DOTS["depth"], 0.3, POCKET, edge=0, verts=12)
            dot.rotation_euler = (0, math.radians(90 * side), 0)
            dot.location = ((wall_x + side * (0.3 - DOTS["depth"]) / 2) * M, y * M, z * M)
            dot_cuts.append(dot)

for o in back_cuts:
    for poly in o.data.polygons:
        poly.use_smooth = False
bpy.ops.object.select_all(action="DESELECT")
for o in back_cuts:
    o.select_set(True)
bpy.context.view_layer.objects.active = back_cuts[0]
bpy.ops.object.join()
subtract(frame, bpy.context.object, overlapping=True)

# The dots are drilled dark inside, so the beat reads from across the room and not only up close.
bpy.ops.object.select_all(action="DESELECT")
for o in dot_cuts:
    o.select_set(True)
bpy.context.view_layer.objects.active = dot_cuts[0]
bpy.ops.object.join()
subtract(frame, bpy.context.object, finish=True)


# ---------- keys ----------
# SHIFT's own name and every SHIFT function share one colour, so the link reads at a glance.
PRINT_SHIFT = mat("print_shift", RED, rough=0.55)
KEY_SHAPE = SHAPE["key"]
# Three sizes of print, from design.json system.legend: a key's name, what it does with SHIFT, a plate's label.
NAME_SIZE, SECOND_SIZE, PLATE_SIZE, LINE_GAP = LEGEND["name"], LEGEND["second"], LEGEND["plate"], LEGEND["lineGap"]


def wide(words, size):
    """How wide `words` print at `size`, in cm."""
    probe = text(words, 0, 0, size, 0)
    bpy.context.view_layer.update()
    across = probe.dimensions.x / M
    bpy.data.objects.remove(probe, do_unlink=True)
    return across


def fit(words, size, width):
    """The type size at which `words` fit across `width`, never larger than `size`."""
    across = wide(words, size)
    return size if across <= width else size * width / across


def lines(words, size, width):
    """A name as the lines it prints on: one if it fits at `size`, else broken at the space nearest
    its middle, so a long name wraps instead of shrinking below the house size."""
    if wide(words, size) <= width or " " not in words:
        return [words]
    middle = len(words) / 2
    cut = min((i for i, ch in enumerate(words) if ch == " "), key=lambda i: abs(i - middle))
    return [words[:cut], words[cut + 1 :]]


def key(ident, c, r, w, h, words, light=False, glyph=None, accent=False, second=None, ink=None):
    """A key: a moulded cap with a shallow dish, legends carved in and filled with paint.
    Every key follows one layout (design.json system.legend): its light is a slim bar at the top,
    a transport key's glyph below that, then its name, then what SHIFT makes it, in SHIFT's orange."""
    name = f"key-{ident}"
    obj, info = cap(c, r, w, h, material=KEY_ACCENT if accent else KEY, name=name)
    x0, y0, x1, y1, cx, cy = info
    room = x1 - x0 - 2 * KEY_SHAPE["dishInset"] - 0.1
    # The dish is the bottom of a large, flattened ball: it runs out into the top with no edge.
    dish, deep = KEY_SHAPE["dish"], KEY_SHAPE["dishRadius"]
    rim_x, rim_y = (x1 - x0) / 2 - KEY_SHAPE["dishInset"], (y1 - y0) / 2 - KEY_SHAPE["dishInset"]
    spread = deep / math.sqrt(2 * dish * deep - dish * dish)
    ax, ay, middle = rim_x * spread, rim_y * spread, CAP_Z - dish + deep

    dished = h > 1  # the slim keys stay flat

    def surface(x, y):
        """How high the dished top is here."""
        inside = 1 - ((x - cx) / ax) ** 2 - ((y - cy) / ay) ** 2
        return min(CAP_Z, middle - deep * math.sqrt(max(0.0, inside))) if dished else CAP_Z

    if dished:
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=6, radius=1.0, location=(cx * M, cy * M, middle * M))
        scoop = bpy.context.object
        for poly in scoop.data.polygons:
            poly.use_smooth = True
        scoop.scale = (ax * M, ay * M, deep * M)
        subtract(obj, scoop)

    def carve(shape, fill, x, y):
        engrave(obj, name, shape, fill, top=surface(x, y))

    def legend(words, x, y, size, fill, width=room):
        size = fit(words, size, width)
        carve(lambda z0, z1: solid_text(words, x, y, size, z0, z1), fill, x, y)

    ink = ink or (PRINT_ON_ACCENT if accent else PRINT)
    shift_ink = PRINT_ON_ACCENT if accent else PRINT_SHIFT
    if h == 1:
        # A slim key: its light a short bar at the left, its name in the middle of the rest.
        start = x0 + (0.62 if light else 0.2)
        if light:
            window(obj, name, f"led-{ident}", x0 + 0.38, cy, surface, width=0.3)
        legend(words, (start + x1 - 0.2) / 2, cy, NAME_SIZE, ink, x1 - 0.2 - start)
        return info
    if light:
        window(obj, name, f"led-{ident}", cx, y1 - KEY_SHAPE["lightFromTop"], surface)
    # The print as one block of lines: the name (wrapped if long), then the SHIFT function.
    block = [(line, NAME_SIZE, ink) for line in lines(words, NAME_SIZE, room)]
    if second:
        block.append((second, SECOND_SIZE, shift_ink))
    steps = [size * LINE_GAP for _, size, _ in block]
    if glyph:
        # Transport: the glyph in the upper part, the words in a block under it.
        gy = y1 - KEY_SHAPE["lightFromTop"] - 0.62
        glyph(lambda shape, fill: carve(shape, fill, cx, gy), cx, gy, ink)
        top = gy - 0.48
    else:
        # The block sits in the middle of the face under the light, the same on every key.
        under = y1 - KEY_SHAPE["lightFromTop"] - 0.12
        top = (under + y0 + 0.1) / 2 + sum(steps) / 2
    y = top
    for (words_line, size, fill), step in zip(block, steps):
        y -= step / 2
        legend(words_line, cx, y, size, fill)
        y -= step / 2
    return info


def window(obj, owner, light, x, y, surface, width=None):
    """A slim frosted light set into the cap, a hair below its face: the one shape of a key's light."""
    lw, lh = width or KEY_SHAPE["lightWidth"], KEY_SHAPE["lightHeight"]
    top = surface(x, y)
    slot = prism("slot", x - lw / 2 - 0.02, y - lh / 2 - 0.02, x + lw / 2 + 0.02, y + lh / 2 + 0.02, top - 0.05, top + 1, KEY, corner=lh / 2 + 0.02, edge=0)
    for poly in slot.data.polygons:
        poly.use_smooth = False
    subtract(obj, slot)
    bar = prism(light, x - lw / 2, y - lh / 2, x + lw / 2, y + lh / 2, top - 0.06, top - 0.012, LED, corner=lh / 2 * 0.98, edge=0.008, edge_segments=2)
    remember(light, bar)
    children[light] = owner


def rec_glyph(carve, cx, cy, ink):
    carve(lambda z0, z1: annulus("ring", cx, cy, 0.19, 0.36, z0, z1, PRINT, verts=96), ink)


def dub_glyph(carve, cx, cy, ink):
    """RECORD's ring, smaller, with a plus: record more on top."""
    carve(lambda z0, z1: annulus("ring", cx - 0.2, cy, 0.13, 0.26, z0, z1, PRINT, verts=96), ink)
    for w, hh in ((0.34, 0.08), (0.08, 0.34)):
        carve(lambda z0, z1, w=w, hh=hh: prism("plus", cx + 0.32 - w / 2, cy - hh / 2, cx + 0.32 + w / 2, cy + hh / 2, z0, z1, PRINT, corner=0.035, edge=0), ink)


def play_glyph(carve, cx, cy, ink):
    def triangle(z0, z1):
        o = cylinder("tri", cx, cy, 0.3, z0, z1, PRINT, edge=0, verts=3)
        o.rotation_euler = (0, 0, math.radians(-90))
        return o

    carve(triangle, PRINT_DARK)


def stop_glyph(carve, cx, cy, ink):
    carve(lambda z0, z1: prism("sq", cx - 0.2, cy - 0.2, cx + 0.2, cy + 0.2, z0, z1, PRINT, corner=0.04, edge=0), PRINT_DARK)


# ---------- knobs ----------
with open(os.path.join(HERE, "controls.json"), encoding="utf-8") as file:
    KNOB_SPECS = __import__("json").load(file)["knobs"]
RING = mat("ring", BODY_COLORS["ring"], rough=0.55)  # frosted light pipe, lit by the app


def annulus(name, cx, cy, r_in, r_out, z0, z1, material, verts=128):
    """A flat ring: the light pipe around a knob."""
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    rings = []
    for r, z in ((r_in, z0), (r_out, z0), (r_out, z1), (r_in, z1)):
        rings.append([bm.verts.new(((cx + r * math.cos(2 * math.pi * i / verts)) * M, (cy + r * math.sin(2 * math.pi * i / verts)) * M, z * M)) for i in range(verts)])
    for k in range(4):
        a, b = rings[k], rings[(k + 1) % 4]
        for i in range(verts):
            j = (i + 1) % verts
            bm.faces.new((a[i], a[j], b[j], b[i]))
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(material)
    for poly in o.data.polygons:
        poly.use_smooth = True
    return o


def knob(ident, c, r, size, words, small=False, push=False, second=None):
    """A solid knob in a well, a light pipe ring round it, a notch to show where it points."""
    plate, info = cap(c, r, size, size, name=f"plate-{ident}")
    x0, y0, x1, y1, cx, cy = info
    side = x1 - x0
    well_r = side * (0.27 if small else 0.36)
    # Room under the knob for its name, and for what SHIFT does under that.
    kcy = cy + (0.12 if words else 0) + (SECOND_SIZE * LINE_GAP * 0.8 if second else 0)
    subtract(plate, cylinder("well", cx, kcy, well_r, CAP_Z - 0.32, CAP_Z + 1, CAP, edge=0))
    body_r = well_r * (0.74 if small else 0.78)
    remember(f"ring-{ident}", annulus(f"ring-{ident}", cx, kcy, body_r + 0.05, well_r - 0.01, CAP_Z - 0.3, CAP_Z - 0.06, RING))
    name = f"knob-{ident}"
    # The top is created first so the joined knob turns around its centre.
    top = cylinder(name, cx, kcy, body_r * 0.985, CAP_Z + 1.0, CAP_Z + 1.25, DISC, edge=0.22, segments=10)
    # The notch: a groove from near the middle to the rim, pointing up at rest.
    bpy.ops.mesh.primitive_cube_add(size=1, location=(cx * M, (kcy + body_r * 0.62) * M, (CAP_Z + 1.25) * M))
    groove = bpy.context.object
    groove.scale = (0.09 * M, body_r * 0.85 * M, 0.16 * M)
    bpy.ops.object.transform_apply(scale=True)
    subtract(top, groove)
    # The groove is filled dark, so where the knob points reads from across the room.
    pointer = prism(f"{name}-pointer", cx - 0.04, kcy + body_r * 0.2, cx + 0.04, kcy + body_r * 0.72, CAP_Z + 1.25 - 0.077, CAP_Z + 1.25 - 0.012, PRINT_DARK, corner=0.04, edge=0)
    if push:
        # A shallow dish in the middle says it can be pushed.
        bpy.ops.mesh.primitive_uv_sphere_add(segments=64, ring_count=32, radius=1.0, location=(cx * M, kcy * M, (CAP_Z + 1.25 + 1.2 - 0.07) * M))
        dish = bpy.context.object
        dish.scale = (body_r * 0.55 * 3.2 * M, body_r * 0.55 * 3.2 * M, 1.2 * M)
        subtract(top, dish)
    remember(name, top)
    remember(name, pointer)
    # A smooth tall body, with a fine grip band just under the top.
    remember(name, cylinder("body", cx, kcy, body_r, CAP_Z - 0.28, CAP_Z + 0.62, DISC, edge=0.03, segments=3))
    remember(name, knurl("grip", cx, kcy, body_r * 1.004, CAP_Z + 0.6, CAP_Z + 1.04, DISC, ridges=90, depth=0.018))
    spec = KNOB_SPECS[ident]
    if "default" in spec:
        share = (spec["default"] - spec["min"]) / (spec["max"] - spec["min"])
        a = math.radians(-150 + 300 * share)
        reach = well_r + 0.15
        engrave(plate, f"plate-{ident}", lambda z0, z1: cylinder("default", cx + math.sin(a) * reach, kcy + math.cos(a) * reach, 0.07, z0, z1, PRINT, edge=0, verts=32), PRINT)
    if words:
        # With a SHIFT function, it sits under the name in SHIFT's orange, as on every key.
        name_y = y0 + 0.36 + (SECOND_SIZE * LINE_GAP if second else 0)
        engrave(plate, f"plate-{ident}", lambda z0, z1: solid_text(words, cx, name_y, NAME_SIZE, z0, z1), PRINT)
        if second:
            engrave(plate, f"plate-{ident}", lambda z0, z1: solid_text(second, cx, y0 + 0.36, SECOND_SIZE, z0, z1), PRINT_SHIFT)


# ---------- layout (grid columns 0-21, rows 0-21) ----------
knob("volume", 0, 0, 5, "MAIN VOLUME", small=True)
# Under the volume, the edit that works anywhere: take back, and bring back.
key("undo", 0, 5, 2.5, 1, "UNDO")
key("redo", 2.5, 5, 2.5, 1, "REDO")

_, scr = cap(5, 0, 12, 6, material=GLASS, name="screen_cap")
sx0, sy0, sx1, sy1, scx, scy = scr
bpy.ops.mesh.primitive_plane_add(size=1, location=(scx * M, scy * M, (CAP_Z + 0.003) * M))
plane = bpy.context.object
plane.name = "screen"
plane.scale = ((sx1 - sx0 - 0.7) * M, (sy1 - sy0 - 0.62) * M, 1)
bpy.ops.object.transform_apply(scale=True)
plane.data.materials.append(SCREEN)
remember("screen", plane)

meter_cap, meter = cap(17, 0, 5, 2, name="meter")
mx0, my0, mx1, my1, mcx, mcy = meter
# The segments sit behind one smoked window, flush with the cap like a real meter's lens: a shallow
# pocket with crisp walls, its floor dark glass, the flat segments a hair under the face.
METER_FLOOR = CAP_Z - 0.045
lens = prism("meter_window", mx0 + 0.32, mcy - 0.36, mx1 - 0.32, mcy + 0.36, METER_FLOOR, CAP_Z + 1, GLASS, corner=0.1, edge=0)
for poly in lens.data.polygons:
    poly.use_smooth = False
subtract(meter_cap, lens, finish=True)
for row, dy in enumerate((0.17, -0.17)):
    for i in range(9):
        lx = mx0 + 0.55 + i * ((mx1 - mx0 - 1.1) / 8)
        name = f"led-meter-{row}-{i}"
        seg = prism(name, lx - 0.15, mcy + dy - 0.07, lx + 0.15, mcy + dy + 0.07, METER_FLOOR - 0.01, CAP_Z - 0.015, LED, corner=0.015, edge=0)
        for poly in seg.data.polygons:
            poly.use_smooth = False
        remember(name, seg)
engrave(meter_cap, "meter", lambda z0, z1: solid_text("OUT", mx0 + 0.3, my0 + 0.22, PLATE_SIZE, z0, z1, align="LEFT"), PRINT)

knob("speed", 5, 6, 4, "SOUND SPEED", second="TEMPO")
knob("pitch", 9, 6, 4, "PITCH", second="SWING")
knob("space", 13, 6, 4, "SPACE", second="BARS")

# The screens, all in one block; each key lights while its screen shows. Then the song's sequences.
key("sounds", 0, 6, 2.5, 2, "SOUNDS", light=True)
key("sample", 2.5, 6, 2.5, 2, "SAMPLE", light=True)
key("chop", 0, 8, 2.5, 2, "CHOP", light=True)
key("pad", 2.5, 8, 2.5, 2, "PAD", light=True, second="LOOP")
key("steps", 0, 10, 2.5, 2, "STEPS", light=True)
key("mix", 2.5, 10, 2.5, 2, "MIX", light=True, second="MASTER")
key("song", 0, 12, 2.5, 2, "SONG", light=True, second="SAVE")
key("seq", 2.5, 12, 2.5, 2, "NEXT SEQ", second="NEW")

# This pad: a slim metal module for its level (a thin slot, a metal cap, three lights) beside what a press does to it.
fad, fad_info = cap(0, 14, 2.5, 6, material=SATIN, name="fader_plate")
fx0, fy0, fx1, fy1, fcx, fcy = fad_info
SLOT_BOTTOM, SLOT_TOP = fy0 + 1.4, fy1 - 0.6
subtract(fad, prism("slot_cut", fcx - 0.08, SLOT_BOTTOM, fcx + 0.08, SLOT_TOP, CAP_Z - 0.3, CAP_Z + 1, CAP, corner=0.075, edge=0))
remember("fader_plate", prism("slot_floor", fcx - 0.08, SLOT_BOTTOM, fcx + 0.08, SLOT_TOP, CAP_Z - 0.31, CAP_Z - 0.29, POCKET, corner=0.075, edge=0))
engrave(fad, "fader_plate", lambda z0, z1: solid_text("PAD LEVEL", fcx, fy0 + 0.4, PLATE_SIZE, z0, z1), PRINT_ON_METAL)
for i, dx in enumerate((-0.3, 0.0, 0.3)):
    led("fader_plate", f"led-level-{i}", fcx + dx, fy0 + 0.95, r=0.1, seat=fad)
# The cap sits at the bottom of its travel; the app moves it up by the pad's volume.
travel_bottom = SLOT_BOTTOM + 0.35
remember("fader-cap", prism("fader-cap", fcx - 0.8, travel_bottom - 0.35, fcx + 0.8, travel_bottom + 0.35, CAP_Z + 0.05, CAP_Z + 0.55, SATIN, corner=0.34, edge=0.16, edge_segments=8))

key("copy", 2.5, 14, 2.5, 2, "COPY", light=True, second="DOUBLE")
key("mute", 2.5, 16, 2.5, 2, "MUTE", light=True, second="SOLO")
key("erase", 2.5, 18, 2.5, 2, "ERASE", light=True, second="CLEAR PAD")
# SHIFT's name is printed in the same orange as every SHIFT function, so the two read as one.
key("shift", 0, 20, 5, 2, "SHIFT", light=True, ink=PRINT_SHIFT)

# Right block, a row per job, read top down. First what the pads play (notes of one sound, or one
# sound soft to hard); then how they play (repeating, moving the effects); then which pads and how
# hard; last, the tempo, right above SELECT, which sets it.
key("notes", 17, 2, 2.5, 2, "NOTES", light=True, second="CHORDS")
key("levels", 19.5, 2, 2.5, 2, "SOFT TO HARD", light=True, second="LEVELS KIND")
key("repeat", 17, 4, 2.5, 2, "REPEAT", light=True, second="LATCH")
key("fx", 19.5, 4, 2.5, 2, "FX PADS", light=True)
key("bank", 17, 6, 2.5, 2, "BANK", light=True, second="PREV")
key("full", 19.5, 6, 2.5, 2, "ALWAYS HARD", light=True)
# Tempo sits right above SELECT: TAP TEMPO opens the TEMPO page, and SELECT sets it there.
key("tap", 17, 8, 2.5, 2, "TAP TEMPO", second="MATCH")
key("click", 19.5, 8, 2.5, 2, "METRONOME", second="TEMPO", light=True)
knob("select", 17, 10, 5, "SELECT · PUSH", small=True, push=True)
# How recording works sits right above RECORD: knob moves, and the timing hits snap to.
key("auto", 17, 15, 2.5, 2, "KNOB REC", light=True, second="CLEAR")
key("tc", 19.5, 15, 2.5, 2, "SNAP", light=True, second="SWING")
key("record", 17, 17, 2.5, 2.5, "RECORD", light=True, glyph=rec_glyph, accent=True, second="COUNT-IN")
key("overdub", 19.5, 17, 2.5, 2.5, "OVERDUB", light=True, glyph=dub_glyph)
key("stop", 17, 19.5, 2.5, 2.5, "STOP", glyph=stop_glyph)
key("play", 19.5, 19.5, 2.5, 2.5, "PLAY", light=True, glyph=play_glyph, second="PREVIEW")

# pads, top row first: 13-16 / 9-12 / 5-8 / 1-4 (pad ids 12-15, 8-11, 4-7, 0-3). Each wears its
# number, counted from the bottom left as on a drum machine: the same number as its step on STEPS
# and its strip on MIX, and the one after the bank letter at the top of the screen.
for ri in range(4):
    for ci in range(4):
        pad_id = (3 - ri) * 4 + ci
        name = f"pad-{pad_id}"
        obj, info = cap(5 + ci * 3, 10 + ri * 3, 3, 3, material=CAP, name=name, pad=True)
        x0, y0, x1, y1, cx, cy = info
        bpy.ops.mesh.primitive_uv_sphere_add(segments=128, ring_count=64, radius=1.0, location=(cx * M, (cy + 0.1) * M, (CAP_Z + 3.0 - 0.1) * M))
        scoop = bpy.context.object
        # Smooth, so the dish takes the sphere's true normals and shows no rings.
        for poly in scoop.data.polygons:
            poly.use_smooth = True
        scoop.scale = (3.4 * M, 3.4 * M, 3.0 * M)
        subtract(obj, scoop)
        # Mirrors the number in the other corner, clear of the cap's rounded edge so its lens sits flat.
        led(name, f"led-pad-{pad_id}", x1 - 0.45, y1 - 0.45, r=0.11, seat=obj)
        # Its number, small in the other top corner.
        engrave(obj, name, lambda z0, z1, k=str(pad_id + 1), x=x0 + 0.33, y=y1 - 0.45: solid_text(k, x, y, 0.26, z0, z1, align="LEFT"), PRINT_SOFT)



# ---------- deck ----------
# One milled metal panel over the whole face, every key and module up through its own hole, and the
# pads lower down in a dark rubber bed cut out of it: hard keys on metal, soft pads in rubber.
BED = (LEFT + 5 * G + PAD_SHAPE["gap"] / 2 - DECK["bedMargin"], TOPY - 22 * G + PAD_SHAPE["gap"] / 2 - DECK["bedMargin"], LEFT + 17 * G - PAD_SHAPE["gap"] / 2 + DECK["bedMargin"], TOPY - 10 * G - PAD_SHAPE["gap"] / 2 + DECK["bedMargin"])
DECK_METAL = mat("deck", BODY_COLORS["deck"], rough=0.5, metal=1.0)
deck = prism("deck", LEFT, TOPY - ROWS * G, LEFT + COLS * G, TOPY, FLOOR_Z + 0.02, DECK_Z, DECK_METAL, corner=0.3, edge=0)
room = DECK["clearance"]
cuts = [prism("hole", x0 - room, y0 - room, x1 + room, y1 + room, FLOOR_Z, DECK_Z + 1, MILLED, corner=corner + room, edge=0) for x0, y0, x1, y1, corner in cap_holes]
cuts.append(prism("bed_hole", *BED, FLOOR_Z, DECK_Z + 1, MILLED, corner=DECK["bedCorner"], edge=0))
bpy.ops.object.select_all(action="DESELECT")
for o in cuts:
    for poly in o.data.polygons:
        poly.use_smooth = False
    o.select_set(True)
bpy.context.view_layer.objects.active = cuts[0]
bpy.ops.object.join()
subtract(deck, bpy.context.object)
remember("frame", deck)
remember("frame", prism("pad_bed", *BED, DECK_Z - DECK["bedDepth"] - 0.03, DECK_Z - DECK["bedDepth"], RUBBER, corner=DECK["bedCorner"], edge=0))

# Move it all so the feet stand on the table.
for o in list(bpy.context.scene.objects):
    if o.parent is None:
        o.location.z -= GROUND * M

def bake_occlusion():
    """Bakes how open the studio is to every vertex into its colour, so the app can shade the gaps
    between caps, the wells round knobs and the sockets as a real object is shaded there."""
    spec = MATERIAL["occlusion"]
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = spec["samples"]
    world = bpy.data.worlds.new("bake")
    world.light_settings.distance = spec["distance"]
    scene.world = world
    scene.render.bake.target = "VERTEX_COLORS"
    # The cut-up body is spanned by long slivers, which would smear the bake, and the knobs' fine
    # grip ridges would flicker dark and light: they stay unshaded.
    skip = ("screen", "signature", "frame", "fader_plate", "port-gain")
    meshes = [o for o in scene.objects if o.type == "MESH" and o.name not in skip and not o.name.startswith("knob-")]
    bpy.ops.object.select_all(action="DESELECT")
    for o in meshes:
        layer = o.data.color_attributes.new("occlusion", "FLOAT_COLOR", "POINT")
        o.data.color_attributes.active_color = layer
        o.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    bpy.ops.object.bake(type="AO")


if not RENDER:
    finalize()
    bake_occlusion()
    bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", export_apply=True, export_yup=True, export_extras=True, export_cameras=False, export_lights=False, export_vertex_color="ACTIVE")
    sys.exit(0)

# ---------- render (design previews only) ----------
bpy.ops.mesh.primitive_plane_add(size=6, location=(0, 0, 0))
bpy.context.object.data.materials.append(mat("studio", "#f2f2f2", rough=0.95))
world = bpy.data.worlds.new("w")
scene.world = world
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.3


def light(name, loc, rot, size, energy):
    data = bpy.data.lights.new(name, "AREA")
    data.size = size
    data.energy = energy
    o = bpy.data.objects.new(name, data)
    scene.collection.objects.link(o)
    o.location = loc
    o.rotation_euler = [math.radians(a) for a in rot]


light("top", (0, 0.5, 0.9), (-29, 0, 0), 1.4, 26)
light("key", (-0.6, 0.3, 0.45), (-30, -50, 0), 0.8, 16)
light("fill", (0.0, -0.9, 0.6), (55, 0, 0), 1.0, 5)
cam_data = bpy.data.cameras.new("cam")
cam_data.lens = 190
cam = bpy.data.objects.new("cam", cam_data)
scene.collection.objects.link(cam)
tilt = math.radians(9)
cam.location = (0, -1.6 * math.sin(tilt), 1.6 * math.cos(tilt))
cam.rotation_euler = (tilt, 0, 0)
scene.camera = cam
scene.render.engine = "CYCLES"
scene.cycles.samples = SAMPLES
scene.cycles.use_denoising = True
scene.render.resolution_x = scene.render.resolution_y = 1600
scene.render.filepath = OUT
scene.view_settings.view_transform = "Khronos PBR Neutral"
scene.view_settings.exposure = -1.25
bpy.ops.render.render(write_still=True)
