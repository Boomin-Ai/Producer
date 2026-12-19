# Learn from an existing edit

Run these commands in the repo with Node. On Apple silicon the installed CLI is also available at /Applications/Producer.app/Contents/Resources/ProducerMotion/author/producer.

    node scripts/producer.mjs reference list
    node scripts/producer.mjs reference hot-wax vermilion
    node scripts/producer.mjs reference pulse > rhythm.json
    node scripts/producer.mjs reference resonance > stage.json
    node scripts/producer.mjs set --scene stage.json NewHall

Use producer_reference in either MCP server. Pass {} for the catalog, {"name":"undertow","cue":"east"} for a single composition or {"name":"undertow-live"} for the complete live design. Select one cue at a time for small context windows. Names are allowlisted. No project is opened by this tool.

The timeline entries contain the original native composition layers and timing, plus a list of cuts with anonymous, one-based source slots. Repeated slots mean the same asset. Times are frames at the supplied fps. Map slots to your own media and append the motion array to a producer.author/1 plan. Preserve timing or shift start to place a cue. Rename colliding IDs. Preview before applying to a new draft. These studies omit footage, music, voices, transcripts and standalone titles.

| Timeline | Study |
| --- | --- |
| hot-wax | Layered paper and record graphics |
| pulse | Fast cuts and shutters |
| undertow | Independent underwater movement |
| in-flow | Product focus rings |
| the-machine | Mechanical choreography |
| stop-scrolling | Hook timing and shot changes |
| observatory | Orbital composition |

Resonance and Undertow Live use the two native worlds. In Flow Live, The Machine Live and Stop Scrolling Live adapt timeline compositions into reusable show graphics. Use the returned authorSet JSON as a starting design. The device benchmark and set-check commands require Dev.
