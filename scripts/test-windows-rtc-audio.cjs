const {spawn} = require('node:child_process');
const {createInterface} = require('node:readline');
const fs = require('node:fs');
const {chromium} = require(process.env.PLAYWRIGHT_PATH || 'playwright-core');
const delay = ms => new Promise(r => setTimeout(r,ms));

async function main() {
  const [executable, report] = process.argv.slice(2);
  const browser = await chromium.launch({channel:process.env.PRODUCER_TEST_BROWSER || 'chrome',headless:true,args:['--autoplay-policy=no-user-gesture-required','--mute-audio']});
  const peer = spawn(executable,['--rehearsal','--lan'],{windowsHide:true});
  const events = [];
  const send = command => peer.stdin.write(JSON.stringify(command)+'\n');
  createInterface({input:peer.stdout}).on('line', line => events.push(JSON.parse(line)));
  let buffer = Buffer.alloc(0), samples = [];
  peer.stderr.on('data',chunk => {
    buffer = Buffer.concat([buffer,chunk]);
    while(buffer.length) {
      const kind = String.fromCharCode(buffer[0]);
      let size = kind === 'A' ? 961 : 1;
      if ('WT'.includes(kind)) {
        if(buffer.length<5) return;
        size=5+buffer.readUInt16LE(1)*buffer.readUInt16LE(3)*(kind==='W'?4:1.5);
      }
      if(buffer.length<size) return;
      if(kind==='A') {
        for(let i=1;i<size;i+=2) samples.push(buffer.readInt16LE(i)/32768);
        if(samples.length>96000) samples=samples.slice(-48000);
      }
      buffer=buffer.subarray(size);
    }
  });
  function level(hz) {
    const n=Math.min(samples.length,48000);
    if(!n) return -120;
    let x=0,y=0;
    for(let i=0;i<n;i++) {
      const phase=2*Math.PI*hz*i/48000, v=samples[samples.length-n+i];
      x+=v*Math.cos(phase);y+=v*Math.sin(phase);
    }
    return Math.max(-120,20*Math.log10(2*Math.hypot(x,y)/n));
  }
  try {
    send({offer:true});
    for(let i=0;!events.some(e=>e.description)&&i<200;i++) await delay(100);
    const offer=events.find(e=>e.description)?.description;
    if(!offer) throw Error('Windows helper did not produce a protocol offer: '+JSON.stringify(events.filter(e=>e.reason)));
    const page=await browser.newPage();
    const {guestPage}=await import('../crates/production-runtime/rtc-signaling/guest-page.mjs');
    await page.route('http://localhost:18473/**', async route=>{
      const req=route.request();
      if(req.url().endsWith('/offer')) return route.fulfill({json:offer});
      if(req.url().endsWith('/answer')) {
        send({description:req.postDataJSON()});
        return route.fulfill({json:{ok:true}});
      }
      return route.fulfill({contentType:'text/html',body:guestPage});
    });
    await page.addInitScript(()=>{
      navigator.mediaDevices.getUserMedia=async ()=>{
        const ctx=new AudioContext({sampleRate:48000});await ctx.resume();
        const osc=ctx.createOscillator(),dest=ctx.createMediaStreamDestination();
        osc.frequency.value=913;osc.connect(dest);osc.start();
        const canvas=document.createElement('canvas');canvas.width=160;canvas.height=90;
        const g=canvas.getContext('2d');setInterval(()=>{g.fillStyle='blue';g.fillRect(0,0,160,90)},100);
        const analysis=ctx.createAnalyser();analysis.fftSize=8192;analysis.smoothingTimeConstant=0;
        window.audio={ctx,analysis,osc,dest};
        return new MediaStream([...dest.stream.getAudioTracks(),...canvas.captureStream(10).getVideoTracks()]);
      };
    });
    await page.goto('http://localhost:18473/r/test#'+'a'.repeat(64));
    await page.locator('input').fill('Audio check');
    await page.locator('form button').click();
    await page.waitForFunction(()=>document.querySelector('#program').srcObject?.getAudioTracks().length>0);
    await page.evaluate(()=>{
      const {ctx,analysis}=window.audio;
      const source=ctx.createMediaStreamSource(document.querySelector('#program').srcObject);
      source.connect(analysis);window.audio.source=source;
    });
    const stageImage=await page.evaluate(()=>{
      const canvas=document.createElement('canvas');
      canvas.width=1920;canvas.height=1080;
      const ctx=canvas.getContext('2d');
      ctx.fillStyle='#12305c';ctx.fillRect(0,0,1920,1080);
      ctx.fillStyle='white';ctx.font='64px sans-serif';ctx.fillText('Producer 1080p return',96,144);
      return canvas.toDataURL('image/jpeg').split(',')[1];
    });
    send({frame:stageImage});
    await page.waitForFunction(()=>{
      const player=document.querySelector('#program');
      return player.videoWidth===1920 && player.videoHeight===1080;
    });
    const readings=[];
    for(const enabled of [true,false,true]) {
      send({microphone:enabled});
      await page.evaluate(enabled=>window.audio.dest.stream.getAudioTracks()[0].enabled=enabled,enabled);
      await delay(4000);
      const browserDb=await page.evaluate(()=>{
        const {ctx,analysis}=window.audio, a=new Float32Array(analysis.frequencyBinCount);
        analysis.getFloatFrequencyData(a);
        const i=Math.round(541*analysis.fftSize/ctx.sampleRate);
        return Math.max(-120,...a.slice(i-1,i+2));
      });
      const windowsDb=level(913);
      readings.push({enabled,browserDb,windowsDb,passed:enabled?browserDb>-50&&windowsDb>-50:browserDb< -65&&windowsDb< -65});
    }
    await page.screenshot({path:report.replace(/\.json$/,'-guest.png')});
    const result={protocol:offer.protocol,decodedGuestSize:[1920,1080],windowsToneHz:541,chromeToneHz:913,readings};
    fs.writeFileSync(report,JSON.stringify(result,null,2));console.log(result);
    if(!readings.every(r=>r.passed)) throw Error('Bidirectional audio check failed');
  } finally {peer.kill(); await browser.close();}
}
main().catch(e=>{console.error(e);process.exitCode=1;});
