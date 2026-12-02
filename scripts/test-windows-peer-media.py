"""Qualify CPU fallback bitstreams and the native Studio guest pipe."""
import asyncio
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
from windows_peer import Camera
from studio_rtc_io import StudioMediaWriter
from studio_rtc_video import ProgramH264


class PeerMedia(unittest.TestCase):
    def test_host_waits_for_a_new_program_surface(self):
        async def exchange():
            frame = av.VideoFrame(320,180,"yuv420p")
            media = SimpleNamespace(guest=False, camera=True, picture=frame, surface_frames=1,
                                    surface_ready=asyncio.Event(), fresh_program_frames=0, outgoing_frames=0)
            track = Camera(media)
            first = await track.recv()
            first_pts = first.pts
            pending = asyncio.create_task(track.recv())
            await asyncio.sleep(.05)
            self.assertFalse(pending.done())
            media.surface_frames += 1
            media.surface_ready.set()
            second = await asyncio.wait_for(pending, 1)
            self.assertGreater(second.pts, first_pts)
            self.assertEqual(media.fresh_program_frames, 2)
        asyncio.run(exchange())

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

    def test_hardware_feedback_preserves_open_nvenc_session(self):
        encoder = ProgramH264()
        frame = av.VideoFrame.from_ndarray(np.zeros((360,640,4),dtype=np.uint8),format="bgra")
        frame.pts, frame.time_base = 0, Fraction(1,90000)
        self.assertTrue(list(encoder._encode_frame(frame, True)))
        if encoder.backend != "h264_nvenc":
            self.skipTest("The native GPU qualification machine covers NVENC feedback")
        hardware = encoder.codec
        texture = np.random.default_rng(541).integers(0, 256, (420,704,4), dtype=np.uint8)
        texture[:,:,3] = 255
        # All three bitrate windows use the same moving crop. Ignore the
        # initial two seconds after each change so rate control can settle.
        payloads = []
        pts = 0
        for rate in (700_000, 1_800_000, 700_000):
            encoder.target_bitrate = rate
            payload = 0
            for index in range(180):
                x,y = (index*7)%64, (index*11)%60
                pixels = np.ascontiguousarray(texture[y:y+360,x:x+640])
                frame = av.VideoFrame.from_numpy_buffer(pixels, format="bgra")
                pts += 3000
                frame.pts, frame.time_base = pts, Fraction(1,90000)
                packets = list(encoder._encode_frame(frame, index==0))
                self.assertTrue(packets)
                self.assertIs(encoder.codec, hardware)
                self.assertEqual(encoder.codec.bit_rate, rate)
                if index >= 60:
                    payload += sum(map(len, packets))
            payloads.append(payload)
        self.assertGreater(payloads[1], 1.35 * max(payloads[0],payloads[2]), payloads)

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
