# Producer room style guide

## Workbench on macOS

Workbench is the default Rune room appearance. The saved theme identifier is `classic`. Operators who explicitly selected Orbital Green retain their preference. The three earlier render studies below document the design exploration.

| Surface | Treatment |
|---|---|
| Program and private preview | An opaque dark-charcoal well holds landscape and portrait at their authored aspect ratios. |
| Room chrome | The room has a solid #08090a backing. Docked glass uses a dark steel gradient from #131517 to #0e1012. Docks meet the canvas at a one-point rule, with a seven-point resize target centered on it. |
| Set editor and Quick Controller | The inspector and floating controller use a 97% dark steel tint and a 14-point backdrop blur over the room. Reduce Transparency or Increase Contrast gives them an opaque surface. Opening controls consumes no stage space. |
| Layout switcher | The neutral selection outline identifies the current layout. A green, amber or red dot signals readiness across both orientations. Hover help and the accessible label explain the state. |
| Actions and fields | Controls use #1c1f22 at rest, #2e3338 on hover, and #363c42 when selected. Reserve signal colors for operational states such as recording, active connections, and errors. |
| Shortcuts | Expanded top and bottom docks show one column per section, with shortcuts stacked beneath its heading. Compact docks show each section name followed by its shortcuts in a single scrollable row. Side docks stack section headings vertically. The one- or two-column setting applies within each section. |
| Outside the studio | Use a solid content surface for accounts, settings and library pages. Studio cards use #16181b over the #101214 content surface. The navigation rail uses a 96–97% dark steel tint over macOS glass. |

The live toolbar and the floating Record control route through the same recording command. Private edit previews keep their own render state. A workspace rearrangement changes the stage allocation only when dock geometry changes.

## Earlier design studies

Compare the room while running the same two-person segment. The photographs and monitor formats stay constant so the interface gets the scrutiny.

### Graphite

![Graphite concept for the Producer room](graphite.png)

The initial Graphite study explored a cool accent. Neutral controls keep attention on skin tones and program graphics. Cobalt identifies editable selections. A tall Set editor pairs source assignments with a private preview.

### Paper

![Paper concept for the Producer room](paper.png)

For editorial work in bright rooms. Warm paper, ink and an oxide accent make forms easy to scan. A left inspector gives workspace placement a visible map and an explicit Pop out option.

### Midnight

![Midnight concept for the Producer room](midnight.png)

For a compact control room. Ink surfaces, short radii and amber selections give adjacent operators a quick read. The detached composer keeps destinations and the final action in one window.

### How to read the renders

These are static macOS AppKit design prototypes using SF Symbols and checked-in demonstration footage. Each shows a paired landscape and portrait crop. The floating surface covers part of the room without moving either monitor. The three pictures exercise different panels.

## Surface, type and state

Use a role at every paint site. Desk tokens apply to operator chrome. Program pixels, clip thumbnails and authored set colors keep their own color pipeline.

| Role | Graphite | Paper | Midnight |
|---|---|---|---|
| desk | #151719 | #eceae4 | #0c131d |
| canvasWell | #0e1012 | #2b2927 | #070c12 |
| panel | #1e2124 | #f9f8f3 | #111e2a |
| field | #292d32 | #eeede6 | #192a39 |
| hover | #353940 | #e4e1d8 | #213648 |
| divider | #353a40 | #d0cdc3 | #304253 |
| text | #f2f4f7 | #201f1b | #ecf1f8 |
| secondaryText | #a1a9b4 | #65635a | #9caec0 |
| accent | #92afff | #92391f | #ffc163 |
| selectedSurface | #28354e | #f3e2d7 | #3b3020 |
| onAccent | #152342 | #ffffff | #241906 |
| danger | #ff8d8d | #923323 | #ff9592 |

### Measured color pairs

Graphite — text to panel 14.7, secondary text to panel 6.8, on-accent to accent 7.3, accent to selected surface 5.7.

Paper — text to panel 15.5, secondary text to panel 5.7, on-accent to accent 7.4, accent to selected surface 5.9.

Midnight — text to panel 14.9, secondary text to panel 7.4, on-accent to accent 10.7, accent to selected surface 8.0.

**Spacing & type.** Desktop points. Use 4, 8, 12, 16, 24, 32. Type roles use 11 for metadata, 13 for controls, 15 for body, 19 for section titles and 26 for the room title. Use system sans and tabular figures for meters, time and counters.

**Shape & motion.** Corner radii are 6 pt in Graphite, 9 in Paper and 3 in Midnight. Default target is 40 pt and compact is 32 pt with a full hit area. Use a 2 pt focus ring, 2 pt inset or offset, and 90/140/180 ms for hover, disclosure and docking. Reduce motion removes transitions.

