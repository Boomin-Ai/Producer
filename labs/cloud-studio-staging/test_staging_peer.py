"""Exercise the provisioned Linux peer startup and the return-audio meter."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import av
import numpy as np
import studio_markers

ROOT = Path(__file__).resolve().parent


class LinuxPeer(unittest.TestCase):
    def test_new_studio_process_installs_record_framing(self):
        with tempfile.TemporaryDirectory() as directory:
            temp = Path(directory)
            for name in ("studio_dtls.py", "studio_markers.py"):
                shutil.copy(ROOT/name, temp/name)
            shutil.copy(ROOT/"native_startup.py", temp/"sitecustomize.py")
            rtc = temp/"rtc"
            rtc.mkdir()
            script = rtc/"producer-rtc.py"
            script.write_text("from aiortc.rtcdtlstransport import RTCDtlsTransport; print(RTCDtlsTransport._write_ssl.__module__)")
            env = dict(os.environ, PYTHONPATH=str(temp), PYTHONDONTWRITEBYTECODE="1")
            output = subprocess.check_output([sys.executable, script], env=env, text=True)
            self.assertEqual(output.strip(), "studio_dtls")

    def test_receives_dj_and_soundboard_without_guest_echo(self):
        meter = studio_markers.Meter()
        with tempfile.TemporaryDirectory() as directory:
            studio_markers.PATH = str(Path(directory)/"markers.json")
            clock = np.arange(48000*4) / 48000
            pcm = np.rint(2000 * (np.sin(2*np.pi*913*clock) + np.sin(2*np.pi*1301*clock))).astype("int16")
            for block in np.split(pcm, 200):
                stereo = np.repeat(block,2).reshape(1,-1)
                frame = av.AudioFrame.from_ndarray(stereo,format="s16",layout="stereo")
                frame.sample_rate = 48000
                meter.push(frame)
            self.assertEqual(meter.hits[0],0)
            self.assertGreater(meter.overlap * studio_markers.BLOCK / 48000,3.8)

    def test_reports_interior_silence_and_ignores_silent_lead_and_tail(self):
        meter = studio_markers.Meter()
        size = studio_markers.BLOCK
        clock = np.arange(size) / studio_markers.RATE
        marker = np.rint(3000 * (np.sin(2*np.pi*913*clock) + np.sin(2*np.pi*1301*clock))).astype("int16")
        quiet = np.zeros(size, dtype="int16")
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)/"markers.json"
            studio_markers.PATH = str(path)
            for block in [quiet]*3+[marker]*3+[quiet]*4+[marker]*2+[quiet]*5:
                frame = av.AudioFrame.from_ndarray(block.reshape(1,-1),format="s16",layout="mono")
                frame.sample_rate = studio_markers.RATE
                meter.push(frame)
            meter.save()
            result = json.loads(path.read_text())
        seconds = size / studio_markers.RATE
        self.assertAlmostEqual(result["absoluteOverlapSeconds"], 5*seconds, places=2)
        self.assertAlmostEqual(result["silentSeconds"], 12*seconds, places=2)
        self.assertAlmostEqual(result["longestInteriorSilenceSeconds"], 4*seconds, places=2)


if __name__ == "__main__":
    unittest.main()
