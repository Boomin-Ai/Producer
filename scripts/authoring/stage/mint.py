"""Generate a stamped, reeded coin and a seamless, transparent Cycles atlas."""
import argparse
import json
from math import cos, pi, sin, radians
from pathlib import Path
import sys
import tempfile
import shutil
import subprocess

TAU = 2*pi
HERE = Path(__file__).resolve().parent


def pose(t):
    """Analytic loop; angle velocity reaches a minimum at the title hold."""
    theta = TAU*t
    return (radians(-7 + 5.4*sin(theta*2) + 1.3*cos(3*theta)),
            theta-.92*sin(theta)+radians(-4),
            radians(2.6 + 7*sin(theta) - 2.6*cos(2*theta)))


def lathe(name, mat, path, parent, segments=192):
    v, faces = [], []
    for i in range(segments):
        a = i*TAU/segments
        v.extend((r*cos(a), r*sin(a), z) for r, z in path)
        start, end = i*len(path), (i+1)%segments*len(path)
        for j in range(len(path)-1):
            faces.append((start+j, end+j, end+j+1, start+j+1))
    obj = ex.mesh(name, mat, v, faces)
    for poly in obj.data.polygons:
        poly.use_smooth = True
    obj.parent = parent
    return obj


def bead(name, mat, r, z, width, parent):
    lathe(name, mat, [(r+width*cos(i*pi/6), z+width*sin(i*pi/6)) for i in range(13)], parent)


def lettering(word, font, x, y, z, size, depth, bevel, mat, parent, turn=0):
    data = bpy.data.curves.new(word, "FONT")
    data.align_x, data.align_y = 'CENTER', 'CENTER'
    data.extrude = depth
    data.bevel_depth = bevel
    data.bevel_resolution = 3
    data.resolution_u = 10
    data.body = word
    data.size = size
    path = Path('/System/Library/Fonts/Supplemental') / (font+'.ttf')
    if path.is_file():
        data.font = bpy.data.fonts.load(str(path), check_existing=True)
    data.materials.append(mat)
    obj = ex.add('Strike  •  '+word, data, (x, y, z))
    obj.rotation_euler.z = turn
    obj.parent = parent
    return obj


def wreath(parent, mat, side):
    verts, faces = [], []
    for i in range(13):
        phi = -.59 + i*.094
        for sign in (-1,1):
            tip = sign*.058
            length = .158
            r = .828
            first = len(verts)
            for j in range(11):
                t = j/10
                q = phi + t*length
                width = .022*sin(pi*t)**.8
                for k in (-1, 0, 1):
                    rr = r + t*tip + k*width
                    verts.append((side*rr*cos(q), rr*sin(q),
                                  .087+(.012 if k == 0 else .002)*sin(pi*t)+.009*t))
                if j:
                    v = first + (j-1)*3
                    for k in (v, v+1):
                        quad = (k, k+1, k+4, k+3)
                        faces.append(quad if side > 0 else quad[::-1])
    obj = ex.mesh('Laurel  •  repoussé', mat, verts, faces)
    obj.parent = parent


