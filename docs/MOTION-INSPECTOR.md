# Editing motion in the Dev Inspector

Select a timeline item and pause the playhead inside it. Changes use the same title or transform operations as CLI edits. A committed change takes one undo step.

## Native shapes and recipes

1. Open Layers and select a numbered layer. The active ID is shown beneath the layer tools. Recipe layers are independent.
2. Drag a parameter label, click its number to type a value, or double-click the label to reset. Press Return to commit a number or Escape to cancel. Enter 50 for a normalized position of 0.5. Angles use degrees and speed uses the units on the layer.
3. Click either color to enter a six-digit hex value. Swap changes the shape and retains its ID, colors and curves. A curve marked inactive becomes visible in the render again after switching back to a shape that uses it.
4. Open Layout to rename the composition, choose a variation seed or place the entire composition. Portrait can offset the shared landscape motion. Link to landscape removes the portrait override.

## Keys on titles and layers

Click the hollow diamond to add a key. At a different frame, changing that property adds a point. Use the arrows to jump between points. The filled diamond removes the current key. Removing the final key keeps its value.

At a key, use the one-frame controls or click Frame and enter an exact **local** frame, starting at zero. The last valid frame is duration minus one. Two properties can share a time. Two keys on one property cannot. The moved key keeps its easing. Curve edits the segment between successive points. Each layer and each title accepts up to 64 keys across its properties.

## Text and media

Text color accepts a hex value for all text or the selected word. Background color appears when the background is on. Brush accents on supported motion text also accept hex. Portrait placement and size share the animation curve with landscape. For a video clip, use its transform controls and enable Lane to drag clip keys on the timeline.

## Browser content

A converted native title or shape has the corresponding controls above. A rendered Web composition exposes placement, scale and shared opacity. Its original scale is 100 percent. Portrait can use separate placement and scale. Changing browser content internally requires editing and rendering its source package.
