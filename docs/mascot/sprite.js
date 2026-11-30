const W = 70, H = 78, TAU = Math.PI * 2;
const hit = document.createElement("canvas").getContext("2d");

class Px {
  constructor() { this.a = new Array(W*H).fill(null); }
  put(x, y, q) { x = Math.round(x); y = Math.round(y); if (x >= 0 && y >= 0 && x < W && y < H) this.a[y*W + x] = q; }
  get(x, y) { return x >= 0 && y >= 0 && x < W && y < H ? this.a[y*W + x] : null; }
  // Fill a path; `over` limits it to pixels already of one of those colours.
  fill(d, q, over) { const p = d instanceof Path2D ? d : new Path2D(d);
    for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) if ((!over || over.includes(this.a[y*W + x])) && hit.isPointInPath(p, x + .5, y + .5)) this.a[y*W + x] = q; return this; }
  // A one-pixel curve, with the corner pixels of steps taken out.
  curve(p, q, over, t0 = 0, t1 = 1, off = 0) { const pts = [];
    for (let k = 0; k <= 160; k++) { const t = t0 + (t1-t0)*k/160, c = bz(p, t), a = bz(p, Math.max(0, t-.01)), b = bz(p, Math.min(1, t+.01)), d = Math.hypot(b[0]-a[0], b[1]-a[1]) || 1;
      const x = Math.floor(c[0] - (b[1]-a[1])/d*off), y = Math.floor(c[1] + (b[0]-a[0])/d*off), l = pts[pts.length-1]; if (!l || l[0] !== x || l[1] !== y) pts.push([x, y]); }
    for (let i = 1; i < pts.length-1; i++) { const a = pts[i-1], c = pts[i], b = pts[i+1]; if (a[0] !== b[0] && a[1] !== b[1] && (a[0] === c[0] || a[1] === c[1]) && (b[0] === c[0] || b[1] === c[1])) pts.splice(i, 1); }
    for (const [x, y] of pts) if (!over || over.includes(this.get(x, y))) this.put(x, y, q); return this; }
  // A lock: tapers from w0 to w1, fattest at `belly` along it.
  lock(p, w0, w1, q, belly = 0, over) { return this.fill(strip(p, u => (w0 + (w1 - w0)*u) + belly*Math.sin(Math.PI*u)), q, over); }
  rect(x, y, w, h, q) { for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) this.put(x + i, y + j, q); return this; }
  art(x, y, map, rows) { rows.forEach((r, j) => [...r].forEach((c, i) => c !== "." && map[c] && this.put(x + i, y + j, map[c]))); return this; }
  outline(col) { const s = this.a.slice(); for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) if (!s[y*W + x]) {
      const n = [x && s[y*W + x-1], x < W-1 && s[y*W + x+1], y && s[(y-1)*W + x], y < H-1 && s[(y+1)*W + x]].find(Boolean); if (n) this.a[y*W + x] = typeof col === "function" ? col(n) : col; } return this; }
  add(o, dx = 0, dy = 0) { o.a.forEach((q, i) => { if (q) this.put(i % W + dx, Math.floor(i/W) + dy, q); }); return this; }
}
const bz = (p, t) => { const u = 1-t; return [0, 1].map(i => u*u*u*p[0][i] + 3*u*u*t*p[1][i] + 3*u*t*t*p[2][i] + t*t*t*p[3][i]); };
function strip(p, width) {
  const L = [], R = [];
  for (let k = 0; k <= 28; k++) { const t = k/28, a = bz(p, Math.max(0, t-.01)), b = bz(p, Math.min(1, t+.01)), c = bz(p, t), d = Math.hypot(b[0]-a[0], b[1]-a[1]) || 1, w = Math.max(.35, width(t)/2);
    L.push([c[0] - (b[1]-a[1])/d*w, c[1] + (b[0]-a[0])/d*w]); R.push([c[0] + (b[1]-a[1])/d*w, c[1] - (b[0]-a[0])/d*w]); }
  const o = new Path2D(); [...L, ...R.reverse()].forEach((q, i) => i ? o.lineTo(...q) : o.moveTo(...q)); o.closePath(); return o;
}
// A 64 x 68 sprite: huge head, tiny body. The face is placed by hand; both
// eyes sit on the same rows and mirror about the face's centre line.
const P = { K: "#0d0a18", h: "#322f38", H: "#545059", g: "#aaa7b3", k: "#1a1420", s: "#ffe2c8", S: "#f6bda0", p: "#ee9a8d", l: "#5c2238", w: "#ffffff", E: "#34313c", e: "#75727f", f: "#b4b1bd", G: "#c8404a",
  m: "#a8434a", t: "#7e2233", T: "#f08a8c", c: "#54545e", C: "#3b3b44", L: "#7d7d89", o: "#292931", O: "#1b1b22", r: "#cf2436", R: "#8a1526", q: "#f0606c", j: "#9fdcc7", F: "#3a3444", x: "#8c8399", y: "#df8e1d", v: "#8839ef", z: "#179299", b: "#5e86b8", n: "#f7efdc" };
