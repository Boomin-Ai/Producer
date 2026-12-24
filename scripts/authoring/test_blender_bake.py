"""Host and binary-format checks. No Blender install or user projects required."""
from argparse import Namespace
import hashlib
import importlib.util
from pathlib import Path
import struct
import shutil
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch, MagicMock

spec = importlib.util.spec_from_file_location('worker', Path(__file__).with_name('blender-bake.py'))
bake = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bake)


def triangle(z=0, indices=(0, 1, 2)):
    points = [(0, 0, z), (1, 0, z), (0, 1, z)]
    return (0, 1, 2), indices, b'\xff' * 12, [(p, (0, 0, 2)) for p in points]


BLENDER = shutil.which('blender') or shutil.which('/Applications/Blender.app/Contents/MacOS/Blender')


class BakeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.source = self.root / 'Test file.blend'
        self.source.write_bytes(b'host-only fixture')
        self.clip = self.root / 'sample.vclip'
        self.args = Namespace(source=self.source, object='Mesh & Item', output=self.clip,
                              start=1, frames=2, fps=30, scale=1, blender='/missing/blender',
                              preflight=False)

    def write(self, samples):
        with self.clip.open('wb') as out:
            bake.write_clip(out, 2, 30, 1., samples)

    @unittest.skipUnless(BLENDER, 'Optional Blender executable unavailable')
    def test_local_blender_evaluates_an_animated_cube(self):
        # Build a disposable fixture in factory startup. Never open a user file.
        script = self.root / 'fixture.py'
        script.write_text(f"""import bpy
cube = bpy.data.objects['Cube']
cube.keyframe_insert(data_path='location', frame=1)
cube.location.z = 1
cube.keyframe_insert(data_path='location', frame=2)
bpy.context.scene.render.fps = 30
bpy.ops.wm.save_as_mainfile(filepath={str(self.source)!r})
""")
        subprocess.run([BLENDER, '--background', '--factory-startup', '--disable-autoexec',
                        '--python-exit-code', '1', '--python', str(script)],
                       check=True, timeout=60, cwd=self.root)
        self.args.object = 'Cube'
        self.args.blender = BLENDER
        result = bake.run(self.args)
        self.assertEqual(result['triangles'], 12)
        data = self.clip.read_bytes()
        pose = 16 + 12 * result['triangles'] + 4 * result['vertices']
        def height(frame):
            return struct.unpack_from('<h', data, pose + frame * result['vertices'] * 16 + 2)[0]
        self.assertEqual(height(1) - height(0), 8192)

    def test_native_layout(self):
        self.write([triangle(), triangle(1)])
        data = self.clip.read_bytes()
        self.assertEqual(len(data), 136)
        self.assertEqual(struct.unpack_from('<7I', data), (3, 3, 2, 30, 0, 1, 2))
        self.assertEqual(struct.unpack_from('<8h', data, 40), (0, 0, 0, 0, 0, 32767, 0, 0))
        self.assertEqual(struct.unpack_from('<3h', data, 88), (0, 8192, 0))
        self.assertEqual(bake.verify(self.clip, 2, 30), (hashlib.sha256(data).hexdigest(), 3, 1))

    def test_declines_invalid_or_oversized_clips(self):
        for sizes in [(65535, 3, 600, 30), (3, 4, 2, 30), (3, 3, 1, 30),
                      (3, 3, 2, 121), (65536, 3, 2, 30), (3, 300003, 2, 30)]:
            with self.assertRaises(ValueError):
                bake.clip_size(*sizes)
        for sequence in [[triangle()], [triangle(), triangle(indices=(1, 0, 2))],
                         [triangle(), triangle(4)], [triangle(), triangle(float('nan'))]]:
            with self.assertRaises(ValueError):
                self.write(sequence)
        with self.assertRaises(ValueError):
            bake.pack_vertex((1, 2, 3), (0, 0, 0), 1)
        self.write([triangle(), triangle()])
        data = self.clip.read_bytes()
        for bad in (b'', data[:-1], data[:16] + struct.pack('<I', 3) + data[20:]):
            self.clip.write_bytes(bad)
            with self.assertRaises(ValueError):
                bake.verify(self.clip, 2, 30)

    def test_preflight_never_launches_or_writes(self):
        with patch.object(subprocess, 'run') as spawn:
            self.args.preflight = True
            self.assertFalse(bake.run(self.args)['ready'])
            self.args.preflight = False
            with self.assertRaisesRegex(ValueError, 'unavailable'):
                bake.run(self.args)
            for key, bad in [('object', ' '), ('scale', float('nan')), ('frames', 601),
                             ('fps', 0), ('source', self.clip), ('output', self.source)]:
                args = Namespace(**{**vars(self.args), key:bad, 'preflight':True})
                with self.assertRaises((ValueError, OSError)):
                    bake.run(args)
            spawn.assert_not_called()
        self.assertFalse(self.clip.exists())

    def test_launch_and_cleanup(self):
        self.args.blender = '/usr/bin/true'  # the actual process call is intercepted
        self.args.output = self.root

        def respond(argv, **kwargs):
            self.assertLess(argv.index('--disable-autoexec'), argv.index(str(self.source.resolve())))
            self.assertIn('--factory-startup', argv)
            self.assertEqual(kwargs['timeout'], 180)
            self.assertNotIn(self.args.object, argv)
            with (Path(kwargs['cwd']) / 'result.vclip').open('wb') as f:
                bake.write_clip(f, 2, 30, 1., [triangle(), triangle(1)])
            return SimpleNamespace(returncode=0)

        with patch.object(subprocess, 'run', side_effect=respond):
            result = bake.run(self.args)
            clip = self.root / (result['mesh']['vertexClip']['digest'] + '.vclip')
            self.assertTrue(clip.exists())
            with self.assertRaises(FileExistsError):
                bake.run(self.args)
        with patch.object(subprocess, 'run', side_effect=subprocess.TimeoutExpired('worker', 180)):
            with self.assertRaises(subprocess.TimeoutExpired):
                bake.run(self.args)
        with patch.object(subprocess, 'run', return_value=SimpleNamespace(returncode=1)):
            with self.assertRaisesRegex(ValueError, 'bake failed'):
                bake.run(self.args)
        self.assertEqual(set(self.root.iterdir()), {clip, self.source})

    def test_resamples_evaluated_geometry_and_clears_temporary_mesh(self):
        bpy = MagicMock()
        obj = bpy.context.view_layer.objects.get.return_value
        obj.type = 'MESH'
        evaluated = obj.evaluated_get.return_value
        world = evaluated.matrix_world.copy.return_value
        world.__matmul__.side_effect = lambda v: v
        basis = world.to_3x3.return_value
        basis.determinant.return_value = -1
        basis.inverted.return_value.transposed.return_value.__matmul__.side_effect = lambda v: v
        mesh = evaluated.to_mesh.return_value
        mesh.loops = [SimpleNamespace(vertex_index=i) for i in range(3)]
        mesh.vertices = [SimpleNamespace(co=p) for p, _ in triangle()[3]]
        mesh.corner_normals = [SimpleNamespace(vector=(0., 0., 1.))] * 3
        mesh.materials = []
        mesh.polygons = [SimpleNamespace(material_index=0, loop_indices=range(3))]
        mesh.loop_triangles = [SimpleNamespace(loops=(0, 1, 2))]
        scene = bpy.context.scene
        scene.render.fps, scene.render.fps_base = 24, 1.
        self.write(bake.samples(bpy, vars(self.args)))
        self.assertEqual(scene.frame_set.call_args_list[-1].kwargs['subframe'], .8)
        self.assertEqual(struct.unpack_from('<3I', self.clip.read_bytes(), 16), (0, 2, 1))
        self.assertEqual(evaluated.to_mesh_clear.call_count, 2)


if __name__ == '__main__':
    unittest.main()
