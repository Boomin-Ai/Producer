import asyncio
import json
import subprocess
import tempfile
from pathlib import Path
import time
from fractions import Fraction
from collections import deque

import numpy as np
from aiohttp import web
from aiortc import RTCConfiguration, RTCIceServer, RTCPeerConnection, RTCSessionDescription, MediaStreamTrack
from av import AudioFrame, VideoFrame
from PIL import Image, ImageDraw

plan = json.loads(subprocess.check_output(['/tmp/producer-core', 'layout', '/tmp/layout.json', 'teaching', 'wide']))
slot = next(n['frame'] for n in plan['nodes'] if n.get('source') == 'screen')
x, y, width, height = [round(slot[k] * 640 / plan['width']) for k in ('x', 'y', 'width', 'height')]
metrics = dict(video=0, audio=0, audible=0, state='idle', geometry=plan['geometryDigest'])
peers = {}
meters = {}
returns = {}

class Program(MediaStreamTrack):
    def __init__(self, track, name):
        super().__init__()
        self.name = name
        self.track = track
        self.kind = track.kind
        self.samples = 0

    async def recv(self):
        frame = await self.track.recv()
        metrics[self.kind] += 1
        meters[self.name][self.kind] += 1
        if self.kind == 'video':
            picture = Image.new('RGB', (640, 360), (16, 48, 88))
            incoming = frame.to_image()
            sent = sum((int(incoming.getpixel((i*10+5, 6))[0] > 128) << i) for i in range(24))
            received = time.time_ns() // 1_000_000
            metrics["guestMark"] = sent
            metrics["hostReceivedMs"] = received
            picture.paste(incoming.resize((width, height)), (x, y))
            draw = ImageDraw.Draw(picture)
            for row, stamp in enumerate((sent, received)):
                for i in range(24):
                    c = 255 if stamp & (1 << i) else 0
                    draw.rectangle((i*10, 330+row*14, i*10+9, 342+row*14), fill=(c,c,c))
            out = VideoFrame.from_image(picture)
            out.pts, out.time_base = frame.pts, frame.time_base
        else:
            if np.abs(frame.to_ndarray().astype(float)).max() > 32:
                metrics['audible'] += 1
            if meters[self.name]['audio'] % 10 == 0:
                wave = frame.to_ndarray().reshape(frame.samples, -1)[:,0].astype(float)
                metrics['guestToneHz'] = round(np.argmax(abs(np.fft.rfft(wave * np.hanning(len(wave))))) * frame.sample_rate / frame.samples)
                meters[self.name]['toneHz'] = metrics['guestToneHz']
            count = frame.samples
            # Opus input is 48 kHz interleaved signed PCM. Mix only other participants.
            mono = frame.to_ndarray().reshape(count, -1).astype(float).mean(axis=1)
            for name, queue in returns.items():
                if name != self.name:
                    queue.append(mono)

            times = np.arange(self.samples, self.samples + count) / frame.sample_rate
            mix = 5000 * np.sin(2*np.pi*660*times)
            if returns[self.name]:
                other = returns[self.name].popleft()
                n = min(len(other), count)
                mix[:n] += other[:n] * .12
            pcm = np.clip(mix, -32768, 32767).astype(np.int16)
            out = AudioFrame.from_ndarray(pcm[None,:], format='s16', layout='mono')
            out.pts, out.sample_rate, out.time_base = self.samples, frame.sample_rate, Fraction(1,frame.sample_rate)
            self.samples += count
        return out

async def offer(request):
    data = await request.json()
    name=data.get('name','guest')
    if name not in ('guest','desktop-browser'):
        raise web.HTTPBadRequest()
    if name in peers:
        await peers[name].close()
    servers = [RTCIceServer(**item) for item in data['iceServers']]
    current=RTCPeerConnection(RTCConfiguration(iceServers=servers))
    peers[name]=current
    meters[name]=dict(audio=0,video=0,state='connecting')
    returns[name]=deque(maxlen=4)
    @current.on('track')
    def on_track(track):
        current.addTrack(Program(track,name))
    @current.on('connectionstatechange')
    async def changed():
        metrics['state'] = current.connectionState
        meters[name]['state']=current.connectionState
    await current.setRemoteDescription(RTCSessionDescription(**data['offer']))
    await current.setLocalDescription(await current.createAnswer())
    return web.json_response(dict(sdp=current.localDescription.sdp,type='answer'))

async def stats(request):
    return web.json_response({**metrics, 'peers': meters, 'clockMs':time.time_ns()//1_000_000})

async def protocol_fixture(request):
    return web.FileResponse('/tmp/layout.json',headers={'Content-Type':'application/json'})

async def protocol_layout(request):
    data = await request.read()
    # Each invocation receives its own document. Parallel checks never edit the active studio.
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder)/'document.json'
        path.write_bytes(data)
        proc = await asyncio.create_subprocess_exec('/tmp/producer-core','layout',str(path),'teaching','wide',
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        try:
            stdout, stderr = await asyncio.wait_for(proc.communicate(), 10)
        except asyncio.TimeoutError:
            proc.kill()
            await proc.wait()
            return web.Response(status=504)
        return web.Response(body=stderr if proc.returncode else stdout,status=422 if proc.returncode else 200,content_type='application/json')

app = web.Application(client_max_size=1024*1024)
app.add_routes([web.get('/protocol/fixture',protocol_fixture),web.post('/protocol/layout',protocol_layout)])
app.add_routes([web.post('/offer', offer), web.get('/stats', stats)])
web.run_app(app,port=8080)