const HEAD = [
  "..........hhhhhhhh..........", ".......hhhhhHHhhhhhhh.......", ".....hhhhhHHhhhhhhhhhhh.....", "....hhhgghhhhkhhhhhhgHhh....",
  "...hhhghhhhhkhhhkhhhhhghh...", "..hhhghhhhhkhhhhhkhhhhhghh..", "..hhHhhhhhkhhhhhhhkhhhhhHh..", ".hhHhhhhhkhhhhhhhhhkhhhhHhh.",
  ".hhhhhhhhhhhhhhkkhhhkhhhhhh.", ".hhhhhhhhhhhhhkSskhhhkhhhhh.", "hhhhhhkhhhhhhhkSsskhhhkhhhhh", "hhhhhkhhhhhhhkSssssSkhhkhhhh",
  "hhhhkhhhhhhhhkSsssssSkhkhhhh", "hhhkhhhhkhhhhkSssssssSkhhhhh".slice(0, 28), "hhkhhhhkSkhhhkSsssssssSkhhhh", "hhkhhhkSSkhhhkSssssssssSkhhh",
  "hhhkkkSSSSkhkSsssssssssskhhh", "hhhSSssssssksssssssssssSShhh", ...Array(6).fill("hhhsssssssssssssssssssssshhh".slice(0, 28)),
  "hhhsssssssssssssssssssssshhh", "hhh.ssssssssssssssssssss.hhh", "hh...ssssssssssssssssss...hh", "hh......ssssssssssss......hh"];
const EYE_L = [".kkkkk.", "kkEEEEk", "kwEWEEw", ".wEWeEw", ".wEeGew", "..efee."], EYE_R = [".kkkkk.", "kEEEEkk", "wEWEEwk", "wEWeEw.", "wEeGew.", ".efee.."];
HEAD.forEach((r, i) => { if (r.length !== 28) throw new Error("head " + i + " " + r.length); });
const X0 = 17, Y0 = 19, YB = Y0 + 28;
const layer = fn => { const g = new Px(); fn(g); return g.outline(P.K); };
const poly = (g, pts, q) => g.fill("M" + pts.map(p => p.join(" ")).join("L") + "Z", q);

