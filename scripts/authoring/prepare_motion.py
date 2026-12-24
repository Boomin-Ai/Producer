"""Prime an offline rig edit for the existing dual-view HD player on macOS."""
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile

MIB = 1024*1024
KEY = re.compile(r'motion-hd-v1-[0-9a-f]{64}')
NAMES = ('wide.mp4', 'tall.mp4')


def tool(name):
    exe = Path(os.environ[name])
    if not exe.is_absolute() or not exe.is_file() or not os.access(exe, os.X_OK):
        raise ValueError('Set '+name+' to an absolute executable')
    return exe


def picture(data):
    key, frames = subprocess.check_output([tool('PRODUCER_PICTURE_KEY')], input=data,
                                           timeout=30).decode().split()
    if not KEY.fullmatch(key) or not 1 <= int(frames) <= 900:
        raise ValueError('Expected a native composition of 1–900 frames')
    return key, int(frames)


def render(stage, data, frames):
    (stage/'Editorial').mkdir()
    (stage/'Editorial/current.json').write_bytes(data)
    env = dict(os.environ, PRODUCER_NATIVE_ROOM_HOME=str(stage), PRODUCER_NO_AUTO_CAPTURE='1',
               PRODUCER_NO_AUTO_MICROPHONE='1', PRODUCER_MOTION_ROOT=str(stage/'Temp'))
    env.pop('PRODUCER_AGENT_ROOM', None)
    subprocess.run([tool('PRODUCER_DEV_BINARY'), 'motion-export', stage], env=env,
                   stdout=sys.stderr, check=True, timeout=900)
    pair = stage/'prepared'
    pair.mkdir()
    ffmpeg = tool('LIVE_TEST_FFMPEG')
    for fmt, name in zip(('Wide','Tall'), NAMES):
        # The private VideoToolbox reader requires independent sync samples.
        # Leave the moov atom at the end for the editor's completeness check.
        result = subprocess.check_output([
            ffmpeg, '-v','error','-nostdin','-xerror','-progress','pipe:1',
            '-i',stage/(fmt+'.mp4'),'-map','0:v:0','-an','-c:v','libx264',
            '-preset','veryfast','-tune','fastdecode','-g','1','-bf','0',
            '-crf','18','-pix_fmt','yuv420p','-maxrate','40M','-bufsize','8M',
            '-threads','3','-n',pair/name], timeout=300).decode()
        counts = re.findall(r'^frame=(\d+)$',result,re.M)
        if not counts or int(counts[-1]) != frames or 'progress=end' not in result:
            raise ValueError('Incomplete '+fmt+' preview')
    return pair


def prepare(room):
    edit = room.resolve()/'Editorial'
    current = edit/'current.json'
    if edit.is_symlink() or current.is_symlink() or current.stat().st_size > 64*MIB:
        raise ValueError('Choose a local studio edit')
    data = current.read_bytes()
    key, frames = picture(data)
    cache = edit/'Cache'
    cache.mkdir(exist_ok=True)
    if cache.is_symlink():
        raise ValueError('Expected a local preview cache')
    with os.fdopen(os.open(cache/'private-motion.lock', os.O_RDWR|os.O_NOFOLLOW|
                           os.O_NONBLOCK|os.O_CREAT, 0o600),'r+b') as lock:
        if not stat.S_ISREG(os.fstat(lock.fileno()).st_mode):
            raise ValueError('Invalid cache lock')
        fcntl.flock(lock, fcntl.LOCK_EX|fcntl.LOCK_NB)
        dest = cache/key
        if dest.is_symlink():
            raise ValueError('Invalid preview directory')
        if dest.exists():
            if all((dest/n).is_file() and not (dest/n).is_symlink() for n in NAMES):
                return dict(key=key, frames=frames, reused=True)
            raise ValueError('Partial preview already present')
        entries = [d for d in cache.iterdir() if KEY.fullmatch(d.name) and not d.is_symlink() and d.is_dir()]
        used = sum(p.stat().st_size for d in entries for p in d.iterdir() if p.name in NAMES)
        if len(entries) >= 12 or used >= 768*MIB:
            raise ValueError('Clear unused HD previews first')
        if shutil.disk_usage(cache).free < 2048*MIB+frames*480*1024:
            raise ValueError('Leave 2 GiB free after preview preparation')
        with tempfile.TemporaryDirectory(prefix='rig-',dir=cache) as stage:
            pair = render(Path(stage), data, frames)
            size = sum((pair/n).stat().st_size for n in NAMES)
            if size > 384*MIB or used+size > 768*MIB:
                raise ValueError('Preview exceeds the HD cache budget')
            if picture(current.read_bytes()) != (key, frames):
                raise ValueError('Picture changed during preparation')
            pair.rename(dest)
        return dict(key=key, frames=frames, reused=False)


if __name__ == '__main__':
    try:
        print(json.dumps(prepare(Path(sys.argv[1]))))
    except (KeyError, ValueError, OSError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
