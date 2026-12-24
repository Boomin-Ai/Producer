# Velvet

A 30-second instrumental and motion score in B-flat minor. Twelve bars at 96 BPM, 480 notes across 12 independent instruments. Bar 7 breaks down into tom triplets, then six 32nd notes. Bar 8 brings the hook back.

## Recreate in a fresh folder

Use a Producer Dev executable with music-project, motion-export and music-master. Set P to its absolute path. Run these commands from this example directory with Python 3. The two directories share the generated audio files by absolute path. Keep both together.

```sh
work=$(mktemp -d)
"$P" music-project "$work/score" "$PWD"/*.json
mkdir -p "$work/film/Editorial"
python3 motion.py "$work/score/Editorial/current.json" "$work/film/Editorial/current.json"
"$P" music-master "$work/film" "$work/Velvet.wav" 3.1
"$P" motion-export "$work/film"
```

The film document retains the notes, motion layers and titles. Motion keyframes are generated from the score at authoring time. For different note timings, regenerate from a fresh score or edit the keyframes. The six roll events are 3,750 samples apart at 48 kHz. Nearest video frames are 511, 513, 516, 518, 520 and 523 at 30 fps. The next downbeat is frame 525.

## Mix

Touch varies the attack and harmonic content with playing dynamics. Low cut filters rumble in Hz. Punch emphasizes onsets. Compress blends in a compressed signal. Width adds stereo separation. Omitted settings retain the original dry processing for legacy parts.

The optional offline master processes a detached stereo mix with bass centering, bus compression and a 5 ms lookahead sample limiter. The last argument is drive in dB (default 0, range −12 to +18). Use a new absolute output path and a timeline of up to 120 seconds. This writes 24-bit stereo PCM at 48 kHz. The normal preview and movie export retain the track processing alone. To use the master in a delivery copy, run this with FFmpeg on PATH.

```sh
for view in Wide Tall; do
  ffmpeg -n -i "$work/film/$view.mp4" -i "$work/Velvet.wav" -map 0:v -map 1:a -c:v copy -c:a aac -b:a 256k -movflags +faststart "$work/$view.mp4"
done
```