function tail(s, dx, dy) {
  const w = (k, a) => Math.sin(TAU*(s.t - k))*a*s.wind, u = s.lift, M = p => p.map(c => [c[0] + X0 + dx, c[1] + Y0 + dy]), g = new Px();
  g.add(layer(a => { a.fill(strip(M([[18, 1], [26, -12], [38 + w(.1, 1), 2 - u], [41 + w(.35, 2), 24 - u]]), t => 8 + 3*Math.sin(Math.PI*t) - 8*t), P.h);
    a.fill(strip(M([[18, 1], [25, -9], [34 + w(.1, 1), 8 - u], [33 + w(.3, 2), 33 - u]]), t => 8 + 3*Math.sin(Math.PI*t) - 8*t), P.h);
    a.fill(strip(M([[18, 1], [24, -12], [42 + w(.1, 1), -4 - u], [46 + w(.3, 1), 12 - u]]), t => 8 - 7.6*t), P.h); a.fill(strip(M([[19, 2], [24, 4], [29, 14 - u], [28 + w(.3, 1), 27 - u]]), t => 6 - 5.6*t), P.h);
    a.fill(strip(M([[20, 0], [27, -8], [34 + w(.1, 1), 2 - u], [36 + w(.3, 1), 17 - u]]), t => 2.4*Math.sin(Math.PI*t)), P.H);
    a.curve(M([[20, -3], [27, -10], [35 + w(.1, 1), -4 - u], [38 + w(.3, 1), 8 - u]]), P.g, [P.h, P.H]); a.curve(M([[20, 2], [26, -4], [31, 8 - u], [31 + w(.3, 1), 24 - u]]), P.k, [P.h, P.H]); }));
  g.add(layer(a => { const R = M([[20, 0], [26, -11], [33 + w(.2, 1), -9 - u], [39 + w(.4, 1), -4 - u + w(.4, 1.5)]]); a.fill(strip(R, t => 2.8 - .8*t), P.r); a.curve(R, P.q, [P.r], .15, .5, .6); }));
  g.add(layer(a => { const R = M([[20, 3], [27, 2], [31, 12 - u], [35 + w(.4, 2), 21 - u]]); a.fill(strip(R, t => 3 - .6*t), P.r); a.curve(R, P.R, [P.r], .1, 1, .8); }));
  return g;
}
function head(s, dx, dy) {
  const g = new Px(), x = X0 + dx, y = Y0 + dy, w = (k, a) => Math.sin(TAU*(s.t - k))*a*s.wind;
  g.add(layer(a => { // gathered root and tie
    poly(a, [[x+13, y+1], [x+14, y-3], [x+19, y-5], [x+22, y-3], [x+22, y+2]], P.h); a.put(x+16, y-3, P.g); a.put(x+17, y-4, P.g); }));
  g.add(layer(a => { a.art(x, y, P, HEAD);
    for (let j = 24; j < 28; j++) for (const e of [0, 1, 26, 27]) a.put(x+e, y+j, P.h);
    // Long locks beside the face, flicked strands.
    const lock = (p, w0) => a.fill(strip(p.map(c => [c[0]+x, c[1]+y]), t => w0*(1 - .8*t)), P.h);
    lock([[1.5, 24], [1.5, 30], [.5, 33], [2 + w(.2, .8), 40]], 3); lock([[26.5, 24], [26.5, 30], [27.5, 33], [26 + w(.25, .8), 40]], 3);
    lock([[1, 11], [-2, 14], [-4, 15], [-7 + w(.2, .7), 14]], 4.4); lock([[2, 4], [-1, 6], [-2, 8], [-4 + w(.1, .5), 8]], 3); lock([[0, 17], [-2, 20], [-3, 21], [-6 + w(.3, .7), 21]], 3.6); lock([[27, 14], [30, 17], [31, 18], [34 + w(.3, .7), 17]], 3.6); lock([[27, 20], [29, 23], [30, 24], [32 + w(.3, .7), 24]], 3);
    a.put(x+1, y+25, P.H); a.put(x+1, y+27, P.H); a.put(x+1, y+29, P.H); a.put(x+26, y+26, P.H); a.put(x+26, y+28, P.H);
    const clump = (d, q) => a.fill(strip(d.map(c => [c[0]+x, c[1]+y]), t => 3*Math.sin(Math.PI*Math.min(1, t + .15)) * (1 - .3*t)), q, [P.h]);
    clump([[12, 3], [7, 5], [5, 9], [4, 14]], P.H); clump([[14, 6], [11, 9], [10, 12], [11, 16]], P.H); clump([[17, 4], [21, 6], [23, 9], [24, 14]], P.H); clump([[2, 14], [2, 18], [1, 22], [1, 28]], P.H); clump([[26, 15], [26, 19], [27, 23], [26, 29]], P.H);
    for (const [i, j, n] of [[6, 5, 3], [7, 4, 2], [8, 8, 3], [20, 5, 2], [21, 6, 3], [23, 10, 2], [12, 4, 2]]) for (let m = 0; m < n; m++) if ([P.h, P.H].includes(a.get(x+i, y+j+m))) a.put(x+i, y+j+m, P.g);
    // Face.
    const b = s.brow;
    a.rect(x+18, y+15-b, 5, 1, P.k); a.rect(x+17, y+16-b, 3, 1, P.k);
    const E = { ...P, W: P.w };
    if (s.eyes === "open") { a.art(x+4, y+18, E, EYE_L); a.art(x+17, y+18, E, EYE_R); a.rect(x+6, y+24, 3, 1, P.S); a.rect(x+19, y+24, 3, 1, P.S); }
    else if (s.eyes === "happy") for (const e of [4, 17]) a.art(x+e, y+20, P, ["..kkk..", ".kkkkk.", "kk...kk"]);
    else for (const e of [4, 17]) a.art(x+e, y+21, P, ["k.....k", "kk...kk", ".kkkkk."]);
    a.put(x+4, y+25, P.S); a.put(x+23, y+25, P.S); for (const e of [5, 6, 21, 22]) a.put(x+e, y+25, s.blush ? P.p : P.S);
    if (s.mouth === 0) { a.rect(x+13, y+25, 2, 1, P.m); }
    if (s.mouth === 1) a.rect(x+13, y+25, 2, 1, P.t);
    if (s.mouth === 2) { a.rect(x+12, y+25, 4, 1, P.t); a.rect(x+13, y+26, 2, 1, P.T); }
    if (s.mouth === 3) { a.rect(x+12, y+24, 4, 2, P.t); a.rect(x+13, y+26, 2, 1, P.T); }
  }));
  g.add(layer(a => { a.rect(x+15, y-1, 7, 2, P.r); a.rect(x+15, y, 7, 1, P.R); a.put(x+16, y-1, P.q); a.put(x+17, y-1, P.q); }));
  return g;
}
const half = ["....rrss", "...crrss", "..ccrrss", ".cccorrs", "cccCorrs", "cccCoorr", ".CCCooor", "..rrrrrr", "..RRRRRR", "..cCoooo", "..cCoooo", ".ccCoooo", ".cLCooOo", ".cLCooOo", "ccLCooOo", "ccLCooOo", "ccLCooOo", "crrCooOo", "rr.ooooo", "....ooo.", "...OOOO.", "...OLOO.", "...OLOO.", "...OOOO.", "..OOOOO."];
function body(s) {
  const g = new Px(), y = YB, w = Math.round(Math.sin(TAU*(s.t - .1))*s.wind*.8);
  g.add(layer(a => half.forEach((r, j) => [...r, ...[...r].reverse()].forEach((q, i) => q !== "." && a.put(X0 + 6 + i + (j > 10 && j < 19 && (i < 4 || i > 11) ? w : 0), y + j, P[q])))));
  // Crossed collar, knot, sash tails.
  for (const [i, j] of [[10, 3], [10, 4], [9, 5], [8, 6], [10, 2], [11, 2], [11, 1]]) g.put(X0 + 6 + i, y + j, P.R);
  g.add(layer(a => { a.rect(X0+12, y+7, 3, 2, P.r); a.put(X0+12, y+7, P.q); a.rect(X0+12 + (w > 0 ? 1 : 0), y+9, 1, 6, P.r); a.rect(X0+14 + (w > 0 ? 1 : 0), y+9, 1, 4, P.R); }));
  return g;
}
function flute(x0, y0, x1, y1, s) {
  const g = new Px(), sw = Math.round(Math.sin(TAU*(s.t - .2))*s.wind);
  g.add(layer(a => { a.put(x0, y0+1, P.R); a.put(x0, y0+2, P.R); a.rect(x0-1, y0+3, 2, 2, P.j); a.rect(x0-1 + sw, y0+5, 3, 6, P.r); a.rect(x0 + sw, y0+6, 1, 5, P.R); a.put(x0-1 + sw, y0+5, P.q); }));
  g.add(layer(a => { const n = Math.max(Math.abs(x1-x0), Math.abs(y1-y0)); for (let k = 0; k <= n; k++) { const x = x0 + (x1-x0)*k/n, y = y0 + (y1-y0)*k/n, r = k < 2 || k === n-2, v = Math.abs(y1-y0) > Math.abs(x1-x0);
    a.put(x, y, r ? P.q : P.x); a.put(x + (v ? 1 : 0), y + (v ? 0 : 1), r ? P.r : P.F); if (!r && k % 4 === 2) a.put(x, y, P.K); } }));
  return g;
}
const hand = (x, y) => layer(a => { a.rect(x, y, 3, 3, P.s); a.put(x+2, y+2, P.S); a.put(x+1, y+2, P.S); });
const sleeve = (pts, cuff, lit) => layer(a => { poly(a, pts, P.c); if (lit) a.curve(lit, P.L, [P.c]); if (cuff) poly(a, cuff, P.r); });
function arms(s, dy) {
  const g = new Px(), x = X0, y = YB + dy;
  if (s.pose === "idle") {
    g.add(sleeve([[x+20, y+1], [x+23, y+3], [x+26, y+12], [x+19, y+12], [x+19, y+6]], [[x+19, y+10.5], [x+25.4, y+10.5], [x+26, y+12], [x+19, y+12]], [[x+22, y+3], [x+23, y+5], [x+24, y+7], [x+24, y+9]]));
    g.add(hand(x+21, y+12));
    g.add(sleeve([[x+8, y+1], [x+5, y+3], [x, y+7], [x+1, y+14], [x+7, y+13], [x+9, y+7]], [[x, y+7], [x+1, y+14], [x+2.6, y+14], [x+2, y+6.6]], [[x+5, y+5], [x+4, y+7], [x+4, y+9], [x+4, y+11]]));
    g.add(flute(x-2, y+13, x-2, y-9, s)); g.add(hand(x-3, y+5));
  } else if (s.pose === "play") {
    const m = Y0 + dy + 25;
    g.add(sleeve([[x+8, y+1], [x+3, y+3], [x-1, y], [x-4, y+1], [x-5, y+10], [x+2, y+11], [x+9, y+7]], [[x-4, y+1], [x-5, y+10], [x-3.4, y+10.4], [x-2.4, y+.6]], [[x-1, y+3], [x-1, y+5], [x, y+6], [x+1, y+8]]));
    g.add(sleeve([[x+20, y+1], [x+22, y+6], [x+15, y+12], [x+7, y+11], [x+6, y+2], [x+9, y+1], [x+14, y+6]], [[x+6, y+2], [x+7, y+11], [x+8.6, y+11.4], [x+8, y+1.4]], [[x+11, y+4], [x+12, y+7], [x+15, y+9], [x+18, y+6]]));
    g.add(flute(x-10, m, x+16, m, s)); g.add(hand(x-4, m)); g.add(hand(x+6, m));
  } else {
    g.add(sleeve([[x+20, y+2], [x+25, y+2], [x+30, y-5], [x+34, y-4], [x+36, y+5], [x+28, y+8], [x+20, y+7]], [[x+32.6, y-4.4], [x+34, y-4], [x+36, y+5], [x+34, y+5.6]], [[x+23, y+4], [x+27, y+2], [x+29, y], [x+31, y-2]]));
    g.add(hand(x+30, y-8));
    g.add(sleeve([[x+8, y+2], [x+3, y+2], [x-2, y-5], [x-6, y-4], [x-8, y+5], [x, y+8], [x+8, y+7]], [[x-4.6, y-4.4], [x-6, y-4], [x-8, y+5], [x-6, y+5.6]], [[x+5, y+4], [x+1, y+2], [x-1, y], [x-3, y-2]]));
    g.add(flute(x-8, y+1, x-8, y-21, s)); g.add(hand(x-9, y-8));
  }
  return g;
}
const N = 12, cache = new Map();
function frameOf(pose, i, eyes, mouth) {
  const key = [pose, i, eyes, mouth].join("|"); if (cache.has(key)) return cache.get(key);
  const cheer = pose === "cheer", s = { pose, t: i/N, eyes, mouth, wind: cheer ? 1.4 : 1, lift: cheer ? 2 : 0, brow: cheer ? 1 : 0, blush: cheer }, hd = Math.sin(TAU*s.t) > 0 ? 1 : 0, hx = 0;
  const g = new Px(); g.add(tail(s, hx, hd)); g.add(body(s)); if (pose !== "play") g.add(arms(s, 0)); g.add(head(s, hx, hd)); if (pose !== "idle") { if (pose === "cheer") g.add(arms(s, 0)); else g.add(arms(s, hd)); }
  if (pose === "idle") g.add(arms(s, 0));
  const seen = new Uint8Array(W*H);
  for (let k = 0; k < W*H; k++) if (!g.a[k] && !seen[k]) { const st = [k], area = []; let open = false; seen[k] = 1;
    while (st.length) { const q = st.pop(), x = q % W, y = Math.floor(q/W); area.push(q); if (!x || !y || x === W-1 || y === H-1) open = true;
      for (const [a, b] of [[x-1, y], [x+1, y], [x, y-1], [x, y+1]]) if (a >= 0 && b >= 0 && a < W && b < H && !g.a[b*W+a] && !seen[b*W+a]) { seen[b*W+a] = 1; st.push(b*W+a); } }
    if (!open && area.length < 12) for (const q of area) g.a[q] = P.K; }
  cache.set(key, g); return g;
}
const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i+2), 16));
const NOTE = ["..xx.", "..x.x", "..x..", "xxx..", "xxx.."], S1 = [".x.", "xxx", ".x."], S2 = ["..x..", "..x..", "xxxxx", "..x..", "..x.."];
function paint(cv, g, up, rim, ink, t, pose) {
  const c = cv.getContext("2d"), im = c.createImageData(W, H), set = (x, y, q, a = 255) => { if (x >= 0 && y >= 0 && x < W && y < H) { const k = (y*W + x)*4; im.data[k] = q[0]; im.data[k+1] = q[1]; im.data[k+2] = q[2]; im.data[k+3] = a; } };
  for (let j = 0; j < 4; j++) for (let x = 19 + [2, 0, 0, 3][j]; x < 43 - [2, 0, 0, 3][j]; x++) set(x, 70 + j, [40, 60, 120], 90);
  const r = rgb(rim), o = (x, y) => g.get(x, y + up);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) if (!o(x, y) && (o(x-1, y) || o(x+1, y) || o(x, y-1) || o(x, y+1))) set(x, y, r);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) { const q = o(x, y); if (q) set(x, y, rgb(q)); }
  const stamp = (rows, x, y, q) => rows.forEach((l, j) => [...l].forEach((v, i) => v === "x" && set(Math.round(x) + i, Math.round(y) + j, q)));
  if (pose === "cheer") for (let n = 0; n < 8; n++) { const q = (t*.5 + n*.618) % 1, a = n*2.4; if (q < .85) stamp(q > .2 && q < .6 ? S2 : S1, 33 + Math.cos(a)*(25 + q*5), 36 + Math.sin(a)*(25 + q*5), rgb([P.q, P.y, P.v, P.z][n % 4])); }
  if (pose === "play") for (let n = 0; n < 3; n++) { const q = (t*.28 + n/3) % 1; if (q < .86) stamp(NOTE, 8 - q*5 + Math.sin(q*9 + n)*2, 36 - q*32, rgb(ink)); }
  c.putImageData(im, 0, 0);
}
