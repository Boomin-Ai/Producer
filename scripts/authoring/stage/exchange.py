"""Rebuild the editable Exchange soundstage and bake calibrated Cycles plates.

Run inside a trusted, local Blender process. No third-party assets, scripts,
downloads or input footage required. All geometry is generated in metres.
"""
import argparse
import json
from math import cos, pi, radians, sin, sqrt
from pathlib import Path
import random
import sys

HERE = Path(__file__).resolve().parent


def validate(recipe):
    if recipe["format"] != "producer.stage/1":
        raise ValueError("Unrecognized stage recipe")
    for key in ("wide", "tall"):
        host, data = recipe[key]["host"], recipe[key]["data"]
        for x, y, w, h in (host, data):
            if not (0 < x < x+w < 1 and 0 < y < y+h < 1 and w > 0.1 and h > 0.1):
                raise ValueError(f"Display outside the frame in {key}")
        ax, ay, aw, ah = host
        bx, by, bw, bh = data
        if (ax < bx+bw and bx < ax+aw and ay < by+bh and by < ay+ah):
            raise ValueError(f"Overlapping displays in {key}")
    if not 22 <= recipe["lens"] <= 70 or not -4 <= recipe["exposure"] <= 4:
        raise ValueError("Invalid studio camera")
    motion = recipe["louvers"]
    if not (0.1 <= motion["mass"] <= 5 and 0 < motion["stiffness"] < 100
            and 0 <= motion["drag"] <= 20 and 0 <= motion["excursion"] < 65):
        raise ValueError("Invalid kinetic fin settings")
    if len(recipe["mark"]) != 3 or not all(isinstance(w, str) and w.strip() for w in recipe["mark"]):
        raise ValueError("Provide three title parts")
    return recipe


def rgb(h):
    def linear(c):
        c = int(c, 16) / 255.
        return ((c + .055) / 1.055) ** 2.4 if c > .04045 else c / 12.92
    if len(h) != 6:
        raise ValueError("Each colour needs six hex digits")
    return tuple(linear(h[i:i+2]) for i in (0, 2, 4))


def rgba(h):
    return (*rgb(h), 1)


def motion_curve(index, spec, count=150):
    """Integrate a torque impulse against damped torsion springs at 240 Hz."""
    torque = radians(spec["excursion"]) * sqrt(spec["stiffness"] * spec["mass"])
    x = v = 0.
    for frame in range(count):
        yield frame+1, x
        for substep in range(8):
            if frame == 9 + index * 2 and substep == 0:
                v += torque / spec["mass"]
            v -= (spec["stiffness"] * x + spec["drag"] * v) / (spec["mass"] * 240)
            x += v / 240


def ramp(node, colors):
    r = node.color_ramp
    for i, (at, color) in enumerate(colors):
        elem = r.elements[i] if i < 2 else r.elements.new(at)
        elem.position = at
        elem.color = rgba(color)
    return r


def material(name, color, metal=0., rough=.34, light=0., grain=None):
    m = bpy.data.materials.new(name)
    m.diffuse_color = rgba(color)
    m.use_nodes = True
    tree = m.node_tree
    node, connect = tree.nodes.new, tree.links.new
    shader = tree.nodes.get('Principled BSDF')
    sock = shader.inputs
    sock["Base Color"].default_value = rgba(color)
    sock["Metallic"].default_value = metal
    sock["Roughness"].default_value = rough
    if light:
        sock["Emission Color"].default_value = rgba(color)
        sock["Emission Strength"].default_value = light
        # Long, narrow LED strips should appear to glossy and camera rays.
        # Key and bounce light are supplied by larger, low-variance emitters.
        if hasattr(m, 'cycles') and hasattr(m.cycles, 'emission_sampling'):
            m.cycles.emission_sampling = 'NONE'
    if grain:
        scale, detail, colors, amount, depth = grain
        uv = node("ShaderNodeTexCoord")
        uv.location = (-1150, 240)
        stretch = node("ShaderNodeVectorMath")
        stretch.location = (-945, 240)
        stretch.operation = 'MULTIPLY'
        stretch.inputs[1].default_value = scale
        connect(uv.outputs['Object'], stretch.inputs[0])
        noise = node("ShaderNodeTexNoise")
        noise.location = (-720, 240)
        noise.inputs['Scale'].default_value = 1.
        noise.inputs['Detail'].default_value = detail
        noise.inputs['Roughness'].default_value = .67
        noise.inputs['Distortion'].default_value = .58
        connect(stretch.outputs[0], noise.inputs[0])
        tint = node("ShaderNodeValToRGB")
        tint.location = (-445, 260)
        ramp(tint, colors)
        connect(noise.outputs['Fac'], tint.inputs[0])
        connect(tint.outputs['Color'], sock['Base Color'])
        bump = node("ShaderNodeBump")
        bump.location = (-380, -45)
        bump.inputs['Strength'].default_value = amount
        bump.inputs['Distance'].default_value = depth
        connect(noise.outputs['Fac'], bump.inputs['Height'])
        connect(bump.outputs['Normal'], sock['Normal'])
    return m


