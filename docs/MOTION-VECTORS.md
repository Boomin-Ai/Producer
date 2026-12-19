# Editable paths and masks in Producer Motion

In a composition, open **Layers → + Layer** and choose **Vector path** or
**Path mask**. A new contour starts as a diamond. Select an anchor with
the arrows, click its coordinates, enter an X and Y separated by a comma,
then click **Apply**. Add an incoming or outgoing handle the same way.
Clear a handle's value to remove it. **Split edge** inserts a point halfway
along the segment following the selection, including the closing segment.
Splitting a cubic preserves its control curve. **Delete point** leaves at
least three anchors.

**Color** fills the path. **Accent** draws the centered stroke with round
joins. Set **Stroke** to zero for fill alone or select **Stroke only**
for an outline. **Path mask** keeps the content inside the contour across
all earlier layers in this composition. **Invert** cuts out the inside.
Layers above a mask draw normally. Use a separate composition to isolate a
masked group. Mask opacity controls the strength of the cut.

## Authoring example

Pass this cue array to the Motion authoring tool. The mask opens from
the center as the underlying curved emblem remains stationary.

```json
[
  {
    "id": "emblem",
    "start": 0,
    "duration": 60,
    "composition": {
      "layers": [
        {
          "id": "leaf",
          "kind": "path",
          "size": 0.24,
          "color": "#168D74",
          "accent": "#F0FFD3",
          "width": 0.045,
          "detail": 0,
          "nodes": [
            {"x": -1, "y": 0.7, "outgoing": [-0.95, -0.6]},
            {"x": 1, "y": -0.7, "incoming": [0.1, -0.5], "outgoing": [0.8, 0.3]},
            {"x": 0, "y": 0.65, "incoming": [0.6, 0.55], "outgoing": [-0.45, 0.8]}
          ]
        },
        {
          "id": "reveal",
          "kind": "mask",
          "detail": 0.08,
          "invert": false,
          "nodes": [
            {"x": 0, "y": -1},
            {"x": 1, "y": 0},
            {"x": 0, "y": 1},
            {"x": -1, "y": 0}
          ],
          "keyframes": [
            {"offset": 0, "size": 0, "easing": "ease"},
            {"offset": 0.7, "size": 0.5}
          ]
        }
      ]
    }
  }
]
```

Each layer has one closed contour of 3–32 nodes. Coordinates and optional
control pairs range from −4 to 4. The layer center is (0, 0), positive Y
points down and one unit equals the layer size times the shorter frame
dimension. Handles use absolute local coordinates. A missing handle falls
on its anchor. Self-intersections use even–odd fill. The renderer keeps
every anchor and flattens cubics into a shared budget of 64 segments.
Very complex curves can show facets when enlarged.

The native fields are `width` for stroke width and `detail` for feather
width, both measured in local units from 0 to 1. Set these explicitly in
compositions because the general layer defaults are both 0.5. Use
`strokeOnly: true` on paths and `invert: true` on masks. Position, size,
angle, opacity, stroke width and feather can be keyframed. Anchor and
handle positions are static. The separate `keyframes.path` animation
option moves a layer along a trajectory and leaves its contour intact.
