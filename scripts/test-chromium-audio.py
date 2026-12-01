"""Verify a known audio signal survives Opus RTP transport and reaches Chromium playout."""
from pathlib import Path
import runpy
import ipaddress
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
    app, driver, mode = sys.argv[1:]
    if mode not in ('plain', 'encoded', 'microphone'):
        raise ValueError('Unknown audio mode')
    def start(pid):
        subprocess.run([driver, str(pid), 'click'], timeout=15, check=True)
        if mode == 'microphone':
            subprocess.run([driver, str(pid), 'consent:Allow'], timeout=25, check=True)
    def validate(result):
        frames = result.get('encodedFrames', {})
        return (audio_ok(result) and result.get('mode') == mode
                and (mode == 'plain' or min(frames.get(k, 0) for k in ('masked','decrypted','matched')) >= 10)
                and (mode != 'microphone' or bool(result.get('captureDevice'))))
    page = Path(__file__).with_name('check-chromium-audio.html').read_bytes().replace(b'FIXTURE_MODE', mode.encode())
    interface = subprocess.check_output(['route', '-n', 'get', 'default'], text=True)
    name = next(line.split(':',1)[1].strip() for line in interface.splitlines() if line.strip().startswith('interface:'))
    address = ipaddress.IPv4Address(subprocess.check_output(['ipconfig','getifaddr',name], text=True).strip())
    probe['main'](app, page.replace(b'RUNNER_ADDRESS', str(address).encode()), validate, start)