def group(name):
    global active
    active = bpy.data.collections.new(name)
    scene.collection.children.link(active)


def add(name, data, xyz=(0., 0., 0.)):
    ob = bpy.data.objects.new(name, data)
    active.objects.link(ob)
    ob.location = xyz
    return ob


def mesh(name, material, vertices, faces, xyz=(0, 0, 0), edge=0.):
    data = bpy.data.meshes.new(name)
    data.from_pydata(vertices, [], faces)
    data.materials.append(material)
    data.update()
    obj = add(name, data, xyz)
    if edge:
        b = obj.modifiers.new("Rounded edge", 'BEVEL')
        b.width, b.segments = edge, 3
        b.harden_normals = True
        obj.modifiers.new("Machined highlights", "WEIGHTED_NORMAL")
    return obj


def box(name, mat, pos, size, edge=0., turn=0.):
    x, y, z = (v/2 for v in size)
    v = [(-x, -y), (x, -y), (x, y), (-x, y)]
    verts = [(a, b, c) for c in (-z, z) for a, b in v]
    faces = [(3, 2, 1, 0), (4, 5, 6, 7)]
    faces.extend((i, (i+1)%4, (i+1)%4+4, i+4) for i in range(4))
    ob = mesh(name, mat, verts, faces, pos, edge)
    ob.rotation_euler.z = turn
    return ob


def band(name, mat, center, radius, thickness, height, limit, bevel=0.):
    """A circular reveal, facing the lens."""
    points, faces = [], []
    for i in range(97):
        t = (-1 + i/48) * limit
        for r, z in [(radius, -height/2), (radius-thickness, -height/2),
                     (radius-thickness, height/2), (radius, height/2)]:
            points.append((r*sin(t), -r*cos(t), z))
        if i:
            a = 4*(i-1)
            for j in range(4):
                b = a + (j+1)%4
                faces.append((a+j, b, b+4, a+j+4))
    faces.extend(((3, 2, 1, 0), (384, 385, 386, 387)))
    return mesh(name, mat, points, faces, center, bevel)


def area(name, xyz, target, tint, watts, width, height):
    light = bpy.data.lights.new(name, 'AREA')
    light.shape = 'RECTANGLE'
    light.energy = watts
    light.size = width
    light.size_y = height
    light.color = rgb(tint)
    obj = add(name, light, xyz)
    obj.rotation_euler = (Vector(target)-obj.location).to_track_quat('-Z', 'Y').to_euler()
    return obj


def typeface(text, name, font, mat, cx, cy, cz, width, height):
    path = Path('/System/Library/Fonts/Supplemental') / (font + '.ttf')
    data = bpy.data.curves.new(name, "FONT")
    if path.exists():
        data.font = bpy.data.fonts.load(str(path), check_existing=True)
    data.body = text
    data.align_x = 'CENTER'
    data.align_y = 'CENTER'
    data.space_character = 1.03
    data.extrude = .049
    data.bevel_depth = .005
    data.bevel_resolution = 3
    data.resolution_u = 12
    data.materials.append(mat)
    obj = add(name, data, (cx, cy, cz))
    obj.rotation_euler.x = pi/2
    bpy.context.view_layer.update()
    offset = sum((Vector(v) for v in obj.bound_box), Vector()) / 8.
    sx, sy = width/obj.dimensions.x, height/obj.dimensions.y
    obj.scale = (sx, sy, min(sx, sy))
    obj.location.x -= sx * offset.x
    obj.location.z -= sy * offset.y
    return obj


