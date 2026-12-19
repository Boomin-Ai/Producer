# Authoring editable variants in Dev

Use Node 24 and a private, portable Producer project. These tools work locally with
the existing producer.project/2 document. They do not require an API key, change
the live protocol, edit an open studio in place, or publish anything. Treat the
project, its transcript and media as private. Authorize only the relevant packages
for a connected agent.

## Start with an inspection

Run these from the repository root. Use scripts/producer-story.mjs to generate a
first project if needed. Pass actual media packages for speech and clip operations.

```sh
node scripts/producer-story.mjs draft docs/producer-story.example.json Relay.produceredit
node scripts/producer.mjs projects .
node scripts/producer.mjs contract
node scripts/producer.mjs inspect Relay.produceredit
node scripts/producer.mjs contract | jq '.example' > hook.json
sha=$(node scripts/producer.mjs inspect Relay.produceredit | jq -r .sha256)
jq --arg sha "$sha" '.expected=$sha' hook.json > plan.json
node scripts/producer.mjs preview Relay.produceredit plan.json
node scripts/producer.mjs apply Relay.produceredit plan.json Hook.produceredit
node scripts/producer.mjs review Hook.produceredit
```

Open the new package in Producer. The new variant is the active tab. The previous
tabs remain available. For a new round, save the manual edit to a fresh portable
project, inspect that revision and use it as the next input. Undo a whole pass by
returning to the original. A changed manifest, invalid edit, damaged asset or
existing destination blocks creation.

## Connect Claude Code or Codex

Register a local stdio MCP process with the absolute Node executable and arguments
shown below. Create the draft directory first. Use absolute paths.

```json
{
  "command": "/absolute/path/to/node",
  "args": ["/repo/scripts/producer.mjs","serve","/work/source.produceredit","/work/drafts"]
}
```

Ask the agent to call producer_contract, producer_inspect and producer_words,
then producer_preview before producer_apply. The last call takes a plan and a
simple output slug. producer_review checks the current source. The server has
no tool for arbitrary paths, shell access, recording, export or publishing.
Open a new session on the saved output to revise that version.

## Plan details

- Use integer frames and exclusive ends. Operations run in order. Contract examples
  illustrate independent operations. A select takes a zero-based range of words
  on one clip and closes pauses at least gap frames long with pad frames on each
  side. Do this before grouping, adding captions and timing other lanes. It does
  not ripple adjacent clips. Captions use stored transcripts. Duck uses audible
  clip boundaries and leaves existing gain keys protected.
- Omit shots to duplicate the active edit. Supply shots for fresh assembly.
  Include audio explicitly. An entry like {"clip":"monitor","library":1,"id":"demo","start":18,"lane":2}
  uses the first extra package supplied after the normal CLI arguments or MCP
  launch arguments. Put its inspected digest in libraries[0]. All packages must
  share fps. Use resetTransform only to discard the copied transform intentionally.
  Native titles use {"title":"id"}. Browser frame caches are external dependencies
  and are not transferred. Keep their original cache or regenerate them.
- Use preset electric or editorial. Inline profile overrides tune font, accent,
  entry frames, estimated safe margin, reading speed, opening and shot durations.
  Place text separately with portrait coordinates. Native shapes share normalized
  coordinates. Use atWord or atBeat in place of start as shown in contract.
  Use proof entries like {"lane":-2,"word":"guest","clip":"guests","tolerance":6}
  to check whether a named shot overlaps a spoken phrase. This checks timing only.
- Review warnings are heuristics. Inspect actual frames for occlusion, font fit,
  facial framing, brand treatment and whether the footage demonstrates the claim.
  Run review-video MOVIE FFMPEG_EXECUTABLE on each export for decoded dimensions,
  audio peaks, silence, freezes and black intervals.
- stage SOURCE NEW_ROOM makes a detached Editorial/current.json referencing the
  portable media. Keep that source in place. render SOURCE NEW_FOLDER uses a Dev
  test executable containing motion_check_delivery. Set PRODUCER_DELIVERY_CHECK,
  LIVE_TEST_FFMPEG and PRODUCER_MOTION_HOST to trusted local paths. This proof
  supports 6 through 1200 frames with a native composition. For regular export,
  use Export timeline in Producer. The CLI is source tooling, not bundled in 0.6.4.

## Motion and playback in Dev

See [Motion kit](MOTION-KIT.md) for native shapes, recipe presets and keyframes.
Use [Live edits](LIVE-EDIT.md) for an explicitly opted-in, paused local Dev room.
The regular author CLI still produces copies. In a shots entry, sourceIn is
an optional absolute media frame. Set fit to true to contain the image,
false to fill. Omitting fit preserves the original. Clip keyframes on shots
refer to the new shot ID. The CLI does not capture new UI video.

Run `node scripts/producer.mjs benchmark CUT.produceredit NEW_DIR` with
PRODUCER_DEV_BINARY pointing to the absolute Mac Dev executable. It stages
only the active native cut (30–1200 frames at 30 fps) in a fresh scratch room,
exercises scrub and edit preview, then plays both 1080p views simultaneously
with prepared previews disabled. Keep the window visible. Compare drawn,
missed, pacing and clock drift, not just the delivery counter. The full
diagnostic log stays in NEW_DIR/screen.txt. Synthetic inputs only.

Timeline clip and title IDs have 1–64 characters. Start with a lowercase ASCII letter and use only lowercase ASCII letters, digits or hyphens. The names constructor and prototype are reserved. Composition layer IDs have separate rules in the motion kit.

See [timeline and live set references](MOTION-REFERENCES.md) for reusable examples in the CLI and MCP.
