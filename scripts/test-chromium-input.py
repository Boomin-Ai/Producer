"""Prove native clicks, focus and typing reach a page in the packaged Rune studio."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = b"""<!doctype html><meta charset="utf-8"><title>Native input regression</title>
<style>html,body,#field{margin:0;box-sizing:border-box;width:100%;height:100%}</style>
<textarea id="field" aria-label="Native typing target"></textarea>
<script>
const field = document.querySelector('textarea');
const report = (type, event) => fetch('/event', {method:'POST',body:JSON.stringify({
  type, trusted:event?.isTrusted, value:field.value, active:document.activeElement === field,
  key:event?.key, agent:navigator.userAgent
})});
for (const type of ['click','keydown','input']) field.addEventListener(type, e => report(type,e));
requestAnimationFrame(() => requestAnimationFrame(() => report('ready')));
</script>"""


def main(executable, driver):
    condition = threading.Condition()
    events = []

    class Fixture(BaseHTTPRequestHandler):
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
            if self.path != '/event':
                self.send_error(404)
                return
            size = int(self.headers.get('Content-Length', 0))
            if not 0 < size < 4096:
                self.send_error(400)
                return
            event = json.loads(self.rfile.read(size))
            self.send_response(204)
            self.end_headers()
            with condition:
                events.append(event)
                condition.notify_all()

    def wait_for(child, predicate, timeout, label):
        deadline = time.monotonic() + timeout
        with condition:
            while not predicate(events):
                if child.poll() is not None:
                    raise RuntimeError(f'Studio exited with {child.returncode} while waiting for {label}')
                if time.monotonic() >= deadline:
                    raise RuntimeError(f'No {label}. Observed {events}')
                condition.wait(0.2)

    with tempfile.TemporaryDirectory(prefix='studio-input-') as profile, ThreadingHTTPServer(('127.0.0.1', 0), Fixture) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, PRODUCER_NO_AUTO_CAPTURE='1', PRODUCER_NATIVE_ROOM_HOME=profile,
                   PRODUCER_CHROMIUM_TEST_URL=f'http://127.0.0.1:{server.server_port}/')
        child = subprocess.Popen([executable], start_new_session=True, env=env)
        try:
            wait_for(child, lambda rows: any(r['type'] == 'ready' and 'Chrome/' in r['agent'] for r in rows), 90, 'Chromium page')
            subprocess.run([driver, str(child.pid), 'click'], check=True, timeout=10)
            wait_for(child, lambda rows: any(r['type'] == 'click' and r['trusted'] and r['active'] for r in rows), 10, 'trusted click and focus')
            subprocess.run([driver, str(child.pid), 'type'], check=True, timeout=10)
            wait_for(child, lambda rows: any(r['type'] == 'input' and r['trusted'] and r['active'] and r['value'] == 'studio' for r in rows), 10, 'trusted typed input')
            keys = sorted(r['key'] for r in events if r['type'] == 'keydown' and r['trusted'])
            assert keys == sorted('studio'), keys
            print('Full Rune Chromium page received a trusted click, six trusted physical keydowns and the typed value studio.')
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGTERM)
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(child.pid, signal.SIGKILL)
                    child.wait()
            server.shutdown()


if __name__ == '__main__':
    main(*sys.argv[1:])