## What each control promises

![Graphite button states, disclosures, recording and split actions](control-states.png)

New post is the reference. A heading names the task, one area owns the input, destinations show their state, and the final action sits in a predictable place.

**Primary action.** Use one filled action per task group. State the outcome with a verb. A submitted action becomes busy, ignores repeat activation and resolves to success or a retryable error.

**Button & icon button.** Neutral rest, raised hover, pressed fill and a separate visible keyboard ring. Icons get an accessible name and tooltip. Record has an explicit state and elapsed time after capture begins.

**Split action.** The leading segment executes the saved action. The chevron opens settings. Give both a separate hit target, focus stop and name. Apply to Clips, Publish and stored sound options.

**Toggles & choices.** Switches expose checked state and visible labels. Radios choose one item. Segments have an accessible group. A verified current value may be read-only. Selection uses a check, thumb or underline along with color.

**Disclosure & menus.** The chevron conveys open or closed. A disclosed header keeps its neutral surface. Menus support arrow navigation, Escape, focus return, and a check next to the selected option.

**Fields & invalid input.** Place labels outside fields. Keep draft values while changing tabs. Count captions against the selected destination limit. Disable Update on air on unchanged text. Show a reason for invalid input and preserve it after an error.

**Numeric controls.** A slider pairs with a signed value and unit. Arrow keys step, Shift steps coarsely and direct value entry is available for precision. Format, frame rate and sample rate render as text when read-only.

**Status & destructive.** Pair words and shape with color. “Queued” follows a successful queue result. “Published” requires publish acknowledgement. “Close audience access” uses a named destructive action. Errors have an explanation and recovery.

**Lists, media & empty.** Use thumbnails with a stable aspect, a primary name and a secondary value. A trailing control owns its own hit area. Empty, loading, unavailable and failed rows each expose the next valid action.

## The dockable panel registry

Thirteen identifiers live in workspace.rs. This inventory follows those identifiers so every launch surface can be tracked through migration. Timeline is reserved.

**Sources.** Device/share list, source settings and add action. Show chosen device, permission, capture readiness and signal loss separately.

**Scenes.** Scene rows and selection. Distinguish the scene being prepared from the source currently on program.

**Audio mixer.** Per-channel mute, fader, meter and level text. Keyboard controls step the value. Silence, mute and a disconnected input have distinct states.

**People.** Guest invitation, connection mode, audience access and guest list. Permission and hosting availability carry an inline reason.

**Set Controls.** Layout thumbnails, source assignment, editable fields, cues and show player. Show the paired orientation selection and when a cue has reached output.

**Shortcuts.** Sections, add/edit, direct sound selection and saved actions. Side rails offer one or two columns. Top and bottom rails use a compact row with horizontal overflow. Edit offers a second row when the operator chooses it.

**Assistant.** Typed, microphone and tool turns, connectivity, activity, logs and Boomin sign-in. Listening, waiting for response and executing a tool must look different.

**Clips.** Buffer enable, duration, save last interval, clip list and file actions. Scope “Saved” to the clip. Disclose storage or capture failures.

**DJ.** Track, transport, seek, level and queue. Disable play with no track, and keep mute and gain separate from play state.

**Sound.** Library, direct trigger and current playback. A stored shortcut targets one sound ID. An unavailable sound opens a repair path.

**Network.** Connection status, destinations and retry. Identify the affected endpoint and preserve its details in compact form.

**Publish.** Account gate, composer, uploads, media picker, destinations, schedule and history. Keep draft and receipt states distinct.

**Timeline.** Registered and excluded from launch panels. Keep its future transport, tracks and playhead out of current launch navigation.

## The canvas and its overlays

An operator can adjust a camera, change guest connection settings or open a draft while watching the same pixels in program. Keep the boundary between desk and program explicit.

**Canvas & controller.** Lay out landscape and portrait from the stage allocation. Anchor the transport above the active rail, paint it as an overlay, then place its inspector above it. Opening, dismissing and switching tools preserves both monitor rectangles and source crops. Only the visible controls intercept input.

**Controller interior.** Keep a fixed title and Close affordance. Use short sections with one label/value row each. Camera owns device, format and corrections. People owns connection mode and access. Output owns orientation, video and audio. A constrained view scrolls its body while actions stay reachable.

**Anchored popovers.** Side, top and bottom docks direct the inspector into the room. Flip or clamp at screen edges. Popovers remain anchored during scroll or dismiss when their anchor leaves view. Escape closes the frontmost layer and returns focus to its opener.

