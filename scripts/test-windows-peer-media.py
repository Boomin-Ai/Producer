"""Qualify CPU fallback bitstreams and the native Studio guest pipe."""
from fractions import Fraction
from io import BytesIO
from pathlib import Path
import sys
import time
from types import SimpleNamespace
import unittest

import av
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "crates/production-runtime/desktop/native/producer-rtc"))
from studio_rtc_io import StudioMediaWriter
from studio_rtc_video import ProgramH264


class PeerMedia(unittest.TestCase):
    def test_software_fallback_gives_the_packetizer_decodable_h264(self):
        class CpuOnly(ProgramH264):
            def _open(self, frame):
                if self.backend == "h264_nvenc":
                    raise av.codec.codec.UnknownCodecError(self.backend)
                return super()._open(frame)

        encoder = CpuOnly()
        frame = av.VideoFrame.from_ndarray(np.zeros((180,320,3), dtype=np.uint8), format="rgb24")
        frame.pts, frame.time_base = 0, Fraction(1,90000)
        nals = list(encoder._encode_frame(frame, True))
        annex_b = b"".join(b"\0\0\0\1" + nal for nal in nals)
        with av.open(BytesIO(annex_b), format="h264") as video:
            decoded = next(video.decode(video=0))
        self.assertEqual((decoded.width,decoded.height), (320,180))

    def test_video_and_audio_arrive_as_complete_native_studio_packets(self):
        media = SimpleNamespace(muted=False, guest=False, video_frames=0, audio_frames=0)
        pipe = BytesIO()
        writer = StudioMediaWriter(media, pipe)
        try:
            video = av.VideoFrame.from_ndarray(np.zeros((180,320,3), dtype=np.uint8), format="rgb24")
            writer.push("video", video)
            audio = av.AudioFrame.from_ndarray(np.zeros((1,960),dtype=np.int16),format="s16",layout="stereo")
            audio.sample_rate = 48000
            writer.push("audio", audio)
            until = time.monotonic()+3
            while time.monotonic()<until and (media.video_frames!=1 or media.audio_frames!=1):
                time.sleep(.005)
        finally:
            writer.close()
        self.assertIsNone(writer.error)
        self.assertEqual((media.video_frames,media.audio_frames), (1,1))
        data = pipe.getvalue()
        if data.startswith(b"A"):
            self.assertEqual(data[:961], b"A"+bytes(960))
            data = data[961:]
        else:
            self.assertEqual(data[-961:], b"A"+bytes(960))
            data = data[:-961]
        self.assertEqual(data[:5], b"W\x40\x01\xb4\x00")
        self.assertEqual(data[5+320*180*4:10+320*180*4], b"T\xa0\x00\x5a\x00")
        self.assertEqual(len(data), 10+320*180*4+160*90*3//2)


if __name__ == "__main__":
    unittest.main()
