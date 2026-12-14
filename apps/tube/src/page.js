// Runs in every page the helper opens, before the page's own scripts: finds
// what the page plays, plays and pauses it with a fade (starting something
// when nothing is picked yet), shows a keyboard to tap on while a field has
// the focus, and tells the helper what is playing.
(() => {
  if (window.top !== window || window.__vt) return;
  const vt = (window.__vt = {});
  const post = (o) => {
    try {
      window.chrome.webview.postMessage(o);
    } catch (e) {}
  };

  // What the page plays: the element that plays now, else the one last
  // played through this, else one that has something loaded.
  let last = null;
  const media = () => {
    const all = Array.from(document.querySelectorAll('video, audio'));
    const m =
      all.find((m) => !m.paused && !m.ended) ||
      (last && all.includes(last) ? last : null) ||
      all.find((m) => m.currentSrc && m.readyState > 0) ||
      null;
    if (m) last = m;
    return m;
  };
  const loaded = (m) => !!m && !!m.currentSrc;

  // How loud it plays, 0 to 1 (`vt.volume`); null: as the page has it.
  let level = null;
  // A fade is a ramp of the element's own volume; the volume the page had
  // set is kept in `full` and put back when a fade out ends.
  let timer = 0;
  let full = null;
  const stop = () => {
    if (timer) {
      clearInterval(timer);
      timer = 0;
    }
  };
  const ramp = (m, to, ms, done) => {
    stop();
    const from = m.volume;
    if (!(ms > 0) || from === to) {
      m.volume = to;
      if (done) done();
      return;
    }
    const t0 = performance.now();
    timer = setInterval(() => {
      const k = Math.min(1, (performance.now() - t0) / ms);
      m.volume = Math.max(0, Math.min(1, from + (to - from) * k));
      if (k >= 1) {
        stop();
        if (done) done();
      }
    }, 25);
  };

  // Nothing is picked yet: the first thing the page offers to play is.
  let startedAt = -1e9;
  const start = () => {
    const now = performance.now();
    if (now - startedAt < 4000) return 'starting';
    for (const s of [
      'ytmusic-play-button-renderer',
      'ytmusic-responsive-list-item-renderer a[href*="watch"]',
      'ytm-rich-item-renderer a[href*="/watch"]',
      'ytm-video-with-context-renderer a[href*="/watch"]',
      'ytm-compact-video-renderer a[href*="/watch"]',
      'a#video-title-link',
      'a#thumbnail[href*="/watch"]',
      'a[href*="/watch?v="]',
    ]) {
      const e = document.querySelector(s);
      if (e) {
        startedAt = now;
        e.click();
        return 'started ' + s;
      }
    }
    return 'nothing to play';
  };

  vt.play = (ms) => {
    const m = media();
    if (!loaded(m)) return 'nothing to play';
    const target = level !== null ? level : full === null ? m.volume : full;
    full = null;
    if (m.paused) {
      if (ms > 0) m.volume = 0;
      const p = m.play();
      if (p && p.catch) p.catch(() => {});
    }
    ramp(m, target, ms);
    return 'playing';
  };
  vt.pause = (ms) => {
    const m = media();
    if (!m || m.paused) return 'not playing';
    if (full === null) full = m.volume;
    ramp(m, 0, ms, () => {
      m.pause();
      if (full !== null) m.volume = full;
      full = null;
    });
    return 'pausing';
  };
  // Plays what the page holds, or with nothing picked yet starts the first
  // thing it offers.
  vt.start = (ms) => (loaded(media()) ? vt.play(ms) : start());
  vt.toggle = (ms) => {
    const m = media();
    return m && !m.paused && timer === 0 ? vt.pause(ms) : vt.play(ms);
  };
  vt.volume = (to) => {
    level = Math.max(0, Math.min(1, to));
    const m = media();
    if (m && timer === 0 && full === null) m.volume = level;
    return level;
  };
  // What starts by itself (the next track, another page's player) plays as
  // loud as was set.
  document.addEventListener(
    'playing',
    (e) => {
      const m = e.target;
      if (level !== null && timer === 0 && full === null && m && typeof m.volume === 'number' && m.volume !== level) m.volume = level;
    },
    true,
  );

  const click = (selectors) => {
    for (const s of selectors) {
      const e = document.querySelector(s);
      if (e && !e.disabled) {
        e.click();
        return s;
      }
    }
    return null;
  };
  vt.next = () => {
    return (
      click([
        'ytmusic-player-bar .next-button',
        'ytmusic-player-controls .next-button',
        '.ytp-next-button',
        'button[aria-label="Next video"]',
        'button[aria-label="Next"]',
        'button[aria-label^="Next"]',
      ]) || 'no next button'
    );
  };
  vt.prev = () => {
    const hit = click([
      'ytmusic-player-bar .previous-button',
      'ytmusic-player-controls .previous-button',
      '.ytp-prev-button',
      'button[aria-label="Previous video"]',
      'button[aria-label="Previous"]',
      'button[aria-label^="Previous"]',
    ]);
    if (hit) return hit;
    const m = media();
    if (m) m.currentTime = 0;
    return 'restarted';
  };

  // Whether what is typed goes into the page: a field has the focus.
  const field = () => {
    const a = document.activeElement;
    if (!a) return null;
    if (a.tagName === 'TEXTAREA' || a.isContentEditable) return a;
    return a.tagName === 'INPUT' && !/^(button|checkbox|radio|range|submit|reset|file|image|color)$/i.test(a.type || '') ? a : null;
  };
  vt.blur = () => {
    const a = field();
    if (a) a.blur();
    return a ? 'blurred' : 'no field';
  };

  // The keyboard: shown over the page's foot while a field has the focus
  // and the page is a phone's. A tap on a key is sent to the helper, which
  // types it into the field as a keyboard would (`text <c>`, `key <name>`).
  // Its part of the page (KEYS_TOP on) and its four rows of ten keys' width
  // are what `larp_hle::tube` steps the pointer by.
  const KEYS_TOP = 0.58;
  const LETTERS = [
    ['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'],
    ['', 'a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', ''],
    ['shift', 'z', 'x', 'c', 'v', 'b', 'n', 'm', 'back'],
    ['layer', ',', 'space', '.', 'enter'],
  ];
  const SIGNS = [
    ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'],
    ['-', '/', ':', ';', '(', ')', '$', '&', '@', '"'],
    ['%', '.', ',', '?', '!', "'", '#', '_', 'back'],
    ['layer', ',', 'space', '.', 'enter'],
  ];
  const WIDE = { shift: 1.5, back: 1.5, layer: 1.5, enter: 1.5, space: 5, '': 0.5, '%': 1.5 };
  const phone = /Android|Mobile/.test(navigator.userAgent);
  let board = null;
  let signs = false;
  let shift = false;
  const press = (name, cap) => {
    if (cap) {
      const was = cap.style.background;
      cap.style.background = '#8e8e93';
      setTimeout(() => (cap.style.background = was), 140);
    }
    if (name === 'shift') {
      shift = !shift;
      draw();
    } else if (name === 'layer') {
      signs = !signs;
      shift = false;
      draw();
    } else if (name === 'back') post('key Backspace');
    else if (name === 'space') post('key Space');
    else if (name === 'enter') post('key Enter');
    else {
      post('text ' + (shift ? name.toUpperCase() : name));
      if (shift) {
        shift = false;
        draw();
      }
    }
  };
  const draw = () => {
    const rows = board.rows;
    while (rows.firstChild) rows.removeChild(rows.firstChild);
    const a = field();
    const search = !a || a.type === 'search' || a.enterKeyHint === 'search' || /youtube\.com$/.test(location.hostname);
    for (const keys of signs ? SIGNS : LETTERS) {
      const row = document.createElement('div');
      Object.assign(row.style, { display: 'flex', flex: '1 1 0', minHeight: '0' });
      for (const name of keys) {
        const cell = document.createElement('div');
        Object.assign(cell.style, { flex: (WIDE[name] || 1) + ' 1 0', display: 'flex', minWidth: '0', padding: '1vw 0.6vw' });
        if (name) {
          const cap = document.createElement('div');
          const plain = name.length === 1;
          Object.assign(cap.style, {
            flex: '1',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            borderRadius: '1.4vw',
            background: name === 'enter' ? '#3ea6ff' : name === 'shift' && shift ? '#d1d1d6' : plain || name === 'space' ? '#3b3b40' : '#232327',
            color: name === 'enter' || (name === 'shift' && shift) ? '#0f0f0f' : '#ffffff',
            fontSize: plain ? '5.6vw' : name === 'enter' && search ? '3.6vw' : '4.4vw',
            fontWeight: plain ? '400' : '500',
            boxShadow: '0 0.3vw 0 rgba(0,0,0,0.45)',
            overflow: 'hidden',
          });
          cap.textContent =
            name === 'shift'
              ? '⇧'
              : name === 'back'
                ? '⌫'
                : name === 'layer'
                  ? signs
                    ? 'ABC'
                    : '123'
                  : name === 'space'
                    ? ''
                    : name === 'enter'
                      ? search
                        ? 'Search'
                        : '⏎'
                      : shift
                        ? name.toUpperCase()
                        : name;
          cell.appendChild(cap);
          cell.__key = name;
          cell.__cap = cap;
        }
        row.appendChild(cell);
      }
      rows.appendChild(row);
    }
  };
  const make = () => {
    const host = document.createElement('div');
    Object.assign(host.style, {
      position: 'fixed',
      left: '0',
      right: '0',
      bottom: '0',
      top: KEYS_TOP * 100 + '%',
      zIndex: '2147483647',
      display: 'none',
      margin: '0',
      padding: '0',
      border: '0',
    });
    const root = host.attachShadow ? host.attachShadow({ mode: 'closed' }) : host;
    const rows = document.createElement('div');
    Object.assign(rows.style, {
      position: 'absolute',
      inset: '0',
      display: 'flex',
      flexDirection: 'column',
      boxSizing: 'border-box',
      padding: '1.2vw 0.6vw 2vw',
      background: '#0c0c0e',
      borderTop: '1px solid #3a3a3c',
      fontFamily: 'Roboto, "Segoe UI", "Segoe UI Symbol", Arial, sans-serif',
      lineHeight: '1',
      userSelect: 'none',
      webkitUserSelect: 'none',
      touchAction: 'none',
      cursor: 'default',
    });
    root.appendChild(rows);
    // A touch or a click on the keyboard is a key's, and never takes the
    // focus from the field.
    let touched = 0;
    const down = (e) => {
      e.preventDefault();
      e.stopPropagation();
      const touch = e.type === 'touchstart';
      if (touch) touched = performance.now();
      else if (performance.now() - touched < 700) return;
      const p = touch ? e.changedTouches[0] : e;
      for (const row of rows.children) {
        const r = row.getBoundingClientRect();
        if (p.clientY < r.top || p.clientY >= r.bottom) continue;
        // The cell under the point, else the nearest key of the row.
        let best = null;
        let far = 1e9;
        for (const cell of row.children) {
          if (!cell.__key) continue;
          const c = cell.getBoundingClientRect();
          const d = p.clientX < c.left ? c.left - p.clientX : p.clientX >= c.right ? p.clientX - c.right : 0;
          if (d < far) {
            far = d;
            best = cell;
          }
        }
        if (best) press(best.__key, best.__cap);
        return;
      }
    };
    for (const type of ['touchstart', 'mousedown']) host.addEventListener(type, down, { capture: true, passive: false });
    for (const type of ['touchend', 'touchmove', 'mouseup', 'click', 'pointerdown', 'pointerup']) {
      host.addEventListener(
        type,
        (e) => {
          e.preventDefault();
          e.stopPropagation();
        },
        { capture: true, passive: false },
      );
    }
    return { host, rows };
  };
  let shown = false;
  const keyboard = () => {
    const a = phone ? field() : null;
    if (!a) {
      if (shown) {
        shown = false;
        board.host.style.display = 'none';
      }
      return false;
    }
    if (!board) board = make();
    if (!board.host.isConnected) (document.documentElement || document.body).appendChild(board.host);
    if (!shown) {
      shown = true;
      signs = false;
      shift = false;
      draw();
      board.host.style.display = 'block';
      // The field stands clear of the keyboard.
      const r = a.getBoundingClientRect();
      if (r.bottom > innerHeight * KEYS_TOP - 8) {
        try {
          a.scrollIntoView({ block: 'center' });
        } catch (e) {}
      }
    }
    return true;
  };
  // Enter in a one-line field is the end of typing: the keyboard goes.
  document.addEventListener(
    'keydown',
    (e) => {
      if (e.key !== 'Enter') return;
      const a = field();
      if (a && a.tagName === 'INPUT') {
        setTimeout(() => {
          if (field() === a) a.blur();
        }, 350);
      }
    },
    true,
  );

  let told = '';
  let toldAt = 0;
  const tell = () => {
    const m = media();
    const meta = (navigator.mediaSession && navigator.mediaSession.metadata) || null;
    const typing = !!field();
    const s = {
      playing: !!m && !m.paused && !m.ended,
      loaded: loaded(m),
      ad: !!document.querySelector('.ad-showing, .ytp-ad-player-overlay, .ytp-ad-player-overlay-layout'),
      title: (meta && meta.title) || document.title || '',
      artist: (meta && meta.artist) || '',
      video: !!m && m.tagName === 'VIDEO' && m.videoWidth > 0,
      typing: typing,
      keys: keyboard(),
      url: location.href,
    };
    const key = JSON.stringify(s);
    const now = performance.now();
    if (key !== told || (s.playing && now - toldAt > 5000)) {
      told = key;
      toldAt = now;
      s.t = m ? Math.round(m.currentTime * 10) / 10 : 0;
      s.dur = m && isFinite(m.duration) ? Math.round(m.duration * 10) / 10 : 0;
      post(s);
    }
  };
  setInterval(tell, 400);
  // A field taking or losing the focus is told at once: the keys change hands.
  document.addEventListener('focusin', () => setTimeout(tell, 0), true);
  document.addEventListener('focusout', () => setTimeout(tell, 0), true);
})();