**Workspace edit.** Show four named dock targets in Edit workspace. Drag the panel header or use Move to in its menu. Preview placement before committing. Escape cancels. A committed dock or resize can change the available stage area. Persist edge, order and split ratio.

**Pop out & return.** A detached panel keeps one state owner. Move focus into its window. Returning restores the remembered dock location, controls and draft. Recover an offscreen window when a second display disconnects.

**Horizontal Shortcuts.** Use a single 42 pt toolbar with 32 pt controls and 5 pt vertical padding. Keep section names inline and Edit pinned at the trailing edge. Omit the separate title row. When actions overflow, scroll horizontally and reveal the focused control. Expanded settings float over the stage.

**Private edit & publish.** The Set editor previews a draft in both orientations. Save changes and Show on output are distinct intents. For publishing, Boomin sign-in owns the modal until connected. Restore the same draft on return. Preserve unsaved input when closing or switching windows.

## Adopting the design in Rune

The registry, editor, shortcuts and composer exist today. The colors, new component contracts and pictured arrangements are design proposals. Native runtime verification is a separate release gate.

**1. Name the roles.** theme.rs translates legacy numeric colors and has Orbital-specific behavior. Replace raw-color matching incrementally with named appearance roles. Scope theme lookup to desk rendering. Keep monitor input and GPU output untouched.

**2. Share the frame.** Use panel_frame.rs for surface, header and scroll body, including the toolbar used in compact mode. Centralize action, option, toggle, field, readout, meter, media row, menu item, tab and group style. Keep published command IDs stable.

**3. Port one full path.** Start with Publish → New post → destination selection → review, and the signed-out path. Use the same form and result states when opened from Shortcuts. Then port camera, people, quick-controller pages and private set edit before the remaining registry panels.

**4. Snapshot the room.** Capture all 12 launchable panels at standard, compact and hidden headers. Exercise all four edges and narrow/wide windows. Include long localized names, empty data, missing media, disabled permissions, waiting and error recovery.

**5. Prove monitor stability.** With both orientations visible, record rectangles before opening every quick tool, switch tabs, close, then compare. At a fixed room size require identical bounds. Test a narrow display and a high-DPI display. A deliberate dock change should update the stage once.

**6. Drive it without a mouse.** Tab into a split action and then its settings. Operate radio groups, sliders, an edit draft and a popout. Verify accessible names, checked/expanded values, focus trapping in modals and return focus. Repeat in reduced-motion mode.

**7. Audit output safety.** Use local fixtures and a fake destination. Compare rendered program pixels across desk themes, and check preview, queued and on-air labels against actual engine events. Capture scroll latency and frame times with both monitors active, then compare with the same build and scene before styling.

## Where the room lives

All source paths below are relative to crates/production-runtime/desktop/src in the Producer repository. The mockups use the project’s demonstration footage.

**Room model.** workspace.rs defines PanelId, QuickControl, ShortcutSection, Edge and HeaderMode. PanelId::launch_panels filters the deferred Timeline.

**Room construction.** rune_studio/mod.rs and panels.rs build the room, strips, placement targets, dock split handles, source settings and show controller. monitor.rs handles monitor presentation.

**Style and frames.** rune_studio/theme.rs contains legacy color resolution. panel_frame.rs builds shared header, surface and scroll body. controls.rs and glyphs.rs provide segmented controls and glyph helpers.

**Operators and authoring.** rune_studio/quick_controls.rs, people.rs, mixer.rs, editor.rs, set_library.rs and set_sources.rs own their respective interaction surfaces. settings.rs contains workspace and output settings.

**Publish and voice.** rune_studio/publish.rs, publish_options.rs, publish_history.rs and publish/ build the publishing path. chat.rs, voice.rs and voice/ own assistant interaction, turn history and voice controls.

**Other room surfaces.** rune_studio/network.rs, channels.rs, updates.rs, release_show.rs and timeline.rs cover connectivity, channels, update/show surfaces and reserved Timeline UI. panels.rs builds DJ, sound and clip controls.

**Media and scale.** Both speakers are still frames extracted locally from site/shots/host.mp4 and guest-1.mp4. See site/shots/CREDITS.md for the asset sources. The exported PNGs use 1536 × 968 logical points and the machine’s native backing scale.

**Deliverables.** Graphite.png, Paper.png and Midnight.png show the three proposals. Paper bottom toolbar.png details the compact dock. The [token file](tokens.json) holds their semantic colors, spacing and rail dimensions. This guide specifies behavior to implement and test after choosing a direction.