def skyline(spec):
    group("05     •     Lower Manhattan    /    evening")
    world = scene.world
    world.use_nodes = True
    tree = world.node_tree
    back = tree.nodes.get("Background")
    back.inputs['Strength'].default_value = 1.2
    coords = tree.nodes.new("ShaderNodeTexCoord")
    coords.location = (-700, 0)
    sep = tree.nodes.new("ShaderNodeSeparateXYZ")
    sep.location = (-500, 0)
    convert = tree.nodes.new("ShaderNodeMath")
    convert.operation = 'MULTIPLY'
    convert.inputs[1].default_value = -1.0
    convert.location = (-320, 0)
    sky = tree.nodes.new("ShaderNodeValToRGB")
    sky.location = (-130, 0)
    back.location = (180, 0)
    tree.nodes.get("World Output").location = (400, 0)
    world.cycles.sampling_method = "NONE"
    level = H*.5/d
    ramp(sky, [(0., '1A1529'), (.48*level, '514273'), (.64*level, 'FFAA6E'),
               (.72*level, 'CC7B65'), (.85*level, '4F4892'), (level, '222053')])
    tree.links.new(coords.outputs['Normal'], sep.inputs[0])
    tree.links.new(sep.outputs['Z'], convert.inputs[0])
    tree.links.new(convert.outputs[0], sky.inputs[0])
    tree.links.new(sky.outputs[0], back.inputs[0])
    draw = random.Random(spec["seed"])
    dark = [material(f"Building 0{i}", h, .18, .38, .7)
            for i, h in enumerate(['1B1930', '101626', '12142D', '26263C', '0D0E24'])]
    neon = [material("Night windows", color, 0., .32, strength)
            for color, strength in [('FFBF70', 2.3), ('FFD59F', .95), ('C6D6FF', 1.3),
                                    ('FF7D35', 1.58), ('9A9AE8', 1.15), ('FF2F26', 6.5)]]
    lights = [[] for _ in neon]

    def lit(index, x, y, z, w, h):
        lights[index].extend([(x, y, z), (x+w, y, z), (x+w, y, z+h), (x, y, z+h)])

    # Layered towers composed in angular coordinates. Each window is real
    # geometry, batched into a single emissive mesh per kind of glass.
    s = H/4.5
    for layer, gap in enumerate([2.6, 4.6]):
        y = d*(gap-1)
        x = -W*.69
        while x < W*.69:
            w = draw.uniform(.16, .53)*s
            h = draw.uniform(.22+layer*.05, .421+layer*.03)*H
            if draw.random() > .75:
                h += .23*s
            length = w*draw.uniform(.45, .75)
            mat = draw.choice(dark)
            box("Tower", mat, ((x+w/2)*gap, y+length*gap*.5, h*gap*.5),
                (w*gap, length*gap, h*gap))
            if draw.random() < .3:
                box("Tower • mechanical", mat, ((x+w/2)*gap, y+length*gap*.46, h*gap),
                    (w*gap*.68, length*gap*.68, .078*gap))
                lit(5, (x+w*.62)*gap, y-.002, (h+.038)*gap, .008*gap, .008*gap)
            columns = max(4, int(w/(.023*s)))
            step = draw.uniform(.019, .037)*s
            style = draw.choice([0, 1, 2, 4])
            for j in range(int(min(h, .78) / step)):
                for k in range(columns):
                    if draw.random() < .52:
                        continue
                    lit(style if draw.random() < .65 else draw.randrange(5),
                        (x+(k+.13)*w/columns)*gap, y-.003, (h-(j+1.15)*step)*gap,
                        w/columns*gap*draw.uniform(.37, .76), step*gap*.42)
            x += w + draw.uniform(.023, .19)*s
    for side in [-1, 1]:
        x = side * W * (.352 if side < 0 else .378)
        f = 2.07
        y = (f - 1)*d
        h = (.428 if side < 0 else .406)*H
        for i in range(5):
            w = (.238-.045*i)*s
            z = h + i*.049*s
            box("Spire • Setback", dark[1], (x*f, y+w*f*.5, z*f*.5), (w*f, w*f, z*f))
            lit(0, (x-w*.49)*f, y-.012, (z-.012)*f, w*.98*f, .007*f)
            if i:
                for n in range(4):
                    lit(2, (x-w*.38+n*w*.25)*f, y-.014, (z-.042)*f, w*.1*f, .023*f)
            else:
                for row in range(21):
                    for column in range(9):
                        if draw.random() < .77:
                            lit(draw.randrange(5), (x-w*.45+column*w*.105)*f, y-.015,
                                (z-.026-row*.021)*f, w*.052*f, .011*f)
        lit(1, x*f, y-.012, (h+.19)*f, .003*f, .114*f)
        lit(5, x*f, y-.012, (h+.31)*f, .01*f, .01*f)
    for mat, vertices in zip(neon, lights):
        if vertices:
            mesh("Manhattan • windows", mat, vertices,
                 [(i, i+1, i+2, i+3) for i in range(0, len(vertices), 4)])


