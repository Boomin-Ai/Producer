// Both functions are serialized inline so a package can preview offline.
export function child(sample,render,assets,manifest) {
  addEventListener("message", async ({source,data})=>{
    if (source!==parent || data?.type!=="seek") return;
    const {frame,portrait,props,id}=data;
    try {
      const width=portrait?1080:1920, height=portrait?1920:1080;
      const state=sample(frame,manifest.fps,manifest.markers);
      await render({...state,width,height,portrait,props:{...manifest.props,...props},
        asset(name) {
          if (!Object.hasOwn(assets,name)) throw Error("Missing asset "+name);
          return assets[name];
        }});
      for (const animation of document.getAnimations()) {
        animation.pause();
        animation.currentTime=state.time*1000;
      }
      await document.fonts.ready;
      await Promise.all(Array.from(document.images).filter(i=>i.currentSrc||i.src).map(i=>i.decode()));
      parent.postMessage({type:"drawn",id,frame},"*");
    } catch(e) {
      parent.postMessage({type:"drawn",id,error:String(e)},"*");
    }
  });
  parent.postMessage({type:"ready"},"*");
}

export function host(doc,manifest) {
  const el=s=>document.querySelector(s);
  const player=el("iframe"), box=player.parentElement, range=el("input"), run=el("#run"), flip=el("#flip");
  let portrait=false, frame=0, id=0, playing=false, latest=0, pending, generation=0;
  range.max=manifest.frames-1;
  document.title=manifest.name;
  function fit(){
    const {clientWidth:w,clientHeight:h}=el("main");
    const width=portrait?1080:1920, height=portrait?1920:1080;
    const scale=Math.min(w/width,h/height);
    player.width=width;
    player.height=height;
    box.style.width=width*scale+"px";
    box.style.height=height*scale+"px";
    player.style.transform="scale("+scale+")";
    flip.textContent=portrait?"16:9":"9:16";
  }
  addEventListener("resize",fit);
  function wait(id) {
    return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(Error("Motion timed out")),10000);
      pending={id,finish(data){
        clearTimeout(timer);
        if (data.error) reject(Error(data.error)); else resolve(data.frame);
      }};
    });
  }
  addEventListener("message",({source,data})=>{
    if (source!==player.contentWindow || !pending) return;
    if (pending.id===0?data?.type==="ready":data?.type==="drawn"&&pending.id===data.id) {
      pending.finish(data);
      pending=null;
    }
  });
  let queue=wait(0);
  player.srcdoc=doc;
  const overrides=Object.create(null);
  const fields=Object.entries(manifest.props??{}).filter(([,v])=>["boolean","string","number"].includes(typeof v));
  if(fields.length){
    const panel=document.createElement("dialog"), toggle=document.createElement("button");
    panel.style.cssText="background:#16181b;color:white;border:1px solid #41434a;border-radius:12px;max-height:75vh";
    toggle.textContent="Properties";
    el("footer").append(toggle);
    document.body.append(panel);
    toggle.onclick=()=>{stop();panel.showModal();};
    for(const [key,value] of fields){
      const label=document.createElement("label"), field=document.createElement("input");
      label.textContent=key;
      label.style.cssText="display:flex;gap:16px;align-items:center;margin-bottom:12px";
      field.type=typeof value==="boolean"?"checkbox":typeof value==="number"?"number":/^#[a-f0-9]{6}$/i.test(value)?"color":"text";
      field.step="any";
      field.checked=value===true;
      field.value=String(value);
      field.onchange=()=>{
        if(field.type==="number"&&!Number.isFinite(field.valueAsNumber))return;
        overrides[key]=field.type==="checkbox"?field.checked:field.type==="number"?field.valueAsNumber:field.value;
        seekFrame(frame,portrait);
      };
      label.append(field);
      panel.append(label);
    }
    const close=document.createElement("button");
    close.textContent="Done";
    close.onclick=()=>panel.close();
    panel.append(close);
  }
  function seekFrame(n,vertical=false,props={}) {
    if (!Number.isInteger(n)||n<0||n>=manifest.frames) return Promise.reject(RangeError("Invalid frame"));
    const result=queue.then(async ()=>{
      if (portrait!==vertical||!id) { portrait=vertical; fit(); }
      const done=wait(++id);
      player.contentWindow.postMessage({type:"seek",id,frame:n,portrait,props:{...overrides,...props}},"*");
      await done;
      frame=n;
      range.value=n;
      el("output").textContent=(n/manifest.fps).toFixed(2)+"s";
      return n;
    });
    queue=result.catch(e=>{stop();el("output").textContent=e.message;});
    return result;
  }
  function stop(){ playing=false; generation++; run.textContent="Play"; }
  function play(){
    if (playing) return stop();
    playing=true;
    run.textContent="Pause";
    const token=++generation, first=frame===manifest.frames-1?0:frame;
    const start=performance.now();
    async function tick(){
      if (token!==generation) return;
      const n=Math.min(manifest.frames-1,first+Math.floor((performance.now()-start)*manifest.fps/1000));
      if (n!==frame) await seekFrame(n,portrait);
      if (token!==generation) return;
      if (n===manifest.frames-1) stop();
      else requestAnimationFrame(tick);
    }
    tick();
  }
  range.oninput=()=>{
    stop();
    const n=Number(range.value), token=++latest;
    requestAnimationFrame(()=>{ if (token===latest) seekFrame(n,portrait); });
  };
  flip.onclick=()=>{stop();seekFrame(frame,!portrait);};
  run.onclick=play;
  window.motion={seekFrame,play,pause:stop,manifest,ready:seekFrame(0)};
}
