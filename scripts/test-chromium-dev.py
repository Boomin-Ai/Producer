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


SCRIPTS = Path(__file__).resolve().parent
DISCORD_ADAPTER = SCRIPTS.parent / 'crates/production-runtime/desktop/native/discord.js'
PAGE = """<!doctype html><meta charset="utf-8"><title>Producer Chromium WebRTC check</title>
<body>
<script>
GUEST_NAME_CHECK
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
    await checkDiscordGuestNames(DISCORD_SOURCE);
    report.discordGuestNames = true;
  } catch (error) {
    report = {...report, error: String(error)};
  } finally {
    peer?.close();
  }
  await fetch('/result', {method: 'POST', body: JSON.stringify(report)});
})();
</script>"""
PAGE = PAGE.replace('GUEST_NAME_CHECK', (SCRIPTS / 'check-discord-guest-names.js').read_text())
PAGE = PAGE.replace('DISCORD_SOURCE', json.dumps(DISCORD_ADAPTER.read_text())).encode()


def print_crash_stack(pid, start_time):
    folders = [Path.home() / 'Library/Logs/DiagnosticReports', Path('/Library/Logs/DiagnosticReports')]
    until = time.monotonic() + 8
    while time.monotonic() < until:
        for folder in folders:
            for path in folder.glob('producer-*.ips'):
                try:
                    if path.stat().st_mtime < start_time:
                        continue
                    with path.open() as report:
                        report.readline()  # macOS crash reports begin with a metadata object.
                        crash = json.load(report)
                    if crash.get('pid') != pid:
                        continue
                    images = crash['usedImages']
                    threads = crash['threads']
                    fault = threads[crash['faultingThread']]
                    print('Crashed browser host thread:', file=sys.stderr)
                    for frame in fault['frames'][:20]:
                        image = images[frame['imageIndex']].get('name', '?')
                        symbol = frame.get('symbol') or f"image offset {frame.get('imageOffset')}"
                        print(f'  {image}: {symbol}', file=sys.stderr)
                    return bool(fault['frames'])
                except (OSError, ValueError, IndexError, KeyError):
                    continue
        time.sleep(0.5)


def debug_crash(executable, env):
    with tempfile.TemporaryDirectory(prefix='producer-chromium-lldb-') as profile:
        debug_env = dict(env, PRODUCER_NATIVE_ROOM_HOME=profile)
        commands = [
            'xcrun', 'lldb', '--batch', '-o', 'settings set target.disable-aslr false',
        ]
        if os.environ.get('PRODUCER_CHROMIUM_TRACE_KVO') == '1':
            module = Path(__file__).resolve().with_name('chromium_kvo_lldb.py')
            commands.extend(['-o', f'command script import "{module}"',
                             '-o', 'script chromium_kvo_lldb.watch(lldb.debugger)'])
        commands += [
            '-o', 'run', '-k', 'thread backtrace', '-k', 'register read',
            '-k', 'thread backtrace all -c 4', '--', executable,
        ]
        with tempfile.TemporaryFile() as trace:
            debugger = subprocess.Popen(commands, env=debug_env, start_new_session=True,
                                        stdout=trace, stderr=subprocess.STDOUT)
            try:
                debugger.wait(timeout=60)
            except subprocess.TimeoutExpired:
                os.killpg(debugger.pid, signal.SIGKILL)
                debugger.wait()
                print('LLDB replay reached its 60-second limit.', file=sys.stderr)
            trace.seek(0)
            print(trace.read().decode(errors='replace')[-32000:], file=sys.stderr)


def rtc_ok(result):
    return (re.search(r'\bChrome/[1-9][0-9]*\.', result.get('agent', ''))
            and result.get('secure') is True and result.get('media') == 'function'
            and result.get('audio') is True and result.get('video') is True
            and result.get('discordGuestNames') is True)


def main(executable, page=PAGE, validate=rtc_ok):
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
            self.wfile.write(page)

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
        start_time = time.time()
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
                if not validate(result):
                    raise RuntimeError(f'Browser WebRTC check failed: {result}')
                print(json.dumps(result, sort_keys=True), flush=True)
            except Exception:
                print(log.read_text(errors='replace')[-12000:], file=sys.stderr)
                if child.returncode is not None and child.returncode < 0:
                    frames = print_crash_stack(child.pid, start_time)
                    if not frames or os.environ.get('PRODUCER_CHROMIUM_FORCE_LLDB') == '1':
                        debug_crash(executable, env)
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
