# Camera-driven mesh streaming

Put static scenery in `districts` and keep the moving actors, camera panels,
lamps, mirrors and important shadow casters in the main scene. Districts
use the same construction nodes and materials as the rest of the world.
Group neighbors together in the source. Pages follow triangle order, so a
page containing distant objects will stay visible more often.

This example places façades along a 1.96-kilometer camera path. Save it as
`route.json` and substitute your own buildings, terrain or track pieces.

```json
{
  "format": "producer.world/1",
  "id": "river-route",
  "title": "River route",
  "duration": 20,
  "nodes": [
    {"type":"box","size":[18,0.25,980],"position":[0,-0.125,490],"material":"#46423f"},
    {"type":"box","size":[18,0.25,980],"position":[0,-0.125,-490],"material":"#46423f"}
  ],
  "districts": [
    {"nodes":[
      {"type":"box","size":[12,16,40],"position":[-16,8,830],"material":"#896753"},
      {"type":"box","size":[12,20,30],"position":[16,10,810],"material":"#ad8768"}
    ]},
    {"nodes":[
      {"type":"box","size":[16,28,45],"position":[-21,14,-860],"material":"#6f7a83"},
      {"type":"box","size":[12,18,30],"position":[17,9,-880],"material":"#767779"}
    ]}
  ],
  "camera": [
    {"time":0,"eye":[0,4,980],"target":[0,4,960]},
    {"time":20,"eye":[0,4,-980],"target":[0,4,-1000]}
  ]
}
```

```sh
producer world check route.json
producer world build route.json River
producer world measure River 20 river-report.json
```

The compiler reports stream bytes, pages and triangle counts separately.
A recipe can include up to 64 districts. The complete scene shares 128 object
slots. Each construction batch needs one slot. The district files have a
combined 160 MiB authoring budget separate from the 64 MiB ordinary clip
budget. The disk format permits a maximum of 255 pages or 32 MiB per file.
Use a shorter far clip and haze where the scene permits it. Geometry in the
visible frustum still has to fit in memory and be drawn every frame.

## Playback

The authoring compiler packs each district into a PWS1 file with a 16 KiB
directory. Each page carries its own vertices, triangle indices and SHA-256
digest. The editor opens the directory, duplicates the file descriptor and
checks each requested page in owned Metal memory before drawing it. A changed
or incomplete page fails the draw. Package verification is a separate step
that reads the complete files before the standalone player starts.

Landscape and portrait predict independently. A normal camera move sweeps
the loading frustum 0.42 seconds forward, up to 160 meters, with extra room
for turns. A cut or reverse seek resets that prediction. The render path
always tests visibility against the current shot. Missing visible pages load
immediately, even if a background request is pending. Cold starts and seeks
can still incur disk latency.

A serial utility queue accepts up to 32 outstanding requests and 4 MiB of
requested bytes. Each archive reserves at most 1 MiB for queued and ready
speculative pages. Skipped requests can retry next pass. Invisible pages
normally age out after 12 passes, or after two passes above 8 MiB resident
per archive. Unused speculative pages expire after six passes outside the
lookahead. Eviction releases the cache reference. In-flight Metal commands
retain the resources until completion.

The standalone measurement prints a stream line for each view. Use
`prefetchedHits` to count pages drawn after a completed prefetch. `deferred`
counts hints that hit the queue or archive budget. `cancelled` includes
seeks that beat a worker. `readFailures` should stay at zero.
`sumOfPeakBytes` adds per-archive high-water marks that can occur on
different frames. It is an upper bound on cached page bytes for that view.
These counters exclude other GPU resources and in-flight frames.

## Test the loader without a GPU

From `crates/production-runtime/desktop/native` run the following commands.

```sh
xcrun clang -O2 -mmacosx-version-min=13.0 -fobjc-arc -fblocks \
  -framework Foundation -framework Metal tests/mesh_stream.m -o /tmp/producer-mesh-test
/tmp/producer-mesh-test
```

This checks the production archive loader against a byte-backed test encoder.
Use the paired measurement above to assess actual playback.
