// This function runs in Chrome. Studio signaling is supplied by the test driver.
export async function startGuest(configuration) {
  const canvas = document.createElement("canvas");
  canvas.width = 320;
  canvas.height = 180;
  const ctx = canvas.getContext("2d");
  let tick = 0;
  const draw = () => {
    ctx.fillStyle = tick++ % 30 < 15 ? "#d94040" : "#21b771";
    ctx.fillRect(0, 0, 320, 180);
    ctx.fillStyle = "white";
    ctx.fillText(String(tick), 20, 40);
    const stamp = Date.now();
    for(let i=0;i<24;i++){
      ctx.fillStyle=stamp & (1<<i) ? "white":"black";
      ctx.fillRect(i*10,0,10,14);
    }
  };
  draw();
  const timer = setInterval(draw, 100);
  const audio = new AudioContext();
  await audio.resume();
  const osc = audio.createOscillator(),
    dest = audio.createMediaStreamDestination();
  osc.frequency.value = configuration.toneHz ?? 440;
  osc.connect(dest);
  osc.start();
  const pc = new RTCPeerConnection(configuration);
  const video = document.createElement("video");
  video.autoplay = true;
  document.body.replaceChildren();
  for (const [name, element] of [["Guest camera",canvas],["Producer program return",video]]) {
    const label=document.createElement("h2"); label.textContent=name;
    document.body.append(label,element);
  }
  video.muted = true;
  const analyzer = audio.createAnalyser();
  const silent = audio.createGain();
  silent.gain.value = 0;
  analyzer.connect(silent).connect(audio.destination);
  const playback = document.createElement("audio");
  playback.autoplay = true;
  document.body.append(playback);
  pc.ontrack = ({ track }) => {
    const stream = new MediaStream([track]);
    if (track.kind === "audio") {
      playback.srcObject = stream;
      playback.play().catch(() => {});
      window.returnAudio = audio.createMediaStreamSource(stream);
      window.returnAudio.connect(analyzer);
    } else {
      video.srcObject = stream;
      video.play().catch(() => {});
    }
  };
  pc.addTrack(canvas.captureStream(10).getVideoTracks()[0]);
  pc.addTrack(dest.stream.getAudioTracks()[0]);
  await pc.setLocalDescription(await pc.createOffer());
  for (let i = 0; i < 100 && pc.iceGatheringState !== "complete"; i++)
    await new Promise((r) => setTimeout(r, 100));
  globalThis.guest = { pc, video, analyzer, audio, canvas, timer };
  return pc.localDescription.toJSON();
}

export async function sampleGuest() {
  const { pc, analyzer, audio, video } = globalThis.guest;
  const data = new Uint8Array(analyzer.frequencyBinCount);
  analyzer.getByteFrequencyData(data);
  const peak = data.indexOf(Math.max(...data));
  const stats = {
    state: pc.connectionState,
    frames: 0,
    packets: 0,
    width: video.videoWidth,
    audioState: audio.state,
    peak: Math.max(...data),
    toneHz: Math.round((peak * audio.sampleRate) / analyzer.fftSize),
  };
  if(video.videoWidth===640) {
    const probe=document.createElement("canvas"); probe.width=640; probe.height=360;
    const ctx=probe.getContext("2d"); ctx.drawImage(video,0,0);
    const read=y=>{const row=ctx.getImageData(0,y,240,1).data;let stamp=0;
      for(let i=0;i<24;i++) if(row[(i*10+5)*4]>128) stamp+=2**i;
      return stamp;
    };
    stats.guestMark=read(336);stats.hostMark=read(350);
    stats.sampledMs=Date.now();
    stats.roundTripFrameAgeMs=(stats.sampledMs-stats.guestMark)&0xffffff;
  }
  const power=new Float32Array(analyzer.frequencyBinCount);analyzer.getFloatFrequencyData(power);
  stats.tonesDb={};
  for(const hz of [440,660,1000]) {
    const bin=Math.round(hz*analyzer.fftSize/audio.sampleRate);
    stats.tonesDb[hz]=Math.max(-140,...power.slice(bin-1,bin+2));
  }
  const report = await pc.getStats();
  for (const item of report.values()) {
    if (item.type === "transport" && item.selectedCandidatePairId) {
      const pair = report.get(item.selectedCandidatePairId);
      const local = report.get(pair?.localCandidateId);
      stats.candidateType = local?.candidateType;
      stats.relayProtocol = local?.relayProtocol;
      stats.networkRttMs=pair?.currentRoundTripTime*1000;
    }
    if (item.type === "inbound-rtp" && item.kind === "video")
      stats.frames = item.framesDecoded || 0;
    if (item.type === "inbound-rtp" && item.kind === "audio") {
      stats.packets = item.packetsReceived || 0;
      stats.energy = item.totalAudioEnergy;
    }
  }
  return stats;
}
