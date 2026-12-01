// The night version, after sprite.js: the same figure with a book, lit by a
// silk bag of fireflies (囊萤夜读). The loose fireflies are the app's.
const NP = { bag0: "#8a5a1c", bag1: "#d89a2b", bag2: "#ffd45e", bag3: "#fff0a8", core: "#fffde6", bug: "#7a4d12", blue: "#7fa2ee", blueD: "#4a66b8", blueL: "#a9c2ff", page: "#fff3d6", pageS: "#e8cf9a" };
const RIM_N = "#aab4ec";
const clampByte = v => Math.max(0, Math.min(255, Math.round(v)));
const toHex = a => "#" + a.map(v => clampByte(v).toString(16).padStart(2, "0")).join("");
const SKINS = new Set([P.s, P.S, P.p]), KEEP = new Set([P.K, P.w]);
const toneCache = new Map();
// Three steps of light per colour: moonlit, warm, close to the glow.
function tone(q, level) {
  if (KEEP.has(q)) return q; const key = q + level; if (toneCache.has(key)) return toneCache.get(key);
  const [r, g, b] = rgb(q), skin = SKINS.has(q);
  const v = level === 2 ? (skin ? [r*1.02 + 4, g*1.0 + 2, b*.86] : [r*1.14 + 20, g*1.05 + 12, b*.95 + 4])
    : level === 1 ? (skin ? [r*.98, g*.94, b*.88] : [r*.96 + 10, g*.88 + 6, b*.86 + 6])
    : (skin ? [r*.84, g*.82, b*.95 + 4] : [r*.66 + 4, g*.68 + 8, b*.86 + 26]);
  const h = toHex(v); toneCache.set(key, h); return h;
}
// The face and eyes keep one even light, so that both eyes match; elsewhere
// the edge of the glow is a checker of two tones.
function relight(g, lights, hd = 0) {
  const fx = X0 + 4, fy = Y0 + hd + 17;
  g.a.forEach((q, i) => { if (!q) return; const x = i % W, y = Math.floor(i/W); let l = 0;
    const hair = q === P.h || q === P.H || q === P.g;
    if (lights.face && !hair && x >= fx && x < fx + 20 && y >= Y0 + hd + 8 && y < fy + 11) { g.a[i] = tone(q, 1); return; }
    for (const [lx, ly, near, far] of lights) { const d = Math.hypot(x - lx, (y - ly)*.95); const j = (x + y) % 2 ? 1.5 : -1.5; l = Math.max(l, d < near ? 2 : d + j < far ? 1 : 0); }
    g.a[i] = tone(q, l); });
  return g;
}
function bag(cx, top, s) { // hangs from its cord; (cx, top) is where it is held
  const g = new Px(), sw = Math.round(Math.sin(TAU*(s.t - .15))*s.wind*.8), x = cx + sw;
  g.add(layer(a => { a.put(cx, top, P.r); a.put(cx + (sw ? Math.sign(sw) : 0), top + 1, P.r); a.put(x, top + 2, P.r); }));
  g.add(layer(a => { a.art(x - 4, top + 3, { o: NP.bag1, y: NP.bag2, l: NP.bag3, c: NP.core, d: NP.bag0, r: P.r, R: P.R },
    ["...rrr...", "...yRy...", "..oyyyo..", ".oyylyyo.", ".oylclyo.", "oyylccyyo", "oyylclyyo", ".oyyllyo.", "..oyyyo..", "...ooo..."]); 
    // The fireflies inside wander.
    const k = Math.floor(s.t*N/3); for (const [i, j] of [[[2, 6], [5, 8], [6, 5]], [[3, 8], [5, 5], [6, 7]], [[2, 7], [4, 9], [6, 6]], [[3, 5], [5, 7], [2, 8]]][k % 4]) a.put(x - 4 + i, top + 3 + j, NP.bug);
  }));
  return g;
}
function book(x, y) { // open, its covers towards us, as on the icon
  return layer(a => { const m = { b: NP.blue, d: NP.blueD, l: NP.blueL, p: NP.page, c: NP.core };
    a.art(x, y, m, ["..pppp.pppp..", ".pbbbbpbbbbp.", "bblllbcblllbb", "blllbbcbblllb", "bllbbbdbbbllb", "blbbbbdbbbbbb", "bbbbbbdbbbbbb", ".dddbbdbbddd.", "....dd.dd...."]); });
}
function armsNight(s, dy) {
  const g = new Px(), top = new Px(), x = X0, y = YB + dy; let lights;
  if (s.pose === "idle") {
    g.add(sleeve([[x+20, y+1], [x+23, y+3], [x+25, y+10], [x+20, y+14], [x+15, y+12], [x+18, y+6]], [[x+15, y+12], [x+20, y+14], [x+21, y+12.6], [x+16, y+10.4]], [[x+22, y+3], [x+23, y+5], [x+23, y+7], [x+22, y+9]]));
    g.add(sleeve([[x+8, y+1], [x+5, y+3], [x, y+4], [x, y+12], [x+6, y+13], [x+9, y+7]], [[x, y+4], [x, y+12], [x+1.8, y+12.4], [x+1.8, y+3.6]], [[x+5, y+4], [x+4, y+6], [x+4, y+8], [x+4, y+10]]));
    g.add(hand(x-3, y+3));
    const b = new Px(); b.add(book(x+10, y+3)); const h = new Px(); h.add(hand(x+22, y+8));
    lights = [[x-3, y+13, 9, 27], [x+17, y+4, 4, 10]];
    return { g, over: () => { const o = new Px(); o.add(b); o.add(relight(h, lights)); o.add(bag(x-2, y+6, s)); return o; }, lights };
  }
  if (s.pose === "play") {
    const m = Y0 + dy + 25;
    g.add(sleeve([[x+8, y+1], [x+3, y+3], [x-1, y], [x-4, y+1], [x-5, y+10], [x+2, y+11], [x+9, y+7]], [[x-4, y+1], [x-5, y+10], [x-3.4, y+10.4], [x-2.4, y+.6]], [[x-1, y+3], [x-1, y+5], [x, y+6], [x+1, y+8]]));
    g.add(sleeve([[x+20, y+1], [x+22, y+6], [x+15, y+12], [x+7, y+11], [x+6, y+2], [x+9, y+1], [x+14, y+6]], [[x+6, y+2], [x+7, y+11], [x+8.6, y+11.4], [x+8, y+1.4]], [[x+11, y+4], [x+12, y+7], [x+15, y+9], [x+18, y+6]]));
    g.add(flute(x-10, m, x+16, m, s)); g.add(hand(x-4, m)); g.add(hand(x+6, m));
    lights = [[x+18, y+16, 8, 25]];
    return { g, over: () => bag(x+18, y+8, s), lights };
  }
  g.add(sleeve([[x+20, y+2], [x+25, y+2], [x+30, y-5], [x+34, y-4], [x+36, y+5], [x+28, y+8], [x+20, y+7]], [[x+32.6, y-4.4], [x+34, y-4], [x+36, y+5], [x+34, y+5.6]], [[x+23, y+4], [x+27, y+2], [x+29, y], [x+31, y-2]]));
  g.add(hand(x+30, y-8));
  g.add(sleeve([[x+8, y+2], [x+3, y+2], [x-2, y-5], [x-6, y-4], [x-8, y+5], [x, y+8], [x+8, y+7]], [[x-4.6, y-4.4], [x-6, y-4], [x-8, y+5], [x-6, y+5.6]], [[x+5, y+4], [x+1, y+2], [x-1, y], [x-3, y-2]]));
  g.add(hand(x-9, y-20+12));
  lights = [[x-9, y-1, 9, 30]];
  return { g, over: () => bag(x-8, y-6, s), lights };
}
const cacheN = new Map();
function frameNight(pose, i, eyes, mouth) {
  const key = [pose, i, eyes, mouth].join("|"); if (cacheN.has(key)) return cacheN.get(key);
  const cheer = pose === "cheer", s = { pose, t: i/N, eyes, mouth, wind: cheer ? 1.4 : 1, lift: cheer ? 2 : 0, brow: cheer ? 1 : 0, blush: cheer }, hd = Math.sin(TAU*s.t) > 0 ? 1 : 0;
  const A = armsNight(s, pose === "play" ? hd : 0), g = new Px();
  g.add(tail(s, 0, hd)); g.add(body(s)); g.add(head(s, 0, hd)); g.add(A.g);
  // Small holes are dark, not rimmed (as by day).
  const seen = new Uint8Array(W*H), fill = () => { seen.fill(0); for (let k = 0; k < W*H; k++) if (!g.a[k] && !seen[k]) { const st = [k], area = []; let open = false; seen[k] = 1;
    while (st.length) { const q = st.pop(), x = q % W, y = Math.floor(q/W); area.push(q); if (!x || !y || x === W-1 || y === H-1) open = true;
      for (const [a, b] of [[x-1, y], [x+1, y], [x, y-1], [x, y+1]]) if (a >= 0 && b >= 0 && a < W && b < H && !g.a[b*W+a] && !seen[b*W+a]) { seen[b*W+a] = 1; st.push(b*W+a); } }
    if (!open && area.length < 12) for (const q of area) g.a[q] = P.K; } };
  A.lights.face = true; relight(g, A.lights, hd); g.add(A.over()); fill();
  // The eyes catch the glow.
  if (eyes === "open") for (const [x, y] of [[X0 + 7, Y0 + hd + 22], [X0 + 19, Y0 + hd + 22]]) g.put(x, y, NP.bag2);
  cacheN.set(key, g); return g;
}
