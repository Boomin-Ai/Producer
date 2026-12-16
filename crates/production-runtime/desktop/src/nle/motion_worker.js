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

// Windows Motion tiles have large transparent areas. Use lossless RGBA
// scanlines and fast deflate instead of spending preview time filtering
// transparent pixels. Retain Canvas for older runtimes and dense artwork.
function motionPng(canvas) {
  if (process.platform !== "win32") return canvas.toBuffer("image/png");
  const z = require("node:zlib");
  if (!z.crc32) return canvas.toBuffer("image/png");
  const {width:w,height:h} = canvas;
  const rgba = canvas.getContext("2d").getImageData(0,0,w,h).data;
  const src = Buffer.from(rgba.buffer,rgba.byteOffset,rgba.byteLength);
  const stride = w*4;
  const rows = Buffer.alloc((stride+1)*h);
  for (let y=0;y<h;y++) {
    src.copy(rows, y*(stride+1)+1, y*stride, (y+1)*stride);
  }
  function chunk(type,data) {
    const block = Buffer.alloc(12+data.length);
    block.writeUInt32BE(data.length);
    block.write(type,4,4,"ascii");
    data.copy(block,8);
    block.writeUInt32BE(z.crc32(block.subarray(4,8+data.length)),8+data.length);
    return block;
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(w);
  header.writeUInt32BE(h,4);
  header[8]=8;
  header[9]=6;
  const compressed = z.deflateSync(rows,{level:1});
  if (compressed.length > 1499900) return canvas.toBuffer("image/png");
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a","hex"), chunk("IHDR",header),
    chunk("IDAT",compressed),chunk("IEND",Buffer.alloc(0))
  ]);
}
