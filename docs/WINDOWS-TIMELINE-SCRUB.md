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
  end of file and recovery against the reference graph.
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
