import math
import unittest

from rig_physics import Bone, Cloth, Skeleton, Transform, spans


class RigTests(unittest.TestCase):
    def setUp(self):
        self.rig = Skeleton([
            Bone('torso', '', Transform(100, 100, math.pi / 2)),
            Bone('shoulder', 'torso', Transform(0, 10)),
            Bone('elbow', 'shoulder', Transform(6, 0)),
            Bone('wrist', 'elbow', Transform(4, 0)),
            Bone('finger', 'wrist', Transform(2, 0), (-.5, .5))])

    def test_reach_from_rotated_parent(self):
        chain = ('shoulder', 'elbow', 'wrist')
        for side in (1, -1):
            for target, expected in [((93, 104), 5), ((90, 100), 2), ((200, 100), 10)]:
                offsets = self.rig.reach({}, chain, target, side)
                bound = self.rig.pose(offsets)
                a, b, c = [bound[n].apply((0, 0)) for n in chain]
                self.assertAlmostEqual(math.dist(a, b), 6)
                self.assertAlmostEqual(math.dist(b, c), 4)
                self.assertAlmostEqual(math.dist(a, c), expected)
                if expected == 5:
                    self.assertLess(math.dist(c, target), 1e-6)
                    self.assertGreater(((c[0]-a[0])*(b[1]-a[1])-(c[1]-a[1])*(b[0]-a[0]))*side, 0)

    def test_weighted_skin_handles_and_limits(self):
        weights = [{'wrist': 3, 'elbow': 1}]
        node = [(90, 110, None, (92, 112))]
        self.assertEqual(self.rig.path(node, weights, self.rig.rest), node)
        pose = self.rig.pose({'wrist': Transform(0, 4), 'finger': Transform(a=3)})
        self.assertAlmostEqual(pose['finger'].a - pose['wrist'].a, .5)
        self.assertEqual(self.rig.path(node, weights, pose), [(87, 110, None, (89, 112))])

    def test_invalid_rig(self):
        with self.assertRaises(ValueError):
            Skeleton([Bone('leaf', 'missing', Transform())])
        with self.assertRaises(ValueError):
            self.rig.skin((0, 0), {'elbow': 0}, self.rig.rest)
        with self.assertRaises(ValueError):
            self.rig.pose({'elbow': Transform(a=math.nan)})

    def test_cloth_is_repeatable_and_pinned(self):
        def simulate(gravity):
            scarf = Cloth(7, 3, lambda i,j: (10*i, 10*j))
            for frame in range(45):
                pins = {i: (frame / 10, i * 10) for i in range(3)}
                points = scarf.step(pins, lambda i,x,y: (90, gravity))
                for i,p in pins.items():
                    self.assertLess(math.dist(points[i], p), 1e-8)
            for i,j,rest,_ in scarf.edges:
                self.assertLess(abs(math.dist(points[i],points[j])-rest), rest*.04)
            return points
        down = simulate(360)
        self.assertEqual(down, simulate(360))
        self.assertGreater(down[-1][1], 21)
        self.assertLess(simulate(-360)[-1][1], 19)

    def test_contact_and_pin_priority(self):
        fabric = Cloth(3, 3, lambda i,j: (10*i, 10*j))
        points = fabric.step({0:(0,0)}, lambda i,x,y: (0,0), [(0,0,12)])
        self.assertEqual(points[0], (0,0))
        self.assertTrue(all(math.hypot(x,y) >= 12-1e-7 for x,y in points[1:]))

    def test_bake_checks_intermediate_handles_and_last_frame(self):
        samples = [[[(0,0,None,(i,i**2)), (5,10), (50,0)]] for i in range(15)]
        poses = list(spans(samples, tolerance=1, max_frames=9))
        self.assertEqual([i for a,b,_ in poses for i in range(a,b)], list(range(15)))
        for a,b,pairs in poses:
            self.assertLessEqual(b-a, 3)
            self.assertAlmostEqual(pairs[0]['pose'][0]['outgoing'][1], (b-1)**2*.001)
