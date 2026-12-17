import {mkdir,writeFile} from "node:fs/promises";
import {resolve} from "node:path";
import {loadPackage,previewHTML} from "./pack.mjs";
import {createRequire} from "node:module";

const require=createRequire(import.meta.url);
const {chromium}=require(require.resolve("playwright-core",{paths:[process.cwd(),import.meta.dirname,resolve(import.meta.dirname,"../../../../discord-test-tools")]}));
const [dir,out,...frames]=process.argv.slice(2);
if (!frames.length) throw Error("Usage: node sample.mjs path.motion outputDirectory 0 20 ...");
const pkg=await loadPackage(dir);
const html=await previewHTML(pkg);
await mkdir(out,{recursive:true});
const browser=await chromium.launch({args:["--disable-gpu"],executablePath:process.env.CHROME_PATH,channel:process.env.CHROME_PATH?undefined:"chrome"});
try {
  const page=await browser.newPage({offline:true});
  page.on("pageerror",e=>console.error(e));
  const origin="https://motion.invalid/";
  await page.route("**/*",route=>route.request().url()===origin
    ? route.fulfill({contentType:"text/html; charset=utf-8",body:html})
    : route.abort());
  await page.goto(origin,{waitUntil:"domcontentloaded"});
  await page.evaluate(()=>window.motion.ready);
  await page.addStyleTag({content:"body{background:transparent}main{height:100vh}footer{display:none}"});
  for (const portrait of [false,true]) {
    await page.setViewportSize(portrait?{width:1080,height:1920}:{width:1920,height:1080});
    for (const n of frames.map(Number)) {
      await page.evaluate(([n,p])=>window.motion.seekFrame(n,p),[n,portrait]);
      const path=resolve(out,(portrait?"portrait-":"landscape-")+n+".png");
      await writeFile(path,await page.screenshot({omitBackground:true}));
      console.log(path);
    }
  }
} finally { await browser.close(); }
