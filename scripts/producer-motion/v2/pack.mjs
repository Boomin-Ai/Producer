import {lstat, readdir, readFile, writeFile} from "node:fs/promises";
import {resolve, join, extname} from "node:path";
import {pathToFileURL} from "node:url";
import {sample} from "./clock.mjs";
import {host, child} from "./runtime.mjs";

const types={".png":"image/png",".jpg":"image/jpeg",".jpeg":"image/jpeg",".webp":"image/webp",
  ".woff2":"font/woff2",".wav":"audio/wav",".mp3":"audio/mpeg",".svg":"image/svg+xml"};
export async function loadPackage(dir) {
  if (!(await lstat(dir)).isDirectory()) throw Error("Expected a local Motion directory");
  async function infoAt(path) {
    try { return await lstat(path); }
    catch (e) { if (e.code!=="ENOENT") throw e; }
  }
  let bytes=0;
  async function file(name,optional=false) {
    const path=join(dir,name);
    const info=await infoAt(path);
    if (!info && optional) return Buffer.alloc(0);
    if (!info?.isFile() || (bytes+=info.size)>64*1024*1024) throw Error("Expected regular files totaling at most 64 MiB: "+name);
    return readFile(path);
  }
  const m=JSON.parse((await file("motion.json")).toString());
  if (typeof m.name!=="string" || !Number.isInteger(m.frames) || m.frames<1 || m.frames>1e7 ||
      !Number.isFinite(m.fps) || m.fps<=0 || m.fps>240 || !Array.isArray(m.markers??[]) ||
      !(m.markers??[]).every(v=>Number.isInteger(v.frame)&&v.frame>=0&&v.frame<m.frames&&typeof v.name==="string")) throw Error("Invalid motion.json");
  const assets={};
  const folder=join(dir,"assets");
  const stat=await infoAt(folder);
  if (stat && !stat.isDirectory()) throw Error("Expected assets directory");
  if (stat) for (const name of (await readdir(folder)).sort()) {
    const mime=types[extname(name).toLowerCase()];
    if (!mime) continue;
    const key="assets/"+name;
    assets[key]="data:"+mime+";base64,"+(await file(key)).toString("base64");
  }
  return {manifest:m,assets,html:String(await file("index.html",true)),
    css:String(await file("styles.css",true)),js:String(await file("animation.js"))};
}
export async function previewHTML(pkg) {
  const literal=value=>JSON.stringify(value).replaceAll("<","\\u003c");
  // Use only opaque-origin frames. No same-origin flag, shell, or file URL.
  const doc=`<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; media-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'"><style>body{margin:0;overflow:hidden}${pkg.css}</style><body>${pkg.html}<script>
${pkg.js.replace(/<\/script/gi,"<\\/script")}
;(${child})(${sample},render,${literal(pkg.assets)},${literal(pkg.manifest)});
</script>`;
  return `<!doctype html><meta charset="utf-8"><title>Producer Motion</title>
<style>body{margin:0;background:#101116;color:white;font:15px system-ui}main{height:calc(100vh - 58px);display:grid;place-items:center;overflow:hidden}iframe{border:0;position:absolute;transform-origin:0 0}footer{display:flex;align-items:center;padding:10px;gap:10px}input{flex:1;min-width:20px;accent-color:#7ddacb}button{font:inherit;color:inherit;background:#333944;border:none;padding:6px 12px;border-radius:5px}output{font:13px monospace}</style>
<main><div style="position:relative"><iframe sandbox="allow-scripts" title="Motion composition" allow="microphone 'none'; camera 'none'; display-capture 'none'"></iframe></div></main>
<footer><button id="run">Play</button><input aria-label="Frame" type="range" min="0" value="0"><output></output><button id="flip">9:16</button></footer>
<script>(${host})(${literal(doc)},${literal(pkg.manifest)});</script>`;
}
if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  await writeFile(process.argv[3],await previewHTML(await loadPackage(process.argv[2])));
}
