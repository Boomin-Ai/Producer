"""Assert which simulated camera actually delivers video through Chromium."""
import json
from pathlib import Path
import runpy
import sys

MONKEY = Path(__file__).resolve().parents[1] / "crates/production-runtime/desktop/native/monkey.js"

PAGE = """<!doctype html><title>Choose camera</title><script>
let started = false;
const bounded = (promise, step) => Promise.race([promise, new Promise((_,reject) =>
    setTimeout(() => reject(Error(step + ' timed out; ' + document.visibilityState)), 12000))]);
async function probe() {
  if (started) return;
  started = true;
  const result = {};
  const capture = async video => {
    const stream = await bounded(navigator.mediaDevices.getUserMedia({video}), "getUserMedia");
    try {
      const track = stream.getVideoTracks()[0];
      const frame = await bounded(new ImageCapture(track).grabFrame(), "grabFrame " + track.label);
      if (!frame.width || !frame.height) throw Error('Empty frame');
      return {label:track.label, id:track.getSettings().deviceId,
        devices:await navigator.mediaDevices.enumerateDevices()};
    } finally { stream.getTracks().forEach(track => track.stop()); }
  };
  try {
    const first = await capture(true);
    result.preferred = first.label;
    const other = first.devices.find(d => d.kind === 'videoinput' && d.label === 'fake_device_0');
    if (!other) throw Error('Explicit camera not found');
    const explicit = await capture({deviceId:{exact:other.deviceId}});
    result.explicit = explicit.label;
    result.distinct = explicit.id !== first.id;
    (new Function(MONKEY_SOURCE))();
    window.producerMonkeyPoll('fake_device_1');
    const monkey = await capture({facingMode:'user',deviceId:{exact:other.deviceId}});
    result.monkey = monkey.label;
    window.producerMonkeyPoll('');
    result.monkeyDefault = (await capture({deviceId:{exact:other.deviceId}})).label;
  } catch (error) { result.error = String(error); }
  await fetch('/result', {method:'POST', body:JSON.stringify(result)});
}
probe();
</script>"""
MONKEY_TEST_SOURCE = MONKEY.read_text().replace(
    "location.protocol !== 'https:' ||\n      !['www.monkey.app', 'monkey.app'].includes(location.hostname)",
    "location.hostname !== '127.0.0.1'",
)
PAGE = PAGE.replace("MONKEY_SOURCE", json.dumps(MONKEY_TEST_SOURCE)).encode()


def valid(result):
    return (result.get('preferred') == 'fake_device_1'
            and result.get('explicit') == 'fake_device_0'
            and result.get('monkey') == 'fake_device_1'
            and result.get('monkeyDefault') == 'fake_device_0'
            and result.get('distinct') is True)


if __name__ == '__main__':
    smoke = runpy.run_path(str(Path(__file__).with_name('test-chromium-dev.py')))
    smoke['main'](sys.argv[1], PAGE, valid)
