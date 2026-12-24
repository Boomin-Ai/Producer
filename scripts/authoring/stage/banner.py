"""Procedural jacquard banner. Two rail controls, skinned hem and dynamic cloth."""
import argparse
from array import array
from dataclasses import dataclass, fields
import json
from math import cos, isfinite, pi, sin
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
HALF_WIDTH = 1.05
TOP = .39


@dataclass(frozen=True)
class Recipe:
    format: str
    fabric: str
    ink: str
    trim: str
    columns: int
    frames: int
    width: int
    height: int
    samples: int
    subdivisions: int
    folds: int
    pleatDepth: float
    mass: float
    bend: float
    damping: float
    keys: tuple

    @classmethod
    def parse(cls, data):
        def between(v, lo, hi):
            return type(v) in (float, int) and lo <= v <= hi and isfinite(v)

        if type(data) is not dict or set(data) != {f.name for f in fields(cls)}:
            raise ValueError("Expected a complete banner recipe")
        if data["format"] != "producer.banner/1":
            raise ValueError("Unknown banner format")
        for key in ("fabric", "ink", "trim"):
            if not isinstance(data[key], str) or not re.fullmatch("[0-9A-Fa-f]{6}", data[key]):
                raise ValueError("Expected a six-digit sRGB colour")
        for key, lo, hi in [("columns", 1, 32), ("frames", 2, 120), ("width", 96, 1024),
                            ("height", 40, 512), ("samples", 1, 64), ("subdivisions", 32, 96),
                            ("folds", 2, 8)]:
            if type(data[key]) is not int or not between(data[key], lo, hi):
                raise ValueError("Invalid " + key)
        for key, lo, hi in [("pleatDepth", .002, .04), ("mass", .01, .3),
                            ("bend", .05, 4.), ("damping", .5, 8.)]:
            if not between(data[key], lo, hi):
                raise ValueError("Invalid " + key)
        keys = data["keys"]
        if type(keys) is not list or not 2 <= len(keys) <= data["frames"]:
            raise ValueError("Expected ordered rail keyframes")
        last = 0
        for k in keys:
            if (type(k) is not list or len(k) != 4 or type(k[0]) is not int
                    or not last < k[0] <= data["frames"] or not between(k[1], 0., .12)
                    or not between(k[2], -.18, .18) or not between(k[3], -.07, .07)):
                raise ValueError("Invalid rail keyframe")
            last = k[0]
        if keys[0] != [1, 0, 0, 0] or last != data["frames"]:
            raise ValueError("Start at the bind pose and end at the last frame")
        spec = cls(**{**data, "keys": tuple(tuple(k) for k in keys)})
        if (spec.frames % spec.columns or spec.columns*spec.width > 4096 or
                spec.rows*spec.height > 4096 or spec.width*spec.height*spec.frames > 8388608):
            raise ValueError("Frame sheet exceeds the texture budget")
        if spec.folds*7 > spec.subdivisions or not 2.0 <= spec.width/spec.height <= 2.55:
            raise ValueError("Insufficient mesh density or unsafe camera aspect")
        return spec

    @property
    def rows(self):
        return self.frames // self.columns

    def sheet(self, asset):
        return dict(kind="frameSheet", asset=asset, columns=self.columns, frames=self.frames,
                    fps=30, looping=False)


def grid(spec):
    """Front faces wind toward the camera on the negative Y axis."""
    nx, nz = spec.subdivisions, round(spec.subdivisions * TOP / HALF_WIDTH)
    verts, faces, coords = [], [], []
    for j in range(nz+1):
        for i in range(nx+1):
            u, t = i/nx, j/nz
            pleat = sin(2*pi*spec.folds*u + t*.8) + .24*cos(8*pi*u - t*.7)
            verts.append(((2*u-1)*HALF_WIDTH, spec.pleatDepth*pleat, (1-2*t)*TOP))
            coords.append((u, 1-t))
            if j < nz and i < nx:
                k = j*(nx+1)+i
                faces.append((k, k+nx+1, k+nx+2, k+1))
    return verts, faces, coords


