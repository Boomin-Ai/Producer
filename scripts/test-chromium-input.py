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
<style>html,body,#field{margin:0;box-sizing:border-box;width:100%;height:100%}#login{position:fixed;right:72px;bottom:96px;width:92px;height:44px;display:grid;place-items:center;background:#08a;color:white}</style>
<textarea id="field" aria-label="Native typing target"></textarea>
<a id="login" target="_blank" rel="opener" href="/login">Log In</a>
<script>
const field = document.querySelector('textarea');
const geometry = () => ({width:innerWidth,height:innerHeight,
  scale:devicePixelRatio * (parseFloat(getComputedStyle(document.documentElement).zoom) || 1),
  field:field.getBoundingClientRect().toJSON(),link:document.querySelector("#login").getBoundingClientRect().toJSON()});
const report = (type, event) => fetch('/event', {method:'POST',body:JSON.stringify({
  type, trusted:event?.isTrusted, value:field.value, active:document.activeElement === field,
  key:event?.key, agent:navigator.userAgent, geometry:(type==="ready" || type==="resize") ? geometry() : undefined
})});
for (const type of ['click','keydown','input']) field.addEventListener(type, e => report(type,e));
document.querySelector('#login').addEventListener('click', e => report('link',e));
window.addEventListener('resize', () => report('resize'));
let scale = geometry().scale;
setInterval(() => {
  const current = geometry().scale;
  if (scale !== current) {
    scale = current;
    report('resize');
  }
}, 125);
requestAnimationFrame(() => requestAnimationFrame(() => report('ready')));
</script>"""


def main(executable, driver, controls=None):
    condition = threading.Condition()
    events = []

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path == '/login':
                self.send_response(200)
                self.send_header('Content-Type', 'text/html')
                self.end_headers()
                self.wfile.write(b'''<!doctype html><script>fetch('/event',{method:'POST',body:JSON.stringify({
                  type:'login',agent:navigator.userAgent,hasOpener:!!window.opener
                })})</script>''')
                return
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
            print('Chromium viewport bounds:', events[0].get('geometry'), flush=True)
            subprocess.run([driver, str(child.pid), 'click'], check=True, timeout=10)
            wait_for(child, lambda rows: any(r['type'] == 'click' and r['trusted'] and r['active'] for r in rows), 10, 'trusted click and focus')
            subprocess.run([driver, str(child.pid), 'type'], check=True, timeout=10)
            wait_for(child, lambda rows: any(r['type'] == 'input' and r['trusted'] and r['active'] and r['value'] == 'studio' for r in rows), 10, 'trusted typed input')
            keys = sorted(r['key'] for r in events if r['type'] == 'keydown' and r['trusted'])
            assert keys == sorted('studio'), keys
            print('Full Rune Chromium page received a trusted click, six trusted physical keydowns and the typed value studio.', flush=True)
            if controls == '--panel-controls':
                initial = next(item['geometry'] for item in events if item['type'] == 'ready')
                def action(command, expected):
                    first = len(events)
                    subprocess.run([driver, str(child.pid), command], check=True, timeout=20)
                    def matching(rows):
                        return next((r['geometry'] for r in reversed(rows[first:])
                                     if r['type'] == 'resize' and expected(r['geometry'])), None)
                    wait_for(child, matching, 10, command)
                    geometry = matching(events)
                    print(command, geometry['width'], geometry['height'], geometry['scale'], flush=True)
                    return geometry
                width = initial['width']
                action('press:Zoom in', lambda g: g['scale'] > initial['scale'])
                action('press:Reset page zoom', lambda g: abs(g['scale'] - initial['scale']) < 0.01 and abs(g['width'] - width) < 3)
                wide = action(f'drag:{width}:-110', lambda g: g['width'] >= width + 106)
                action('press:Maximize browser', lambda g: g['width'] > wide['width'] + 80 and g['height'] > initial['height'] + 30)
                restored = action('press:Restore browser size', lambda g: abs(g['width'] - wide['width']) < 3 and abs(g['height'] - initial['height']) < 3)
                action(f"drag:{restored['width']}:85", lambda g: g['width'] < restored['width'] - 81)
            subprocess.run([driver, str(child.pid), 'link'], check=True, timeout=10)
            wait_for(child, lambda rows: any(r['type'] == 'link' and r['trusted'] for r in rows), 10, 'trusted click on the 92x44 Log In link')
            wait_for(child, lambda rows: any(r['type'] == 'login' and 'Chrome/' in r['agent'] and r['hasOpener'] for r in rows), 15, 'new Chromium login tab with its opener')
            print('The small Log In link received the native click and opened a second Chromium tab.')
            if controls == '--panel-controls':
                subprocess.run([driver, str(child.pid), 'diagnostics'], check=True, timeout=20)
        except Exception:
            if child.poll() is None:
                commands = Path(__file__).with_name('chromium-hit-test.lldb')
                debugger = subprocess.Popen(['xcrun', 'lldb', '--batch', '--attach-pid', str(child.pid),
                                             '--source', str(commands)], start_new_session=True)
                try:
                    debugger.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    os.killpg(debugger.pid, signal.SIGKILL)
                    debugger.wait()
            raise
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
