# Private timeline scrubbing on Windows

On Windows the playhead can move before media analysis has populated the
session's proxy maps. Auto also used to favor an available compact copy even
when a sharper indexed copy was ready. The Windows still worker now resolves
the current visible clips on each requested frame. Playback keeps its own
stable media snapshot. Exports, relinking and saved project paths are unchanged.

## Policy to reuse on Mac

Keep VideoToolbox and prepared GPU frames first where available. Apply the
following selection to fallback scrub requests in the worker. The implementation
is in `crates/production-runtime/desktop/src/nle/quality.rs` under
`resolve_scrub`. The packaged Python reader is Windows-specific.

1. Take the visible picture layers at the requested tick, including transition
   handles. Use the original document as the starting point each time.
2. Look up each asset by its full 64-digit hexadecimal digest and timeline fps
   in the project's Editorial/Cache. Use `analysis::proxy_cache::cached_video`
   for freshness, path and completeness checks. Never match by filename alone.
3. With online originals use the following preferences.

| Mode | First choice | Next | Last |
| --- | --- | --- | --- |
| Original or Exact scrub | Source | | |
| Auto | Indexed 1080p | Compact intra or small | Source |
| 1080p | Indexed 1080p | Source | |
| 540p | Compact intra or small | Source | |

4. If the original is missing, a valid HD or compact copy can support a private
   preview. Never grant delivery permission from that fallback.
5. Resolve again on the next request. Promote newly completed copies during a
   drag. Compare the resolved paths, edit, tick, orientation and dimensions
   before serving cached pictures. Keep a generation fence for stop and release.

## Windows implementation and checks

For a plain camera clip, the bundled media helper holds one demuxer per recent
source and uses one decoded frame for both orientations. Eligible large AVC
sources try hardware decoding. Reverse jogs use a bounded history. Reuse the
standard compositor for effects, transitions, captions, grades and unsupported
media. The reader protocol has a startup signature and fixed NV12 plane sizes.
A timeout releases the process and falls back to the normal path.

- Rebuild the Windows media helper with `scripts/build-windows-rtc.ps1`.
  Run `python scripts/test-windows-timeline-reader.py <Studio-directory>`
  with the packaged ffmpeg.exe and rtc/producer-rtc.exe. This checks generated
  AVC and intra MPEG-4, jumps, reverse, both resolutions, missing media,
  end of file and recovery against the reference graph. Append `--4k` to
  include a predicted cut and nine dual-monitor comparisons using a generated
  4K AVC clip with 150-frame keyframe spacing and B pictures.
- To time the real scrub mailbox, use a detached profile with a
  `benchmark-only` sentinel, an Editorial/current.json document and its indexed
  HD cache. Supply online clips at least 300 ticks long. Set
  `PRODUCER_WINDOWS_TIMELINE_LAB` to this profile and `LIVE_TEST_FFMPEG`
  to the packaged executable. Run the desktop Rust test
  `original_and_auto_scrub --ignored --nocapture` with the compiler idle.
  It waits for both monitor publications for each request. It does not measure
  display presentation.
- Also replay a timed drag in Rune with both monitors visible. Inspect Scrub
  draws and p95 in the quality menu. The editor coalesces pointer events, so
  a benchmark that waits after each frame can conceal jump latency. Check
  the same sequence in Original and Auto, with the same window size and media.

## Original media jumps

For Original or Exact scrub, Studio can send up to two upcoming 4K camera
cuts within 30 timeline seconds as optional hints. The source times include
trims. The helper opens the original files on a background thread and decodes
up to three seconds per upcoming accelerated camera. On a cut, foreground
work takes over the same decoder. After 120 ms without a new request, the
current source can read forward, stopping at the next request. Background
decoding of later cuts yields to the visible GPU camera. All of this
work is local to a private preview. The worker exits after about 12 seconds
of inactivity. The operating system then reclaims its memory.

The decoded history uses a shared byte limit across sources. It can use up
to 4 GiB on a workstation, recomputing the allowance from available physical
memory as frames arrive. Under 2 GiB available it drops to at most 96 MiB.
This is a cache limit. Decoder surfaces, filters and Studio use additional
memory. The history stores original pictures in RAM. No additional media
files are written. A change in path, fps, size, modification time or file
identity causes the helper to open a separate source.

During large AVC jumps the decoder can omit non-reference pictures before
the target. Selection uses presentation timestamps, and sparse samples
cannot cover missing ticks. A short reverse move restores a continuous
interval behind the requested picture. An uncached long-GOP seek still
has to decode the reference chain. Measure the first visit and the return
separately. Always compare the actual monitor pixels, including around a
keyframe boundary, when changing these heuristics.