def panel(name, rect):
    x, y, w, h = rect
    x, z = (x + w*.5 - .5)*W, (.5 - y - h*.5)*H
    w, h = w*W, h*H
    # Each surface coincides with the projection at exactly Y = 0.
    trim = .023 if not tall else .012
    for suffix, mat, depth, extra, thick, edge in [
        ("Carcass", satin, .14, trim*3.8, .19, trim*.72),
        ("Soft white reveal", warm, .044, trim*3.42, .010, .002),
        ("Anodised champagne", brass, .038, trim*3.2, .024, trim*.36),
        ("Black surround", ink, .023, trim*2.44, .017, trim*.31),
        ("Hairline", gold, .013, trim*.83, .009, .002),
        ("Keyline", ink, .008, trim*.57, .008, .001),
        ("Glass", glass, .004, .0, .008, .001)]:
        obj = box(f"{name}   /   {suffix}", mat, (x, depth, z), (w+extra, thick, h+extra), edge)
    obj["producer_surface"] = name.lower()
    obj["producer_rect"] = rect
    # Editable material visible in reflections only once the compositor binds
    # dynamic media into the projection of this plane.
    color = bpy.data.materials.new(name+" • pool")
    color.use_nodes = True
    tree = color.node_tree
    node, connect = tree.nodes.new, tree.links.new
    emit = node("ShaderNodeEmission")
    emit.location = (0, 0)
    coords = node("ShaderNodeTexCoord")
    coords.location = (-940, 0)
    split = node("ShaderNodeSeparateXYZ")
    split.location = (-734, 0)
    tint = node("ShaderNodeValToRGB")
    tint.location = (-480, 0)
    ramp(tint, [(0., "42315A" if name == "DATA" else "3A2E27"), (.57, "10101B"), (1., "11101C")])
    connect(coords.outputs['Generated'], split.inputs[0])
    connect(split.outputs['Z'], tint.inputs[0])
    connect(tint.outputs[0], emit.inputs[0])
    connect(emit.outputs[0], tree.nodes.get("Material Output").inputs['Surface'])
    color.cycles.emission_sampling = "NONE"
    obj.data.materials[0] = color
    return obj


