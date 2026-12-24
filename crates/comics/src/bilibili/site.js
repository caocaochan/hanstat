// Runs in the pages of Bilibili Manga (docs/comics-plan.md §8). In a page out
// of sight it hands over what the page shows; in a chapter on the screen it
// lets 夜读's bars drive the site's own reader. It presses the page's buttons
// and reads what is written on it, nothing else: no requests of its own, no
// pixels, no form fields.
(() => {
  // hidden, shown (a chapter or the sign-in), or site: the site's own page,
  // which only gets the colours.
  const ROLE = '@ROLE@', HIDDEN = ROLE === 'hidden';
  if (window !== window.top || window.__yeduSite) return;
  const manga = location.host === 'manga.bilibili.com';
  const signIn = location.host === 'passport.bilibili.com';
  if (!manga && !signIn) return;

  const post = (m) => {
    try { (window.ipc || window.yeduPort).postMessage(JSON.stringify(m)); } catch (e) {}
  };
  const all = (s, r = document) => [...r.querySelectorAll(s)];
  const one = (s, r = document) => r.querySelector(s);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const words = (el) => (el ? el.textContent.replace(/\s+/g, ' ').trim() : '');
  const visible = (el) => !!el && el.getClientRects().length > 0;

  // The nth match, after what holds it was opened.
  const press = async (selector, n = 0, opener = null) => {
    if (opener && !one(selector)) {
      one(opener)?.click();
      for (let i = 0; i < 30 && !one(selector); i++) await wait(100);
    }
    const el = all(selector)[n];
    if (el) (el.closest('button') || el).click();
    return !!el;
  };

  // ---- colours of 夜读, for what is left of the site's own pages
  const style = (id, css) => {
    let el = document.getElementById(id);
    if (!el) {
      el = document.createElement('style');
      el.id = id;
      (document.head || document.documentElement).append(el);
    }
    if (el.textContent !== css) el.textContent = css;
  };
  const theme = (css, dark) => {
    style('yedu-theme', css);
    const root = document.documentElement;
    root.classList.toggle('theme-dark', dark);
    root.classList.toggle('theme-light', !dark);
    root.style.colorScheme = dark ? 'dark' : 'light';
  };

  // ---- a page out of sight
  const isChapter = () => /^\/(m\/)?mc\d+\/\d+/.test(location.pathname);
  // What is needed of the page, without its pictures, scripts and bars.
  const trimmed = () => {
    const root = (one('.app-layout') || one('#root') || document.body).cloneNode(true);
    for (const el of all('script,style,svg,nav,footer,iframe,canvas,link,noscript,.purchase-panel,.fix-scroller,.season-comment,.right-side', root)) el.remove();
    for (const el of all('*', root)) {
      for (const a of [...el.attributes]) {
        if (/^(class|href|title|src|style)$/.test(a.name) && !a.value.includes('data:')) continue;
        el.removeAttribute(a.name);
      }
    }
    return root.outerHTML.replace(/<!--[\s\S]*?-->/g, '');
  };
  const signedIn = () => {
    const nav = one('nav') || one('.manga-navbar') || one('header');
    if (!nav) return null;
    return !all('button,a', nav).some((b) => words(b) === '登录');
  };
  const hidden = () => {
    // A chapter's address is only told to whoever presses its button.
    window.open = (url) => {
      try { post({ k: 'open', url: new URL(url, location.href).href }); } catch (e) {}
      return null;
    };
    let told = '', last = '', still = 0;
    const from = performance.now();
    setInterval(() => {
      if (document.readyState === 'loading') return;
      const json = one('#vike_pageContext');
      // These two have everything in their data, and pictures that change.
      const data = /^\/($|ranking)/.test(location.pathname);
      const shown = [
        location.pathname + location.search, json ? json.textContent.length : 0, signedIn(),
        ...(data ? [] : [
          all('a[href*="/detail/mc"]').map((a) => a.getAttribute('href')).join(),
          all('.list-item').length, all('.locked').length,
          all('.selected,.pivot-button.enabled,button[class*="_active"]').map(words).join(),
          words(one('.manga-info')), one('.do-favourite [style]')?.style.transform,
        ]),
      ].join('|');
      still = shown === last ? still + 1 : 0;
      last = shown;
      // An empty list may be about to fill.
      const something = data || all('a[href*="/detail/mc"]').length > 0 || all('.list-item').length > 0;
      const begun = performance.now() - from > 5000 || one('.season-limitation p');
      if (shown === told || still < (something ? 2 : 10) || (!something && !begun)) return;
      told = shown;
      post({
        k: 'page', url: location.href, title: document.title, user: signedIn(),
        json: json ? json.textContent : '', html: trimmed(),
      });
    }, 150);
  };

  // ---- a chapter on the screen
  const reader = () => {
    const phone = !!window.yeduPort;
    const strip = () => one('.vertical-mode .ps-container');
    const items = () => all('.vertical-mode .image-item');
    const slider = () => one('.page-slider .range-input');
    const chapterButton = (next) => one(next ? '.page-slider .pagedown' : '.page-slider .pageup')?.closest('button');

    const dress = () => {
      style('yedu-reader',
        (phone ? '.vertical-mode .ps-container{overflow:hidden auto!important;overscroll-behavior:contain;scrollbar-width:none}' : '') +
        '.manga-reader-ui,.floating-left,.floating-buttons,.message-box,.ps__rail-y,.app-promo,.shortcuts-info-panel,.snake-hinter{display:none!important}.reader-body{filter:none!important}' +
        '.load-next-btn-container{visibility:hidden!important;height:' + (phone ? 300 : 340) + 'px!important}' +
        '.app-promo-container{visibility:hidden!important}');
      const list = one('.image-list'), wide = phone && list && parseFloat(list.style.width);
      if (!wide) return;
      const zoom = (innerWidth / wide).toFixed(4);
      if (list.style.zoom !== zoom) list.style.zoom = zoom;
    };

    // The place to go to, until the pages around it have stopped changing their sizes.
    let held = null;
    for (const by of ['wheel', 'touchmove', 'pointerdown', 'keydown']) {
      addEventListener(by, () => { held = null; }, { capture: true, passive: true });
    }
    const hold = () => {
      const box = strip(), el = held && items()[held.page - 1];
      if (!box || !el) return;
      const r = el.getBoundingClientRect();
      const off = r.top - box.getBoundingClientRect().top + held.part * r.height;
      if (Math.abs(off) > 2) {
        box.scrollTop += off;
        held.since = performance.now();
      }
      const over = performance.now() - held.asked > 6000;
      if (over || performance.now() - held.since > 900) held = null;
    };

    // Where the strip is: a page, and how much of it is above the view.
    const place = () => {
      const box = strip();
      if (!box) return null;
      const top = box.getBoundingClientRect().top;
      const all = items().map((el) => el.getBoundingClientRect());
      const at = all.findIndex((r) => r.bottom > top + 1);
      if (at < 0) return [Math.max(0, all.length - 1), 1];
      return [at, Math.min(1, Math.max(0, (top - all[at].top) / Math.max(1, all[at].height)))];
    };
    const middle = (box) => {
      const y = box.getBoundingClientRect().top + box.clientHeight / 2;
      return items().findIndex((el) => el.getBoundingClientRect().bottom > y);
    };
    // Why there is nothing to read.
    const gate = () => {
      const panel = one('.purchase-panel');
      if (panel) {
        if (visible(one('.login-hinter', panel))) return ['sign_in', ''];
        const shown = all('.dialog-layout .slot-container', panel).find((d) => visible(d) && words(d));
        if (shown) return ['locked', words(shown).slice(0, 400)];
      }
      if (one('.reader-body canvas,.reader-first-image canvas')) return [null, ''];
      const said = all('.dialog-layout .slot-container,.reader-body,.error,.empty,[class*="error"]')
        .filter((el) => visible(el) && !el.closest('.manga-reader-ui') && !one('.vertical-mode,.horizontal-mode', el)).map(words).filter((t) => t && !/^載?载?入中|^\d+%$/.test(t));
      return ['nothing', (said[0] || '').slice(0, 400)];
    };
    const named = (part) => {
      const name = words(one('.read-nav ' + part));
      return name.includes('--') ? '' : name;
    };
    const state = () => {
      const progress = /(\d+)\s*\/\s*(\d+)/.exec(words(one('.progress-indicator')));
      const box = strip(), pages = one('.horizontal-mode');
      const [why, text] = gate();
      const drawn = box ? !!one('.vertical-mode .image-item.image-loaded') : !!pages && all('canvas', pages).some(visible);
      let page = progress ? +progress[1] : 0, total = progress ? +progress[2] : 0, end = false;
      if (box) {
        total = items().length;
        const at = middle(box);
        page = box.scrollTop < 2 ? Math.min(1, total) : at < 0 ? total : at + 1;
        // Before the pages have their sizes, everything is at the end.
        end = drawn && !held && total > 0 && box.scrollTop + box.clientHeight >= box.scrollHeight - 60;
      } else if (pages) {
        end = !!one('.app-promo-container', pages) && !all('canvas', pages).some(visible);
      }
      return {
        k: 'read', url: location.href,
        comic: named('.manga-title'), chapter: named('.episode'),
        page, pages: total, place: place(), end, strip: !!box, ready: drawn || end,
        spread: !!one('.images-container.double-page'),
        prev: !!chapterButton(false) && !chapterButton(false).disabled,
        next: !!chapterButton(true) && !chapterButton(true).disabled,
        gate: why, text,
      };
    };
    let told = '';
    const look = () => {
      if (!isChapter()) return;
      dress();
      hold();
      const now = state(), text = JSON.stringify(now);
      if (text === told) return;
      told = text;
      post(now);
    };
    let soon = 0;
    addEventListener('scroll', () => {
      if (!soon) soon = setTimeout(() => { soon = 0; look(); }, 120);
    }, { capture: true, passive: true });
    setInterval(look, 300);

    const slide = (to) => {
      const el = slider();
      if (!el) return;
      // It counts from 0 for single pages, and from 1 for two at a time.
      const value = Math.min(+el.max, Math.max(+el.min, +el.min + to - 1));
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, value);
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    };
    // Pages count from 1.
    // The site's scroll bar stops the browser's own smooth scrolling.
    let gliding = 0, aim = null;
    const glide = (box, by) => {
      cancelAnimationFrame(gliding);
      held = null;
      const from = box.scrollTop, start = performance.now();
      const to = aim = Math.max(0, Math.min(box.scrollHeight - box.clientHeight, (aim ?? from) + by));
      const still = window.yeduStill || matchMedia('(prefers-reduced-motion: reduce)').matches;
      const quick = still ? 1 : 220;
      const move = (now) => {
        const k = Math.min(1, Math.max(0, now - start) / quick);
        box.scrollTop = from + (to - from) * (1 - (1 - k) ** 3);
        if (k < 1) gliding = requestAnimationFrame(move);
        else aim = null;
      };
      gliding = requestAnimationFrame(move);
    };
    // A panel fills the window: the box with the pages gets larger, and the
    // site knows nothing of it. Touch screens have the browser's own zoom.
    let larger = 1, corner = null;
    const zoom = (x, y, by) => {
      const box = strip() || one('.horizontal-mode .ps-container');
      if (!box || (by === 1 && larger === 1)) return;
      if (larger === 1) corner = box.getBoundingClientRect();
      const still = window.yeduStill || matchMedia('(prefers-reduced-motion: reduce)').matches;
      box.style.transformOrigin = '0 0';
      box.style.transition = still ? 'none' : 'transform .2s ease-in-out';
      box.style.transform = by === 1 ? '' : `translate(${x + corner.left * (by - 1)}px,${y + corner.top * (by - 1)}px) scale(${by})`;
      larger = by;
    };
    const go = (page, part = 0) => {
      zoom(0, 0, 1);
      const box = strip(), all = items();
      cancelAnimationFrame(gliding);
      aim = null;
      held = null;
      if (box && page > all.length) box.scrollTop = box.scrollHeight;
      else if (box) held = { page, part, asked: performance.now(), since: performance.now() };
      else slide(page);
      look();
    };
    // Keys are ours as well: the site would turn a second page, some of them
    // when the key is let go.
    const TURNS = ['ArrowLeft', 'ArrowRight', ' ', 'PageUp', 'PageDown', 'Home', 'End'];
    for (const kind of ['keydown', 'keypress', 'keyup']) {
      addEventListener(kind, (e) => {
        const at = e.composedPath()[0];
        const asks = at instanceof Element && at.closest('input:not([type=range]),textarea,.dialog-layout,.purchase-panel');
        if (asks || e.key === 'Tab') return;
        e.stopImmediatePropagation();
        if (TURNS.includes(e.key) && !e.ctrlKey && !e.altKey && !e.metaKey) e.preventDefault();
      }, true);
    }
    // A click on the pictures is ours: it looks a word up, or turns the page.
    // On phones 夜读 takes the taps before the page sees them.
    if (!phone) {
      addEventListener('click', (e) => {
        const at = e.target instanceof Element && e.target;
        if (!e.isTrusted || !at || !at.closest('.vertical-mode,.horizontal-mode')) return;
        if (at.closest('a,button,.dialog-layout,.purchase-panel')) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        post({ k: 'click', x: e.clientX, y: e.clientY });
      }, true);
    }
    const LIST = '.manga-reader-ui .episode-list .list-item';
    const SETTING = '.reader-setting .view-setting .section';
    return {
      go,
      // One screen or one page further, or back.
      step: (by) => {
        const box = strip();
        if (box) glide(box, by * box.clientHeight * 0.85 / larger);
        else go(state().page + by);
      },
      chapter: (next) => {
        const b = chapterButton(next);
        zoom(0, 0, 1);
        if (b && !b.disabled) b.click();
      },
      openChapter: (n) => zoom(0, 0, 1) || press(LIST, n, '.episode-list-button button'),
      chapters: async () => {
        if (!one(LIST)) one('.episode-list-button button')?.click();
        for (let i = 0; i < 50 && !one(LIST); i++) await wait(100);
        post({
          k: 'chapters',
          at: all(LIST).findIndex((e) => e.classList.contains('selected')),
          list: all(LIST).map((e) => [words(one('.label', e)), !!one('.locked', e)]),
        });
      },
      settings: async () => {
        if (!one(SETTING)) one('.setting-button')?.click();
        for (let i = 0; i < 30 && !one(SETTING); i++) await wait(100);
        await wait(250);
        post({
          k: 'settings',
          list: all(SETTING).filter((s) => s.style.display !== 'none' && one('button', s)).map((s) => ({
            name: words(one('.section-title', s)),
            options: all('button', s).map(words),
            chosen: all('button', s).findIndex((b) => b.classList.contains('selected')),
            fixed: all('button', s).some((b) => b.disabled),
          })),
        });
      },
      choose: (name, option) => {
        const s = all(SETTING).find((e) => words(one('.section-title', e)) === name);
        const b = s && all('button', s).find((e) => words(e) === option);
        zoom(0, 0, 1);
        if (b && !b.disabled) b.click();
      },
      zoom,
      larger: () => larger,
      again: () => { told = ''; look(); },
    };
  };

  const app = { press, theme, more: () => scrollTo(0, document.documentElement.scrollHeight) };
  // The site moves the strip under the finger itself: it hardly glides, and
  // stands still while a page is drawn. The browser scrolls without the page,
  // but only if nothing on the strip listens to fingers.
  if (manga && !HIDDEN && window.yeduPort && isChapter()) {
    const listen = EventTarget.prototype.addEventListener;
    const scrolls = (el) => el instanceof Element && (el.classList.contains('ps') || el.classList.contains('ps-container'));
    EventTarget.prototype.addEventListener = function (kind, ...rest) {
      if (/^touch(start|move|end)$/.test(kind) && scrolls(this)) return undefined;
      return listen.call(this, kind, ...rest);
    };
    // On single pages it cancels every move, so that nothing can be zoomed.
    listen.call(window, 'touchmove', (e) => {
      const at = e.target instanceof Element && e.target;
      if (at && at.closest('.horizontal-mode') && !at.closest('.dialog-layout,.purchase-panel')) e.stopPropagation();
    }, { capture: true, passive: true });
  }
  if (manga && HIDDEN) hidden();
  if (manga && ROLE === 'shown' && isChapter()) Object.assign(app, reader());
  Object.defineProperty(window, '__yeduSite', { value: Object.freeze(app) });
  // Before the page draws itself.
  const css = '@THEME@';
  if (css[0] !== '@') {
    const dress = () => theme(css, '@DARK@' === '1');
    if (document.documentElement) dress();
    // The script can run before there is anything to put colours on.
    else new MutationObserver((_, o) => {
      if (!document.documentElement) return;
      o.disconnect();
      dress();
    }).observe(document, { childList: true });
  }
})();