def face(parent, half, args, gold, edge, bronze, enamel, lit):
    root = ex.add("Obverse" if half == 0 else "Reverse", None)
    root.parent = parent
    root.rotation_euler.y = half*pi
    # Cross-section of the milled shoulder and beaded outside rim.
    lathe("Raised rim", edge, [(.993,.055),(.991,.071),(.985,.08),(.973,.091),
            (.953,.093),(.946,.089),(.936,.074),(.927,.072)], root)
    for r,z,w,m in [(.925,.075,.009,gold),(.741,.077,.008,edge),(.719,.081,.011,gold),
                    (.636,.084,.009,edge),(.593,.085,.006,lit),(.574,.088,.006,gold)]:
        bead("Coining  •  moulding", m, r, z, w, root)
    lathe("Medallion", enamel, [(.73,.076),(.713,.082),(.62,.086),(.58,.085),
                             (.568,.083),(.451,.083),(.0,.084)], root)
    lathe("Legend", bronze, [(.938,.071),(.916,.079),(.741,.079),(.727,.07)], root)
    lettering(args.letter if not half else args.reverse,
              'Georgia Bold', 0, .034 if not half else .029, .105, 1.08 if not half else .95,
              .027, .015, gold, root)
    # A turned, guilloché annulus between the letter and legend.
    v, f = [], []
    for i in range(92):
        a = TAU*i/92
        r = .646 if i%4 == 0 else .671
        idx = len(v)
        for x, delta, z in [(r, .0, .087), (.7,.01,.087), (.7,.02,.092), (r,.013,.089)]:
            v.append((x*cos(a+delta),x*sin(a+delta),z))
        f.append(tuple(range(idx,idx+4)))
    ex.mesh("Medallion  •  sunburst", edge, v, f).parent = root
    for side, word in [(1,args.head),(-1,args.tail)]:
        step = min(.177, 1.63/len(word))
        for i,ch in enumerate(word):
            angle = (i-(len(word)-1)/2)*step
            lettering(ch, 'Arial Bold', .828*sin(angle), .828*side*cos(angle)+.003, .085,
                      .158,.007,.0024,edge,root,-angle*side)
        wreath(root, edge, side)
        for sign in (-1,1):
            x, y = .6*side, .572*sign
            star = [(x+.045*cos(TAU*j/8)*(1 if j%2 == 0 else .35),
                     y+.045*sin(TAU*j/8)*(1 if j%2 == 0 else .35), .089) for j in range(8)]
            ex.mesh("Compass", lit, star, [tuple(range(8))]).parent = root


def build(args):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = args.samples
    scene.cycles.max_bounces = 3
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = 'OPENIMAGEDENOISE'
    scene.cycles.sample_clamp_indirect = 1.3
    scene.render.use_persistent_data = True
    scene.render.film_transparent = True
    scene.render.resolution_percentage = 100
    scene.render.resolution_x = scene.render.resolution_y = args.size
    scene.render.fps = 30
    scene.frame_end = args.frames
    scene.render.image_settings.file_format = 'PNG'
    scene.render.image_settings.color_mode = 'RGBA'
    scene.render.image_settings.color_depth = '8'
    scene.view_settings.view_transform = 'AgX'
    scene.view_settings.look = "AgX - Medium High Contrast"
    scene.view_settings.exposure = -.34
    scene.world = bpy.data.worlds.new("Velvet")
    scene.world.color = (.127, .1, .079)
    scene.world.cycles.sampling_method = 'NONE'
    ex.scene = scene
    ex.group("01   •   Die")
    root = ex.add("Spin    /    1 cycle", None)
    root.rotation_mode = 'XYZ'
    gold = ex.material("Champagne", args.gold, .84, .226, .086)
    bronze = ex.material("Aged bronze", "714721", .82, .284)
    edge = ex.material("Burnished gold", 'FFDF92', .89, .17, .19)
    enamel = ex.material("Vitreous enamel", args.enamel, .5, .22, .17)
    shader = enamel.node_tree.nodes.get('Principled BSDF')
    shader.inputs["Coat Weight"].default_value = .42
    shader.inputs["Coat IOR"].default_value = 1.49
    shader.inputs["Coat Roughness"].default_value = .132
    lit = ex.material("Inlaid signal", args.signal, .45, .17, .66)
    lathe("Blank", bronze, [(0,-.072),(.974,-.072),(.989,-.065),(.989,.065),
                            (.974,.072),(0,.072)], root)
    # A single lathed edge with 140 milled reeds.
    v, f = [], []
    for i in range(140):
        for j,r in enumerate((.986, 1., 1., .986)):
            phi = TAU*(i+(0, .118, .652, .77)[j])/140
            for z in [-.056, .056]:
                v.append((r*cos(phi),r*sin(phi),z))
            k = len(v)-2
            f.append((k, (k+2)%1120, (k+3)%1120, k+1))
    ex.mesh("Reeded edge   /   140 cuts", gold, v, f).parent = root
    for half in (0, 1):
        face(root, half, args, gold, edge, bronze, enamel, lit)
    for i in range(args.frames+1):
        root.rotation_euler = pose(i/args.frames)
        root.keyframe_insert('rotation_euler', frame=i+1)
    ex.group("02   •   Reflection cards")
    ex.area("Key", (-2.42, 2.5, 3.44), (0,0,0), 'FFECCC', 145., 2.4, 2.17)
    ex.area("Silk", (.64, .31, 4.), (0,0,0), 'FFEDC7', 27., 2.95,.85)
    ex.area("Cool", (3., .68, 1.064), (0,0,0), 'D9D9FF', 111., .67, 3.6)
    ex.area("Rim", (-2.64, .42,-1.33), (0,0,0), 'FFB04A', 182., .55, 4.)
    ex.area("Bounce", (1., -3., 1.), (0,0,0), 'FFCB82', 63., 2., .8)
    ex.area("Strip", (-1.86,-1., 1.27), (0,0,0), 'FFEABD', 29., .36, 2.42)
    cam = bpy.data.cameras.new("Macro")
    cam.type = 'ORTHO'
    cam.ortho_scale = 2.137
    scene.camera = ex.add("Macro", cam, (0.,0.,6.))
    scene.frame_set(1)
    return scene


