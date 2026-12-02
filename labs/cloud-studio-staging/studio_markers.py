"""Measure the three synthetic qualification tones in decoded remote Opus audio."""
import asyncio
import json
import os
import time

import numpy as np
from aiortc import RTCPeerConnection
from aiortc.rtcrtpreceiver import RemoteStreamTrack

RATE, BLOCK = 48000, 8192
BINS = np.rint(np.array([541, 913, 1301]) * BLOCK / RATE).astype(int)
WINDOW = np.hanning(BLOCK)
PATH = "/tmp/native-received-marker-levels.json"


class Meter:
    def __init__(self):
        self.tail = np.empty(0, dtype=np.float32)
        self.videoFrames = 0
        self.videoProcessing = self.videoWait = self.lastVideo = 0.
        self.network = {}
        self.frames = self.overlap = self.windows = 0
        self.hits = np.zeros(3, dtype=int)
        self.peak = np.full(3, -160.)
        self.unconfirmed_silence = 0
        self.silent = self.pending_silence = self.interior_silence = 0
        self.absolute_hits = np.zeros(3, dtype=int)
        self.absolute_overlap = 0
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
            samples = self.tail[:BLOCK]
            silent = np.mean(samples**2) < 10**(-55 / 10)
            bins = np.abs(np.fft.rfft(samples*WINDOW)) * (2 / WINDOW.sum())
            self.tail = self.tail[BLOCK:]
            db = 20*np.log10(np.maximum(1.e-8, np.maximum.reduce([bins[BINS+i] for i in (-1,0,1)])))
            noise = 20*np.log10(np.maximum(1.e-8, np.maximum(bins[BINS-5],bins[BINS+5])))
            found = (db > -48) & (db - noise > 12)
            absolute = db > -48
            self.silent += int(silent)
            self.absolute_hits += absolute
            if self.absolute_overlap and silent:
                self.pending_silence += 1
                self.unconfirmed_silence = max(self.unconfirmed_silence, self.pending_silence)
            elif absolute[1] and absolute[2]:
                self.interior_silence = max(self.interior_silence, self.unconfirmed_silence)
                self.unconfirmed_silence = 0
                self.pending_silence = 0
            elif not silent:
                self.pending_silence = 0
            self.absolute_overlap += int(absolute[1] and absolute[2])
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
                           windows=self.windows, videoFrames=self.videoFrames, videoProcessing=self.videoProcessing, videoWait=self.videoWait, rtp=self.network, peakDb=self.peak.round(1).tolist(),
                           markerHz=[541,913,1301], matchedSeconds=(self.hits*(BLOCK/RATE)).round(2).tolist(),
                           silentSeconds=round(self.silent*BLOCK/RATE, 2),
                           longestInteriorSilenceSeconds=round(self.interior_silence*BLOCK/RATE, 2),
                           absoluteMarkerSeconds=(self.absolute_hits*BLOCK/RATE).round(2).tolist(),
                           absoluteOverlapSeconds=round(self.absolute_overlap*BLOCK/RATE, 2),
                           djAndSoundboardSeconds=round(self.overlap*BLOCK/RATE, 2)), out)
        os.replace(PATH+".pending", PATH)


def install():
    if "--stage-monitor" not in __import__("sys").argv:
        return
    meter = Meter()
    meter.save()
    init = RTCPeerConnection.__init__
    def peer_init(peer,*args,**kwargs):
        init(peer,*args,**kwargs)
        async def stats():
            while peer.connectionState != "closed":
                inbound = [row for row in (await peer.getStats()).values()
                           if row.type == "inbound-rtp" and row.kind == "video"]
                if inbound:
                    main = max(inbound, key=lambda row: row.packetsReceived)
                    meter.network = dict(packetsReceived=sum(row.packetsReceived for row in inbound),
                                         packetsLost=sum(row.packetsLost for row in inbound), jitterTicks=main.jitter)
                await asyncio.sleep(1)
        asyncio.get_event_loop().create_task(stats())
    RTCPeerConnection.__init__ = peer_init
    receive = RemoteStreamTrack.recv
    async def measured(track):
        start = time.monotonic()
        frame = await receive(track)
        if track.kind == "video":
            stop = time.monotonic()
            meter.videoFrames += 1
            if meter.lastVideo:
                meter.videoProcessing += start - meter.lastVideo
                meter.videoWait += stop - start
            meter.lastVideo = stop
        if track.kind == "audio":
            meter.push(frame)
        return frame
    RemoteStreamTrack.recv = measured
