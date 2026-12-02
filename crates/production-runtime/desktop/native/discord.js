(() => {
  if (location.origin !== 'https://discord.com' || globalThis.__producerDiscordGuests) return;

  const roomPattern = /^\/channels\/\d{16,22}\/\d{16,22}(?:\/|$)/;
  const userIdPattern = /^\d{16,22}$/;
  const tileSelector = '[data-call-tile], [data-selenium-video-tile]';
  const identitySelector = '[data-selenium-video-tile], [data-user-id], [data-participant-id]';
  const displayNameSelector = '[data-display-name], [class*="overlayTitle"], [class*="nameTag"], ' +
    '[class*="participantName"], [class*="displayName"], [class*="nickname"]';
  const rosterNameSelector = '[class*="username"], [class*="name_"]';
  const knownAudio = new Set();
  const peers = new Set();
  const trackStreams = new WeakMap();
  const guestsByUser = new Map();
  let guestsByTrack = new WeakMap();
  const videoFeeds = new Map();
  const frameGrace = 3000;
  const audioBlockFrames = 1024;
  const framesPerMillisecond = 48;
  const captures = new Map();
  const started = crypto.randomUUID();
  let nextId = 0;
  let room;
  let roster = [];
  let scannedAt = -Infinity;
  let context;
  let canvas;
  let captureDeadline;

  // Some calls play inbound audio through off-DOM audio elements. Remember
  // those players without keeping them or their streams alive.
  const sources = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'srcObject');
  if (sources?.configurable && sources.set) {
    const observed = new WeakSet();
    Object.defineProperty(HTMLMediaElement.prototype, 'srcObject', {
      ...sources,
      set(value) {
        sources.set.call(this, value);
        if (this instanceof HTMLAudioElement && value && !observed.has(this)) {
          observed.add(this);
          knownAudio.add(new WeakRef(this));
        }
      }
    });
  }
  if (globalThis.RTCPeerConnection) {
    globalThis.RTCPeerConnection = new Proxy(globalThis.RTCPeerConnection, {
      construct(target, args, constructor) {
        const peer = Reflect.construct(target, args, constructor);
        peers.add(new WeakRef(peer));
        peer.addEventListener('track', event => trackStreams.set(event.track, event.streams));
        return peer;
      }
    });
  }

  function videoTrack(video) {
    return video.srcObject?.getVideoTracks?.().find(track => track.readyState === 'live' && track.enabled);
  }

  function cameraReady(video) {
    return video.isConnected && video.videoWidth && !video.paused &&
      video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && video.getClientRects().length;
  }

  function cleanName(value) {
    return value?.trim().replace(/\s+/g, ' ').slice(0, 64) || '';
  }

  function label(value) {
    const name = cleanName(value);
    return name && !/^(video|camera|microphone|mute|unmute|screen share|user actions|more options|avatar|profile)(\b|$)/i.test(name)
      ? name : '';
  }

  function nameFrom(element) {
    return cleanName(element?.getAttribute('data-display-name') || element?.textContent);
  }

  function linkedName(element) {
    const id = element.getAttribute('aria-labelledby');
    return id ? nameFrom(document.getElementById(id)) : '';
  }

  function userId(element) {
    if (!element) return null;
    for (const key of ['data-user-id', 'data-participant-id', 'data-selenium-video-tile']) {
      const value = element.getAttribute(key);
      if (value && userIdPattern.test(value)) return value;
      // Discord also labels some media with a room/user stream key.
      const streamUser = value?.match(/^(?:guild:\d+:\d+|call:\d+):(\d{16,22})$/)?.[1];
      if (streamUser) return streamUser;
    }
    return null;
  }

  function callTile(video) {
    const tile = video.closest(tileSelector);
    let card = video;
    let display = linkedName(video);
    let fallback = label(video.getAttribute('aria-label'));
    let user = userId(tile) || userId(video);
    for (let node = video.parentElement, depth = 0; node && depth < 8; node = node.parentElement, depth++) {
      if (node.querySelectorAll('video').length !== 1) break;
      card = node;
      const avatar = node.querySelector('img[src*="/avatars/"], img[src*="/guilds/"][src*="/users/"]');
      user ||= userId(node) || userId(node.querySelector(identitySelector)) ||
        avatar?.getAttribute('src')?.match(/\/(?:avatars|users)\/(\d{16,22})\//)?.[1];
      display ||= nameFrom(node.querySelector(displayNameSelector)) || linkedName(node);
      fallback ||= label(node.querySelector('[class*="username"]')?.textContent) ||
        label(node.getAttribute('aria-label')) || label(avatar?.getAttribute('alt'));
      if (node === tile || !tile && node.matches(identitySelector)) break;
    }
    return { card, user, display, fallback, hovered: (tile || card).matches(':hover') };
  }

  function rosterName(user) {
    if (!user) return '';
    const rows = new Set(document.querySelectorAll(
      `[data-list-item-id$="___${user}"], [data-list-item-id$="-${user}"], [data-user-id="${user}"]`
    ));
    for (const avatar of document.querySelectorAll(
      `img[src*="/avatars/${user}/"], img[src*="/users/${user}/"], [style*="/avatars/${user}/"], [style*="/users/${user}/"]`
    )) {
      const row = avatar.closest('[class*="voiceUser"], [class*="voiceParticipant"], [role="listitem"]');
      if (row) rows.add(row);
    }
    for (const row of rows) {
      if (row.closest(tileSelector) || row.querySelector('video')) continue;
      const display = row.matches(displayNameSelector) ? row : row.querySelector(displayNameSelector);
      const name = nameFrom(display) || linkedName(row) || nameFrom(row.querySelector(rosterNameSelector));
      if (name) return name;
    }
    return '';
  }

  function guestFor(track, user) {
    // A hover update can hide the tile's identity for a scan. A reused track
    // with a different known owner gets that owner's record.
    const previous = guestsByTrack.get(track);
    const sameOwner = !user || !previous?.user || previous.user === user;
    const guest = (user && guestsByUser.get(user)) || (sameOwner && previous) ||
      { id: ++nextId, user, name: '', nameRank: 0, idleLabel: null };
    if (user && !guest.user) guest.user = user;
    if (guest.user) guestsByUser.set(guest.user, guest);
    guestsByTrack.set(track, guest);
    return guest;
  }

  function rememberName(guest, { display, fallback, hovered }) {
    const listed = rosterName(guest.user);
    if (!hovered) guest.idleLabel = fallback;
    const hoverCaption = hovered ? display : '';
    const hoverLabel = hovered && guest.idleLabel !== null && fallback !== guest.idleLabel ? fallback : '';
    const name = hoverCaption || hoverLabel || listed || display || fallback;
    // The display caption can be mounted only on hover. Account handles and
    // fallback camera labels must not replace a caption we've already found.
    const rank = hoverCaption ? 4 : hoverLabel ? 3 : listed || display ? 2 : 1;
    const confirmedUpdate = rank === guest.nameRank && (hoverCaption || (rank === 2 && listed));
    if (name && (rank > guest.nameRank || confirmedUpdate)) {
      guest.name = name;
      guest.nameRank = rank;
    }
  }

  function scan() {
    const found = new Set();
    roster = [];
    for (const video of document.querySelectorAll('video')) {
      if (!cameraReady(video)) continue;
      const track = videoTrack(video);
      if (!track) continue;
      const tile = callTile(video);
      const { card, user } = tile;
      if (!user && !guestsByTrack.has(track) && !video.closest(tileSelector)) continue;
      const declared = video.getAttribute('aria-label') || card.getAttribute('aria-label') || '';
      if (/screen share|is streaming|watch stream/i.test(declared)) continue;
      const guest = guestFor(track, user);
      const { id } = guest;
      if (found.has(id)) continue;
      found.add(id);
      rememberName(guest, tile);
      roster.push({ id, user: guest.user, name: guest.name || `Discord camera ${id}`, video, card, track });
      if (roster.length === 8) break;
    }
  }

  function liveAudio(stream) {
    return stream?.getAudioTracks?.().filter(track => track.readyState === 'live' && track.enabled) || [];
  }

  function audioFor(entry, localTracks) {
    // The host's self-view can be staged as video. Its outgoing microphone
    // belongs to the host input and must never feed the guest mix.
    if (localTracks.has(entry.track)) return null;
    const tracks = [...liveAudio(entry.video.srcObject)];
    for (const stream of trackStreams.get(entry.track) || []) tracks.push(...liveAudio(stream));
    const players = new Set(document.querySelectorAll('audio'));
    for (const ref of knownAudio) {
      const player = ref.deref();
      if (player) players.add(player);
      else knownAudio.delete(ref);
    }
    for (const player of players) {
      if (player.srcObject?.getVideoTracks?.().includes(entry.track) || entry.card.contains(player) || entry.user &&
          (userId(player.closest(identitySelector)) === entry.user ||
           player.id.split(/[^\d]+/).includes(entry.user))) {
        tracks.push(...liveAudio(player.srcObject));
      }
    }
    if (!tracks.length) {
      // A one-to-one peer may render its voice in a separate player. A peer
      // carrying multiple cameras or voices cannot establish that association.
      for (const ref of peers) {
        const peer = ref.deref();
        if (!peer || peer.connectionState === 'closed') { peers.delete(ref); continue; }
        const active = peer.getReceivers().map(receiver => receiver.track)
          .filter(track => track?.readyState === 'live' && track.enabled);
        const videos = active.filter(track => track.kind === 'video');
        const audio = active.filter(track => track.kind === 'audio');
        if (videos.length === 1 && videos[0] === entry.track && audio.length === 1) tracks.push(audio[0]);
      }
    }
    const unique = [...new Set(tracks.filter(track => !localTracks.has(track)))];
    return unique.length === 1 ? unique[0] : null;
  }

  function clearAudio(id) {
    const binding = captures.get(id);
    if (!binding) return;
    binding.processor.onaudioprocess = null;
    binding.input.disconnect();
    binding.processor.disconnect();
    binding.silent.disconnect();
    captures.delete(id);
  }

  function audioPacket(id, track) {
    let binding = captures.get(id);
    if (binding?.track !== track) {
      clearAudio(id);
      if (!track) return [];
      context ||= new AudioContext({ sampleRate: 48000 });
      if (context.sampleRate !== 48000) return [];
      if (context.state !== 'running') {
        context.resume().catch(() => {});
        return [];
      }
      const input = context.createMediaStreamSource(new MediaStream([track]));
      const processor = context.createScriptProcessor(audioBlockFrames, 1, 1);
      const silent = context.createGain();
      silent.gain.value = 0;
      binding = { track, input, processor, silent, queue: [] };
      captures.set(id, binding);
      input.connect(processor).connect(silent).connect(context.destination);
      processor.onaudioprocess = event => {
        const readyAt = performance.now();
        if (binding.queue.length >= 6) binding.queue.shift();
        const pcm = Int16Array.from(event.inputBuffer.getChannelData(0),
          value => Math.round(Math.max(-1, Math.min(1, value)) * 32767));
        binding.queue.push({ readyAt, pcm });
      };
    }
    const blocks = binding?.queue.splice(0) || [];
    // Audio callbacks can arrive together after the renderer was busy.
    // Assign those blocks backward from their observed delivery times so
    // the sample ranges stay ordered on the same clock as the video sink.
    let end = Infinity;
    for (let i = blocks.length - 1; i >= 0; i--) {
      const block = blocks[i];
      block.at = Math.min(end, block.readyAt) - block.pcm.length / framesPerMillisecond;
      end = block.at;
    }
    return blocks.map(({ at, pcm }) => ({
      at, data: btoa(String.fromCharCode(...new Uint8Array(pcm.buffer)))
    }));
  }

  function clearVideo(id) {
    const feed = videoFeeds.get(id);
    if (!feed) return;
    videoFeeds.delete(id);
    feed.reader?.cancel().catch(() => {});
    feed.frame?.close();
    if (feed.video) {
      feed.video.pause();
      feed.video.srcObject = null;
    }
  }

  function bindVideo(entry, now) {
    const old = videoFeeds.get(entry.id);
    if (old?.entry.track === entry.track) {
      old.entry = entry;
      old.seen = now;
      return old;
    }
    clearVideo(entry.id);
    const feed = { entry, seen: now, lastFrame: now, lastTime: -1 };
    videoFeeds.set(entry.id, feed);
    try {
      if (globalThis.MediaStreamTrackProcessor) {
        feed.reader = new MediaStreamTrackProcessor({ track: entry.track, maxBufferSize: 1 }).readable.getReader();
        (async () => {
          for (;;) {
            const { done, value } = await feed.reader.read();
            if (done) return;
            if (videoFeeds.get(entry.id) !== feed) { value.close(); return; }
            feed.frame?.close();
            feed.frame = value;
            feed.lastFrame = performance.now();
          }
        })().catch(() => {});
        return feed;
      }
    } catch {}
    // Older Chromium builds can use a detached player as a track sink.
    feed.video = document.createElement('video');
    feed.video.muted = true;
    feed.video.playsInline = true;
    feed.video.srcObject = new MediaStream([entry.track]);
    feed.video.play().catch(() => {});
    return feed;
  }

  function picture(feed) {
    const frame = feed.frame;
    const video = feed.video;
    if (!frame && (!video?.videoWidth || video.currentTime === feed.lastTime)) return null;
    feed.frame = null;
    const at = frame ? feed.lastFrame : performance.now();
    const ratio = frame ? frame.displayWidth / frame.displayHeight : video.videoWidth / video.videoHeight;
    canvas ||= document.createElement('canvas');
    const width = Math.max(1, Math.round(720 * Math.min(1, ratio)));
    const height = Math.max(1, Math.round(width / ratio));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    const paint = canvas.getContext('2d', { alpha: false });
    try {
      paint.drawImage(frame || video, 0, 0, width, height);
      if (video) feed.lastTime = video.currentTime;
      feed.lastFrame = at;
      const data = canvas.toDataURL('image/jpeg', 0.8).split(',')[1];
      return data ? { at, data } : null;
    } finally {
      frame?.close();
    }
  }

  globalThis.__producerDiscordGuests = (revision, selected) => {
    const channel = location.pathname.match(roomPattern)?.[0]?.replace(/\/$/, '') || '';
    if (room !== channel) {
      for (const id of captures.keys()) clearAudio(id);
      for (const id of videoFeeds.keys()) clearVideo(id);
      guestsByUser.clear();
      guestsByTrack = new WeakMap();
      room = channel;
      scannedAt = -Infinity;
    }
    if (!channel) return null;

    const now = performance.now();
    if (now - scannedAt > 260) {
      scan();
      const localTracks = new Set();
      for (const ref of peers) {
        const peer = ref.deref();
        if (!peer || peer.connectionState === 'closed') { peers.delete(ref); continue; }
        for (const sender of peer.getSenders()) if (sender.track) localTracks.add(sender.track);
      }
      for (const entry of roster) entry.audio = audioFor(entry, localTracks);
      const shared = new Set(roster.flatMap(entry => entry.audio &&
        roster.some(other => entry !== other && other.audio === entry.audio) ? [entry.audio] : []));
      for (const entry of roster) if (shared.has(entry.audio)) entry.audio = null;
      scannedAt = now;
    }
    const shown = [];
    const visible = new Map(roster.map(entry => [entry.id, entry]));
    for (const id of selected) {
      const entry = visible.get(id);
      const previous = videoFeeds.get(id);
      if (entry && videoTrack(entry.video) === entry.track) {
        // DOM replacement can hide the audio element for a layout turn too.
        if (!entry.audio && previous?.entry.track === entry.track &&
            previous.entry.audio?.enabled && previous.entry.audio.readyState === 'live' &&
            !roster.some(other => other !== entry && other.audio === previous.entry.audio)) {
          entry.audio = previous.entry.audio;
        }
        shown.push(bindVideo(entry, now));
      } else if (previous && guestsByTrack.get(previous.entry.track)?.id === id &&
                 now - Math.max(previous.lastFrame, previous.seen) < frameGrace) {
        shown.push(previous);
        visible.set(id, previous.entry);
      }
    }
    const live = new Set(shown.map(feed => feed.entry.id));
    for (const id of captures.keys()) if (!live.has(id)) clearAudio(id);
    for (const id of videoFeeds.keys()) if (!live.has(id)) clearVideo(id);
    clearTimeout(captureDeadline);
    if (shown.length) captureDeadline = setTimeout(() => {
      for (const id of captures.keys()) clearAudio(id);
      for (const id of videoFeeds.keys()) clearVideo(id);
    }, 5000);

    const pictures = shown.flatMap(feed => {
      try {
        const frame = picture(feed);
        return frame ? [{ id: feed.entry.id, ...frame }] : [];
      }
      catch { canvas = undefined; return []; }
    });
    for (const id of visible.keys()) {
      if (visible.size <= 8) break;
      if (!live.has(id)) visible.delete(id);
    }
    const voices = shown.map(({ entry: { id, audio } }) => ({ id, blocks: audioPacket(id, audio) }));
    return {
      revision, scope: started + channel,
      rows: [...visible.values()].sort((a, b) => a.id - b.id)
        .map(({ id, name, audio }) => ({ id, name, audio: Boolean(audio) })),
      pictures,
      voices, sentAt: performance.now()
    };
  };
})();
