# Windows timeline performance at 1080p

Windows dev build 0.6.1, GTX 1660, 16 December 2026. Measurements are from one workstation with three other Producer windows open. There was no concurrent build during the final measurements. No matching CapCut timing was taken.

## Earlier whole-timeline benchmark

The detached 30 fps edit contains six cuts from 2K 10-bit 4:2:2 HEVC and 4K AVC camera and portrait files, plus a three-second HyperFrames counter rendered as 1920×1080 H.264. Producer Motion renders Orbit, Wind and spoken text alongside caption and grading tests. The two output surfaces are 1920×1080 and 1080×1920. The tests used 10 discrete seeks and a 450-frame play from zero. The cached counter showed the same number on both Rune monitors.

| Mode | Median seek | Worst seek | Play start | Max lateness |
| --- | ---: | ---: | ---: | ---: |
| Indexed sources, first Motion run | 664 ms | 703 ms | 6017 ms | 32 frames |
| Indexed sources, warm Motion | 378 ms | 443 ms | 973 ms | 22 frames |
| Freshly prepared HD | 70 ms | 127 ms | 134 ms | 0 frames |
| Restored HD | 80 ms | 125 ms | 131 ms | 0 frames |

All four player runs published 450 frames per orientation. Publication counts do not measure on-screen presentation. The headless Rune run averaged 28.0 fps with 21 of 554 post-initial UI frames over 33.33 ms. The cold run began with source proxies already indexed. Preparation from the original sources after the first Motion pass cost 41.05 seconds and 126.23 MiB. Restoring a valid cache cost 338 ms. Startup timings exclude preparation and restoration. Ten seeks do not establish tail latency on long edits.

## Playhead rendering and Producer Motion

The new 30 fps fixture uses camera originals, cuts, grading, captions, Orbit, Wind and spoken text. Its last three seconds use a Producer Motion composition with a gradient, two rotating arcs and a fixed dial. Editable title cues count from 00 to 87 in steps of three. There is no imported animation. This is a different workload from the original benchmark.

* Select 1080p with fast scrubbing enabled. After 350 ms of idle time, Windows prepares the current three-second interval first. Up to five intervals stay open. Playback, scrubbing, recording and high load interrupt preparation. The existing Prepare HD command still builds the complete preview.
* Cache keys include the time range, view, overlapping clips, transition tails, titles and media metadata. The cache keeps complete orientations together. A caption edit changes the keys for the intervals that contain it. The player starts with a contiguous run of ready intervals and launches the ordinary renderer for the remainder. In Both mode the decoder threads pass the same frame index to a single presentation step. The uncached continuation can buffer up to one second of video with a 192 MiB total queue cap. Audio follows the edit.
* Producer Motion uses the shared Windows DX12 device for compositions made of fills, rings, discs and boxes. Unsupported combinations go through the reference renderer. The GPU path still has a readback. Preview encoding requests hardware H.264 through Media Foundation with a software fallback. Export settings stay unchanged.

The initial pass on the detached edit started with HD source proxies and an empty Motion and segment cache. The centre interval was ready at 11.72 s and all five at 46.88 s. FFprobe verified 90 independently seekable frames with consecutive timestamps in each of ten files. An edit to caption frames 65–114 on a second copy reused the three non-overlapping intervals. The reference comparison for the four supported shape types averaged less than 0.001 channel levels of difference on the 0–255 scale across both 1080p views. These checks use a muted camera lane to measure picture timing. They do not test speaker sync.

### Paired monitor results

On the final build with the compiler idle, all five sections restored in 1.53 seconds. Six seeks including the 89/90 boundary took 9–127 ms with an 83.5 ms median. The player started in 56 ms for fully cached video and 95 ms when only the first section was available to playback. Both runs published 450 frames per view in about 15.1 seconds with zero skips or late frames. The partial test retained already-rendered Motion tiles and source proxies. During a simultaneous Rust build and UI suite, one partial test took 16.35 seconds and missed four frames per view.

Rune headless measurements for the same prepared 30 fps timeline at 1520×980 follow. These are unique monitor submissions. Neither run was perfectly paced.

| Forced UI rate | Landscape | Portrait | Frames drawn out of 450 | Longest gap |
| --- | ---: | ---: | ---: | ---: |
| 60 Hz | 29.8 fps | 29.7 fps | 447 / 446 | 68 ms |
| 30 Hz | 29.1 fps | 29.2 fps | 437 / 438 | 70 ms |

## Design and tradeoffs

* CapCut also uses [preview proxies](https://www.capcut.com/help/video-quality-change-after-exporting). Compare at matched resolution and cache state. Auto in this version of Producer can render 540p. Select 1080p and wait for the prepared label to measure HD.
* [NVIDIA documents 4:2:2 decode with Blackwell](https://developer.nvidia.com/video-codec-sdk). The GTX 1660 cannot accelerate the tested HEVC camera format in NVDEC. [FFmpeg documents the cost of copying hardware surfaces back to system memory](https://www.ffmpeg.org/ffmpeg.html#Advanced-Video-options). The Windows work uses native Media Foundation on Producer's all-IDR preview files and leaves camera-original delivery on its existing path. Hardware acceleration and zero-copy presentation were not verified.
* Keep one reader per view on a dedicated COM worker. [A seek is approximate](https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-imfsourcereader-setcurrentposition), so check sample timestamps. [Low latency](https://learn.microsoft.com/en-us/windows/win32/medfound/mf-low-latency) is restricted to private intra-only assets. Allow right and bottom coded padding and copy visible luma and chroma separately. Both streams matched FFmpeg over 900 frames in a separate byte comparison.
* The optimized Motion worker uses lossless level-one PNG compression on Windows. A comparison on 18 sampled tiles took 0.98 s versus 2.75 s with identical decoded RGBA. It trades disk space for time. The original encoder remains available for oversized output and runtimes without CRC support.

## Reproduction

Run scripts/benchmark-windows-timeline.ps1 with -Studio pointing to a detached Studio containing a benchmark-only marker, Editorial/current.json and indexed HD proxies, -AppDirectory pointing to the packaged dev folder and -TestBinary pointing to the desktop Rust test executable. Include Motion and keep the fixture at or below 600 frames. Run once with a fresh private Motion and prepared cache, then again on the same project. Record preparation separately. The tool tests native decoding, exact cuts, backwards seeks, compact and full Motion and both HD surfaces.

Pass `-Incremental` for a test edit of at least 180 frames and up to 15 seconds with captions and Motion. This mode checks interval order, caption invalidation, complete and partial playback, shape rendering against the reference, and the existing cut and Motion tests. Check the maximum late frames as well as the published frame counts.

## Remaining work in priority order

1. Test overlap at every transition against the delivery renderer and measure cold playback on long edits.
2. Instrument Rune upload and present times independently of decoder publication. Test one Studio and a concurrent live output. Avoid queueing stale display work during drags.
3. Benchmark D3D11-aware decoding with GPU-resident NV12 and a synchronized handoff to the DX12 renderer for supported inputs. Measure copies and device resets before making this the default. Preserve CPU fallback and the reference image tests.
