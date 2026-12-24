import math
import unittest

from ink_rig import correspondence, elbow, follow, nib


class InkRigTests(unittest.TestCase):
    def test_two_bone_reach(self):
        for target in [(0,0), (2,1), (10,0), (-1,-2)]:
            for bend in (-1, 1):
                j, w = elbow((0,0),target,3,2,bend)
                self.assertAlmostEqual(math.hypot(*j),3)
                self.assertAlmostEqual(math.dist(j,w),2)
        self.assertEqual(elbow((0,0),(8,0),3,2)[1], (5,0))

    def test_follow_settles(self):
        samples = list(follow([(0,0)]+[(2,3)]*100))
        self.assertLess(math.dist(samples[-1], (2,3)), .001)

    def test_ribbon_bounds_and_correspondence(self):
        a=nib((0,0),(80,20),(110,250),(200,300),11)
        layer=correspondence(a,a)
        self.assertEqual(layer['nodes'],layer['pose'])
        self.assertAlmostEqual(layer['nodes'][1]['x'],.2)
        with self.assertRaises(ValueError):
            correspondence(a,a[:-1])
        with self.assertRaises(ValueError):
            correspondence(a,scale=1)
