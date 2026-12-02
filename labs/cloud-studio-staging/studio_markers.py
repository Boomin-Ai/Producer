"""Measure the three synthetic qualification tones in decoded remote Opus audio."""
import json
import os
import time

import numpy as np
from aiortc.rtcrtpreceiver import RemoteStreamTrack

RATE, BLOCK = 48000, 8192
BINS = np.rint(np.array([541, 913, 1301]) * BLOCK / RATE).astype(int)
WINDOW = np.hanning(BLOCK)
PATH = "/tmp/native-received-marker-levels.json"


class Meter:
    def __init__(self):
        self.tail = np.empty(0, dtype=np.float32)
        self.frames = self.overlap = self.windows = 0
        self.hits = np.zeros(3, dtype=int)
        self.peak = np.full(3, -160.)
        self.published = 0.

    def push(self, frame):
        if frame.sample_rate != RATE:
            return
        raw = frame.to_ndarray()
        channels = len(frame.layout.channels)
        channels_first = raw if frame.format.is_planar else raw.reshape(-1, channels).T
        mono = channels_first.mean(axis=0, dtype=np.float32)
        if np.issubdtype(raw.dtype, np.integer):
            mono /= 2. ** (8 * raw.dtype.itemsize - 1)
        self.frames += 1
        self.tail = np.concatenate((self.tail, mono))
        while self.tail.size >= BLOCK:
            bins = np.abs(np.fft.rfft(self.tail[:BLOCK]*WINDOW)) * (2 / WINDOW.sum())
            self.tail = self.tail[BLOCK:]
            db = 20*np.log10(np.maximum(1.e-8, np.maximum.reduce([bins[BINS+i] for i in (-1,0,1)])))
            noise = 20*np.log10(np.maximum(1.e-8, np.maximum(bins[BINS-5],bins[BINS+5])))
            found = (db > -48) & (db - noise > 12)
            self.hits += found
            self.overlap += int(found[1] and found[2])
            self.windows += 1
            self.peak = np.maximum(self.peak, db)
            now = time.monotonic()
            if now - self.published >= 1:
                self.published = now
                self.save()

    def save(self):
        with open(PATH+".pending", "w") as out:
            json.dump(dict(updatedUnix=time.time(), peerPid=os.getpid(), frames=self.frames,
                           windows=self.windows, peakDb=self.peak.round(1).tolist(),
                           markerHz=[541,913,1301], matchedSeconds=(self.hits*(BLOCK/RATE)).round(2).tolist(),
                           djAndSoundboardSeconds=round(self.overlap*BLOCK/RATE, 2)), out)
        os.replace(PATH+".pending", PATH)


def install():
    if "--stage-monitor" not in __import__("sys").argv:
        return
    meter = Meter()
    meter.save()
    receive = RemoteStreamTrack.recv
    async def measured(track):
        frame = await receive(track)
        if track.kind == "audio":
            meter.push(frame)
        return frame
    RemoteStreamTrack.recv = measured
