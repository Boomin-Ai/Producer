"""Pure tests plus a small optional Blender simulation, with no network access."""
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import banner


HERE = Path(__file__).resolve().parent


class TestBanner(unittest.TestCase):
    def setUp(self):
        self.values = json.loads((HERE/'banner.json').read_text())
        self.spec = banner.Recipe.parse(self.values)

    def test_sheet_is_sized_for_both_views(self):
        self.assertEqual(self.spec.sheet("banner"), {
            "kind": "frameSheet", "asset": "banner", "frames": 48, "columns": 8,
            "fps": 30, "looping": False
        })
        self.assertEqual((self.spec.width*self.spec.columns, self.spec.height*self.spec.rows),
                         (2688, 816))

    def test_rejects_over_budget_or_untrusted_recipe(self):
        for patch in [{"mass": True}, {"fabric": "x12345"}, {"ink": "F"}, {"height": 0},
                      {"script": "payload"}, {"folds": 9}, {"subdivisions": 33}, {"keys": []},
                      {"width": 1000, "height": 420}, {"columns": 3.5}, {"columns": 5},
                      {"bend": float("nan")}, {"pleatDepth": float("inf")}, {"samples": -1}]:
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                banner.Recipe.parse({**self.values, **patch})

    def test_disallows_unordered_or_unbounded_controls(self):
        for keys in [[[1, 0, 0, 0], [48, -.01, 0, 0]], [[1, 0, 0, 0], [47, 0, 0, 0]],
                     [[2, 0, 0, 0], [48, 0, 0, 0]], [[1, 0, 0, 0], [48, .1, 0, .2]],
                     [[1, 0, 0, 0], [2, 0, 0, 0], [2, 0, 0, 0], [48, 0, 0, 0]],
                     [[1, 0, 0, 0], [48, 0, float('nan'), 0]]]:
            with self.subTest(keys=keys), self.assertRaises(ValueError):
                banner.Recipe.parse({**self.values, "keys": keys})

    def test_quad_winding_and_weights(self):
        verts, faces, uv = banner.grid(self.spec)
        self.assertEqual(len(verts), len(uv))
        n = self.spec.subdivisions
        self.assertTrue(all(v == 1 and 0 <= u <= 1 for u, v in uv[:n+1]))
        self.assertTrue(all(v < 1 for u, v in uv[n+1:]))
        self.assertEqual(uv[0], (0, 1))
        self.assertEqual(uv[n], (1, 1))
        edges = Counter()
        for face in faces:
            self.assertEqual(len(set(face)), 4)
            a, b, c, _ = (verts[i] for i in face)
            self.assertLess((b[2]-a[2])*(c[0]-a[0]) - (b[0]-a[0])*(c[2]-a[2]), 0)
            for i, j in zip(face, face[1:]+face[:1]):
                edges[tuple(sorted((i, j)))] += 1
        self.assertEqual(set(edges.values()), {1, 2})
        self.assertEqual(len(verts)-len(edges)+len(faces), 1)

    def test_ink_and_woven_trim(self):
        self.assertEqual(banner.jacquard(.5, .5), 1)
        self.assertEqual(banner.jacquard(.5, .04), 2)
        self.assertEqual(banner.jacquard(.5, .9), 0)
        pixels = [banner.jacquard(x/100, y/100) for y in range(101) for x in range(101)]
        self.assertEqual(set(pixels), {0, 1, 2})
        self.assertLess(pixels.count(1), len(pixels)/2)

    @unittest.skipUnless(os.path.isfile(os.getenv("BLENDER", "")) and
                         os.path.isfile(os.getenv("LIVE_TEST_FFMPEG", "")),
                         "Set BLENDER and LIVE_TEST_FFMPEG to run Cycles integration")
    def test_solver_and_tiles(self):
        blender, ffmpeg = os.environ["BLENDER"], os.environ["LIVE_TEST_FFMPEG"]
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)/"output"
            recipe = Path(tmp)/"input.json"
            recipe.write_text(json.dumps({
                **self.values, "width": 120, "height": 52, "frames": 8, "samples": 1,
                "columns": 4, "subdivisions": 32, "folds": 4,
                "keys": [[1, 0, 0, 0], [4, .05, -.08, .025], [8, .08, .04, .02]]
            }))
            cmd = [blender, "-b", "--factory-startup", "--disable-autoexec", "-t", "2",
                   "--python-exit-code", "1"]
            subprocess.run([*cmd, "--python", str(HERE/"banner.py"), "--",
                            "--out", str(out), "--ffmpeg", ffmpeg, "--recipe", str(recipe)],
                           check=True, timeout=240)
            check = """
import bpy, math
obj=bpy.data.objects["Selvedge"]
assert [m.type for m in obj.modifiers]==["ARMATURE","CLOTH","SUBSURF","SOLIDIFY"]
assert len(obj.modifiers[0].object.pose.bones)==2
def points():
    mesh=obj.evaluated_get(bpy.context.evaluated_depsgraph_get()).data
    return [v.co.copy() for v in mesh.vertices]
for frame in range(1,9):
    bpy.context.scene.frame_set(frame)
pose=points()
assert all(math.isfinite(v.length) for v in pose)
assert max(v.length for v in pose) < 2
obj.modifiers[1].show_viewport=False
bpy.context.view_layer.update()
rest=points()
assert len(rest)==len(pose) and max((a-b).length for a,b in zip(rest,pose)) > .002
"""
            subprocess.run([*cmd, str(out/"banner.blend"), "--python-expr", check], check=True,
                           timeout=90)
            rgba = subprocess.check_output([
                ffmpeg, "-nostdin", "-v", "error", "-threads", "1", "-filter_threads", "1",
                "-i", str(out/"banner.png"), "-vf", "untile=4x2", "-threads", "1",
                "-frames:v", "8", "-pix_fmt", "rgba", "-f", "rawvideo", "-"
            ], timeout=30)
            n = 4*120*52
            self.assertEqual(len(rgba), n*8)
            frames = [rgba[k:k+n] for k in range(0, len(rgba), n)]
            self.assertEqual(len(set(frames)), 8)
            for f in frames:
                alpha = f[3::4]
                self.assertTrue(0 in alpha and 255 in alpha)


if __name__ == "__main__":
    unittest.main()
