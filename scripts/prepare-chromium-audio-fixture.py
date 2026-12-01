"""Prepare a deterministic microphone input for the isolated full-studio CI build."""
from array import array
import math
from pathlib import Path
import sys
import wave

path = Path(sys.argv[1]).resolve()
rate = 48000
samples = array('h')
for pitch in (440, 880) * 4:
    samples.extend(round(9000 * math.sin(2 * math.pi * pitch * i / rate)) for i in range(rate * 2))
with wave.open(str(path), 'wb') as output:
    output.setparams((1, 2, rate, 0, 'NONE', ''))
    output.writeframes(samples.tobytes())

# Modify only the CI checkout's compile-time loopback permission fixture.
# The original signed application and normal device flags are kept intact.
p = Path('crates/production-runtime/desktop/native/chromium_tab.m')
s = p.read_text()
before = '"--use-mock-keychain", NULL};\n#elif defined(NR_CEF_CAMERA_FIXTURE)'
assert s.count(before) == 1
p.write_text(s.replace(before, f'"--use-file-for-fake-audio-capture={path}", {before}'))
