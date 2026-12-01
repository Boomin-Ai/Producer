"""Verify native pointer consent in Rune and the requesting site's actual media result."""
import json
import os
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


def main(executable, driver):
    events = queue.Queue()

    class Site(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path != '/':
                self.send_error(404)
                return
            print(f'{self.server.choice} fixture received GET /', flush=True)
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.end_headers()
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

    def expect(choice, kind, number):
        cold_start = (choice, kind, number) == ('Deny', 'request', 1)
        deadline = time.monotonic() + (100 if cold_start else 30)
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

    with ThreadingHTTPServer(('127.0.0.1', 0), Site) as deny, ThreadingHTTPServer(('127.0.0.1', 0), Site) as allow, tempfile.TemporaryDirectory(prefix='producer-site-permission-') as profile:
        deny.choice, allow.choice = 'Deny', 'Allow'
        deny.next_url, allow.next_url = f'http://127.0.0.1:{allow.server_port}/', None
        for server in (deny, allow):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, PRODUCER_NO_AUTO_CAPTURE='1', PRODUCER_NATIVE_ROOM_HOME=profile,
                   PRODUCER_CHROMIUM_TEST_URL=f'http://127.0.0.1:{deny.server_port}/')
        child = subprocess.Popen([executable], env=env, start_new_session=True)
        try:
            for choice in ('Deny', 'Allow'):
                for number in (1, 2):
                    expect(choice, 'request', number)
                    if number == 1:
                        subprocess.run([driver, str(child.pid), f'consent:{choice}'], timeout=25, check=True)
                    if choice == 'Deny':
                        result = expect(choice, 'denied', number)
                        assert result['reason'] == 'NotAllowedError', result
                    else:
                        result = expect(choice, 'media', number)
                        assert result['audio'] == result['video'] == 'live', result
                        assert result['width'] > 0 and result['height'] > 0, result
                    print(f'{choice} request {number}: {result}', flush=True)
        except Exception:
            if child.poll() is None:
                subprocess.run(['/usr/sbin/screencapture','-x', os.path.join(os.environ['RUNNER_TEMP'], 'permission-fixture-screen.png')],timeout=10)
                subprocess.run(['xcrun', 'lldb','--batch','-p',str(child.pid),'-o','expr -l objc++ -- @import AppKit',
                                '-o','expr -l objc++ -O -- [NSApp keyWindow]',
                                '-o','expr -l objc++ -- NSView *$v = [[NSApp keyWindow] contentView]; NSPoint $pt = [[NSApp keyWindow] mouseLocationOutsideOfEventStream]; (void*)$v',
                                '-o','expr -l objc++ -- $pt',
                                '-o','expr -l objc++ -O -- [$v hitTest:$pt]',
                                '-o','expr -l objc++ -O -- [[$v hitTest:$pt] superview]',
                                '-o','expr -l objc++ -O -- [$v performSelector:@selector(recursiveDescription)]',
                                '-o','process detach'], timeout=40, check=False)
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
            deny.shutdown()
            allow.shutdown()


if __name__ == '__main__':
    main(*sys.argv[1:])
