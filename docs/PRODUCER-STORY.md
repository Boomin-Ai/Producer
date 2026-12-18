# Author a Producer story without building the app

Give Codex or Claude Code a local copy of [producer-story.mjs](../scripts/producer-story.mjs) and the [Relay example](producer-story.example.json). These two files are separate from the installed app. On an Apple Silicon Mac with Producer Motion installed, run the helper with the bundled Node runtime. A standalone Node 24 also works. The helper reads JSON and writes a private, editable project. It never starts the app, takes a cue to Program, exports a movie, sends a transcript, signs in, or calls a model.

## First run

Run from the directory containing both files. Pick fresh output names.

```sh
NODE="/Applications/Producer.app/Contents/Resources/ProducerMotion/node"
story() { env -i LANG=en_US.UTF-8 "$NODE" --jitless ./producer-story.mjs "$@"; }
story check producer-story.example.json
story draft producer-story.example.json Relay.produceredit
story cue producer-story.example.json relay Signal.produceredit
```

In the Monitor project menu choose **Open project…** and open Relay. Inspect the six-second timeline in both orientations. The title rises, two rings turn around a beacon, and an example caption highlights three words. The sample is silent. Its word timings illustrate hand authoring. Select **Export timeline…** to render in Producer.

Signal contains the same transparent beacon at frame zero, on its own. Select **Relay signal** in either project. In an authorized rehearsal with a Set on Program, the composition’s **Show on output…** and **Confirm show** play it once over both outputs. **Clear Motion** ends it early. This is a real output action. Keep the recording, streaming and virtual camera consequences in mind. The project-level **Show on output** instead targets the whole timeline. The `night` layer in the example is opaque and would cover the show.

## Work with a cut

Choose the desired tab, then **Save as…** in the Monitor project menu. Use that portable .produceredit copy. The active cut supplies the timing and shared assets. The helper keeps all original tabs in a new project and adds a separate, active draft with a new ID. Leave room for a tab under the 64-tab cap. All catalog media travels with the project, including unused takes and their transcripts.

```sh
story inspect Interview.produceredit
story words Interview.produceredit 1
story check plan.json Interview.produceredit
story draft plan.json Interview-v2.produceredit Interview.produceredit
```

`inspect` reads the manifest and lists the active cut, frame rate, duration, lane speech counts and manifest SHA-256. `words` emits trimmed spans on one audible lane in absolute frames. Select a lane from 1 to 8 or −1 to −8. Both commands skip media reads. The explicit `words` command exposes private speech in its output. Limit any agent’s access to user-approved content.

`check` and `draft` independently validate the authored controls, reject stale `sourceSha256` values when supplied and verify every distinct media SHA-256. To avoid two full media reads on a slow drive, run `draft` directly. It requests copy-on-write clones where supported. Other filesystems may need space for all originals. It refuses to replace an existing folder. Producer performs final native validation of historical tabs, effects and media when opening. Neither a hash nor a successful dry run proves decoding, playback or export.

The following plan requires an actual source transcript containing the words “right here” on lane 1. Adjust the quote, occurrence and frame rate to your source. Import or transcribe the source in Producer first. The script uses existing timed words and does no speech recognition.

```json
{
  "name":"A place to start",
  "fps":30,
  "autoCaptions":{"lane":1,"maxWords":5,"maxGapFrames":14,"accent":"#FFB798"},
  "cues":[
    {"id":"arrival","design":"title","text":"ARRIVAL",
     "sync":{"lane":1,"text":"right here","occurrence":1,"offset":-3},
     "duration":40,"y":0.22,
     "animation":{"enter":{"kind":"rise","frames":8},"exit":{"kind":"fade","frames":8}}}
  ]
}
```

