# Contact physics in Producer Dev

Every actor with a `physics.shape` in the same [world](WORLDS.md) shares one
simulation. Choose native playback for spin and off-centre hits or bake keys
for editable translation tracks and moving obstacles.

## Native rigid bodies

```sh
producer world example break-shot-live live.json
producer world check live.json
producer world build live.json live-take
producer world open live-take
```

Set `livePhysics:true` at the root of the recipe. In this version of the
table seven striped balls roll, collide, spin and rebound. Watch the ivory
ball at 1.6 and 9.8 seconds. Edit its first event's `point` from
`[0.015,0.069,0]` to `[0,0,0]` for a centre strike, then rebuild the
world and compare the rolling motion and the path after the break.
The native scene contains the bodies and impulses. The check report
shows their counts under `livePhysics`. It contains no baked impact list.

* Each moving actor needs a sphere collider and may have several visible
  parts. All parts rotate about the actor's `position`. Set
  `physics.angularVelocity` in radians per second about the world axes.
  Use a stationary box, sphere or plane with `fixed:true` for boundaries.
* `events` and `behaviors` accept an optional `point` with an `impulse`.
  This vector is measured in metres from the centre in world axes at
  impact. The impulse changes linear momentum and also applies torque
  when the lever arm is off-axis. A trigger records an event in the
  recipe. This version has no external mid-play input or offline ray pick.
* Keep friction in [0,1], gravity in [0,100], up to 32 colliders, 256
  impulses and 60 seconds. The solver advances at 120 Hz, with up to
  eight motion substeps per tick and four contact passes. It approximates
  rigid solids with solid-sphere inertia, Coulomb friction, restitution
  and exponential damping. Use larger radii or lower speeds if a body
  can travel over four radii in one tick. There is no continuous collision
  test or mesh contact.
* The native renderer advances from timeline time. Every second it
  caches a checkpoint of the positions, orientations and velocities.
  Repeated samples and reverse seeks restore the same transforms. At
  30 fps each video frame spans four ticks. Changing output aspect
  changes the view only. The first seek across a long unsampled run
  must evaluate the intervening ticks.

## Baked contact tracks

Without `livePhysics` the compiler samples contacts at 120 Hz and
reduces translation to native linear keys, keeping impact and kick times.
The two outputs, preview, seeking and export use the same scene clock.
Running the show consumes no JS and advances no solver state.

### Try the two-shot carom table

```sh
producer world example break-shot carom.json
producer world check carom.json
producer world build carom.json first-take
producer world open first-take
```

The ivory ball breaks the rack at 1.6 seconds and receives a jump impulse
at 9.8 seconds. The first impact follows the break as the ball crosses the
cloth. Edit the `events` list to change aim or timing. For a new take try
setting the second impulse to `[1.5,0,-5]`. Watch the bank off the cushion
and compare the new chain of impacts in the `world check` report.

The report includes the total number of impact impulses and the first 128
under `contacts.impacts`. Each entry includes both actor IDs, simulation time,
nearest 30 fps frame boundary and incoming normal speed in m/s. Multiple
contacts can land on the same tick. Resting contacts are omitted. An impact
on the end boundary can lie beyond the last displayed frame.

### Author a collision

Save this as `bank.json`. The sphere drops, then hits a raised rail.
The rail and floor have visible geometry and independent collision shapes.

```json
{
  "format":"producer.world/1","id":"bank","title":"Bank","duration":4,
  "camera":[{"time":0,"eye":[0,3,8],"target":[0,0,0]}],
  "actors":[
    {"id":"table","position":[0,0,0],
     "nodes":[{"type":"box","size":[30,0.2,10],"position":[0,-0.1,0],"material":"#11645b"}],
     "physics":{"shape":"plane","fixed":true,"normal":[0,1,0],"friction":0.03,"restitution":0.4}},
    {"id":"rail","position":[2,0.45,0],
     "nodes":[{"type":"box","size":[0.2,0.9,10],"material":"#912922"}],
     "physics":{"shape":"box","fixed":true,"size":[0.2,0.9,10],"restitution":0.9}},
    {"id":"ivory","position":[-1,1,0],
     "nodes":[{"type":"sphere","radius":0.3,"material":"#fff2cd"}],
     "physics":{"shape":"sphere","radius":0.3,"mass":1,"friction":0.05,"restitution":0.85}}
  ],
  "behaviors":[{"id":"strike","target":"ivory","impulse":[4,0,0]}]
}
```

```sh
producer world trigger bank.json strike 0.5 bank-take
producer world check bank-take/Studio/world.json
producer world pick bank.json '{"time":0,"origin":[-1,1,5],"direction":[0,0,-1]}'
```

A trigger writes an event into a fresh take. Use its `Studio/world.json` for
the next trigger. MCP offers `producer_world_example`, `producer_world_check`,
`producer_world_trigger` and `producer_world_pick` for the same operations.
A scheduled impulse can also go directly into the world recipe.

```json
{"events":[{"target":"ivory","time":0.5,"impulse":[4,0,0]}]}
```

## Body settings

* `shape:"sphere"` uses `radius` in metres. `shape:"box"` takes full
  `size:[width,height,depth]`. Centre both on the actor's `position`.
  The minimum radius or half-size is 0.01 m. Visual nodes can be offset
  and beveled independently. Match the collider to the visible shape.
* `shape:"plane"` needs `fixed:true` and a nonzero `normal`. The plane
  extends infinitely through the actor position. Start bodies on the
  normal side. Use `[0,1,0]` for a level surface, or `[0.1,1,0]` for a
  gentle slope descending toward +X. There is no implicit floor.
* `fixed:true` creates an immovable obstacle. Give it `move` keys or
  normal `by` events for a moving platform. Its velocity affects the
  other bodies. It stays on the authored path through collisions.
* Moving bodies default to 1 kg, zero `velocity` in m/s, 9.81 m/s²
  downward `gravity` and exponential `drag` of 0.03 per second. Set
  `mass` between 0.01 and 10,000, gravity between 0 and 250, and drag
  between 0 and 20. Apply `impulse:[x,y,z]` in N·s to change momentum
  on the nearest simulation tick. For paths driven by commands, use
  fixed colliders. Keep `move` and `by` actions off dynamic bodies.
* All shapes take `friction` from 0 to 2, default 0.4, and `restitution`
  from 0 to 1, default 0.35. The solver takes the geometric mean of
  friction and the lower restitution. Low speeds settle without bouncing.
* Ray picking uses the simulated sphere or box at the requested time.
  Give an actor a `pickSize` to use an explicit box, including for planes.
* Existing `physics` without a shape retains the isolated ballistic model
  and centre-height `floor`. Those paths and plain meshes do not collide.

## Baked solver bounds

This is a translation solver for spheres, axis-aligned boxes and fixed planes.
Angular momentum, rolling spin, triangle contacts and real-time network
interactions are outside its scope. Contact shapes must start separated or
touching. The solver uses adaptive substeps and up to eight constraint
passes. Small fast bodies may need larger colliders or lower speeds.
Keep scenes under 32 contact bodies, 256 events, 60 seconds and 16 million
pair checks. Up to 24 substeps are allowed per tick. The compiler rejects
paths that exceed 128 timing boundaries or cannot meet 5 cm translation
tolerance at sampled ticks within the native key budget. Scrub through fast
impacts in both views before air.
