"""Windows media peer. JSON command/event pipes use producer-rtc/1; stderr is the binary guest media pipe."""
import sys
if __name__ == "__main__":
    if sys.argv[1:2] == ['--timeline-reader']:
        from timeline_reader import serve
        serve(sys.stdin.buffer, sys.stdout.buffer)
        sys.exit(0)
    if sys.argv[1:2] == ['--virtual-camera']:
        from studio_virtual_camera import publish
        publish(sys.stdin.buffer,*map(int,sys.argv[2:4]))
        sys.exit(0)
    if sys.argv[1:2] == ['--publish']:
        from studio_encoder import publish
        publish(sys.stdin.buffer,sys.argv[2])
        sys.exit(0)
    if sys.argv[1:2] == ['--encode']:
        from studio_encoder import encode
        sys.stdout.buffer.write(b"READY"); sys.stdout.buffer.flush()
        encode(sys.stdin.buffer,sys.stdout.buffer,*map(int,sys.argv[2:5]))
        sys.exit(0)

import asyncio
import base64
import io
import mmap
import json
import os
import struct
import sys
import threading
import time
from collections import deque
from fractions import Fraction

import av
import numpy as np
import sounddevice as sd
from aiortc import (RTCPeerConnection, RTCSessionDescription, RTCConfiguration, RTCIceServer,
                    AudioStreamTrack, VideoStreamTrack)
from PIL import Image


def event(**fields):
    print(json.dumps(fields, separators=(',', ':')), flush=True)


class PeerMedia:
    def __init__(self):
        self.rehearsal = '--rehearsal' in sys.argv
        self.guest = '--stage-monitor' in sys.argv
        self.mic = '--start-muted' not in sys.argv
        self.camera = True
        self.muted = False
        self.staged = False
        self.program_audio = "--program-audio" in sys.argv
        self.program_tail = bytearray()
        self.picture = None
        self.surface_ready = asyncio.Event()
        self.fresh_program_frames = 0
        self.mic_blocks = deque(maxlen=12)
        self.speaker_blocks = deque(maxlen=12)
        self.devices = []
        self.video_frames = self.audio_frames = self.outgoing_frames = self.surface_frames = 0

    def open_audio(self):
        if self.rehearsal or self.program_audio:
            return
        def capture(data, frames, timestamp, status):
            self.mic_blocks.append(bytes(data))
        self.devices.append(sd.RawInputStream(dtype='int16', channels=1, samplerate=48000, blocksize=480, callback=capture))
        if self.guest:
            def play(out, frames, timestamp, status):
                out[:] = self.speaker_blocks.popleft() if self.speaker_blocks else bytes(frames * 2)
            self.devices.append(sd.RawOutputStream(dtype='int16', channels=1, samplerate=48000, blocksize=480, callback=play))
        for device in self.devices:
            device.start()

    def shutdown(self):
        for device in self.devices:
            device.close()


class Mic(AudioStreamTrack):
    def __init__(self, media):
        super().__init__()
        self.media = media
        self.origin = None
        self.samples = 0

    async def recv(self):
        now = time.monotonic()
        if self.origin is None:
            self.origin = now
        await asyncio.sleep(max(0, self.origin + self.samples / 48000 - now))
        pcm = bytes(960)
        if self.media.mic_blocks:
            pcm = self.media.mic_blocks.popleft()
        if self.media.rehearsal:
            t = np.arange(self.samples, self.samples + 480)
            pcm = (4800 * np.sin(2 * np.pi * 541 * t / 48000)).astype('<i2').tobytes()
        if not self.media.mic:
            pcm = bytes(960)
        frame = av.AudioFrame(format='s16', layout='mono', samples=480)
        frame.planes[0].update(pcm)
        frame.pts, frame.sample_rate, frame.time_base = self.samples, 48000, Fraction(1,48000)
        self.samples += 480
        return frame


