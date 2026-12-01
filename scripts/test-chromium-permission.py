"""Verify native pointer consent in Rune and the requesting site's actual media result."""
import json
import os
from pathlib import Path
import queue
import signal
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = """<!doctype html><title>Studio site permission check</title>
<script>
const send = data => fetch('/result', {method:'POST',body:JSON.stringify(data)});
async function request(number) {
  await send({type:'request',number});
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({audio:true,video:true});
    const audio = stream.getAudioTracks()[0], video = stream.getVideoTracks()[0];
    const frame = await new ImageCapture(video).grabFrame();
    await send({type:'media', number, audio:audio.readyState, video:video.readyState,
                width:frame.width, height:frame.height});
    frame.close();
  } catch (error) {
    await send({type:'denied',number, reason:error.name});
  } finally { stream?.getTracks().forEach(track => track.stop()); }
}
(async () => {
  await request(1);
  await request(2);
  const next = NEXT;
  if (next) location.replace(next);
})();
</script>"""


def main(executable, driver, pointer=None):
    events = queue.Queue()
    camera_visible = threading.Event()

    class Site(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.server.choice == 'Separate' and self.path == '/wait-camera':
                events.put(('Separate', {'type':'camera-started', 'number':1}))
                self.send_response(204 if camera_visible.wait(25) else 408)
                self.end_headers()
                return
            if self.path != '/':
                self.send_error(404)
                return
            print(f'{self.server.choice} fixture received GET /', flush=True)
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.end_headers()
            if self.server.choice == 'Separate':
                self.wfile.write(Path(__file__).with_name('check-chromium-pending-camera.html').read_bytes())
            else:
                self.wfile.write(PAGE.replace('NEXT', json.dumps(self.server.next_url)).encode())

        def do_POST(self):
            size = int(self.headers.get('Content-Length', 0))
            if self.path != '/result' or not 0 < size <= 4096:
                self.send_error(400)
                return
            data = json.loads(self.rfile.read(size))
            events.put((self.server.choice, data))
            self.send_response(204)
            self.end_headers()

    def expect(choice, kind, number, timeout=None):
        cold_start = (choice, kind, number) == ('Deny', 'request', 1)
        deadline = time.monotonic() + (timeout or (100 if cold_start else 30))
        while time.monotonic() < deadline:
            if child.poll() is not None:
                raise RuntimeError(f'Studio exited with {child.returncode}')
            try:
                site, result = events.get(timeout=0.25)
            except queue.Empty:
                continue
            if (site, result.get('type'), result.get('number')) != (choice, kind, number):
                raise AssertionError(f'{choice} expected {kind} #{number}, received {site} {result}')
            return result
        raise TimeoutError(f'{choice}: no {kind} result for request #{number}')

    def live_audio(number):
        result = expect('Separate', 'microphone', number)
        assert result['state'] == 'live' and result['frames'] > 0, result
        print(f'Independent microphone request {number}: {result}', flush=True)

    with ThreadingHTTPServer(('127.0.0.1', 0), Site) as deny, ThreadingHTTPServer(('127.0.0.1', 0), Site) as allow, ThreadingHTTPServer(('127.0.0.1', 0), Site) as separate, tempfile.TemporaryDirectory(prefix='producer-site-permission-') as profile:
        deny.choice, allow.choice = 'Deny', 'Allow'
        separate.choice = 'Separate'
        deny.next_url = f'http://127.0.0.1:{allow.server_port}/'
        allow.next_url = None if pointer else f'http://127.0.0.1:{separate.server_port}/'
        for server in (deny, allow, separate):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, PRODUCER_NO_AUTO_CAPTURE='1', PRODUCER_NATIVE_ROOM_HOME=profile,
                   PRODUCER_CHROMIUM_TEST_URL=f'http://127.0.0.1:{deny.server_port}/')
        child = subprocess.Popen([executable], env=env, start_new_session=True)
        try:
            missed_first = []
            for choice in ('Deny', 'Allow'):
                for number in (1, 2):
                    expect(choice, 'request', number)
                    kind = 'denied' if choice == 'Deny' else 'media'
                    if number == 1 and pointer:
                        duration = '0.025' if choice == 'Deny' else '0.24'
                        subprocess.run([pointer, str(child.pid), f'background:{choice}:{duration}'], timeout=20, check=True)
                        try:
                            result = expect(choice, kind, number, 5)
                            print(f'Reactivating physical {choice} succeeded on first click.', flush=True)
                        except TimeoutError:
                            missed_first.append(choice)
                            print(f'Reactivating {choice} click missed. Testing a second click.', flush=True)
                            subprocess.run([pointer,str(child.pid),f'stay:{choice}:0.1'],timeout=20,check=True)
                            result = expect(choice, kind, number)
                    else:
                        if number == 1:
                            subprocess.run([driver,str(child.pid),f'consent:{choice}'],timeout=25,check=True)
                        result = expect(choice, kind, number)
                    if choice == 'Deny':
                        assert result['reason'] == 'NotAllowedError', result
                    else:
                        assert result['audio'] == result['video'] == 'live', result
                        assert result['width'] > 0 and result['height'] > 0, result
                    print(f'{choice} request {number}: {result}', flush=True)
            if pointer:
                if missed_first: raise AssertionError(f'Reactivating clicks missed on {missed_first}')
                return
            expect('Separate', 'request', 1)
            subprocess.run([driver, str(child.pid), 'consent:Allow'], timeout=25, check=True)
            live_audio(1)
            expect('Separate', 'camera-started', 1)
            subprocess.run([driver, str(child.pid), 'observe:Deny'], timeout=25, check=True)
            camera_visible.set()
            live_audio(2)
            subprocess.run([driver, str(child.pid), 'consent:Deny'], timeout=25, check=True)
            for number in (1, 2):
                result = expect('Separate', 'camera-denied', number)
                assert result['reason'] == 'NotAllowedError', result
                print(f'Independent camera request {number}: {result}', flush=True)
            live_audio(3)
        except Exception:
            if child.poll() is None:
                for command in ([driver, str(child.pid), 'windows'],
                                ['/usr/bin/sample', str(child.pid), '1', '1', '-file', os.path.join(profile, 'studio.sample')]):
                    try:
                        subprocess.run(command, timeout=8, check=False)
                    except subprocess.TimeoutExpired:
                        print(f'Diagnostics timed out: {command[0]}', flush=True)
                sample = os.path.join(profile, 'studio.sample')
                if os.path.isfile(sample):
                    with open(sample) as stack:
                        print(''.join(stack.readlines()[:120]), flush=True)
            raise
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGTERM)
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(child.pid, signal.SIGKILL)
                    child.wait()
            camera_visible.set()
            separate.shutdown()
            deny.shutdown()
            allow.shutdown()


if __name__ == '__main__':
    main(*sys.argv[1:])
