"""Prove native clicks, focus and typing reach a page in the packaged Rune studio."""
import json
import os
import re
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
const report = (type, event) => fetch('/event', {method:'POST',body:JSON.stringify({
  type, trusted:event?.isTrusted, value:field.value, active:document.activeElement === field,
  key:event?.key, agent:navigator.userAgent, geometry:(type==="ready" || type==="resize") ? {width:innerWidth,height:innerHeight,scale:devicePixelRatio,
    field:field.getBoundingClientRect().toJSON(),link:document.querySelector("#login").getBoundingClientRect().toJSON()} : undefined
})});
for (const type of ['pointerdown', 'pointerup']) document.addEventListener(type, event => fetch('/event', {
  method:'POST',body:JSON.stringify({type, node:event.target.id, x:event.clientX, y:event.clientY, trusted:event.isTrusted})
}), true);
window.addEventListener('pagehide', () => navigator.sendBeacon('/event', JSON.stringify({type:'pagehide',path:location.pathname})));
for (const type of ['click','keydown','input']) field.addEventListener(type, e => report(type,e));
document.querySelector('#login').addEventListener('click', e => report('link',e));
window.addEventListener('resize', () => report('resize'));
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
            if controls == '--reactivation':
                failures = []
                library = os.environ['POINTER_VIEW_MEASURE']
                expr = ('script f=lldb.target.FindFunctions("NRMeasureFixtureViewport").GetContextAtIndex(0).GetFunction(); '
                        'addr=f.GetStartAddress().GetLoadAddress(lldb.target); o=lldb.SBExpressionOptions(); '
                        'o.SetLanguage(lldb.eLanguageTypeObjC); o.SetTimeoutInMicroSeconds(4000000); '
                        'print(lldb.process.GetThreadAtIndex(0).GetFrameAtIndex(0).EvaluateExpression("((const char *(*)(void))%d)()" % addr, o).GetSummary())')
                trace = subprocess.run(['xcrun','lldb','--batch','--attach-pid',str(child.pid),'-o',
                                        f'process load "{library}"','-o',expr,'-o','process detach'],
                                       capture_output=True,text=True,timeout=25)
                print(trace.stdout[-3000:],trace.stderr[-1000:],flush=True)
                rect = re.search(r'CEF_VIEW ([.0-9-]+) ([.0-9-]+) ([.0-9-]+) ([.0-9-]+) (\w+)',trace.stdout)
                if not rect: raise RuntimeError('Could not measure actual native CEF child viewport')
                x,y,w,h = map(float,rect.groups()[:4])
                initial = next(r['geometry'] for r in events if r['type']=='ready')
                assert abs(w-initial['width'])<=2 and abs(h-initial['height'])<=2, (rect.groups(), initial)
                link = initial['link']
                coords = {'field': (x+w*0.60, y+h*0.55),
                          'link': (x+link['x']+link['width']/2, y+link['y']+link['height']/2),
                          'near-link': (x+link['x']-10,y+link['y']+link['height']/2)}
                point_env = dict(os.environ, POINTER_COORDS=json.dumps(coords))

                def command(mode, target, hold):
                    subprocess.run([driver, str(child.pid), f'{mode}:{target}:{hold}'], check=True, timeout=12,env=point_env)
                def check(label, fn):
                    try:
                        fn()
                        print('PASS',label,flush=True)
                    except Exception as error:
                        failures.append(label)
                        print('FAIL',label,str(error)[:1200],flush=True)
                def pointer(mode, target, hold, predicate):
                    offset = len(events)
                    command(mode,target,hold)
                    try:
                        wait_for(child, lambda rows:any(predicate(r) for r in rows[offset:]), 3, target)
                    finally:
                        print('DOM events after',target,[e for e in events[offset:] if e['type'] in ('pointerdown','pointerup','click','pagehide','link')],flush=True)
                def field(row):
                    return row['type']=='click' and row['trusted'] and row['active']
                check('reactivating click in page', lambda:pointer('background','field',0.025,field))
                check('second, longer click in page', lambda:pointer('stay','field',0.24,field))
                def type_page():
                    command('stay','type',0.1)
                    wait_for(child,lambda rows:any(r['type']=='input' and r['trusted'] and r['value']=='studio' for r in rows),3,'typed DOM input')
                check('webpage text focus and physical keyboard',type_page)
                check('reactivating long click in page',lambda:pointer('background','field',0.24,field))
                check('successive short click in page',lambda:pointer('stay','field',0.025,field))
                initial = next(r['geometry'] for r in events if r['type']=='ready')
                scale = initial['scale']
                def greater(row):
                    return row['type']=='resize' and row['geometry']['scale'] > scale
                check('reactivating click on native Zoom in',lambda:pointer('background','Zoom in',0.025,greater))
                before = next((r['geometry']['scale'] for r in reversed(events) if r['type']=='resize'),scale)
                check('second, longer click on native Zoom in',lambda:pointer('stay','Zoom in',0.24,lambda r:r['type']=='resize' and r['geometry']['scale']>before))
                check('native zoom reset',lambda:pointer('stay','Reset page zoom',0.085,lambda r:r['type']=='resize' and r['geometry']['scale']==scale))
                def address():
                    command('background','Website address',0.08)
                    command('stay','replace',0.1)
                    command('stay','read-address',0.1)
                check('reactivating pointer and keyboard in native address',address)
                check('same known textarea center after address editing',lambda:pointer('stay','field',0.08,field))
                check('successive click at same textarea center after address editing',lambda:pointer('stay','field',0.14,field))
                def near_miss():
                    offset = len(events)
                    pointer('activate','near-link',0.07,field)
                    assert all(r['type'] not in ('login','link') for r in events[offset:]), events[offset:]
                check('near miss lands in page without opening target',near_miss)
                check('small link center opens popup',lambda:pointer('stay','link',0.07,lambda r:r['type']=='login'))
                if failures: raise RuntimeError('Physical input failures: ' + ', '.join(failures))
                return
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
                action('press:Zoom in', lambda g: g['scale'] > initial['scale'] and g['width'] < width)
                action('press:Reset page zoom', lambda g: g['scale'] == initial['scale'] and abs(g['width'] - width) < 3)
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
