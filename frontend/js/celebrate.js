// Celebration after uploading a clip: confetti + a soft two-tone sound + praise.
// Classic script (global scope). Called from upload.js through queueCelebration().
// 1 clip = yellow with white and a bit of purple, 2 = more purple, 3+ = pastel rainbow.

const CELEBRATE_LINES = [tx("celebrate.line1"), tx("celebrate.line2"), tx("celebrate.line3"), tx("celebrate.line4")];
let celebrateCount = 0, celebrateTimer = 0, celebrateCtx = null;

function queueCelebration(n = 1) {
  celebrateCount += n;
  clearTimeout(celebrateTimer);
  // Clips saved shortly after each other are celebrated together.
  celebrateTimer = setTimeout(() => { const n = celebrateCount; celebrateCount = 0; celebrateUpload(n); }, 900);
}

function celebrateUpload(n = 1) {
  const head = tx("celebrate.head", { n });
  toast(`${head} ${CELEBRATE_LINES[Math.random() * CELEBRATE_LINES.length | 0]}`);
  celebrateChime();
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  celebrateConfetti(n);
}

function celebrateChime() {
  try {
    celebrateCtx = celebrateCtx || new (window.AudioContext || window.webkitAudioContext)();
    const ac = celebrateCtx;
    if (ac.state === "suspended") ac.resume();
    const t = ac.currentTime;
    const lp = ac.createBiquadFilter(); lp.type = "lowpass"; lp.frequency.value = 2200;
    lp.connect(ac.destination);
    [[392, 0], [523.25, 0.11]].forEach(([fq, dt]) => {
      [1, 2].forEach((h) => {
        const o = ac.createOscillator(), g = ac.createGain();
        o.type = "sine"; o.frequency.value = fq * h;
        g.gain.setValueAtTime(0.0001, t + dt);
        g.gain.exponentialRampToValueAtTime(h === 1 ? 0.06 : 0.013, t + dt + 0.03);
        g.gain.exponentialRampToValueAtTime(0.0001, t + dt + 1.1);
        o.connect(g).connect(lp); o.start(t + dt); o.stop(t + dt + 1.2);
      });
    });
  } catch { /* no sound */ }
}

function celebrateOrigin() {
  const dlg = document.getElementById("upload");
  const pill = document.getElementById("upload-pill");
  const target = dlg && dlg.open ? dlg : pill && !pill.hidden ? pill : null;
  if (target) { const r = target.getBoundingClientRect(); return [r.left + r.width / 2, r.top + Math.min(r.height / 2, 120)]; }
  return [innerWidth / 2, innerHeight * 0.4];
}

function celebrateConfetti(n) {
  const rnd = (a, b) => a + Math.random() * (b - a);
  const pal = n >= 3
    ? () => `hsl(${Math.round(rnd(0, 360))} 85% ${Math.round(rnd(66, 76))}%)`
    : () => (n === 1
      ? ["#EFE521", "#EFE521", "#EFE521", "#FFF6A3", "#FFFFFF", "#7C5CFF"]
      : ["#EFE521", "#EFE521", "#FFF6A3", "#FFFFFF", "#7C5CFF", "#B9A9FF"])[Math.random() * 6 | 0];
  const c = document.createElement("canvas");
  c.className = "celebrate-canvas"; c.setAttribute("aria-hidden", "true");
  c.setAttribute("popover", "manual");                 // top layer -> above an open modal dialog
  document.body.append(c);
  try { c.showPopover(); } catch { /* older browser: just a fixed layer */ }
  const g = c.getContext("2d"), dpr = Math.min(2, devicePixelRatio || 1);
  const w = innerWidth, h = innerHeight;
  c.width = Math.round(w * dpr); c.height = Math.round(h * dpr); g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const bits = [];
  const add = (x, y, a, sp) => bits.push({
    x, y, vx: Math.cos(a) * sp, vy: Math.sin(a) * sp, w: rnd(6, 10), h: rnd(3, 5), r: rnd(1.2, 2.2),
    rot: rnd(0, 6.3), vr: rnd(-0.25, 0.25), flip: rnd(0, 6.3), vf: rnd(0.12, 0.3), c: pal(),
    life: rnd(2200, 3000), spark: Math.random() < 0.2,
  });
  const [ox, oy] = celebrateOrigin();
  for (let i = 0; i < 26; i++) add(ox, oy, rnd(0, Math.PI * 2), rnd(2.5, 7.5));
  const s0 = Math.max(0.9, h / 700), per = 45 + Math.min(n, 3) * 12;
  for (const [x, dir] of [[4, 1], [w - 4, -1]]) for (let i = 0; i < per; i++) add(x, h - 4, -Math.PI / 2 + dir * rnd(0.25, 0.8), rnd(9, 16) * s0);
  if (n >= 2) setTimeout(() => { for (const [x, dir] of [[4, 1], [w - 4, -1]]) for (let i = 0; i < 35; i++) add(x, h - 4, -Math.PI / 2 + dir * rnd(0.25, 0.8), rnd(9, 15) * s0); }, 380);
  if (n >= 3) setTimeout(() => { for (let i = 0; i < 50; i++) add(w / 2, h * 0.35, rnd(0, Math.PI * 2), rnd(2.5, 7.5)); }, 760);

  let last = 0;
  const loop = (now) => {
    const dt = last ? Math.min(40, now - last) : 16.7; last = now;
    const f = dt / 16.7, d = Math.pow(0.985, f);
    g.clearRect(0, 0, w, h);
    for (let i = bits.length - 1; i >= 0; i--) {
      const b = bits[i];
      b.life -= dt;
      if (b.life <= 0 || b.y > h + 30) { bits.splice(i, 1); continue; }
      b.vx *= d; b.vy = b.vy * d + 0.17 * f; if (b.vy > 3.4) b.vy = 3.4;
      b.flip += b.vf * f; b.rot += b.vr * f;
      b.x += (b.vx + Math.sin(b.flip) * 0.6) * f; b.y += b.vy * f;
      const a = Math.min(1, b.life / 450);
      if (b.spark) {
        g.globalAlpha = a * (0.55 + 0.45 * Math.sin(now / 40 + b.rot * 5));
        g.fillStyle = "#FFF6A3"; g.beginPath(); g.arc(b.x, b.y, b.r, 0, 7); g.fill();
      } else {
        const sy = Math.cos(b.flip);
        g.globalAlpha = a * (sy < 0 ? 0.7 : 1);
        g.save(); g.translate(b.x, b.y); g.rotate(b.rot); g.scale(1, sy);
        g.fillStyle = b.c; g.fillRect(-b.w / 2, -b.h / 2, b.w, b.h); g.restore();
      }
    }
    g.globalAlpha = 1;
    if (bits.length || now - start < 900) requestAnimationFrame(loop); else c.remove();
  };
  const start = performance.now();
  requestAnimationFrame(loop);
}