def sign(spec):
    group("01     •     Marquee    /    raised type")
    token = spec["mark"]
    ink_light = material("Letter • opal", "FFF3D8", .54, .19, .77)
    acid = material("Letter • glass", spec["palette"]["signal"], .38, .19, .64)
    sw = W*(.587 if tall else .52)
    sh = H*(.092 if tall else .108)
    cz = H*(.426 if tall else .408)
    for mat, y, width, height, r in [(brass, .18, sw+.04, sh+.04, .018),
                                     (ink, .135, sw+.016, sh+.016, .008),
                                     (satin, .106, sw, sh, .007)]:
        box("Shadowbox", mat, (0., y, cz), (width, .051, height), r)
    for side in [-1, 1]:
        box("Return • reveal", warm, (0., .074, cz+side*(sh*.5-.008)), (sw*.984, .006, .005), .002)
        box("Suspension", brass, (side*sw*.412, .18, cz+sh), (.026, .026, sh*1.2), .002)
    # Deliberately reflow the type in portrait.
    if tall:
        pieces = [
            (token[0]+' '+token[1], 'Arial Black', ink_light, 0., .213, .72, .265),
            (token[2], 'Arial Bold Italic', acid, 0., -.189, .8, .341)]
    else:
        pieces = [
            (token[0], 'Arial Black', ink_light, -.266, 0., .385, .479),
            (token[1], 'Georgia Bold Italic', ink_light, -.013, 0., .057, .358),
            (token[2], 'Arial Bold Italic', acid, .251, 0., .396, .479)]
    for word, font, mat, x, z, width, height in pieces:
        typeface(word, "Title    /    "+word, font, mat, x*sw, .034, cz+z*sh, width*sw, height*sh)
    for side in [-1, 1]:
        for n in range(5):
            a = (.018 if tall else .042) * n
            box("Side • grille", brass, (side*(sw*.5+.018+a), .26, cz),
                (.012 if tall else .028, .095, sh*(1.-n*.124)), .004, side*radians(17))


def camera(spec):
    global d, W, H
    H = 4.5
    W = H * (9/16 if tall else 16/9)
    d = max(H, W) * spec['lens']/36
    group("00     •     Production cameras")
    data = bpy.data.cameras.new("Locked projection")
    data.lens = spec['lens']
    data.sensor_width = 36.
    data.sensor_fit = 'AUTO'
    data.clip_start = .1
    data.clip_end = 250.
    data.dof.use_dof = True
    data.dof.focus_distance = d
    data.dof.aperture_fstop = 1.41
    data.dof.aperture_blades = 9
    ob = add("Program    /    calibrated", data, (0, -d, 0))
    ob.rotation_euler.x = pi/2
    scene.camera = ob
    # A separate motion-control rig. The Program view always stays locked,
    # so the operator can re-render a matching plate at a different time.
    focus = add("Aim    /    rack", None, (0., 0., 0.))
    focus.empty_display_type = 'SPHERE'
    focus.empty_display_size = .055
    rail = add("Boom    /    five second move", data.copy(), (0, -d, 0))
    aim = rail.constraints.new("TRACK_TO")
    aim.target = focus
    aim.track_axis, aim.up_axis = 'TRACK_NEGATIVE_Z', 'UP_Y'
    rail.data.dof.focus_object = focus
    for frame, where, look in [(1, (-W*.398, -d*.38, 1.27), (-W*.16, 0., 1.878)),
                               (48, (-W*.139, -d*.68, .47), (0., 0., 1.2)),
                               (124, (0., -d, 0.), (0., 0., 0.))]:
        rail.location = where
        focus.location = look
        rail.keyframe_insert('location', frame=frame)
        focus.keyframe_insert('location', frame=frame)
    return rail


