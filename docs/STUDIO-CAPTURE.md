# Capture studio on macOS Dev

Open a file-based edit, switch the monitor to Timeline preview, then open the project name menu by Export and choose **Capture studio…**. Select a clip first to show its Inspector. A still renders the playhead at 3×. Studio scrub and Timeline scrub render up to the next three seconds at 2×, ending at the last frame. Finder reveals the finished file in **Movies / Producer Captures**. Import it as ordinary media and keyframe position and scale to move into a detail.

The app snapshots your active edit, media links and desk into a temporary room. A separate offscreen process lays out the native controls at the chosen point dimensions and rasterizes the text and geometry at the requested density. It never starts Program or records devices. Source video and filmstrips have their own resolution limits. A still or movie captures a fresh view of the document. Transient popovers, pointer movement, live devices, show runs, audio and arbitrary operator actions are outside this path.

## Script a scrub

Use the executable in the Dev bundle alongside its bundled ffmpeg. The input room must contain room.json and Editorial/current.json with online linked media. For example, to seek backwards from timeline frame 257 to frame 104 over 52 output frames, save this as rewind.json.

```json
{"panel":"timeline","width":1440,"height":330,"scale":3,"start":257,"end":104,"frames":52}
```

```sh
"$PRODUCER" studio-capture "$ROOM" rewind.json rewind.mp4
```

- Use studio, monitor, assets, inspector or timeline for panel. Optional select takes a clip ID.
- Width and height are points. Scale is an integer from 1 through 4. The result needs even dimensions, at most 8192 pixels per side and 20 million total pixels.
- Frame numbers are zero-based and inclusive. Both endpoints must be inside the edit. Use one output frame with equal endpoints for a PNG. Use 2 to 18000 frames for an MP4 at the edit rate. Set frames to the endpoint distance plus one to visit every source frame. The destination must be new.
- Studio and monitor wait for both 1080p preview surfaces at each requested seek. The other panels use the same session playhead without decoding unnecessary monitor frames. Rendering runs offline. The output log maps every encoded frame to a timeline frame.
- Keyframes and clips in the source edit remain editable. To update captured pixels after an edit, render another pass and replace the movie.