Speech anchors match a contiguous phrase inside one clip, ignoring case and punctuation. A repeated phrase requires a one-based occurrence. Use a signed frame offset to shift the cue. An omitted duration follows the matched span. Silence inside a matched phrase counts towards its duration. The helper respects trims, repeats, clip and lane mute, solo and source audio. Auto captions split at cuts, long pauses, sentence endings and the word limit. It keeps phrase-level transcript segments as plain captions and uses local word onsets for timed highlights. Existing titles and captions remain. Check for collisions before approving the cut.

## Plan reference

- Set `name`, integer `fps` from 1 to 120 and `cues` or `autoCaptions`. Add the exact `sourceSha256` from inspect to pin the source revision. One day is the maximum edit duration.
- Each cue has a unique `id` matching `^[a-z][a-z0-9-]{0,63}$`, a `design`, 1–3 nonempty lines of `text` within 512 UTF-8 bytes, integer `start` and positive `duration` in frames. Use `sync` in place of `start` to anchor to dialogue.
- Pick `title`, `caption`, `wind`, `orbit`, `spoken` or `composition`. Spoken takes one nondecreasing local frame in `beats` per word, up to 64. Wind and Orbit can include a short `label`. All three accept a hex `accent`.
- Text accepts `font` (bold, sans, serif, mono, italic), `align`, `color`, `backgroundColor`, and boolean `background`, `stroke`, `shadow` and `uppercase`. Use #RRGGBB colors. Control horizontal and vertical center with normalized `x` and `y`, `size` from 0.01 to 0.30 and `opacity` from 0 to 1. Override placement with a `portrait` object carrying x, y and size.
- A composition’s text names the cue. To draw copy, add a separate title. Use 1–16 ordered layers per composition. Each needs a unique identifier and a kind chosen from fill, sky, particle, flare, trail, burst, ring, disc, box, waves, ridge or grain. Layer properties include color, accent and animatable x, y, size, angle, width, opacity, speed and detail. An optional unsigned 32-bit `seed` fixes procedural variation.
- Put up to 64 `keys` on each layer or cue. Use `property`, integer local frame `at`, numeric `value` and optional `easing` of linear, hold, ease or bezier-000-999 with two three-digit ordinates. A key must fall inside the cue. See the example for declarative `animation` entry and exit settings.
- `cue` extracts a single explicitly timed 2D composition. It ignores the source and unrelated cues, resets its start to zero and includes no media. It does not install a Set or start Program.

## Agent instructions

> Read the example and inspect my approved portable copy locally. Use its fps and sourceSha256. Make a separate three-beat narrative draft. Read only my approved dialogue lane. Anchor the reveal to an exact transcript quote. Preserve the source and existing cuts. Avoid overlapping existing captions. Use one transparent composition that will also work over a Set. Write a new plan, draft and isolated composition cue. Report the IDs, frame ranges and unresolved assumptions. Leave live output and distribution to me.

## What runs where

The JSON plan compiles to Producer’s timeline titles and `style.motion` data. The output is an ordinary project with `edit.json` plus content-addressed `media/`. No custom shader, plug-in or arbitrary JavaScript goes in the project. The installed Canvas worker handles Wind, Orbit and Spoken. The [shared frame sampler](../crates/production-runtime/desktop/src/render_graph/composition.rs) evaluates 2D composition layers by local frame for the timeline and [Program](../crates/production-runtime/desktop/src/engine/motion_output.rs). A confirmed Program cue follows presentation timestamps and leaves live audio untouched. A revision or permission change can invalidate it.

The helper generates 2D plans. Producer’s native tools also support compatible 3D Sets with camera paths and up to two project video inputs on the timeline. Use Set Controls for live 3D. Persistent bindings from a named Set slot to a reusable Motion package and automatic rundown cues need separate app support. For the in-app Assistant’s preview and review flow see [Editorial graphics](EDITORIAL-GRAPHICS.md).

From a checkout, run `node --test scripts/test-producer-story.mjs` to check packaging, dialogue timing, safety and cue isolation on synthetic fixtures.

For CLI and MCP variants, see [Producer authoring in Dev](PRODUCER-AUTHORING.md).
