// Runs only in the studio browser’s Monkey tab. Observe the media exposed by
// the browser so that only audio associated with the visible contestant is used.
(() => {
  if (window.producerMonkeyPoll || window.top !== window || location.protocol !== 'https:' ||
      !['www.monkey.app', 'monkey.app'].includes(location.hostname)) return;
  const events = [];
  let picture;
  const send = (type, id, data) => {
    const message = { type, id, data };
    if (type === 'video') {
      picture = message;
    } else {
      if (events.length >= 16) events.shift();
      events.push(message);
    }
  };
  // Monkey requests a front-facing camera. An explicit camera picked in the
  // studio takes precedence, including when Monkey supplies its own device ID.
  let preferredCamera, setCameraReady, lastCameraWarning;
  const cameraReady = new Promise(resolve => { setCameraReady = resolve; });
  const devices = navigator.mediaDevices;
  const cameraLabel = label => label?.replace(/\s*\([\da-f]{4}:[\da-f]{4}\)$/i, '').trim().toLowerCase();
  const retryCamera = error => ['OverconstrainedError', 'NotFoundError', 'NotReadableError',
    'AbortError'].includes(error?.name);
  if (devices?.getUserMedia) {
    const capture = devices.getUserMedia.bind(devices);
    const enumerate = devices.enumerateDevices.bind(devices);
    const neutral = constraints => {
      const { deviceId, facingMode, ...retained } = constraints;
      return retained;
    };
    const exactCamera = async name => {
      const matching = (await enumerate()).filter(device => device.kind === 'videoinput' &&
        device.deviceId && cameraLabel(device.label) === name);
      // Use Chromium's native ranking when physical cameras share a label.
      return matching.length === 1 ? matching[0].deviceId : null;
    };
    devices.getUserMedia = async function (constraints) {
      if (!constraints?.video) return capture(constraints);
      if (preferredCamera === undefined) {
        await Promise.race([cameraReady, new Promise(resolve => setTimeout(resolve, 500))]);
      }
      const picked = preferredCamera;
      if (!picked) return capture(constraints);
      const wanted = cameraLabel(picked);
      const video = neutral(constraints.video === true ? {} : constraints.video);
      if (Array.isArray(video.advanced)) video.advanced = video.advanced.map(neutral);
      const selected = await exactCamera(wanted).catch(() => null);
      let stream;
      if (selected) {
        try { stream = await capture({ ...constraints, video: { ...video, deviceId: { exact: selected } } }); }
        catch (error) { if (!retryCamera(error)) throw error; }
      }
      stream ||= await capture({ ...constraints, video });
      let track = stream.getVideoTracks()[0];
      // Device labels can stay hidden until a permitted stream is open.
      if (!selected && track && cameraLabel(track.label) !== wanted) {
        const revealed = await exactCamera(wanted).catch(() => null);
        if (revealed) {
          try {
            const replacement = await capture({ video: { ...video, deviceId: { exact: revealed } } });
            const newTrack = replacement.getVideoTracks()[0];
            if (newTrack) {
              stream.removeTrack(track);
              stream.addTrack(newTrack);
              track.stop();
              track = newTrack;
            }
          } catch (error) {
            if (!retryCamera(error)) {
              stream.getTracks().forEach(active => active.stop());
              throw error;
            }
          }
        }
      }
      if (picked === preferredCamera && track?.label) {
        const warning = cameraLabel(track.label) === wanted ? '' : track.label;
        if (lastCameraWarning !== warning) {
          lastCameraWarning = warning;
          send('camera', 0, warning);
        }
      }
      return stream;
    };
  }
  const peers = new Set();
  if (window.RTCPeerConnection) {
    window.RTCPeerConnection = new Proxy(window.RTCPeerConnection, {
      construct(target, args, constructor) {
        const peer = Reflect.construct(target, args, constructor);
        peers.add(peer);
        peer.addEventListener('connectionstatechange', () => {
          if (['closed', 'failed'].includes(peer.connectionState)) peers.delete(peer);
        });
        return peer;
      }
    });
  }

  const visible = el => !!el && el.getBoundingClientRect().width > 0 &&
    el.getBoundingClientRect().height > 0 && getComputedStyle(el).visibility !== 'hidden';
  const canvas = document.createElement('canvas');
  const paint = canvas.getContext('2d', { alpha: false });
  let current, identity, epoch = 0, staged = false, skipping = false, skipTimer;
  let context, audioTrack, input, processor, silent, lastPulse = 0;
  function buttons(selector) {
    return [...document.querySelectorAll(selector)].filter(visible);
  }
  function enabled(el) {
    return el && !el.matches(':disabled,.disabled,.van-button--disabled,.van-button--loading,[aria-disabled="true"]');
  }
  function startButton() {
    if (!/^\/home\/?$/.test(location.pathname)) return null;
    const starts = buttons('.start-video');
    return starts.length === 1 && enabled(starts[0]) ? starts[0] : null;
  }
  let lobby, starting = 0, quitting = false, quitTimer;
  function updateLobby(r) {
    // During a transition Monkey can leave the home controls in the DOM.
    const searching = buttons('.match-ing,.match-with-user').length > 0;
    const state = r ? 'matched' : searching ? 'searching' : startButton() ? 'ready' : 'pending';
    if (quitting && state === 'ready') {
      clearTimeout(quitTimer);
      quitting = false;
    }
    if (state === 'searching' || r) starting = 0;
    if (starting && performance.now() < starting && !r && !searching) return;
    starting = 0;
    if (quitting || lobby === state) return;
    lobby = state;
    if (!r) send(state, 0, '');
  }
  function nextButton() {
    const controls = [...document.querySelectorAll('.next-btn')].filter(visible);
    return controls.length === 1 && !controls[0].matches(':disabled,[aria-disabled="true"]') ? controls[0] : null;
  }
  function remote() {
    const v = [...document.querySelectorAll('.target-video video')].find(visible);
    const track = v?.srcObject?.getVideoTracks()[0];
    // Some players reuse a media track between calls. Keep the visible match
    // identity inside this page and never send its contents to Producer.
    const info = document.querySelector('.match-user-info');
    const participant = info?.querySelector('.name')?.textContent?.trim() || '';
    return track && track.readyState === 'live' && !track.muted && !v.paused && v.videoWidth
      ? { v, track, participant } : nextButton() ? { participant } : null;
  }
  function stopAudio() {
    if (processor) processor.onaudioprocess = null;
    input?.disconnect();
    processor?.disconnect();
    silent?.disconnect();
    input = processor = silent = audioTrack = undefined;
  }
  function disarm() {
    staged = false;
    stopAudio();
  }
  function refresh() {
    const r = remote();
    if (r?.track !== current || r?.participant !== identity) {
      disarm();
      clearTimeout(skipTimer);
      skipping = false;
      current = r?.track;
      identity = r?.participant;
      epoch = r ? crypto.getRandomValues(new Uint32Array(1))[0] || 1 : 0;
      send(r && !current ? 'noCamera' : 'match', epoch, '');
    }
    return r;
  }
  function bindAudio(r) {
    let tracks = r.v.srcObject.getAudioTracks();
    if (!tracks.length) {
      for (const p of peers) {
        const received = p.getReceivers().map(x => x.track).filter(t => t?.readyState === 'live');
        if (received.some(t => t.id === r.track.id)) {
          tracks = received.filter(t => t.kind === 'audio');
          break;
        }
      }
    }
    const track = tracks.length === 1 ? tracks[0] : undefined;
    if (track === audioTrack && context?.state === 'running') return;
    stopAudio();
    if (!track) return;
    context ||= new AudioContext({sampleRate: 48000});
    if (context.state !== 'running') { context.resume().catch(() => {}); return; }
    if (context.sampleRate !== 48000) return;
    audioTrack = track;
    input = context.createMediaStreamSource(new MediaStream([track]));
    processor = context.createScriptProcessor(2048, 1, 1);
    silent = context.createGain();
    silent.gain.value = 0;
    input.connect(processor).connect(silent).connect(context.destination);
    const id = epoch;
    processor.onaudioprocess = e => {
      const shown = remote();
      if (!staged || epoch !== id || shown?.track !== current || shown?.participant !== identity) return;
      const samples = e.inputBuffer.getChannelData(0);
      const pcm = Int16Array.from(samples, x => Math.round(Math.max(-1, Math.min(1, x)) * 32767));
      send('audio', id, btoa(String.fromCharCode(...new Uint8Array(pcm.buffer))));
    };
  }
  let logoUrl, logoImage;
  function attribution(video, width, height) {
    const logo = document.querySelector('.logo-mask');
    if (!visible(logo)) return;
    const url = getComputedStyle(logo).backgroundImage.match(/^url\(["']?(.*?)["']?\)$/)?.[1];
    if (url && url !== logoUrl) {
      logoUrl = url;
      logoImage = new Image();
      logoImage.crossOrigin = 'anonymous';
      logoImage.src = url;
    }
    const box = logo.getBoundingClientRect();
    const tile = video.getBoundingClientRect();
    const scale = Math.min(width / tile.width, height / tile.height);
    const inset = Math.max(3, Math.round(width * .015));
    if (logoImage?.complete && logoImage.naturalWidth) {
      paint.drawImage(logoImage, inset, height - inset - box.height * scale,
        box.width * scale, box.height * scale);
      return;
    }
    const size = Math.max(12, width * .032);
    paint.save();
    paint.font = 'bold ' + size + 'px sans-serif';
    paint.shadowBlur = 4; paint.shadowColor = 'black'; paint.fillStyle = 'white';
    paint.fillText('monkey.app', inset, height - inset);
    paint.restore();
  }
  function tick() {
    const r = quitting ? null : refresh();
    if (quitting && remote()) return;
    updateLobby(r);
    if (!r || quitting) return;
    if (performance.now() - lastPulse > 250) {
      send('pulse', epoch, '');
      lastPulse = performance.now();
    }
    if (!staged || !r.track) return;
    bindAudio(r);
    const scale = Math.min(1, 960 / Math.max(r.v.videoWidth, r.v.videoHeight));
    const width = Math.max(1, Math.floor(r.v.videoWidth * scale));
    const height = Math.max(1, Math.floor(r.v.videoHeight * scale));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width; canvas.height = height;
    }
    paint.drawImage(r.v, 0, 0, width, height);
    // The site displays this attribution over the video as a separate layer.
    attribution(r.v, width, height);
    send('video', epoch, canvas.toDataURL('image/jpeg', .83).split(',')[1]);
  }
  // A host can also use Monkey's own button in the Monkey tab.
  document.addEventListener('click', event => {
    if (staged && event.target instanceof Element && event.target.closest('.next-btn')) {
      disarm();
      send('match', epoch, '');
    }
  }, true);
  Object.defineProperty(window, 'producerMonkeyPoll', { value(cameraName) {
    if (typeof cameraName === 'string' && cameraName !== preferredCamera) {
      preferredCamera = cameraName;
      lastCameraWarning = undefined;
      setCameraReady();
    }
    try { tick(); } catch {}
    const result = events.splice(0);
    if (picture) result.push(picture);
    picture = undefined;
    return result;
  }});
  Object.defineProperty(window, 'producerMonkeyControl', { value(action, id) {
    if (action === 'quit') {
      if (quitting) return true;
      disarm();
      starting = 0;
      skipping = false;
      clearTimeout(skipTimer);
      current = identity = undefined;
      epoch = 0;
      lobby = undefined;
      quitting = true;
      const quit = buttons('.match-ing .quit-btn').find(enabled);
      const home = () => location.replace('https://www.monkey.app/home');
      if (quit) {
        quitTimer = setTimeout(home, 3000);
        quit.click();
      } else if (!startButton() || remote() || buttons('.match-ing,.match-with-user').length) {
        home();
      }
      return true;
    }
    const r = refresh();
    if (action === 'start') {
      const start = startButton();
      if (!start || r || quitting || starting || buttons('.match-ing,.match-with-user').length) return false;
      lobby = undefined;
      starting = performance.now() + 5000;
      start.click();
      return true;
    }
    if (!r || !epoch || id !== epoch) return false;
    if (action === 'off') { disarm(); return true; }
    if (skipping) return false;
    if (action === 'take') { staged = !!r.track; return staged; }
    if (action !== 'next') return false;
    disarm();
    const button = nextButton();
    if (!button) return false;
    skipping = true;
    skipTimer = setTimeout(() => {
      if (refresh()?.track === r.track && skipping) {
        skipping = false;
        send('skipFailed', id, '');
      }
    }, 6000);
    button.click();
    return true;
  }});
  addEventListener('pagehide', () => {
    clearTimeout(skipTimer); clearTimeout(quitTimer); disarm(); send('match', 0, '');
    context?.close(); peers.clear();
  }, {once:true});
})();
