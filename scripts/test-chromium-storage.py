"""Exercise synthetic origin storage across two real studio processes using one profile."""
import json
import os
import secrets
import signal
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def main(executable, driver):
    token = secrets.token_hex(16)
    observed = threading.Event()
    reports = []

    class Origin(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path != '/':
                self.send_error(404)
                return
            page = """<!doctype html><script>
const before = {local:localStorage.getItem('studio-test'), cookie:document.cookie, agent:navigator.userAgent};
document.cookie = 'studio_test=TOKEN; Max-Age=3600; SameSite=Strict; Path=/';
localStorage.setItem('studio-test','TOKEN');
fetch('/observed', {method:'POST',body:JSON.stringify(before)});
</script>""".replace('TOKEN', token).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.end_headers()
            self.wfile.write(page)

        def do_POST(self):
            n = int(self.headers.get('Content-Length', 0))
            if self.path != '/observed' or not 0 < n < 4096:
                self.send_error(400)
                return
            reports.append(json.loads(self.rfile.read(n)))
            self.send_response(204)
            self.end_headers()
            observed.set()

    with ThreadingHTTPServer(('127.0.0.1', 0), Origin) as server, tempfile.TemporaryDirectory(prefix='producer-browser-storage-') as profile:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, PRODUCER_NO_AUTO_CAPTURE='1', PRODUCER_NATIVE_ROOM_HOME=profile,
                   PRODUCER_CHROMIUM_TEST_URL=f'http://127.0.0.1:{server.server_port}/')
        try:
            for launch in range(2):
                observed.clear()
                child = subprocess.Popen([executable], start_new_session=True, env=env)
                try:
                    if not observed.wait(80):
                        raise RuntimeError(f'No browser storage report on launch {launch + 1}, status {child.poll()}')
                    subprocess.run([driver, str(child.pid), 'quit'], timeout=10, check=True)
                    child.wait(timeout=25)
                finally:
                    if child.poll() is None:
                        os.killpg(child.pid, signal.SIGKILL)
                        child.wait()
            before, after = reports
            assert 'Chrome/' in before['agent'] and 'Chrome/' in after['agent']
            assert before['local'] is None and before['cookie'] == '', 'Expected fresh profile on first launch'
            assert after['local'] == token, 'Local storage did not survive restart'
            assert f'studio_test={token}' in after['cookie'].split('; '), 'Persistent cookie did not survive restart'
            print('Synthetic persistent cookie and localStorage survived a full Rune studio process restart.')
        finally:
            server.shutdown()

if __name__ == '__main__':
    main(*sys.argv[1:])
