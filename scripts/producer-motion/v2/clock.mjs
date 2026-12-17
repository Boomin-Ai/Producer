// Project clips use end-exclusive ranges and integral frame positions. Nesting
// applies each parent's trims and speed before sampling its child.
export function sample(frame, fps, markers = []) {
  if (!Number.isSafeInteger(frame) || !(fps > 0 && Number.isFinite(fps))) throw Error("Invalid timeline position");
  function clock({start=0,frames,offset=0,rate=1,loop=0}={}) {
    if (![start,offset,loop].every(Number.isSafeInteger) || loop < 0 || !Number.isFinite(rate) ||
        !(frames === undefined || Number.isSafeInteger(frames) && frames > 0)) throw Error("Invalid clip timing");
    let local = offset + Math.floor((frame-start)*rate);
    if (loop) local = ((local%loop)+loop)%loop;
    const child = sample(local,fps,markers);
    child.active = state.active && frame >= start && (frames === undefined || frame-start < frames);
    return child;
  }
  const state = {frame,fps,time:frame/fps,active:true,markers,clock,
    since(name) {
      let delta = Infinity;
      for (const m of markers) if (m.name===name && m.frame<=frame) delta=Math.min(delta,frame-m.frame);
      return delta;
    }};
  return state;
}