def assemble(args, scene, out):
    ffmpeg = shutil.which(str(args.ffmpeg))
    if not ffmpeg:
        raise RuntimeError("Set --ffmpeg to the local FFmpeg executable")
    rows = args.frames // args.columns
    with tempfile.TemporaryDirectory(dir=out) as temp:
        scene.render.filepath = str(Path(temp)/"coin-")
        bpy.ops.render.render(animation=True)
        atlas = Path(temp)/"coin.png"
        subprocess.run([ffmpeg, "-nostdin", "-hide_banner", "-loglevel", "error", "-start_number", "1",
                        "-i", str(Path(temp)/"coin-%04d.png"), "-vf", f"format=rgba,tile={args.columns}x{rows}",
                        "-frames:v", "1", "-pix_fmt", "rgba", "-compression_level", "7", str(atlas)], check=True)
        atlas.replace(out/"coin.png")
    metadata = dict(frames=args.frames, cell=args.size, columns=args.columns, rows=rows,
                    fps=scene.render.fps, order="row-major", alpha="straight")
    (out/"coin.json").write_text(json.dumps(metadata, indent=2)+"\n")


def run():
    p = argparse.ArgumentParser()
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--samples', type=int, default=10)
    p.add_argument('--size', type=int, default=264)
    p.add_argument('--head', default='ATTENTION')
    p.add_argument('--tail', default='CURRENCY')
    p.add_argument('--letter', default='A')
    p.add_argument('--reverse', default='C')
    p.add_argument('--enamel', default='14352B')
    p.add_argument('--gold', default='FFBD52')
    p.add_argument('--signal', default='CDF84B')
    p.add_argument('--frames', type=int, default=48)
    p.add_argument('--columns', type=int, default=8)
    p.add_argument('--study', type=int)
    p.add_argument('--ffmpeg', default='ffmpeg')
    args = p.parse_args(sys.argv[sys.argv.index('--')+1:])
    if not (1 <= args.columns <= args.frames <= 240 and args.frames%args.columns == 0
            and 32 <= args.size <= 1024 and args.frames*args.size**2 <= 16777216
            and 1 <= args.samples <= 1024):
        p.error("Check frame count, dimensions, grid and samples")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    scene = build(args)
    if args.study is not None:
        scene.frame_set(args.study+1)
        scene.render.filepath = str(out/f"proof-{args.study}.png")
        bpy.ops.render.render(write_still=True)
        return
    scene.render.filepath = "//frames/coin-"
    bpy.context.preferences.filepaths.save_version = 0
    bpy.ops.wm.save_as_mainfile(filepath=str(out/"coin.blend"), compress=True)
    assemble(args, scene, out)


if __name__ == "__main__":
    import bpy
    import mathutils
    sys.path.insert(0, str(HERE))
    sys.dont_write_bytecode = True
    import exchange as ex
    ex.bpy = bpy
    ex.Vector = mathutils.Vector
    run()