def architecture(spec):
    group("03     •     Walnut, fluted bronze and glass")
    wood = material("Walnut • oil", spec['palette']['wood'], .07, .34,
                    grain=((33., 4., 1.), 7., [(.15, '160D0B'), (.33, '442010'),
                           (.57, spec['palette']['wood']), (.79, 'A56036')], .24, .003))
    for side in [-1, 1]:
        # Rotating acoustic absorbers on torsion springs. Left and right
        # banks are mirrored for a symmetrical sweep.
        for i in range(17):
            step = W*.0122
            x = side*W*(.467 + .0122*i)
            y = .055 + (.88 - i*.148)*(.396 if tall else 1.)
            depth = .095 if tall else .207
            pivot = add(("Left" if side < 0 else "Right")+f" • pivot {i+1:02d}", None, (x, y, .15))
            pivot.empty_display_size = .022
            fin = box("Slat   /   walnut", wood, (0, 0, 0), (step*.89, depth, 6.1), .006)
            fin.parent = pivot
            crown = box("Slat   /   brass", brass, (0, -depth*.5, 0), (step*.17, .011, 6.1), .003)
            crown.parent = pivot
            if i % 4 == 2:
                glow = box("Slat   /   light", warm, (step*.29, -.48*depth, 0), (.008, .008, 6.1), .002)
                glow.parent = pivot
            for f, angle in motion_curve(i, spec['louvers']):
                pivot.rotation_euler.z = side*(radians(-19) + angle)
                pivot.keyframe_insert("rotation_euler", index=2, frame=f)
        for i in range(4):
            xx = side*W*(.41 - .091*i) * (1+1.8/d)
            box("Window mullion", ink, (xx, 1.8, .8), (.032, .08, 6.), .004)
            box("Gasket", brass, (xx-side*.017, 1.74, .8), (.008, .022, 6.), .002)
        box("Bronze post", brass, (W*.499*side, .37, .0), (.085, .187, 4.78), .016)
        box("Eclipse", warm, (W*.499*side, .27, .0), (.009, .02, 4.78), .003)
    hz = 2.38 if not tall else 2.36
    r = W*1.5
    # Curved lighting soffit seen from beneath.
    for mat, radius, z, t, height in [(ink, r+.13, hz+.114, .48, .24),
                                     (brass, r+.13, hz, .06, .038),
                                     (warm, r+.05, hz, .03, .026),
                                     (brass, r-.02, hz+.011, .095, .044)]:
        band("Ceiling • ellipse", mat, (0, r-.86, z), radius, t, height, .52, .003)

    group("04     •     Stage and inlaid stone")
    stone = material("Nero • polished stone", spec["palette"]["floor"], .37, .198,
                     grain=((1.4, 4., .06), 6., [(.094, '17111A'), (.24, '332D35'), (.27, '777063'),
                            (.28, '393339'), (.295, spec["palette"]["floor"]), (.64, '0D0F18'),
                            (.707, '272838'), (.712, '635A56'), (.79, '1F1723')], .082, .007))
    floor = -1.809 if not tall else -1.987
    box("Floor", stone, (0, -.1, floor-.07), (W*2.6, 9., .14))
    for i in range(-6, 7):
        box("Floor   /   gilt pinstripe", brass, (i*W*.235, -.08, floor-.003),
            (.007, 5.7, .008))
    r = 2.1*W
    for mat, lift, offset, thick, height in [
        (ink, .055, 0., .97, .11),
        (brass, .009, .001, .013, .008),
        (warm, .032, .002, .016, .012),
        (brass, .06, .011, .036, .023),
        (stone, .091, .012, .97, .036),
        (brass, .107, .009, .956, .011),
        (satin, .12, -.035, .99, .019)
    ]:
        band("Dais", mat, (0, r-.168, floor+lift), r+offset, thick, height, .286, .002)
    for j in range(2):
        band("Inlay    /    halos", gold, (0, r-.48-j*.025, floor-.003), r, .012, .008, .34)
    if not tall:
        band("Mirror ring", gold, (0, r-.764, floor-.003), r, .016, .009, .34)
    for side in [-1, 1]:
        x = W*.385*side
        box("Foot", brass, (x, .121, floor+.247), (W*.065, .119, .23), .013)
        box("Spine", satin, (x, .12, .0), (.068, .081, 3.09), .012)


def lights(spec):
    group("06     •     Light plot")
    key = spec["palette"]["key"]
    fill = spec["palette"]["fill"]
    area("Key • overhead silk", (-W*.281, -2.1, 2.28), (.24, 0., .1), key, 116., W*.41, .79)
    area("Fill • lavender", (W*.398, -1.69, 1.48), (.51, .1, .06), fill, 76., W*.36, .73)
    area("Marquee • grazing", (0, -.6, 2.28), (0., 0., 1.75), "FFE8CA", 6., W*.48, .144)
    for side in [-1, 1]:
        area("Sconce • amber", (side*W*.405, -.44, .14), (side*W*.55, .38, .01),
             'FFBD72', 9.6, .14, 3.18)
        area("Rim • violet", (side*W*.37, .35, -.51), (side*W*.55, .19, .32),
             fill, 47., .15, 2.)
        area("Plinth • amber", (side*W*.317, .89, -1.45), (side*W*.317, -.12, -1.83),
             "FFBE72", 1.2, W*.31, .161)
        area("Sweep", (side*W*.46, .13, -1.55), (side*W*.41, -.4, -1.78),
             fill, 1.4, .6, .155)