def jacquard(u, v):
    """Index into the palette in undeformed fabric coordinates."""
    hem = min(min(u, 1-u)*2.7, v, 1-v)
    if .033 <= hem <= .046 or .065 <= hem <= .071:
        return 2
    if .095 <= min(u, 1-u) <= .161 and .15 < v < .85 and (v*13+u*67)%1 < .44:
        return 1
    x = (u-.5)*2.7 - (v-.5)*.16
    y = (v-.5)*2
    if abs(y) < .55:
        # Stencil A, solid I, elliptical C.
        a = abs(x+.415)
        if (a < .22 - .278*(y+.16) and
                (a > .091 - .278*(y+.16) or -.265 < y < -.073)):
            return 1
        if abs(x-.027) < .075:
            return 1
        if .24 < ((x-.454)/.293)**2 + (y/.56)**2 < 1 and (x < .456 or abs(y) > .148):
            return 1
    return 0


def textile(spec):
    mat = ex.material("Satin • jacquard", spec.fabric, .12, .39)
    graph = mat.node_tree
    bsdf = graph.nodes.get("Principled BSDF")
    bsdf.inputs["Sheen Weight"].default_value = .24
    palette = [ex.rgba(color) for color in (spec.fabric, spec.ink, spec.trim)]
    w, h = 864, 320
    pattern = bpy.data.images.new("Woven AIC", width=w, height=h, float_buffer=True)
    pattern.colorspace_settings.name = 'Non-Color'
    pixels = array("f")
    for j in range(h):
        for i in range(w):
            pixels.extend(palette[jacquard((i+.5)/w, (j+.5)/h)])
    pattern.pixels.foreach_set(pixels)
    pattern.update()
    pattern.pack()
    dye = graph.nodes.new("ShaderNodeTexImage")
    dye.location = (-480, 350)
    dye.image = pattern
    graph.links.new(dye.outputs["Color"], bsdf.inputs["Base Color"])
    uv = graph.nodes.new("ShaderNodeTexCoord")
    uv.location = (-840, 0)
    noise = graph.nodes.new("ShaderNodeTexNoise")
    noise.location = (-640, -80)
    noise.inputs["Scale"].default_value = 360
    graph.links.new(uv.outputs["UV"], noise.inputs["Vector"])
    bump = graph.nodes.new("ShaderNodeBump")
    bump.location = (-360, -100)
    bump.inputs["Strength"].default_value = .18
    bump.inputs["Distance"].default_value = .005
    graph.links.new(noise.outputs["Fac"], bump.inputs["Height"])
    graph.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def rails(spec, cloth, uv):
    rig = ex.add("Twin suspension", bpy.data.armatures.new("Rail controls"))
    bpy.context.view_layer.objects.active = rig
    rig.select_set(True)
    rig.show_in_front = True
    ends = [("Left", -1), ("Right", 1)]
    bpy.ops.object.mode_set(mode='EDIT')
    for label, side in ends:
        bone = rig.data.edit_bones.new(label)
        bone.head = (side*HALF_WIDTH, 0, TOP)
        bone.tail = (side*HALF_WIDTH, 0, TOP+.2)
    bpy.ops.object.mode_set(mode='OBJECT')
    for label, side in ends:
        target = ex.add("Handle • " + label, None)
        target.empty_display_size = .12
        constraint = rig.pose.bones[label].constraints.new('COPY_LOCATION')
        constraint.target = target
        constraint.target_space = constraint.owner_space = 'WORLD'
        for frame, pinch, heave, tilt in spec.keys:
            target.location = (side*(HALF_WIDTH-pinch), heave, TOP+side*tilt)
            for axis in (0, 1, 2) if side == -1 else (0, 2):
                target.keyframe_insert(data_path="location", index=axis, frame=frame)
        if side == -1:
            left = target
        else:
            # A native driver keeps depth in phase even after interactive edits.
            driver = target.driver_add("location", 1).driver
            driver.type = 'AVERAGE'
            variable = driver.variables.new()
            variable.type = 'SINGLE_PROP'
            variable.targets[0].id = left
            variable.targets[0].data_path = "location[1]"
        group = cloth.vertex_groups.new(name=label)
        for i in range(spec.subdivisions+1):
            w = uv[i][0]
            group.add([i], w if side == 1 else 1-w, 'REPLACE')
    cloth.vertex_groups.new(name="Hem").add(list(range(spec.subdivisions+1)), 1., 'REPLACE')
    skin = cloth.modifiers.new("Weighted hem", 'ARMATURE')
    skin.object = rig
    sim = cloth.modifiers.new("Satin dynamics", 'CLOTH')
    s = sim.settings
    s.quality = 8
    s.vertex_group_mass = "Hem"
    s.pin_stiffness = 1.
    s.mass, s.bending_stiffness, s.air_damping = spec.mass, spec.bend, spec.damping
    s.tension_stiffness = s.compression_stiffness = 35.
    s.shear_stiffness = 20.
    sim.point_cache.frame_start = 1
    sim.point_cache.frame_end = spec.frames
    smooth = cloth.modifiers.new("Silk finish", 'SUBSURF')
    smooth.levels = smooth.render_levels = 1
    edge = cloth.modifiers.new("Stitched edge", 'SOLIDIFY')
    edge.thickness = .003
    bpy.context.view_layer.objects.active = cloth
    cloth.select_set(True)


