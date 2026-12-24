// Runs in every page of "Read on the web" (docs/comics-plan.md §7.3). Says
// where the pointer is, when the page moves and which pictures are visible.
// It has the next pictures fetched early, fits one site to phones, and never
// looks at form fields.
(() => {
  if (window.__yedu) return;
  const top = window === window.top;
  const MARK = '\u5915\u8bfb/1';
  const STILL = 100;
  const post = (m) => {
    try {
      if (!top) window.parent.postMessage({ [MARK]: m }, '*');
      else (window.ipc || window.yeduPort).postMessage(JSON.stringify(m));
    } catch (e) {}
  };
  const round = (v) => Math.round(v * 10) / 10;

  // Everything is told in pixels of the view, also while the page is pinched
  // larger. A frame is placed by the page around it.
  const pinched = () => {
    const v = top && window.visualViewport;
    return v && (Math.abs(v.scale - 1) > 0.001 || v.offsetLeft || v.offsetTop) ? v : null;
  };
  const seen = () => {
    const v = pinched();
    const [w, h] = v ? [v.width * v.scale, v.height * v.scale] : [innerWidth, innerHeight];
    return [round(w), round(h)];
  };
  const out = (x, y) => {
    const v = pinched();
    return v ? [(x - v.offsetLeft) * v.scale, (y - v.offsetTop) * v.scale] : [x, y];
  };
  const boxOf = (r) => {
    const [x0, y0] = out(r.left, r.top), [x1, y1] = out(r.right, r.bottom);
    return { left: x0, top: y0, right: x1, bottom: y1, width: x1 - x0, height: y1 - y0 };
  };

  // ---- frames: what they say, at their place in this page
  const frames = new Map();
  const frameOf = (source) =>
    [...document.querySelectorAll('iframe,frame')].find((f) => f.contentWindow === source);
  const inside = (frame) => {
    const r = frame.getBoundingClientRect(), by = pinched()?.scale ?? 1;
    const [x, y] = out(r.left + frame.clientLeft, r.top + frame.clientTop);
    return [x, y, frame.clientWidth * by, frame.clientHeight * by, by];
  };

  // ---- pictures
  const drawn = new WeakMap();
  let numbers = 0;
  const visit = Math.random().toString(36).slice(2, 10);
  const short = (s) => (s.length < 400 ? s : s.length + ':' + s.slice(0, 90) + s.slice(-90));
  // Where nothing scrolls, a canvas that is dragged does not say so.
  const scrolls = (el) => {
    for (let e = el.parentElement; e; e = e.parentElement) {
      if (e.scrollHeight <= e.clientHeight + 40 || !e.clientHeight) continue;
      if (e === document.documentElement || getComputedStyle(e).overflowY !== 'visible') return true;
    }
    return false;
  };
  const nameOf = (el) => {
    if (el.tagName === 'IMG') {
      const src = el.currentSrc || el.src;
      return el.complete && el.naturalWidth > 60 && src ? short(src) : null;
    }
    if (el.tagName === 'CANVAS') {
      // Bilibili: nothing has been drawn on it yet.
      if (el.closest('.image-item:not(.image-loaded)')) return null;
      if (!drawn.has(el)) drawn.set(el, ++numbers);
      return (scrolls(el) ? '*' : '*~') + visit + '/' + drawn.get(el) + '/' + el.width + 'x' + el.height;
    }
    const url = /url\(["']?([^"')]+)/.exec(el.style.backgroundImage);
    return url ? short(new URL(url[1], document.baseURI).href) : null;
  };
  const pictures = () => {
    const [w, h] = seen(), found = [];
    // Nobody looks at a page where the user signs in.
    for (const el of document.querySelectorAll('input[type=password]')) if (el.offsetWidth) return found;
    // Bilibili's window for paying lies on the page: it would be read as part of it.
    for (const el of document.querySelectorAll('.purchase-panel,.dialog-layout')) if (el.offsetWidth > 99 && el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return found;
    for (const el of document.querySelectorAll('img,canvas,[style*="background-image"]')) {
      const r = boxOf(el.getBoundingClientRect());
      if (r.width < 160 || r.height < 60 || r.width * r.height < 24000) continue;
      if (r.bottom < 20 || r.right < 20 || r.top > h - 20 || r.left > w - 20) continue;
      if (el.checkVisibility && !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      const name = nameOf(el);
      if (name) found.push([name, round(r.left), round(r.top), round(r.width), round(r.height)]);
      if (found.length >= 40) break;
    }
    for (const [source, theirs] of frames) {
      const frame = frameOf(source);
      if (!frame) { frames.delete(source); continue; }
      const [x, y, fw, fh, by] = inside(frame);
      if (fw < 160 || y > h || y + fh < 0) continue;
      for (const p of theirs) {
        if (found.length < 40) found.push([p[0], round(p[1] * by + x), round(p[2] * by + y), round(p[3] * by), round(p[4] * by)]);
      }
    }
    return found;
  };

  // What the page itself puts over a canvas: its bars and buttons.
  const bars = (w, h) => {
    const found = new Map();
    for (let y = 4; y < h; y += Math.max(12, h / 50)) {
      for (const x of [0.06, 0.3, 0.5, 0.7, 0.94]) {
        let best = null;
        for (let el = document.elementFromPoint(w * x, y); el && el !== document.body; el = el.parentElement) {
          const r = boxOf(el.getBoundingClientRect());
          if (el.tagName === 'CANVAS' || r.height > h * 0.3) break;
          best = r;
        }
        if (best && best.width > 0) found.set([best.left, best.top, best.right, best.bottom].map(round).join(), best);
        if (found.size >= 40) break;
      }
    }
    return [...found.values()].map((r) => [round(r.left), round(r.top), round(r.right), round(r.bottom)]);
  };

  // ---- pictures further down, before they are needed: many sites are slow
  const AHEAD = 6;
  const early = new Map();
  const ahead = () => {
    if (navigator.connection?.saveData) return;
    const all = [...document.images];
    let last = -1;
    all.forEach((el, n) => {
      const r = el.getBoundingClientRect();
      if (r.width >= innerWidth * 0.3 && r.height >= 60 && r.top < innerHeight && r.bottom > 0) last = n;
    });
    if (last < 0) return;
    for (const el of all.slice(last + 1, last + 1 + AHEAD)) {
      if (el.loading === 'lazy') el.loading = 'eager';
      const later = ['data-src', 'data-original', 'data-lazy-src', 'data-lazy', 'data-url'].map((n) => el.getAttribute(n)).find(Boolean);
      if (!later) continue;
      let url;
      try { url = new URL(later.trim(), document.baseURI).href; } catch (e) { continue; }
      if (!/^https?:/.test(url) || url === el.currentSrc || early.has(url)) continue;
      const picture = new Image();
      picture.referrerPolicy = el.referrerPolicy;
      picture.src = url;
      early.set(url, picture);
      if (early.size > 2 * AHEAD) early.delete(early.keys().next().value);
    }
  };

  // ---- Bilibili's chapters on a phone: as wide as the screen, without the
  // buttons made for a mouse
  const fit = () => {
    if (!top || !window.yeduPort || window.__yeduSite?.go || location.host !== 'manga.bilibili.com') return;
    const list = document.querySelector('.image-list');
    const wide = list && parseFloat(list.style.width);
    if (!wide) return;
    const zoom = (innerWidth / wide).toFixed(4);
    if (list.style.zoom !== zoom) list.style.zoom = zoom;
    if (document.getElementById('yedu-fit')) return;
    const style = document.createElement('style');
    style.id = 'yedu-fit';
    style.textContent = '.vertical-mode .ps-container{overflow:hidden auto!important;overscroll-behavior:contain;scrollbar-width:none}.floating-left,.floating-buttons,.ps__rail-y,.app-promo{display:none!important}.load-next-btn{zoom:2.4}';
    document.head.append(style);
  };

  // ---- moving and standing still
  let told = '', moving = false, timer = 0, fresh = false, watched = 0, canvas = false;
  // 夜读's reader says when it turns a page, so zooming never means a new one.
  const zoomed = () => (window.__yeduSite?.go && window.visualViewport ? innerWidth / visualViewport.width * __yeduSite.larger() : 1);
  let zoom = 1;
  const settle = () => {
    moving = false;
    const by = Math.round(zoomed() * 1000) / 1000;
    if (by > 1.01 || zoom > 1.01) fresh = false;
    zoom = by;
    const pics = pictures();
    canvas = pics.some((p) => p[0].startsWith('*~'));
    const [w, h] = seen();
    const now = JSON.stringify([w, h, pics]);
    if (now === told && !fresh) return;
    told = now;
    post({ k: 'view', w, h, d: devicePixelRatio, z: Math.max(1, by), fresh, pics, bars: canvas ? bars(w, h) : [] });
    fresh = false;
    ahead();
  };
  let scrolling = false;
  const moved = (scrolled) => {
    if (!moving || (scrolled && !scrolling)) post({ k: 'moved', s: scrolled });
    if (!moving) told = '';
    scrolling = scrolled || (moving && scrolling);
    moving = true;
    clearTimeout(timer);
    timer = setTimeout(settle, STILL);
  };
  const look = () => {
    if (moving || document.hidden) return;
    fit();
    const now = JSON.stringify([...seen(), pictures()]);
    if (now !== told) moved(false);
  };
  // A page can turn without scrolling, and only shows it a moment later.
  const watch = () => {
    clearInterval(watched);
    let left = 8;
    watched = setInterval(() => {
      look();
      if (--left === 0) { clearInterval(watched); if (!moving) { fresh = true; settle(); } }
    }, 150);
  };
  const quiet = { capture: true, passive: true };
  // A finger scrolls the page, or drags what the page draws in a canvas, which
  // nothing else tells. Without either it was a tap, and may turn a page.
  let rolled = false, dragged = false, from = null;
  addEventListener('touchstart', (e) => { rolled = dragged = false; from = e.touches[0]; }, quiet);
  addEventListener('touchmove', (e) => {
    const at = e.touches[0];
    dragged = dragged || (canvas && !!from && Math.hypot(at.clientX - from.clientX, at.clientY - from.clientY) > 10);
    if (dragged && !rolled) moved(true);
  }, quiet);
  const lifted = () => {
    if (rolled) return;
    if (dragged) { fresh = true; moved(true); }
    watch();
  };
  addEventListener('scroll', () => { rolled = true; moved(true); }, quiet);
  addEventListener('resize', () => moved(true), quiet);
  if (top && window.visualViewport) {
    visualViewport.addEventListener('scroll', () => moved(true), quiet);
    visualViewport.addEventListener('resize', () => moved(true), quiet);
  }
  addEventListener('load', look, quiet);
  setInterval(look, 1000);

  // ---- pointer and keys
  const keys = (e) => (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
  let last = null, waiting = false;
  addEventListener('mousemove', (e) => {
    const [x, y] = out(e.clientX, e.clientY);
    last = { k: 'point', x: round(x), y: round(y), m: keys(e) };
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => { waiting = false; post(last); });
  }, quiet);
  document.addEventListener('mouseleave', () => post({ k: 'left' }), quiet);
  addEventListener('mousedown', (e) => { post({ k: 'down' }); watch(); }, quiet);
  addEventListener('touchend', lifted, quiet);
  addEventListener('touchcancel', lifted, quiet);
  const typing = (e) => {
    const el = e.composedPath()[0];
    return !!el && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));
  };
  addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    // Only these are told: what the user types stays in the page.
    if (!/^(Shift|Control|Alt|Meta)$/.test(e.key)) watch();
    else if (!e.repeat && !typing(e)) post({ k: 'keys', m: keys(e) });
  }, true);
  addEventListener('keyup', (e) => {
    if (/^(Shift|Control|Alt|Meta)$/.test(e.key)) post({ k: 'keys', m: keys(e) });
  }, true);

  // ---- real text, when asked for
  const closestBlock = (node) => {
    let el = node.parentElement;
    while (el && el.parentElement && /^(inline|contents|ruby)/.test(getComputedStyle(el).display)) el = el.parentElement;
    return el;
  };
  const pressed = 'a,button,summary,label,[role=button],[role=link],[role=tab],[onclick]';
  // `tap`: a finger, which also presses what is there.
  const textAt = (vx, vy, tap) => {
    const v = pinched();
    const [x, y] = v ? [vx / v.scale + v.offsetLeft, vy / v.scale + v.offsetTop] : [vx, vy];
    const caret = document.caretPositionFromPoint
      ? document.caretPositionFromPoint(x, y)
      : document.caretRangeFromPoint(x, y);
    const node = caret && (caret.offsetNode || caret.startContainer);
    if (!node || node.nodeType !== 3) return;
    const el = document.elementFromPoint(x, y);
    if (!el || /^(INPUT|TEXTAREA|SELECT|OPTION)$/.test(el.tagName) || el.isContentEditable) return;
    if (tap && (el.closest(pressed) || getComputedStyle(el).cursor === 'pointer')) return;
    const block = closestBlock(node);
    if (!block) return;
    const walk = document.createTreeWalker(block, 4, (n) =>
      n.parentElement && n.parentElement.closest('rt,rp,script,style,noscript,textarea,select') ? 2 : 1);
    const nodes = [];
    let all = 0, at = -1;
    for (let n = walk.nextNode(); n && all < 60000; n = walk.nextNode()) {
      if (n === node) at = all + (caret.offset ?? caret.startOffset);
      nodes.push([n, all]);
      all += n.data.length;
    }
    if (at < 0) return;
    const from = Math.max(0, at - 160), to = at + 160;
    const range = document.createRange();
    let text = '';
    const boxes = [];
    for (const [n, start] of nodes) {
      let i = Math.max(0, from - start);
      if (i > 0 && (n.data.charCodeAt(i) & 0xfc00) === 0xdc00) i++;
      for (; i < n.data.length && start + i < to;) {
        const c = String.fromCodePoint(n.data.codePointAt(i));
        range.setStart(n, i);
        range.setEnd(n, i + c.length);
        i += c.length;
        const space = !c.trim();
        if (space && (!text || text.endsWith(' '))) continue;
        text += space ? ' ' : c;
        const seenAt = range.getClientRects()[0], r = seenAt && boxOf(seenAt);
        boxes.push(r ? [round(r.left), round(r.top), round(r.right), round(r.bottom)] : [0, 0, 0, 0]);
      }
    }
    const vertical = getComputedStyle(block).writingMode.startsWith('vertical');
    return { k: 'text', x: vx, y: vy, t: text, b: boxes, v: vertical };
  };
  const ask = (x, y, tap) => {
    const v = pinched();
    const el = v
      ? document.elementFromPoint(x / v.scale + v.offsetLeft, y / v.scale + v.offsetTop)
      : document.elementFromPoint(x, y);
    if (el && /^I?FRAME$/.test(el.tagName) && el.contentWindow) {
      const [fx, fy, , , by] = inside(el);
      el.contentWindow.postMessage({ [MARK]: { ask: [(x - fx) / by, (y - fy) / by, !!tap] } }, '*');
      return;
    }
    const found = textAt(x, y, tap);
    if (found) post(found);
  };

  addEventListener('message', (e) => {
    const m = e.data && typeof e.data === 'object' && e.data[MARK];
    if (!m) return;
    e.stopImmediatePropagation();
    if (e.source === window.parent && !top) {
      if (m.ask) ask(+m.ask[0], +m.ask[1], !!m.ask[2]);
      return;
    }
    const frame = frameOf(e.source);
    if (!frame) return;
    const [x, y, , , by] = inside(frame);
    if (m.k === 'view' && Array.isArray(m.pics)) {
      frames.set(e.source, m.pics.slice(0, 40).filter((p) => Array.isArray(p) && p.length === 5));
      fresh = fresh || !!m.fresh;
      clearTimeout(timer);
      settle();
    } else if (m.k === 'moved') {
      moved(!!m.s);
    } else if (m.k === 'text' && Array.isArray(m.b)) {
      post({ ...m, x: m.x * by + x, y: m.y * by + y, b: m.b.map((r) => [r[0] * by + x, r[1] * by + y, r[2] * by + x, r[3] * by + y]) });
    } else if (m.k === 'point') {
      post({ ...m, x: m.x * by + x, y: m.y * by + y });
    } else if (m.k === 'keys' || m.k === 'down') {
      post(m);
    }
  }, true);

  const app = Object.freeze({
    text: ask,
    again: () => { told = ''; look(); },
  });
  Object.defineProperty(window, '__yedu', { value: app });
  if (document.readyState !== 'loading') look();
  else addEventListener('DOMContentLoaded', look);
})();
