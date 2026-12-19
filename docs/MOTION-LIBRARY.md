# 100 editable motion designs

Use the Producer CLI in the Dev checkout. Each design generates a named native Motion composition with up to 16 editable layers. Display copy is a second, independently editable title with the suffix `-type`. No image sequence, browser cache, build step or server is required. The new drawing primitives need the matching Dev app.

```sh
node scripts/producer.mjs library list
node scripts/producer.mjs library list lower
node scripts/producer.mjs library get title-offset
node scripts/producer.mjs library build cues.json > motion.json
```

For a short promo, put this array in `cues.json`. Leave room for the product footage on the underlying video lane.

```json
[
  {"name":"title-offset","start":0,"duration":42,"text":"PRODUCER"},
  {"name":"ui-tap","start":43,"duration":18,"x":0.72,"y":0.44,"portrait":{"x":0.59,"y":0.33}},
  {"name":"lower-caption","start":62,"duration":48,"text":"Cut on the beat"},
  {"name":"cut-iris","start":110,"duration":16,"color":"#FD445B","accent":"#FFF6D8"},
  {"name":"light-trace","start":127,"duration":42,"text":"GO LIVE"}
]
```

`build` and `get` return an object containing `motion`. Append those entries to your [author/1 plan](PRODUCER-AUTHORING.md) before preview and apply. If plan.json already contains your inspected source hash, name, edit and shot list, combine them with

```sh
node -e 'const p=require("./plan.json"); p.motion=[...(p.motion||[]),...require("./motion.json").motion];console.log(JSON.stringify(p))' > cut.json
node scripts/producer.mjs preview Source.produceredit cut.json
node scripts/producer.mjs apply Source.produceredit cut.json Promo.produceredit
```

Every catalog entry includes a working example. `library get NAME OPTIONS.json` accepts one object with the same options as a build entry except for `name`.

- Give repeated designs distinct lowercase IDs up to 59 characters. The default is the design name.
- Start and duration use integer frames. Start defaults to 0. Duration accepts 12–3600 frames. Try 12–20 for transitions and 48–90 for titles at 30 fps.
- Color and accent use #RRGGBB. Some designs retain fixed inks for contrast. Seed controls procedural noise. Edit any individual color, key or layer in the expanded JSON or Inspector.
- X and Y are normalized centers. Use lowercase `x`, `y` and `portrait` as in the example. Art dimensions scale with the short side. Text scales separately for each output. Use short headlines up to 28 characters and review both orientations, particularly when moving a group near an edge.
- Keep one design active per frame for the native fast path. Use `cut` over a shot boundary, centered on the cut. Some transitions and backdrops cover the camera. Inspect them privately before live use. For transparent live graphics try `lower`, `ui` or `mark`.
- A `show` label such as a score or number is editable copy. Update it for the actual event. The animated meters and plots are illustrative and do not read microphone or analytics data.

## Browse by use

| Search | Contents |
| --- | --- |
| title | Opening cards, editorial type accents and tape |
| lower | Guest names, captions, score and station graphics |
| cut | Wipes, shutters and film transitions |
| ui | Product demonstrations, controls and cursor accents |
| data | Charts, timelines, milestones and plots |
| audio | Rhythmic visualizers, turntable and speaker graphics |
| backdrop | Light, gradients, terrain and patterns |
| mark | Animated geometric emblems and focus markers |
| light | Traced paths, glow, particle accents and masks |
| show | Count-ins, rounds, questions, breaks and closing cards |
