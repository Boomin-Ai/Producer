"""Assert which simulated camera actually delivers video through Chromium."""
from pathlib import Path
import runpy
import sys

PAGE = b"""<!doctype html><title>Choose camera</title><script>
async function probe() {
  if (location.hash !== '#selected') return;
  const result = {};
  try {
    const stream = await navigator.mediaDevices.getUserMedia({video:true});
    stream.getTracks().forEach(t => t.stop());
    result.unexpected = 'granted';
  } catch (error) { result.denied = error.name; }
  await fetch('/result', {method:'POST', body:JSON.stringify(result)});
}
addEventListener('hashchange', probe);
probe();
</script>"""


def valid(result):
    return result == {'denied':'NotAllowedError'}


if __name__ == '__main__':
    smoke = runpy.run_path(str(Path(__file__).with_name('test-chromium-dev.py')))
    smoke['main'](sys.argv[1], PAGE, valid)
