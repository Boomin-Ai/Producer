# Windows timeline performance at 1080p

Windows dev build 0.6.1, GTX 1660, 16 December 2026. Measurements are from one workstation with three other Producer windows open. There was no concurrent build during the final measurements. No matching CapCut timing was taken.

## What was measured

The detached 30 fps edit contains six cuts from 2K 10-bit 4:2:2 HEVC and 4K AVC camera and portrait files, plus a three-second HyperFrames counter rendered as 1920×1080 H.264. Producer Motion renders Orbit, Wind and spoken text alongside caption and grading tests. The two output surfaces are 1920×1080 and 1080×1920. The tests used 10 discrete seeks and a 450-frame play from zero. The cached counter showed the same number on both Rune monitors.

| Mode | Median seek | Worst seek | Play start | Max lateness |
| --- | ---: | ---: | ---: | ---: |
| Indexed sources, first Motion run | 664 ms | 703 ms | 6017 ms | 32 frames |
| Indexed sources, warm Motion | 378 ms | 443 ms | 973 ms | 22 frames |
| Freshly prepared HD | 70 ms | 127 ms | 134 ms | 0 frames |
| Restored HD | 80 ms | 125 ms | 131 ms | 0 frames |

All four player runs published 450 frames per orientation. Publication counts do not measure on-screen presentation. The headless Rune run averaged 28.0 fps with 21 of 554 post-initial UI frames over 33.33 ms. The cold run began with source proxies already indexed. Preparation from the original sources after the first Motion pass cost 41.05 seconds and 126.23 MiB. Restoring a valid cache cost 338 ms. Startup timings exclude preparation and restoration. Ten seeks do not establish tail latency on long edits.

## Design and tradeoffs

* CapCut also uses [preview proxies](https://www.capcut.com/help/video-quality-change-after-exporting). Compare at matched resolution and cache state. Auto in this version of Producer can render 540p. Select 1080p and wait for the prepared label to measure HD.
* [NVIDIA documents 4:2:2 decode with Blackwell](https://developer.nvidia.com/video-codec-sdk). The GTX 1660 cannot accelerate the tested HEVC camera format in NVDEC. [FFmpeg documents the cost of copying hardware surfaces back to system memory](https://www.ffmpeg.org/ffmpeg.html#Advanced-Video-options). The Windows work uses native Media Foundation on Producer's all-IDR preview files and leaves camera-original delivery on its existing path. Hardware acceleration and zero-copy presentation were not verified.
* Keep one reader per view on a dedicated COM worker. [A seek is approximate](https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-imfsourcereader-setcurrentposition), so check sample timestamps. [Low latency](https://learn.microsoft.com/en-us/windows/win32/medfound/mf-low-latency) is restricted to private intra-only assets. Allow right and bottom coded padding and copy visible luma and chroma separately. Both streams matched FFmpeg over 900 frames in a separate byte comparison.
* The optimized Motion worker uses lossless level-one PNG compression on Windows. A comparison on 18 sampled tiles took 0.98 s versus 2.75 s with identical decoded RGBA. It trades disk space for time. The original encoder remains available for oversized output and runtimes without CRC support.

## Reproduction

Run scripts/benchmark-windows-timeline.ps1 with -Studio pointing to a detached Studio containing a benchmark-only marker, Editorial/current.json and indexed HD proxies, -AppDirectory pointing to the packaged dev folder and -TestBinary pointing to the desktop Rust test executable. Include Motion and keep the fixture at or below 600 frames. Run once with a fresh private Motion and prepared cache, then again on the same project. Record preparation separately. The tool tests native decoding, exact cuts, backwards seeks, compact and full Motion and both HD surfaces.

## Remaining work in priority order

1. Prepare a short playhead window first, then render the rest in cancellable segments. Key each segment by visible inputs, transitions, absolute animation frame and view. Reuse unaffected segments after edits. Test overlap at every cut against the delivery renderer.
2. Instrument Rune upload and present times independently of decoder publication. Test one Studio and a concurrent live output. Avoid queueing stale display work during drags.
3. Benchmark D3D11-aware decoding with GPU-resident NV12 and a synchronized handoff to the DX12 renderer for supported inputs. Measure copies and device resets before making this the default. Preserve CPU fallback and the reference image tests.
