"""Transfer decoded media to Studio without blocking the WebRTC event loop."""
import struct
import sys
import threading
from collections import deque

import numpy as np
from av.audio.resampler import AudioResampler


class StudioMediaWriter:
    def __init__(self, media, pipe=None):
        self.media = media
        self.pipe = sys.stderr.buffer if pipe is None else pipe
        self.condition = threading.Condition()
        self.audio = deque(maxlen=24)
        self.video = None
        self.error = None
        self.clear_audio = self.closed = False
        self.resampler = AudioResampler(format="s16", layout="mono", rate=48000, frame_size=480)
        self.worker = threading.Thread(target=self._run, name="studio-media-pipe", daemon=True)
        self.worker.start()

    def push(self, kind, frame):
        with self.condition:
            if kind == "video":
                self.video = frame
            elif not self.media.muted:
                self.audio.append(frame)
            self.condition.notify()

    def mute(self):
        with self.condition:
            self.audio.clear()
            self.clear_audio = True
            self.condition.notify()

    def close(self):
        with self.condition:
            self.closed = True
            self.condition.notify()
        self.worker.join(timeout=2)

    def _run(self):
        try:
            self._drain()
        except Exception as error:
            self.error = str(error)

    def _drain(self):
        while True:
            with self.condition:
                self.condition.wait_for(lambda: self.closed or self.clear_audio or self.audio or self.video is not None)
                if self.closed:
                    return
                audio = list(self.audio)
                self.audio.clear()
                video, self.video = self.video, None
                clear, self.clear_audio = self.clear_audio, False
            if clear:
                self.pipe.write(b"a")
            for frame in audio:
                if self.media.muted:
                    break
                for block in self.resampler.resample(frame):
                    pcm = block.to_ndarray().tobytes()
                    self.pipe.write(b"A" + pcm)
                    if self.media.guest:
                        self.media.speaker_blocks.append(pcm)
                    self.media.audio_frames += 1
            if video is not None:
                self._write_video(video)
            self.pipe.flush()

    def _write_video(self, frame):
        w, h = frame.width, frame.height
        if max(w,h)>1920 or min(w,h)>1080:
            raise ValueError("Peer frame exceeds the supported Studio canvas")
        self.media.received_size = (w,h)
        pixels = frame.to_ndarray(format="bgra")
        self.pipe.write(b"W"+struct.pack("<HH",w,h))
        self.pipe.write(memoryview(np.ascontiguousarray(pixels)).cast("B"))
        thumb = frame.reformat(width=160, height=90, format="nv12")
        self.pipe.write(b"T"+struct.pack("<HH",160,90))
        self.pipe.write(memoryview(np.ascontiguousarray(thumb.to_ndarray())).cast("B"))
        self.media.video_frames += 1
