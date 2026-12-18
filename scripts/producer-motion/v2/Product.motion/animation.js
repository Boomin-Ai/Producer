function render({props,since,fps,frame}){
  const el=s=>document.querySelector(s);
  const elapsed=since("start");
  const active=props.running && Number.isFinite(elapsed);
  const seconds=Math.max(0,Math.round(props.minutes*60)-(active?Math.floor(elapsed/fps):0));
  el("strong").textContent=props.product;
  el("h1").textContent=props.task;
  el("time").textContent=[Math.floor(seconds/60),seconds%60].map(n=>String(n).padStart(2,"0")).join(":");
  const button=el("button");
  function show(running){
    button.textContent=running?"Pause":"Start focus";
    button.onclick=()=>show(!running);
  }
  show(active);
  button.style.transform="scale("+(1-.055*Math.max(0,1-Math.abs(frame-30)/5))+")";
  document.body.style.setProperty("--accent",props.accent);
  document.body.style.setProperty("--angle",(active?elapsed*6/fps:0)+"deg");
}
