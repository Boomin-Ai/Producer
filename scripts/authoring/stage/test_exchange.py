"""Pure-Python regression checks for the trusted stage recipe and projection."""
from pathlib import Path
import json
import math
import unittest

import exchange
import mint


class Stage(unittest.TestCase):
    def setUp(self):
        self.spec = exchange.validate(json.loads(Path(__file__).with_name("exchange.json").read_text()))

    def test_identity_projection(self):
        actual = exchange.calibrated_rects(self.spec, 1.)
        for view in actual:
            self.assertEqual(actual[view], self.spec[view])

    def test_dolly_scales_all_corners_about_the_optical_axis(self):
        shots = exchange.calibrated_rects(self.spec, .84)
        for view in shots:
            for role, (x, y, w, h) in shots[view].items():
                x0, y0, w0, h0 = self.spec[view][role]
                for u in [0, 1]:
                    self.assertAlmostEqual(x + u*w - .5, (x0 + u*w0 - .5)*.84)
                    self.assertAlmostEqual(y + u*h - .5, (y0 + u*h0 - .5)*.84)

    def test_bad_geometry(self):
        for coverage in (float('nan'), 0, -1, 3):
            with self.assertRaises(ValueError):
                exchange.calibrated_rects(self.spec, coverage)
        for invalid in ([0, .1, .2, .2], [.15, .1, .2, .3], [1., .3, .24, .12]):
            self.spec["wide"]["data"] = invalid
            with self.assertRaises(ValueError):
                exchange.validate(self.spec)

    def test_springs_are_staggered_repeatable_and_damped(self):
        curve = list(exchange.motion_curve(0, self.spec['louvers']))
        self.assertEqual(curve, list(exchange.motion_curve(0, self.spec['louvers'])))
        self.assertEqual(len(curve), 150)
        self.assertEqual(curve[0], (1, 0.))
        self.assertGreater(curve[11][1], 0.)
        self.assertEqual(list(exchange.motion_curve(3, self.spec['louvers']))[11][1], 0.)
        self.assertLess(max(abs(a) for _, a in curve), math.radians(28))
        self.assertLess(max(abs(a) for _, a in curve[-30:]), math.radians(2))

    def test_spin_seam_and_staging(self):
        for t in [0., .25, .5, .75, .99]:
            for a, b in zip(mint.pose(t), mint.pose(t+1.)):
                self.assertAlmostEqual(math.sin(a), math.sin(b))
                self.assertAlmostEqual(math.cos(a), math.cos(b))
        front = mint.pose(1/48)[1] - mint.pose(0)[1]
        spin = mint.pose(.5)[1] - mint.pose(.5 - 1/48)[1]
        self.assertGreater(spin, front * 10)
        self.assertLess(abs(mint.pose(0)[1]), .1)

    def test_colors(self):
        self.assertEqual(exchange.rgb("00FF00"), (0., 1., 0.))
        self.assertAlmostEqual(exchange.rgb("808080")[0], .21586, places=5)
        with self.assertRaises(ValueError):
            exchange.rgb("A4")


if __name__ == "__main__":
    unittest.main()
