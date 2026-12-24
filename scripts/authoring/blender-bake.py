#!/usr/bin/env python3
"""Bake one trusted Blender mesh into a portable native Set vertex clip."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile

LIMITS = dict(vertices=65535, indices=300000, frames=600, fps=120,
              clipBytes=32 << 20, sourceBytes=512 << 20)
HEADER = struct.Struct('<4I')
POSE = struct.Struct('<8h')


def clip_size(vertices, indices, frames, fps):
    """Keep these bounds in lockstep with desktop/src/glb.rs."""
    if not 2 <= frames <= LIMITS['frames'] or not 1 <= fps <= LIMITS['fps']:
        raise ValueError('Choose 2–600 frames and 1–120 fps')
    if not 3 <= vertices <= LIMITS['vertices'] or not 3 <= indices <= LIMITS['indices'] or indices % 3:
        raise ValueError('Expected 3–65535 face corners and 1–100000 triangles')
    size = HEADER.size + vertices * (4 + POSE.size * frames) + indices * 4
    if size > LIMITS['clipBytes']:
        raise ValueError('Clip exceeds 32 MiB. Reduce frames or simplify the mesh')
    return size


def pack_vertex(position, normal, scale):
    # Right-handed Blender Z-up -> Producer Y-up. Preserve world translation.
    x, y, z = position
    nx, ny, nz = normal
    length = math.hypot(nx, ny, nz)
    if not math.isfinite(length) or length < 1e-12:
        raise ValueError('Invalid corner normal or degenerate face')
    p = [v * scale * 8192 for v in (x, z, -y)]
    if not all(math.isfinite(v) and -32768 <= round(v) <= 32767 for v in p):
        raise ValueError('Vertex outside [-4, 4). Reduce --scale or move the mesh toward the origin')
    return POSE.pack(*(round(v) for v in p), 0,
                     *(round(v / length * 32767) for v in (nx, nz, -ny)), 0)


def write_clip(out, frames, fps, scale, samples):
    original = None
    count = 0
    for corners, indices, colors, vertices in samples:
        count += 1
        size = clip_size(len(corners), len(indices), frames, fps)
        if count > frames:
            raise ValueError('Too many samples')
        if original is None:
            original = corners, indices
            if min(indices) < 0 or max(indices) >= len(corners) or len(colors) != 4 * len(corners):
                raise ValueError('Invalid triangle or albedo data')
            out.write(HEADER.pack(len(corners), len(indices), frames, fps))
            out.write(struct.pack('<%dI' % len(indices), *indices))
            out.write(colors)
        elif original != (corners, indices):
            raise ValueError('Changing topology. Triangulate before deformation or bake a stable mesh')
        for position, normal in vertices:
            out.write(pack_vertex(position, normal, scale))
        if out.tell() != size - (frames - count) * len(corners) * POSE.size:
            raise ValueError('Incomplete pose')
    if count != frames:
        raise ValueError('Incomplete animation')


def albedo(mesh):
    # Static viewport colors in scene linear, reconstructed with pow(..., 2.2)
    # by geometry.metal. Duplicate corners preserve hard edges and material seams.
    result = bytearray(len(mesh.loops) * 4)
    for face in mesh.polygons:
        mat = mesh.materials[face.material_index] if face.material_index < len(mesh.materials) else None
        rgb = mat.diffuse_color[:3] if mat else (1., 1., 1.)
        color = bytes(round(255 * max(0., min(c, 1.)) ** (1 / 2.2)) for c in rgb) + b'\xff'
        for i in face.loop_indices:
            result[i * 4:i * 4 + 4] = color
    return result


def samples(bpy, job):
    scene = bpy.context.scene
    obj = bpy.context.view_layer.objects.get(job['object'])
    if obj is None or obj.type != 'MESH':
        raise ValueError('Choose a mesh in the active scene and view layer')
    step = scene.render.fps / scene.render.fps_base / job['fps']
    for frame in range(job['frames']):
        t = job['start'] + frame * step
        if not -500000 <= t <= 500000:
            raise ValueError('Requested time exceeds Blender frame range')
        scene.frame_set(math.floor(t), subframe=t - math.floor(t))
        evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
        mesh = evaluated.to_mesh()
        try:
            # Reject oversized meshes before allocating Python lists of loops.
            clip_size(len(mesh.loops), 3, job['frames'], job['fps'])
            mesh.calc_loop_triangles()
            clip_size(len(mesh.loops), 3 * len(mesh.loop_triangles), job['frames'], job['fps'])
            if len(mesh.corner_normals) != len(mesh.loops):
                raise ValueError('Missing face corner normals')
            world = evaluated.matrix_world.copy()
            basis = world.to_3x3()
            normal = basis.inverted().transposed()
            order = (0, 2, 1) if basis.determinant() < 0 else (0, 1, 2)
            indices = tuple(tri.loops[i] for tri in mesh.loop_triangles for i in order)
            corners = tuple(loop.vertex_index for loop in mesh.loops)
            vertices = ((world @ mesh.vertices[v].co, normal @ mesh.corner_normals[i].vector)
                        for i, v in enumerate(corners))
            yield corners, indices, albedo(mesh) if frame == 0 else None, vertices
        finally:
            evaluated.to_mesh_clear()


def worker(job_path):
    import bpy
    job = json.loads(job_path.read_text())
    if Path(bpy.data.filepath).resolve() != Path(job['source']):
        raise ValueError('Blender did not open the requested file')
    poses = samples(bpy, job)
    try:
        with (job_path.parent / 'result.vclip').open('xb') as out:
            write_clip(out, job['frames'], job['fps'], job['scale'], poses)
    finally:
        poses.close()


def verify(path, frames, fps):
    size = path.stat().st_size
    with path.open('rb') as f:
        header = f.read(HEADER.size)
        if len(header) != HEADER.size:
            raise ValueError('Missing clip header')
        vertices, n, length, rate = HEADER.unpack(header)
        if (length, rate) != (frames, fps) or size != clip_size(vertices, n, length, rate):
            raise ValueError('Unexpected clip duration or size')
        if any(i >= vertices for i, in struct.iter_unpack('<I', f.read(n * 4))):
            raise ValueError('Invalid vertex index')
        f.seek(0)
        return hashlib.sha256(f.read()).hexdigest(), vertices, n // 3


def run(args):
    clip_size(3, 3, args.frames, args.fps)
    if not -500000 <= args.start <= 500000 or not 0 < args.scale <= 10000:
        raise ValueError('Invalid --start or --scale')
    if not args.object.strip() or len(args.object.encode()) > 255:
        raise ValueError('Choose a mesh by its exact name')
    source = args.source.resolve(strict=True)
    if source.suffix.lower() != '.blend' or not source.is_file() or not 0 < source.stat().st_size <= LIMITS['sourceBytes']:
        raise ValueError('Expected a nonempty local .blend file up to 512 MiB')
    dest = args.output.absolute()
    folder = dest.is_dir()
    if not folder and (dest.suffix != '.vclip' or os.path.lexists(dest)):
        raise ValueError('Output must be a new .vclip file or an existing staging directory')
    parent = dest if folder else dest.parent
    if not parent.is_dir() or not os.access(parent, os.W_OK):
        raise ValueError('Output directory missing or read-only')
    exe = shutil.which(args.blender) if args.blender else (
        shutil.which('blender') or shutil.which('/Applications/Blender.app/Contents/MacOS/Blender'))
    if args.preflight:
        return dict(ready=bool(exe), blender=exe, limits=LIMITS, frames=args.frames, fps=args.fps,
                    note='Host checks only. Mesh and topology are checked during bake.')
    if not exe:
        raise ValueError('Blender unavailable. Pass --blender /path/to/blender')
    with tempfile.TemporaryDirectory(prefix='.bake-', dir=parent) as scratch:
        request = Path(scratch) / 'request.json'
        request.write_text(json.dumps(dict(source=str(source), object=args.object, start=args.start,
                                           frames=args.frames, fps=args.fps, scale=args.scale)))
        cmd = [str(Path(exe).resolve()), '--background', '--factory-startup', '--disable-autoexec',
               '--python-exit-code', '1', str(source), '--python', str(Path(__file__).resolve()),
               '--', 'producer-bake', str(request)]
        with tempfile.TemporaryFile() as log:
            proc = subprocess.run(cmd, cwd=scratch, stdin=subprocess.DEVNULL,
                                  stdout=log, stderr=subprocess.STDOUT, timeout=180)
            result = request.parent / 'result.vclip'
            if proc.returncode or not result.is_file() or result.is_symlink():
                log.seek(max(0, log.tell() - 2048))
                raise ValueError('Blender bake failed. ' + log.read().decode(errors='replace').strip())
        digest, vertices, triangles = verify(result, args.frames, args.fps)
        target = dest / (digest + '.vclip') if folder else dest
        os.link(result, target)  # atomic publish on same volume, never clobber
        return dict(path=str(target), mesh=dict(vertexClip=dict(digest=digest, phase=0)),
                    vertices=vertices, triangles=triangles, frames=args.frames, fps=args.fps)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path, help='Trusted local .blend file')
    parser.add_argument('object', help='Mesh in the active view layer')
    parser.add_argument('output', type=Path, help='New .vclip or existing staging directory')
    parser.add_argument('--blender', help='Path to a local Blender executable')
    parser.add_argument('--start', type=int, default=1, help='First Blender frame')
    parser.add_argument('--frames', type=int, default=60, help='Number of output samples')
    parser.add_argument('--fps', type=int, default=30)
    parser.add_argument('--scale', type=float, default=1.)
    parser.add_argument('--preflight', action='store_true', help='Check the host without opening Blender')
    try:
        print(json.dumps(run(parser.parse_args())))
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        print(json.dumps(dict(error=str(error))), file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    if sys.argv[-3:-1] == ['--', 'producer-bake']:
        worker(Path(sys.argv[-1]))
    else:
        sys.exit(main())
