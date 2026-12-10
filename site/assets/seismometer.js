// The home page's live seismometer: paper moves left under a fixed pen, which writes a
// quiet trace. Moving the mouse, scrolling or touching the page shakes it, and a big
// enough shake is picked as an event (EV-4, EV-5, ... after the three on the day plot).
// It only animates while it is on screen and the tab is visible; with reduced motion it
// draws one still trace.
(function () {
  'use strict';

  var strip = document.querySelector('[data-seismometer]');
  if (!strip) return;
  var canvas = strip.querySelector('canvas');
  var ctx = canvas.getContext('2d');
  var ampOut = strip.querySelector('[data-amp]');
  var evOut = strip.querySelector('[data-events]');
  var reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  var INK = '#24231f';
  var RED = '#b0172d';
  var RULE = 'rgba(36, 35, 31, 0.10)';
  var STEP = 2; // pixels of paper per sample
  var dpr = 1;
  var width = 0;
  var height = 0;
  var samples = []; // newest last: { y, pick }
  var energy = 0;
  var phase = 0;
  var tick = 0;
  var nextEvent = 4;
  var quietFor = 0;
  var lastX = null;
  var lastY = null;
  var running = false;
  var visible = true;

  function noise() { return Math.random() - 0.5; }

  function resize() {
    dpr = Math.min(2, window.devicePixelRatio || 1);
    width = strip.clientWidth;
    height = strip.clientHeight;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    var keep = Math.ceil(width / STEP) + 4;
    while (samples.length < keep) samples.unshift({ y: noise() * 1.2, pick: null });
    if (samples.length > keep) samples = samples.slice(samples.length - keep);
    draw();
  }

  function penX() { return width - Math.min(120, width * 0.12); }

  function addSample() {
    // A seismic swing: alternating sign, a size that grows with the energy.
    phase += 1;
    var swing = 1.1 + energy * (height * 0.36);
    var y = (phase % 2 ? 1 : -1) * swing * (0.35 + Math.random() * 0.65) + noise() * 0.8;
    var pick = null;
    if (energy > 0.5 && quietFor > 40) {
      pick = 'EV-' + nextEvent;
      nextEvent += 1;
      quietFor = 0;
      if (evOut) evOut.textContent = String(nextEvent - 1);
    }
    quietFor += 1;
    samples.push({ y: y, pick: pick });
    samples.shift();
  }

  function draw() {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    var mid = Math.round(height * 0.55) + 0.5;
    var pen = penX();

    // Minute marks that travel with the paper.
    ctx.strokeStyle = RULE;
    ctx.lineWidth = 1;
    var offset = (tick * STEP) % 80;
    for (var x = pen - offset; x > 0; x -= 80) {
      ctx.beginPath();
      ctx.moveTo(Math.round(x) + 0.5, height - 22);
      ctx.lineTo(Math.round(x) + 0.5, height - 14);
      ctx.stroke();
    }
    ctx.beginPath();
    ctx.moveTo(0, mid);
    ctx.lineTo(width, mid);
    ctx.stroke();

    // The trace, from the pen back to the left edge.
    ctx.strokeStyle = INK;
    ctx.lineWidth = 1.1;
    ctx.lineJoin = 'round';
    ctx.beginPath();
    var n = samples.length;
    for (var i = n - 1, px = pen; i >= 0 && px >= -STEP; i--, px -= STEP) {
      var y = mid + samples[i].y;
      if (i === n - 1) ctx.moveTo(px, y); else ctx.lineTo(px, y);
    }
    ctx.stroke();

    // Picks: a red tick under the trace and the event's number.
    ctx.fillStyle = RED;
    ctx.strokeStyle = RED;
    ctx.font = '500 11px "IBM Plex Mono", Consolas, monospace';
    for (var j = n - 1, qx = pen; j >= 0 && qx >= -40; j--, qx -= STEP) {
      if (!samples[j].pick) continue;
      ctx.beginPath();
      ctx.moveTo(qx, mid - height * 0.42);
      ctx.lineTo(qx, mid + height * 0.32);
      ctx.lineWidth = 1.2;
      ctx.stroke();
      ctx.fillText(samples[j].pick, qx + 5, mid + height * 0.32);
    }

    // The pen and its arm.
    ctx.strokeStyle = INK;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(pen, 0);
    ctx.lineTo(pen, height);
    ctx.globalAlpha = 0.18;
    ctx.stroke();
    ctx.globalAlpha = 1;
    ctx.fillStyle = RED;
    ctx.beginPath();
    ctx.arc(pen, mid + samples[n - 1].y, 4, 0, Math.PI * 2);
    ctx.fill();
  }

  var shown = 0;
  function frame() {
    if (!running) return;
    // Two samples a frame: the paper moves about 4 px every 16 ms.
    for (var k = 0; k < 2; k++) {
      addSample();
      tick += 1;
    }
    energy *= 0.955;
    if (energy < 0.002) energy = 0;
    draw();
    if (ampOut && ++shown % 8 === 0) ampOut.textContent = (energy * 100).toFixed(0).padStart(3, '0');
    requestAnimationFrame(frame);
  }

  function start() {
    if (running || reduceMotion || !visible || document.hidden) return;
    running = true;
    requestAnimationFrame(frame);
  }
  function stop() { running = false; }

  function shake(amount) {
    energy = Math.min(1, energy + amount);
    start();
  }

  window.addEventListener('pointermove', function (ev) {
    if (lastX !== null) {
      var d = Math.hypot(ev.clientX - lastX, ev.clientY - lastY);
      shake(Math.min(d, 120) / 120 * 0.16);
    }
    lastX = ev.clientX;
    lastY = ev.clientY;
  }, { passive: true });
  var lastScroll = window.scrollY;
  window.addEventListener('scroll', function () {
    var d = Math.abs(window.scrollY - lastScroll);
    lastScroll = window.scrollY;
    shake(Math.min(d, 200) / 200 * 0.22);
  }, { passive: true });
  strip.addEventListener('pointerdown', function () { shake(0.7); });

  if ('IntersectionObserver' in window) {
    new IntersectionObserver(function (entries) {
      visible = entries[0].isIntersecting;
      if (visible) start(); else stop();
    }).observe(strip);
  }
  document.addEventListener('visibilitychange', function () {
    if (document.hidden) stop(); else start();
  });
  window.addEventListener('resize', resize);

  resize();
  if (reduceMotion) {
    // One still trace with a single event, instead of a moving one.
    samples = samples.map(function (s, i) {
      var d = Math.abs(i - samples.length * 0.6);
      var amp = 1.2 + (d < 30 ? (1 - d / 30) * height * 0.3 : 0);
      return { y: (i % 2 ? 1 : -1) * amp * (0.4 + Math.random() * 0.6), pick: i === Math.round(samples.length * 0.6) - 30 ? 'EV-4' : null };
    });
    draw();
  } else {
    start();
  }
})();