class Camera(VideoStreamTrack):
    def __init__(self, media):
        super().__init__()
        self.media = media
        self.seen_surface = 0
        self.first_time = None
        self.last_time = self.last_pts = 0

    async def recv(self):
        media = self.media
        # Once Studio publishes a program surface, each transmitted host frame
        # is backed by a new render. Camera controls can wake a waiting sender.
        if not media.guest and media.picture is not None and media.camera:
            while self.seen_surface == media.surface_frames and media.camera:
                media.surface_ready.clear()
                await media.surface_ready.wait()
            if media.camera:
                self.seen_surface = media.surface_frames
                media.fresh_program_frames += 1
        else:
            await asyncio.sleep(max(0, self.last_time + 1/30 - time.monotonic()))
        self.last_time = time.monotonic()
        if self.first_time is None:
            self.first_time = self.last_time
            self.last_pts = -1
        pts = max(self.last_pts+1, round((self.last_time-self.first_time)*90000))
        self.last_pts = pts
        base = Fraction(1,90000)
        self.media.outgoing_frames += 1
        image = self.media.picture if self.media.camera else None
        if image is None:
            size = (360,640) if '--portrait' in sys.argv else (640,360)
            color = (int(pts//3000) % 256,100,32) if self.media.rehearsal and self.media.camera else (0,0,0)
            image = Image.new('RGB',size,color)
        frame = image if isinstance(image,av.VideoFrame) else av.VideoFrame.from_image(image)
        frame.pts, frame.time_base = pts, base
        return frame


async def receive(track, media):
    while True:
        media.pipe.push(track.kind, await track.recv())


async def main():
    from studio_dtls import install as install_dtls_transport
    install_dtls_transport()
    loop=asyncio.get_running_loop()
    from studio_rtc_io import StudioMediaWriter
    media=PeerMedia()
    media.pipe=StudioMediaWriter(media)
    stage_map=None
    if path := os.environ.get("PRODUCER_STAGE_MAP"):
        with open(path,"rb") as source:
            stage_map=mmap.mmap(source.fileno(),0,access=mmap.ACCESS_READ)
    servers = [] if '--lan' in sys.argv else [RTCIceServer(urls='stun:stun.cloudflare.com:3478')]
    relay_file = os.getenv('PRODUCER_STAGING_ICE_FILE')
    if relay_file:
        with open(relay_file, encoding="utf-8-sig") as config:
            servers = [RTCIceServer(**item) for item in json.load(config)["iceServers"]]
    pc=RTCPeerConnection(RTCConfiguration(iceServers=servers))
    pc.addTrack(Mic(media))
    pc.addTrack(Camera(media))
    if not media.guest:
        from studio_rtc_video import configure
        configure(pc)
    commands=asyncio.Queue(maxsize=8)
    tasks=set()
    done=asyncio.Event()
    def read():
        for line in sys.stdin.buffer:
            if len(line)>4_000_000:
                break
            asyncio.run_coroutine_threadsafe(commands.put(json.loads(line)),loop).result()
        loop.call_soon_threadsafe(done.set)
    threading.Thread(target=read,daemon=True).start()
    tally=None
    def bind(channel):
        nonlocal tally
        if channel.label != 'producer-stage/1':
            channel.close()
            return
        tally=channel
        @channel.on('open')
        def opened():
            if not media.guest: channel.send(bytes([media.staged]))
        @channel.on('message')
        def message(value):
            if media.guest and value in (b'\0',b'\1'):event(stageTally=bool(value[0]))
    if media.guest:
        pc.on('datachannel',bind)
    else:
        bind(pc.createDataChannel('producer-stage/1'))
    @pc.on('track')
    def remote(track):
        task=asyncio.create_task(receive(track,media))
        tasks.add(task)
        def finished(t):
            tasks.discard(t)
            if not t.cancelled() and t.exception() and pc.connectionState=='connected':
                event(warning='Remote '+track.kind+' ended')
        task.add_done_callback(finished)
    @pc.on('connectionstatechange')
    async def state():
        event(phase=pc.connectionState)
        if pc.connectionState=='connected':
            try: media.open_audio()
            except Exception as error: event(warning='Windows audio device: '+str(error))
        if pc.connectionState in ('failed','closed'):done.set()
    async def report_stats():
        while not done.is_set():
            await asyncio.sleep(1)
            if media.pipe.error:
                event(phase='failed', reason='Studio media pipe: ' + media.pipe.error)
                done.set()
                return
            if pc.connectionState != 'connected':
                continue
            stats = dict(sampleMonotonicSeconds=time.monotonic(), sentFreshProgramFrames=media.fresh_program_frames, sentVideoFrames=media.outgoing_frames, sourceVideoFrames=media.surface_frames, receivedAudioBlocks=media.audio_frames, receivedVideoFrames=media.video_frames,decodedSize=getattr(media,'received_size',None))
            ice = pc.getTransceivers()[0].sender.transport.transport
            # aiortc's public stats omit the nominated ICE candidate pair.
            for pair in ice._connection._nominated.values():
                stats.update(local=pair.local_candidate.type, remote=pair.remote_candidate.type)
                break
            event(stats=stats)
    stats_task = asyncio.create_task(report_stats())
    async def description(local):
        await pc.setLocalDescription(local)
        event(description=dict(protocol='producer-rtc/1',type=pc.localDescription.type,sdp=pc.localDescription.sdp))
    try:
        while not done.is_set():
            try: cmd=await asyncio.wait_for(commands.get(),1)
            except asyncio.TimeoutError:
                continue
            if 'programAudio' in cmd and media.program_audio:
                media.program_tail.extend(base64.b64decode(cmd['programAudio'], validate=True))
                while len(media.program_tail) >= 960:
                    media.mic_blocks.append(bytes(media.program_tail[:960]))
                    del media.program_tail[:960]
            elif 'stageFrame' in cmd:
                width,height,w,h=cmd['stageFrame']
                if min(width,height,w,h)<=0 or stage_map is None or width*height*4>len(stage_map):
                    raise ValueError("Invalid stage surface")
                pixels=np.ndarray((height,width,4),np.uint8,buffer=stage_map)
                # Own the pixels before acknowledging the reusable mapping. NVENC
                # accepts a native BGRA surface and does color conversion on the GPU.
                if sys.platform == "win32" and not media.guest and (width,height)==(w,h):
                    media.picture=av.VideoFrame.from_numpy_buffer(pixels.copy(),format="bgra")
                else:
                    surface=av.VideoFrame.from_numpy_buffer(pixels,format="bgra")
                    media.picture=surface.reformat(width=w,height=h,format="yuv420p")
                del pixels
                media.surface_frames += 1
                media.surface_ready.set()
                event(stageFrameCopied=True)
            elif 'frame' in cmd:
                media.picture=Image.open(io.BytesIO(base64.b64decode(cmd['frame']))).convert('RGB')
                media.surface_frames += 1
                media.surface_ready.set()
            elif cmd.get('offer'):
                await description(await pc.createOffer())
            elif 'description' in cmd:
                data=cmd['description']
                if data.get('protocol')!='producer-rtc/1' or (not relay_file and ' typ relay' in data['sdp']):raise ValueError('Invalid direct peer description')
                await pc.setRemoteDescription(RTCSessionDescription(sdp=data['sdp'],type=data['type']))
                if data['type']=='offer': await description(await pc.createAnswer())
            elif 'stage' in cmd:
                media.staged=bool(cmd['stage'])
                if tally and tally.readyState=='open':tally.send(bytes([media.staged]))
            elif 'camera' in cmd:
                media.camera=bool(cmd['camera']);media.surface_ready.set();event(cameraEnabled=media.camera)
            elif 'microphone' in cmd:
                media.mic=bool(cmd['microphone']);event(microphoneEnabled=media.mic)
            elif 'guestMuted' in cmd:
                media.muted=bool(cmd['guestMuted']);event(guestMuted=media.muted)
                if media.muted: media.pipe.mute()
    finally:
        stats_task.cancel()
        for task in tasks: task.cancel()
        await pc.close()
        media.pipe.close()
        media.shutdown()


if __name__=='__main__':
    try: asyncio.run(main())
    except Exception as error:
        event(phase='failed',reason=str(error))
        sys.exit(1)
