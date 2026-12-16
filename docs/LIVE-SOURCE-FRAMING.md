# Framing a source in Live program

Select **Live program** in the Monitor. Click a camera, screen share, guest or video in the picture to show its handles. When sources overlap, use the source name or **Next** in the Monitor header to cycle through them.

If a camera is green in the input list but the picture is empty, open **Set Controls → Sources → Host** and check which camera the layout uses. You can reconnect the assigned device or select a connected input. Changing the Host assignment affects all layouts that share that role. Framing changes apply only to the selected placement.

**Changes are visible on Program while you drag.** Any active stream, recording or virtual camera receiving Program can see the framing change. Only the operator sees the handles and guides. The padlock disables direct editing in both views.

| Action | Control |
| --- | --- |
| Move | Drag inside the picture. The frame snaps to the output edges and center. Hold Command to bypass snapping. |
| Nudge | With the picture selected and focused, press an arrow for one output pixel or Shift + arrow for ten. |
| Resize | Drag a corner to keep proportions. Hold Shift for free resizing. Drag an edge to adjust one dimension. |
| Crop | Hold Option as you grab an edge or corner, or turn on **Crop**. In Crop mode, drag inside to pan the visible portion. |
| Rotate | Drag the round handle at the top. Hold Shift to use 45° steps. |
| Round corners | Drag **Radius**. The number is in output pixels. |
| Fit | Show the full source at its original aspect ratio with Command + F or **Fit**. |
| Fill | Cover the output with a centered crop using **Fill**. |
| Stretch | Use Command + S with the source focused to stretch it to both output edges. |
| Center | Use Command + D or **Center** to move the frame without changing its size. |
| Cancel | Press Escape during a drag to restore the previous framing. Press Escape again to deselect. |
| Reset | Restore the current source to its authored position, crop, rotation and corner radius with **Reset** or Command + R. |

Each placement is saved on release in the studio, separately for each scene, layout, input and output orientation. A duplicate scene starts with a copy of its framing. Timeline clips and the shared Set stay independent.

Only drawn video layers have handles. A graphic or a shader that samples a camera directly has no separate picture rectangle to select. For Sets that composite their layers through a final shader, edited video appears above that shader and beneath global cues. Reset returns the layer to the original composition.
