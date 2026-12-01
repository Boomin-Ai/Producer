"""Run the embedded Chromium WebRTC probe in a fresh local profile."""
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


PAGE = b"""<!doctype html><meta charset="utf-8"><title>Producer Chromium WebRTC check</title>
<script>
(async () => {
  let peer;
  let report;
  try {
    peer = new RTCPeerConnection();
    peer.addTransceiver('audio');
    peer.addTransceiver('video');
    const {sdp} = await peer.createOffer();
    report = {agent: navigator.userAgent, secure: isSecureContext,
      media: typeof navigator.mediaDevices?.getUserMedia,
      audio: /^m=audio /m.test(sdp), video: /^m=video /m.test(sdp)};
  } catch (error) {
    report = {error: String(error)};
  } finally {
    peer?.close();
  }
  await fetch('/result', {method: 'POST', body: JSON.stringify(report)});
})();
</script>"""


def main(executable):
    reported = threading.Event()
    result = {}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path != '/':
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.end_headers()
            self.wfile.write(PAGE)

        def do_POST(self):
            if self.path != '/result':
                self.send_error(404)
                return
            length = int(self.headers.get('Content-Length', 0))
            if not 0 < length <= 4096:
                self.send_error(400)
                return
            result.update(json.loads(self.rfile.read(length)))
            self.send_response(204)
            self.end_headers()
            reported.set()

    with tempfile.TemporaryDirectory(prefix='producer-chromium-smoke-') as directory, \
            ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f'http://127.0.0.1:{server.server_port}/'
        env = dict(os.environ, PRODUCER_NATIVE_ROOM_HOME=directory,
                   PRODUCER_NO_AUTO_CAPTURE='1', PRODUCER_CHROMIUM_TEST_URL=url)
        log = Path(directory) / 'launch.log'
        with log.open('wb') as output:
            child = subprocess.Popen([executable], env=env, start_new_session=True,
                                     stdout=output, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + 100
                while not reported.wait(0.25):
                    if child.poll() is not None:
                        raise RuntimeError(f'Browser host exited with {child.returncode}')
                    if time.monotonic() > deadline:
                        raise TimeoutError('No result arrived from the embedded Chromium tab')
                if not (re.search(r'\bChrome/[1-9][0-9]*\.', result.get('agent', ''))
                        and result.get('secure') is True
                        and result.get('media') == 'function'
                        and result.get('audio') is True and result.get('video') is True):
                    raise RuntimeError(f'Browser WebRTC check failed: {result}')
                print(json.dumps(result, sort_keys=True), flush=True)
            except Exception:
                print(log.read_text(errors='replace')[-12000:], file=sys.stderr)
                raise
            finally:
                try:
                    os.killpg(child.pid, signal.SIGTERM)
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(child.pid, signal.SIGKILL)
                    child.wait()
                except ProcessLookupError:
                    pass
                server.shutdown()


if __name__ == '__main__':
    main(sys.argv[1])