def build(spec):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = ex.scene = bpy.context.scene
    scene.frame_start, scene.frame_end = 1, spec.frames
    scene.render.engine = 'CYCLES'
    scene.cycles.max_bounces = 3
    scene.cycles.samples = spec.samples
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = 'OPENIMAGEDENOISE'
    scene.render.film_transparent = True
    scene.render.use_persistent_data = True
    scene.render.image_settings.file_format = 'PNG'
    scene.render.image_settings.color_mode = 'RGBA'
    scene.render.image_settings.color_depth = '8'
    scene.render.resolution_percentage = 100
    scene.render.resolution_x, scene.render.resolution_y = spec.width, spec.height
    scene.render.fps = 30
    scene.world = bpy.data.worlds.new("Softbox")
    scene.world.color = (.24, .22, .31)
    scene.view_settings.view_transform = 'AgX'
    scene.view_settings.look = "AgX - Medium High Contrast"
    ex.group("01 • Woven banner")
    verts, faces, uv = grid(spec)
    cloth = ex.mesh("Selvedge", textile(spec), verts, faces)
    tex = cloth.data.uv_layers.new(name="Dye")
    for loop in cloth.data.loops:
        tex.data[loop.index].uv = uv[loop.vertex_index]
    for poly in cloth.data.polygons:
        poly.use_smooth = True
    rails(spec, cloth, uv)
    ex.group("02 • Studio")
    ex.area("Grazing light", (-2.5, -1., 1.2), (0, 0, 0), 'FFF5D7', 125, 1., 1.6)
    ex.area("Soft key", (.25, -2., .55), (0, 0, 0), 'FFFDE8', 75, 2.3, 1.)
    ex.area("Rim", (1.8, -.32, .7), (0, 0, 0), 'DBB5FF', 84, .5, 1.4)
    lens = bpy.data.cameras.new("Banner lens")
    lens.type = 'ORTHO'
    lens.ortho_scale = 2.48
    scene.camera = ex.add("Camera", lens, (0, -5, -.015))
    scene.camera.rotation_euler.x = pi/2
    scene.frame_set(1)
    return scene


def run():
    p = argparse.ArgumentParser()
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--recipe', type=Path, default=HERE/'banner.json')
    p.add_argument('--ffmpeg', default='ffmpeg')
    args = p.parse_args(sys.argv[sys.argv.index('--')+1:])
    if args.recipe.stat().st_size > 16384:
        p.error("Recipe exceeds 16 KiB")
    spec = Recipe.parse(json.loads(args.recipe.read_text()))
    ffmpeg = shutil.which(args.ffmpeg)
    if not ffmpeg:
        p.error("Choose a local FFmpeg executable")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    scene = build(spec)
    scene.render.filepath = "//frames/banner-"
    bpy.ops.wm.save_as_mainfile(filepath=str(out/"banner.blend"), compress=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        scene.render.filepath = str(Path(tmp)/"frame-")
        bpy.ops.render.render(animation=True)
        result = Path(tmp)/"sheet.png"
        subprocess.run([ffmpeg, "-nostdin", "-hide_banner", "-loglevel", "error",
                        "-threads", "1", "-filter_threads", "1",
                        "-start_number", "1", "-i", str(Path(tmp)/"frame-%04d.png"),
                        "-vf", f"format=rgba,tile={spec.columns}x{spec.rows}",
                        "-threads", "1", "-frames:v", "1", "-pix_fmt", "rgba", str(result)],
                       check=True)
        result.rename(out/'banner.png')
    (out/'paint.json').write_text(json.dumps(spec.sheet("banner"), indent=2)+"\n")


if __name__ == "__main__":
    import bpy
    import mathutils
    sys.path.insert(0, str(HERE))
    sys.dont_write_bytecode = True
    import exchange as ex
    ex.bpy, ex.Vector = bpy, mathutils.Vector
    run()
