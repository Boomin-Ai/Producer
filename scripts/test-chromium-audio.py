"""Verify a known audio signal survives Opus RTP transport and reaches Chromium playout."""
from pathlib import Path
import runpy
import subprocess
import sys

probe = runpy.run_path(str(Path(__file__).with_name('test-chromium-dev.py')))


def audio_ok(result):
    tones = result.get('tones', [])
    return ('Chrome/' in result.get('agent', '') and result.get('trusted') is True
            and result.get('playing') is True and result.get('playoutSeconds', 0) > 0.4
            and result.get('codec', '').lower() == 'audio/opus'
            and result.get('packetsSent', 0) >= 10 and result.get('packetsReceived', 0) >= 10
            and result.get('bytesReceived', 0) > 0 and result.get('decodedEnergy', 0) > 0
            and result.get('samplesReceived', 0) > 0
            and [tone['target'] for tone in tones] == [440, 880]
            and all(tone['rms'] > 0.01 and abs(tone['observedHz'] - tone['target']) <= 22 for tone in tones))


if __name__ == '__main__':
    app, driver = sys.argv[1:]
    probe['main'](app, Path(__file__).with_name('check-chromium-audio.html').read_bytes(), audio_ok,
                  lambda pid: subprocess.run([driver, str(pid), 'click'], timeout=15, check=True))