def build(spec, view):
    global scene, tall, ink, brass, gold, satin, warm, glass
    tall = view == 'tall'
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.name = "Exchange • "+view
    scene.world = bpy.data.worlds.new("Dusk")
    scene.render.engine = 'CYCLES'
    scene.render.fps = 30
    scene.frame_end = 150
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "AgX - Medium High Contrast"
    scene.view_settings.exposure = spec["exposure"]
    scene.cycles.device = 'CPU'
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = 'OPENIMAGEDENOISE'
    scene.cycles.max_bounces = 4
    scene.cycles.diffuse_bounces = 2
    scene.cycles.glossy_bounces = 3
    scene.cycles.sample_clamp_indirect = 4.
    scene.cycles.seed = spec["seed"]
    scene.cycles.use_adaptive_sampling = True
    brass = material("Champagne • spun bronze", spec["palette"]["brass"], .84, .224,
                     grain=((2., 245., 5.), 3., [(.045,'966942'), (.77, spec['palette']['brass']),
                            (1.,'FFDE96')], .095, .00066))
    gold = material("Gold • mirror", "FFE5AE", .92, .122)
    ink = material("Ebonite", "111017", .21, .227)
    satin = material("Charcoal • lacquer", "1A1624", .57, .328,
                     grain=((121., 113., 92.), 2., [(0., '06070B'), (1., '1B1A1E')], .058, .0004))
    warm = material("Warm white • filament", "FFBF77", .12, .31, 3.6)
    glass = material("Standby • diffuser", "322B59", .11, .314, .09)
    rail = camera(spec)
    skyline(spec)
    architecture(spec)
    sign(spec)
    group("02     •     Program surfaces")
    for role in ("host", "data"):
        panel(role.upper(), spec[view][role])
    lights(spec)
    scene.frame_set(1)
    return rail


def calibrated_rects(spec, coverage):
    if not .65 <= coverage <= 1.:
        raise ValueError("Coverage must be between 0.65 and 1")
    return {
        view: {
            role: [round((xy - .5)*coverage + .5 if i < 2 else xy*coverage, 8)
                   for i, xy in enumerate(spec[view][role])]
            for role in ("host", "data")
        } for view in ("wide", "tall")
    }


def set_projection(coverage, layout):
    from bpy_extras.object_utils import world_to_camera_view
    scene.camera.location.y = -d / coverage
    scene.camera.data.dof.focus_distance = d / coverage
    bpy.context.view_layer.update()
    # Check all four glass corners of each editable monitor against the
    # native live compositor in output pixels, including the portrait lens.
    resolution = (scene.render.resolution_x, scene.render.resolution_y)
    for ob in scene.objects:
        key = ob.get("producer_surface")
        if key is None:
            continue
        x, y, w, h = layout[key]
        ob["producer_rect"] = layout[key]
        for a, b in [(0, 0), (1, 0), (1, 1), (0, 1)]:
            p = ob.matrix_world @ Vector(((a-.5)*ob.dimensions.x,
                                         -.5*ob.dimensions.y, (.5-b)*ob.dimensions.z))
            uv = world_to_camera_view(scene, scene.camera, p)
            dx, dy = (uv.x-x-w*a)*resolution[0], (1-uv.y-y-h*b)*resolution[1]
            if uv.z <= 0 or max(abs(dx), abs(dy)) > .51:
                raise ValueError(f"{key}: misaligned compositor ({dx:.2f}, {dy:.2f} px)")
        print("Calibrated", key, layout[key])


