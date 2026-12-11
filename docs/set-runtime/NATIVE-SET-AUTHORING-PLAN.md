# General-purpose native set authoring

**Goal.** A creator can describe a set, design each output, decide how the operator runs it, rehearse it, and move the complete show to another supported studio. Changing artwork, layout, fields, controller organization, or the composition of installed capabilities is an authoring operation. Adding a new capture device integration, data provider, playback primitive, or GPU feature can require a Producer release.

**First proof.** In a blank studio, ask the assistant to create an interview set. Give it an independently designed wide shot and portrait shot, host and guest inputs, and a shared text field. Ask for a collapsible *Editorial* section with that field and a *Framing* section with a slider. Rename the sections, move the slider, and add a second segment with its own framing. The resulting show must work under a fresh ID. A creator should be able to make those changes in plain language and inspect the actual controls before taking the design to Program.

## What a creator owns

| Part | What the creator can author | What Producer supplies |
| --- | --- | --- |
| Visual design | Independent layout trees per output, sources, typography, artwork, masks, layer order, transitions, reusable components and GPU treatments | The existing compositor, render graph, asset loader, clocks and validation |
| Fields and bindings | Stable field IDs, types, labels, defaults, limits and scope. One value can drive several layers or outputs with different presentation | Typed storage, binding resolution, validation and live updates |
| Operator surface | Named sections, order, collapsible behavior, default expansion, visibility conditions, controls and bindings | Native accordions, text inputs, sliders, selectors, toggles, buttons and lists, with keyboard access and consistent focus |
| Behavior | Cues, source roles, actions, collection selection and declared interactions on a monitor tile or control | Action routing, playback, Program audio, device assignment and capability discovery |
| Show | Segment order and timing, layout pairs, sequences and cues | Rundown execution, rehearsal, import and export |

An accordion is just a section the author marked collapsible. A question, a headline and a sponsor name can all use the same text field type. A layout may expose zero controls. Presets are starting points. Preserve direct access to supported layer and graph properties so that a new design need not fit a template.

## Execution model

1. The assistant reads the current set, stable IDs, field and action schemas, and capabilities available on the target runtime. It proposes a scoped edit that an advanced editor could make through the same API.
2. Producer validates the candidate and compiles the visual bindings and operator surface. Check field types, target existence in the intended orientations, capability versions, and resource budgets. Report errors against the specific field, control, layer or material.
3. Rehearsal renders the real operator panel and both outputs in isolated state. The creator can type, switch segments, trigger cues and exercise an empty or disconnected source before applying the revision. A failed edit retains the working revision. Editing one section preserves unrelated layers, graphs and controls.
4. At run time, a control changes a value or issues a declared action. For a grid click, the operator monitor resolves a tile to its item ID, the player opens that item, and the compositor draws the result inside the authored bounds. The audience sees the resulting scene and hears the routed audio. The operator panel stays local.

| State owner | Examples | Lifetime |
| --- | --- | --- |
| Set or show document | Field definitions and defaults, panel structure, bindings, asset IDs, segment order | Editable, versioned, exported, undoable |
| Running show | Current field values, selected post, visible cue, transport position | Shared by the relevant outputs. Persist selected values only when a declared resume policy calls for it |
| Studio and operator | Actual device assigned to a role, account connection, preferred collapsed sections | Local to the receiving studio or operator. Authored defaults apply on first open |

## Implementation order

| Milestone | Engineering work | Acceptance gate |
| --- | --- | --- |
| **1. Capture a portable baseline** | Exercise full-production export starting with the saved AIC show. Include its rundown, sequences, sets and asset dependencies. Support existing compiled sets that lack saved assistant source. Preserve richer authoring source when available. Add a manifest of required capabilities and define downgrade behavior for older readers. | Import into a clean Mac room, bind the host once, reopen, and recover the show and all five layout pairs. A missing asset or unsupported required feature is identified before take. |
| **2. Ship a thin end-to-end controller** | Extend the native contract and runtime with typed fields, stable binding targets and scoped control sections. Start with text and number fields, an input, a slider, collapsible sections and host framing. Reuse existing section-order and preference semantics. Render existing action buttons through a compatibility path. | The assistant builds the interview example above in a blank room. Editing one field updates both outputs. Adding, moving or renaming an accordion is a document edit. Old sets still open and run. |
| **3. Reach the existing design ceiling** | Expose components, source roles, orientation-specific geometry, asset placement, transitions and supported graph parameters through assistant inspection and scoped edits. Add bounded visibility and enabled conditions, toggles, choices, cue buttons and action targets. Changing segment or role binding updates every dependent view. | Recreate AIC’s camera treatment, guest split and stinger without show-ID checks. Build an unrelated product demo with screen share, picture-in-picture and a collapsible sponsor cue. Round-trip both without losing advanced graph or layer properties. |
| **4. Generalize interactive data and media** | Define versioned data-provider and player interfaces. A provider describes inputs, output fields, pagination and errors. The set describes item presentation and interactions. A shared player owns buffering, overlay lifetime, close/toggle behavior, and Program audio. Move AIC’s TikTok implementation behind those interfaces. Namespace each instance so two grids can coexist. | A local fixture collection and TikTok can drive the same authored grid. Page and play without rewriting the set or interrupting the host. Test empty data, slow loading, changing profiles during fetch, unavailable media and segment exit during playback. |
| **5. Release and migrate** | Port the required adapters and controller widgets to the supported Mac and Windows builds. Migrate AIC to declarations one feature at a time. Compare each against the existing behavior before removing special cases. Publish the compatible runtime and portable example show. | Import the same package on both systems. Verify control behavior, overlays, recording, rolling Clips, mixed audio and source rebinding. Repeat with the unrelated set under a new ID. |

The first two milestones establish portability and authorability independently. Run an early Windows import as soon as the baseline exports, even if it reports a missing adapter. Use that report to scope the port.

## Performance and release evidence

- Compile visual structure and control bindings when a design revision changes. A keystroke, zoom drag or page turn updates the affected live state. Expanding an accordion is operator UI state and should produce zero Program revisions.
- Keep provider fetch, image decoding and prefetch off the frame and audio paths. Bound concurrent requests and cache size. Prioritize the visible page, warm the next page, and discard stale work when the selected account or collection changes.
- Measure on named Mac and Windows hardware with both outputs active. Record frame-time distribution and missed frames against the chosen output rate, cold and warm click-to-first-visible-frame, audio/video offset in saved output, and memory after repeated page and segment changes. Capture a baseline before migration and agree on pass thresholds before release.
- Exercise the **in-app assistant** from a clean room as a release test. A developer script is useful for fixtures; the creator journey must also pass through the shipped assistant, controller, rehearsal and import flows.

## Starting points in this repository

- [Native set, graph, action and control contract](../../crates/production-runtime/contract/src/model.rs)
- [Assistant authoring and lowering](../../crates/production-runtime/desktop/src/authored_set.rs)
- [Existing authored control arrangements](../../shared/presentation/controlArrangements.ts)
- [Native controller and current show-specific dispatch](../../crates/production-runtime/desktop/src/rune_studio/panels.rs)
- [Current authored-set export](../../crates/production-runtime/desktop/src/authored_set/package.rs) and [full production interchange](../../protocol/v1/README.md)
- [Current Brand Review grid and page updates](../../crates/production-runtime/desktop/src/rune_studio/brand_review_post.rs)
