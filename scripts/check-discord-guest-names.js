async function checkDiscordGuestNames(source) {
  const room = { origin: 'https://discord.com', pathname: '/channels/100000000000000001/100000000000000002' };
  let clock = 0;
  (new Function('location', 'performance', source))(room, { now: () => clock += 300 });
  const roster = () => window.__producerDiscordGuests(1, []).rows;
  const clients = [];
  const owner = '100000000000000003';
  const second = '100000000000000004';
  const verify = (condition, issue) => { if (!condition) throw new Error(issue); };

  async function addCamera(user, aria = '') {
    const tile = document.createElement('div');
    tile.setAttribute('data-call-tile', '');
    tile.setAttribute('data-selenium-video-tile', user);
    const matches = tile.matches.bind(tile);
    let hovered = false;
    tile.matches = selector => selector === ':hover' ? hovered : matches(selector);

    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 64;
    const paint = canvas.getContext('2d');
    const stream = canvas.captureStream(24);
    const video = document.createElement('video');
    video.setAttribute('aria-label', aria);
    video.muted = true;
    video.srcObject = stream;
    tile.append(video);
    document.body.append(tile);
    clients.push({ tile, stream });
    const painting = setInterval(() => paint.fillRect(0, 0, 64, 64), 40);
    const timeout = new Promise((_, reject) => {
      setTimeout(() => reject(new Error('Camera fixture did not play')), 6000);
    });
    try {
      await Promise.race([video.play(), timeout]);
    } finally {
      clearInterval(painting);
    }
    return { tile, video, hover: value => { hovered = value; } };
  }

  const member = document.createElement('div');
  member.setAttribute('data-list-item-id', `voice-users___100000000000000002-${second}`);
  member.innerHTML = '<span class="username_test">riveraccount</span><span data-display-name="River Jones"></span>';
  document.body.append(member);
  try {
    const north = await addCamera(owner);
    const river = await addCamera(second, 'riveraccount');
    const [first, next] = roster();
    verify(first?.name.startsWith('Discord camera '), 'Expected an unnamed camera before hover');

    north.hover(true);
    const caption = document.createElement('span');
    caption.className = 'overlayTitle_test';
    caption.textContent = 'North Lee';
    north.tile.append(caption);
    verify(roster()[0]?.name === 'North Lee', 'Hover revealed the guest name');
    caption.remove();
    north.hover(false);
    north.video.setAttribute('aria-label', 'northaccount');
    verify(roster()[0]?.name === 'North Lee', 'Leaving hover replaced the guest name with a handle');
    north.video.removeAttribute('aria-label');
    verify(roster()[0]?.name === 'North Lee', 'Leaving hover replaced the guest name with a camera label');
    verify(next?.name === 'River Jones', 'The voice roster name should be available before hover');

    member.remove();
    river.hover(true);
    river.video.setAttribute('aria-label', 'River K. Jones');
    verify(roster()[1]?.name === 'River K. Jones', 'Hover may expose the name in the accessible label');
    river.hover(false);
    river.video.setAttribute('aria-label', 'riveraccount');
    verify(roster()[1]?.name === 'River K. Jones', 'The corrected accessible name regressed after hover');

    north.tile.removeAttribute('data-selenium-video-tile');
    const duringRemount = roster().find(guest => guest.id === first.id);
    verify(duringRemount?.name === 'North Lee', 'Temporarily hidden tile metadata lost the guest name');

    north.tile.remove();
    const replacement = await addCamera(owner);
    const afterReplacement = roster().find(guest => guest.id === first.id);
    verify(afterReplacement?.name === 'North Lee', 'A replacement track lost its participant name');

    replacement.tile.setAttribute('data-selenium-video-tile', '100000000000000007');
    const renamedOwner = roster().find(guest => guest.id !== next.id);
    verify(renamedOwner && renamedOwner.id !== first.id && renamedOwner.name.startsWith('Discord camera '),
      'A different participant inherited the previous name');
    room.pathname = '/channels/100000000000000001/100000000000000009';
    const nextRoom = roster();
    verify(nextRoom.length === 2 && nextRoom.every(guest => !['North Lee', 'River K. Jones'].includes(guest.name)),
      'A new channel inherited transient participant names');
  } finally {
    member.remove();
    for (const { tile, stream } of clients) {
      tile.remove();
      stream.getTracks().forEach(track => track.stop());
    }
  }
}