def gallery():
    # Second, wider lens position reveals additional foreground architecture.
    group("07     •     Gallery    /    extended")
    for n in range(3):
        r = 2.1*W
        y = r-(.821 if tall else 1.31)-n*.048
        floor = -1.987 if tall else -1.809
        band("Gilt floor channel", brass if n != 1 else warm, (0, y, floor-.003),
             r, .014 if n != 1 else .007, .009, .32)
    r = 1.5*W
    box("Overhead acoustic canopy", satin, (0, .77, 2.568), (2*W, 3.6, .222), .025)
    for offset, mat, width in [(0., brass, .17), (.086, warm, .029), (.142, brass, .052)]:
        band("Baffle    /    return", mat, (0, r-.295+offset, 2.39), r, width, .086, .48, .009)
    for side in [-1, 1]:
        for n in range(5):
            x = side*(.08+n*.108)*W
            y = (x*x / (2*r))
            box("Cove    /    recessed", ink, (x, y, 2.424), (W*.062, .178, .079), .018)
            box("Cove    /    emitter", warm, (x, y, 2.384), (W*.051, .124, .019), .008)


def bind_image(role, path):
    if path.suffix.lower() not in ('.png', '.jpg', '.jpeg') or not path.is_file():
        raise ValueError(f"{role} must be a local PNG or JPEG")
    ob = next(o for o in scene.objects if o.get("producer_surface") == role)
    tree = ob.data.materials[0].node_tree
    node, link = tree.nodes.new, tree.links.new
    split = next(n for n in tree.nodes if n.type == "SEPXYZ")
    emit = next(n for n in tree.nodes if n.type == "EMISSION")
    texture = node("ShaderNodeTexImage")
    texture.image = bpy.data.images.load(str(path.resolve()))
    texture.extension = 'EXTEND'
    texture.location = (-410, -287)
    uv = node("ShaderNodeCombineXYZ")
    uv.location = (-620, -240)
    link(split.outputs['X'], uv.inputs['X'])
    link(split.outputs['Z'], uv.inputs['Y'])
    link(uv.outputs[0], texture.inputs[0])
    link(texture.outputs[0], emit.inputs[0])


def run():
    arg = argparse.ArgumentParser()
    arg.add_argument("--out", type=Path, required=True)
    arg.add_argument("--view", choices=("wide", "tall", "both"), default="both")
    arg.add_argument("--recipe", type=Path, default=HERE / "exchange.json")
    arg.add_argument("--long-edge", type=int, default=1920)
    arg.add_argument("--samples", type=int, default=24)
    arg.add_argument("--coverage", type=float, default=1.)
    arg.add_argument("--host-image", type=Path)
    arg.add_argument("--data-image", type=Path)
    arg.add_argument("--frame", type=int, default=1)
    arg.add_argument("--boom", action="store_true")
    arg.add_argument("--skip-save", action="store_true")
    args = arg.parse_args(sys.argv[sys.argv.index("--")+1:])
    if not (32 <= args.long_edge <= 8192 and 1 <= args.samples <= 4096 and 1 <= args.frame <= 150):
        arg.error("Check resolution, sample count and frame")
    out = args.out.resolve()
    out.mkdir(exist_ok=True, parents=True)
    spec = validate(json.loads(args.recipe.read_text()))
    rects = calibrated_rects(spec, args.coverage)
    if not args.boom:
        (out/"geometry.json").write_text(json.dumps(rects, indent=2)+"\n")
    for view in (("wide", "tall") if args.view == "both" else [args.view]):
        rail = build(spec, view)
        edge = args.long_edge
        scene.render.resolution_percentage = 100
        scene.render.resolution_x = round(edge*9/16) if tall else edge
        scene.render.resolution_y = edge if tall else round(edge*9/16)
        scene.render.image_settings.file_format = 'PNG'
        scene.render.image_settings.color_mode = 'RGB'
        scene.render.image_settings.color_depth = '8'
        scene.cycles.samples = args.samples
        if args.coverage < 1.:
            gallery()
        scene.frame_set(args.frame)
        set_projection(args.coverage, rects[view])
        if args.host_image:
            bind_image("host", args.host_image)
        if args.data_image:
            bind_image("data", args.data_image)
        if args.boom:
            scene.camera = rail
        scene.render.filepath = str(out/(view+".png"))
        if not args.skip_save:
            bpy.context.preferences.filepaths.save_version = 0
            bpy.ops.wm.save_as_mainfile(filepath=str(out/(view+".blend")), compress=True)
        bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    import bpy
    from mathutils import Vector
    run()
