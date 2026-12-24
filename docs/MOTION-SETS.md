# From timeline to live Set in Dev

Use a current Mac Dev build with an absolute `PRODUCER_DEV_BINARY` path. Keep the
source project intact and choose a new destination for each command.

```sh
node scripts/producer.mjs set Cut.produceredit Studio opening-night --with-timeline
node scripts/producer.mjs set-check Studio Rehearsal
```

The optional set ID defaults to `motion-live`. Use lowercase letters, digits or
hyphens, starting with a letter. This creates a private, mounted rehearsal studio
in `Studio/room`, an importable native set under `Studio/set`, and editable
`Studio/design.json`. Nothing goes to the user's active studio or a destination.
Use `--with-timeline` to link the Set to an Editor copy of the active timeline in
a `producer.project/2` package. Omit this flag for a standalone snapshot.

## Editing a linked Set

Open the private room in the same Dev build with automatic capture disabled.
Keep the source package in place for linked media.

```sh
PRODUCER_NATIVE_ROOM_HOME="$PWD/Studio/room" PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_NO_AUTO_MICROPHONE=1 "$PRODUCER_DEV_BINARY"
```

Change a native Motion layer in the room's Editor, then view
the mounted Set. After autosave, the badge and Headline artwork follow the
committed edit. Undo and Redo work the same way. Reopening the room checks the
saved timeline, even when another tab is selected. No export or rebuild is
needed. Draft previews stay private. Refresh waits while recording,
broadcasting or playing an editorial take on output.

The room remembers the original project, timeline tab and Set IDs. A duplicate
tab, a different project, a cloned Set or a separately imported portable Set
has no link. The loop takes its artwork, order, duration and frame rate from
the linked timeline. Show copy, accent styling, layout frames and input
bindings remain under the operator's control. If the edit has no eligible
compositions, exceeds the limit or uses a media-bound composition, the Set
keeps its previous artwork. Correct the timeline or use Undo to resume updates.

The source package, `Studio/design.json` and `Studio/set` remain as created.
To share the current artwork, export the updated room to a new directory.

```sh
PRODUCER_NATIVE_ROOM_HOME="$PWD/Studio/room" "$PRODUCER_DEV_BINARY" --export-authored-set opening-night UpdatedSet
```

## Designing a promo for live reuse

Include 1–64 [native Motion compositions](MOTION-KIT.md) on the active timeline.
Use fully visible marks and lively curves. Avoid media-bound worlds. Place the
show name in the timeline name, up to 24 characters. Keep the first title concise.
The topic uses up to 36 characters from the opening titles, ending on a word boundary when possible. Check the text before
sharing a package. The **Show copy** controls change both fields in all four looks.

| Look | Landscape and portrait |
| --- | --- |
| Conversation | Live camera and guest, side by side or stacked |
| Host | Single camera |
| Headline | Large animated artwork paired with camera |
| Showcase | Screen share and camera |

The badge uses one sixth of each canvas dimension, or half in Headline. It follows
the Set clock. The compiler copies the native composition layers, seeds, keyframes
and portrait transforms in start order, then closes gaps and sequences overlapping
titles back to back. It loops this graphic sequence using the same sampled Motion
pass as the timeline. It derives an accent color from the artwork. Captions,
browser overlays, original footage and soundtrack stay on the timeline. The Set
replaces those media with live slots. It does not play a flattened promo.

For a standalone snapshot, edit the original project and run **set** with a
fresh destination. Alternatively, edit the paired layout rectangles or the
typed `motionBadge.cues` in a copy of the design. Keep motion cues contiguous
from zero and regenerate the native package in a fresh private room.

```sh
"$PRODUCER_DEV_BINARY" --rehearse-authored-set Studio/design.json - RevisedRoom
PRODUCER_NATIVE_ROOM_HOME="$PWD/RevisedRoom" "$PRODUCER_DEV_BINARY" --export-authored-set opening-night RevisedSet
```

## Full-canvas openers

Use the Pressure reference to try a native speaker, filaments and particles
without attaching any media. The movement is keyed to a four-bar rhythm at
150 BPM. The reference contains no audio and does not listen to a microphone.

```sh
node scripts/producer.mjs reference pressure-live > Pressure.json
node scripts/producer.mjs set --scene Pressure.json PressureStudio
```

Select **Anthem** to see the full canvas. Switch to **Headline** for a
half-size graphic next to a host. The remaining looks use a small corner
mark. All three sizes sample the same loop on both outputs. To reuse its
editable layers on a timeline, run `node scripts/producer.mjs reference pressure`
and use the returned `motion` list in an authoring plan.

In an `authorSet` design, `motionBadge.fullLook` and `motionBadge.heroLook`
each take a look ID without an orientation suffix. They must name distinct
looks. The artwork is drawn over the layout. Reserve space for it, especially
if the layers include an opaque fill. Pressure uses a source-free opener so
that the artwork never covers a camera.

## Checking motion

**set-check** creates landscape and portrait stills under
`Rehearsal/frames/000` through `005`. Review both the badge and the large
Headline artwork, then read `Rehearsal/timing.json`. The timing run imports the
portable set into a separate temporary studio. For a linked room it first
exports the latest saved Set to `Rehearsal/set`. The run measures native Metal
completion for both Conversation outputs over 180 paired frames after 15 warmup
frames. It uses static generated host and guest images, no camera, microphone or
broadcast. The maximum observed completion interval and count above 50 ms are
reported separately for each output. This measures native set composition,
excluding device acquisition, UI presentation and encoding overhead.

The screen well in Showcase is empty until you provide a screen source.
`missedDeadlines` counts GPU completions later than the next frame deadline.
The measured rate uses the first and last completion. Small variations around
30 can occur even with every frame on time. The pass flag still requires at
least 30 fps, zero gaps and zero missed deadlines in each view.
