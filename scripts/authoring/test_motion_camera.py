"""Run with python3 -m unittest discover -s scripts/authoring -p test_motion_camera.py."""
from unittest import TestCase

from motion_camera import camera, path

class CameraTests(TestCase):
    def test_tracking_and_focus(self):
        eye = path((0,0,0,-4),(10,.3,0,-2))
        subject = path((0,0,1,0),(10,.7,-.4,0))
        lens = camera(eye,subject)
        for aspect in (16/9,9/16):
            keys = lens(subject,.7,[0,3,5,10],aspect)
            self.assertEqual((keys['x'],keys['y'],keys['blur']),(.5,.5,0))
            self.assertGreater(keys['size'][-1][1],keys['size'][0][1])
        rack = camera(eye,subject,focus=lambda t: 4.1)
        self.assertGreater(rack(subject,.7,[0,10])['blur'][-1][1],.1)

    def test_seek_and_rig_limits(self):
        eye = path((0,0,0,0),(12,1,0,0),(24,0,0,0))
        point = path((0,1,0,3))
        lens = camera(eye,point,roll=lambda f: f*12)
        self.assertEqual(lens(point,1,[6])['angle'],-72)
        self.assertEqual(eye(12),(1,0,0))
        self.assertEqual(lens(point,1,[0,10]),lens(point,1,[0,10]))
        with self.assertRaises(ValueError): lens(path((0,0,0,-1)),1,[0])
        with self.assertRaises(ValueError): path((0,0),(0,1))
        with self.assertRaises(ValueError): lens(point,1,[1,0])
