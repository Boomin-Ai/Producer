// No browser clock, network, storage, HTML interpolation, or dynamic code.
// All dimensions are design pixels. Recompose in the narrow orientation.
// All time-varying parts of a spoken caption. The Canvas worker can reuse
// a settled pose without guessing when a word or an animation changes.
function spokenPose(t, fps, frame) {
  const words=(t.style.uppercase?t.text.toUpperCase():t.text).trim().split(/\s+/);
  const points=t.style.motion.beats;
  const beats=points?.length===words.length?points:words.map((_,i)=>i*t.duration/words.length);
  let active=-1;
  for(let i=0;i<beats.length;i++)if(beats[i]<=frame)active=i;
  const ease=z=>1-(1-Math.min(1,Math.max(0,z)))**4;
  const appear=ease((frame+1)/(.16*fps));
  const key=active<0?0:ease((frame-beats[active]+1)/(.112*fps));
  return {words,active,appear,key};
}

function paint({title:t, portrait, fps, frame, x,y,size,alpha,sx,sy,angle,compact=false}, speech) {
  const W=portrait?1080:1920,H=portrait?1920:1080;
  const canvas=document.createElement("canvas");
  canvas.width=compact?W/2:W; canvas.height=compact?H/2:H;
  const g=canvas.getContext("2d",{alpha:true,willReadFrequently:true});
  if(compact) g.scale(.5,.5);
  const s=t.style,m=s.motion, accent=m.accent, ink=t.color;
  const u=frame/fps, end=(t.duration-frame)/fps, pi=Math.PI;
  const clamp=z=>Math.min(1,Math.max(0,z)), ease=z=>1-(1-clamp(z))**4;
  const fade=clamp(end/.26)*clamp((u+.04)/.17);
  function layer(k,fn){g.save();g.globalAlpha*=clamp(k);fn();g.restore();}
  function path(color,width,draw){g.beginPath();draw();g.lineWidth=width;g.strokeStyle=color;g.stroke();}
  function dot(a,b,r,c){g.beginPath();g.arc(a,b,r,0,2*pi);g.fillStyle=c;g.fill();}
  function round(a,b,w,h,r,c){g.beginPath();g.roundRect(a,b,w,h,r);g.fillStyle=c;g.fill();}
  function star(a,b,r,c){
    g.fillStyle=c;g.beginPath();g.moveTo(a,b-r);
    for(let i=1;i<=4;i++)g.quadraticCurveTo(a,b,a+Math.sin(pi*i/2)*r,b-Math.cos(pi*i/2)*r);
    g.fill();
  }
  const copy=s.uppercase?t.text.toUpperCase():t.text;
  const spoken=m.design==="spoken";
  const fs=size*H, font=spoken?'Arial, sans-serif':'"Times New Roman",serif';
  g.textBaseline="alphabetic";g.textAlign="left";
  g.lineJoin="round";g.lineCap="round";
  g.translate(x*W,y*H);
  g.rotate(angle*pi/180);g.scale(sx,sy);
  g.globalAlpha=alpha;
  const maxWidth=W*(spoken?.89:(portrait?.84:.444));
  if(spoken) {
    const {words,active,appear,key}=speech ?? spokenPose(t,fps,frame);
    g.font="bold "+fs+"px "+font;
    const widths=words.map(word=>g.measureText(word).width);
    const space=fs*.36, max=maxWidth-fs*.64;
    let rows=[[]], length=0;
    for(let i=0;i<words.length;i++){
      if(length && length+space+widths[i]>max && rows.length<3){rows.push([]);length=0;}
      rows.at(-1).push(i);length+=widths[i]+space;
    }
    const sizes=rows.map(row=>row.reduce((w,i)=>w+widths[i]+space,0)-space);
    const fit=Math.min(1,max/Math.max(...sizes));
    g.translate(0,fs*.16*(1-appear));g.scale(fit,fit);
    for(let r=0;r<rows.length;r++) {
      const w=sizes[r], cy=(r-(rows.length-1)/2)*fs*1.51;
      let start=-w/2;
      if(t.background)layer(.86,()=>round(start-fs*.33,cy-fs*.69,w+fs*.66,fs*1.38,fs*.25,s.backgroundColor));
      for(const i of rows[r]) {
        const attrs=s.words.find(a=>a.index===i);
        if(i===active){
          layer(.94,()=>round(start-fs*.135,cy-fs*(.46+.10*key),widths[i]+fs*.27,fs*(.92+.2*key),fs*.155,accent));
        }
        const c=accent.slice(1).match(/../g).map(h=>parseInt(h,16));
        g.fillStyle=i===active?(c[0]*.299+c[1]*.587+c[2]*.114>135?"#0B1120":"#ffffff"):(attrs?.color||ink);
        g.font=(attrs?.italic?"italic ":"")+(attrs?.bold===false?"":"bold ")+fs+"px "+font;
        if(!t.background&&i!==active){g.strokeStyle="#000b";g.lineWidth=fs*.084;g.strokeText(words[i],start,cy+fs*.345);}
        g.fillText(words[i],start,cy+fs*.345);
        if(attrs?.underline)g.fillRect(start,cy+fs*.43,widths[i],fs*.04);
        start+=widths[i]+space;
      }
    }
  } else {
    const orbit=m.design==="orbit";
    const lines=copy.split("\n");
    g.font="italic "+fs+"px "+font;
    const width=Math.max(...lines.map(v=>g.measureText(v).width));
    const fit=Math.min(1,maxWidth/width);
    g.scale(fit,fit);
    const a=fs*.56, mid=-fs*(.76+(lines.length-1)*.5), drift=1-ease(u/.85);
    g.globalAlpha*=fade;
    if(t.background)layer(.8,()=>round(-width/2-fs*.18,mid-a,width+fs*.36,-2*mid+a*1.6,fs*.12,s.backgroundColor));
    // A hand-drawn seed head. Each barb has a different release point.
    layer(1,()=>{
      g.translate(0,mid);g.scale(a,a);
      const progress=ease(u/.95);
      if(orbit){
        g.rotate(-.29);
        for(let i=0;i<3;i++){
          const sign=i%2?1:-1, theta=sign*(u*1.85+i*1.4);
          layer(.75,()=>path(i===1?ink:accent,.018,()=>g.ellipse(0,0,1.22+i*.12,.24+i*.1,0,theta-2*pi*progress,theta)));
          dot((1.22+i*.12)*Math.cos(theta),(.24+i*.1)*Math.sin(theta),.053,ink);
        }
        star(0,0,.31,accent);
      } else {
        g.rotate(-.18+.08*Math.sin(2*u));
        path(ink,.023,()=>{g.moveTo(-1.3,.32);g.bezierCurveTo(-.25,.22,.04,-.18,1.12*progress,-.18*progress);});
        for(let i=0;i<15;i++){
          const q=i/15, z=ease((u-q*.28)/.64);
          const b=i%2?-1:1;
          layer(z,()=>{
            g.translate(-.88+q*1.85,.16-.4*q+.033*Math.cos(q*6));
            g.rotate(b*(.83-.53*q)-.16+.11*Math.sin(u*2+i));
            g.scale(z,z);
            g.fillStyle=i%3?accent:ink;
            g.beginPath();g.moveTo(0,0);g.bezierCurveTo(.18,-.11,.39,-.09,.53,0);
            g.quadraticCurveTo(.22,.1,0,0);g.fill();
          });
        }
      }
      for(let i=0;i<11;i++){
        const z=clamp((u-i*.13)/1.9);
        layer(Math.sin(pi*z),()=>star(.76+z*(1.7+i%4),-.11-(.5+i%3*.33)*z+.21*Math.sin(i+z*6),.04+.04*(i%3),i%2?accent:ink));
      }
    });
    for(let l=0;l<lines.length;l++){
      const letters=Array.from(lines[l]), baseline=fs*(.33+(l-(lines.length-1)*.5));
      const start=-g.measureText(lines[l]).width/2;
      let prefix="";
      for(let i=0;i<letters.length;i++){
        const phase=ease((u+.065-.28*i/letters.length)/.65);
        const px=start+g.measureText(prefix).width;
        layer(phase,()=>{
          g.translate(px+(1-phase)*fs*.17,baseline+(1-phase)*fs*.36);
          g.rotate((1-phase)*.13);
          g.fillStyle=ink;
          g.fillText(letters[i],0,0);
        });
        prefix+=letters[i];
      }
    }
    const by=fs*(.63+(lines.length-1)*.5);
    layer(ease((u-.2)/.43),()=>{
      g.translate(0,by+drift*fs*.15);
      const label=(m.label||"").toUpperCase(), sub=fs*.146;
      g.font="600 "+sub+"px Arial,sans-serif";
      g.letterSpacing=(sub*.23)+"px";g.textAlign="center";
      const span=Math.min(maxWidth/fit*.85,g.measureText(label).width);
      if(label){g.fillStyle=ink;g.fillText(label,0,sub*.68,span);}
      for(const sign of [-1,1]){
        const start=sign*(span/2+fs*.11);
        path(accent,Math.max(1.5,fs*.012),()=>{g.moveTo(start,sub*.33);g.lineTo(start+sign*fs*.45*ease((u-.16)/.6),sub*.33);});
      }
    });
  }
  return typeof motionPng === "function" ? motionPng(canvas) : canvas.toBuffer("image/png");
}
