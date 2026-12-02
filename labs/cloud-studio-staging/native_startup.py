import sys
from pathlib import Path
entry = Path(sys.argv[0])
if entry.parent.name == 'rtc' and entry.name == 'producer-rtc.py':
    from studio_dtls import install
    install()
    import studio_markers
    studio_markers.install()
