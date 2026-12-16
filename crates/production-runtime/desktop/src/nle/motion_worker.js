// Bundled Canvas worker. Input is typed data on stdin, never project code.
const fs = require("node:fs");
const { createCanvas } = require("./node_modules/@napi-rs/canvas");
const document = { createElement: () => createCanvas(1, 1) };
function write(bytes) {
  for (let offset = 0; offset < bytes.length;) {
    offset += fs.writeSync(1, bytes, offset, bytes.length - offset);
  }
}
for (const { title, portrait, fps, poses } of JSON.parse(fs.readFileSync(0, "utf8"))) {
  // Keep just one PNG per job. Never share across styles, captions, or views.
  let last, png;
  for (const pose of poses) {
    const speech = title.style.motion.design === "spoken"
      ? spokenPose(title, fps, pose.frame) : null;
    const {frame, ...transform} = pose;
    const key = speech && JSON.stringify([speech.active, speech.appear, speech.key, transform]);
    if (!speech || last !== key) {
      png = paint({ title, portrait, fps, ...pose }, speech);
      last = key;
    }
    const header = Buffer.alloc(4);
    header.writeUInt32BE(png.length);
    write(header);
    write(png);
  }
}
