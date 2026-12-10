// The home page's helicorder: a day plot of CPU use, one line per hour, like the drum
// recorder of a seismic station. The day is made up (no real PC's data), and the same
// every time. Pointing at the sheet shows a loupe and the apps busy at that moment, the
// way Seismo's Rewind does; the three event buttons do the same from the keyboard.
(function () {
  'use strict';

  var plot = document.querySelector('[data-helicorder]');
  if (!plot) return;

  // On a phone the sheet is drawn narrower, so its labels stay readable.
  var NARROW = plot.getBoundingClientRect().width < 620;
  var W = NARROW ? 520 : 1000;
  var LEFT = NARROW ? 50 : 62;
  var RIGHT = W - 10;
  var TOP = 34;
  var GAP = NARROW ? 24 : 21;
  var FONT = NARROW ? 13 : 10;
  var LINES = 24;
  var H = TOP + GAP * (LINES - 1) + 34;
  var PER_LINE = 240; // one sample every 15 seconds
  var NOW_LINE = 23;
  var NOW_SAMPLE = 164; // 23:41
  var reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  // ---- the made-up day ----

  function noise(i) {
    var x = Math.sin(i * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  }

  // Events: start and end in minutes of the day, CPU at the peak, and the app behind it.
  var EVENTS = [
    { id: 'EV-1', from: 9 * 60 + 12, to: 9 * 60 + 18, peak: 0.82, app: 'Windows Update', what: 'installing updates', dur: '6 min' },
    { id: 'EV-2', from: 14 * 60 + 2.18, to: 14 * 60 + 2.95, peak: 1.0, app: 'Web browser', what: 'one tab stuck in a loop', dur: '45 s' },
    { id: 'EV-3', from: 21 * 60 + 30, to: 21 * 60 + 39, peak: 0.94, app: 'Video editor', what: 'exporting a video', dur: '9 min' }
  ];

  // The steady apps of the day and how busy each is, by hour (0 to 1 of the PC's CPU).
  function steady(hour) {
    var awake = hour >= 8 && hour < 23;
    var work = hour >= 9 && hour < 18;
    return [
      ['Web browser', awake ? 0.05 : 0.004],
      ['Code editor', work ? 0.035 : 0.0],
      ['Music player', hour >= 10 && hour < 13 ? 0.02 : 0.0],
      ['Chat app', awake ? 0.012 : 0.002],
      ['Antivirus', hour === 3 ? 0.18 : 0.004],
      ['Windows Search', hour === 2 ? 0.06 : 0.003],
      ['Seismo', 0.0014]
    ];
  }

  function eventAt(minute) {
    for (var i = 0; i < EVENTS.length; i++) {
      var e = EVENTS[i];
      if (minute >= e.from && minute <= e.to) return e;
    }
    return null;
  }

  // CPU use (0 to 1) and the busiest apps at a minute of the day.
  function moment(minute) {
    var hour = Math.floor(minute / 60);
    var apps = steady(hour).map(function (a) {
      var wobble = 0.6 + noise(minute * 7 + a[0].length) * 0.8;
      return { name: a[0], load: a[1] * wobble };
    });
    var e = eventAt(minute);
    if (e) {
      var span = e.to - e.from;
      var t = (minute - e.from) / span;
      var shape = Math.min(1, t * 6, (1 - t) * 4 + 0.15);
      var extra = e.peak * Math.max(0.3, shape);
      var found = false;
      apps.forEach(function (a) {
        if (a.name === e.app) { a.load += extra; found = true; }
      });
      if (!found) apps.push({ name: e.app, load: extra });
    }
    var total = apps.reduce(function (s, a) { return s + a.load; }, 0.01);
    if (total > 1) {
      apps.forEach(function (a) { a.load = a.load / total; });
      total = 1;
    }
    apps.sort(function (a, b) { return b.load - a.load; });
    return { cpu: Math.min(1, total), apps: apps.slice(0, 3), event: e };
  }

  // ---- drawing ----

  var NS = 'http://www.w3.org/2000/svg';
  var svg = plot.querySelector('svg.trace');
  svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);
  var ink = document.createElementNS(NS, 'g');
  ink.setAttribute('id', 'heli-ink');
  svg.appendChild(ink);

  function el(name, attrs, parent) {
    var e = document.createElementNS(NS, name);
    for (var k in attrs) e.setAttribute(k, attrs[k]);
    (parent || ink).appendChild(e);
    return e;
  }

  function xOf(sample) { return LEFT + (RIGHT - LEFT) * (sample / PER_LINE); }

  // The minute ruler along the top.
  for (var m = 0; m <= 60; m += 5) {
    var x = LEFT + (RIGHT - LEFT) * (m / 60);
    el('line', { x1: x, x2: x, y1: 20, y2: m % 15 === 0 ? 27 : 24, stroke: '#57544c', 'stroke-width': 1 });
    if (m % (NARROW ? 30 : 15) === 0) {
      var t = el('text', { x: x, y: 14, 'text-anchor': m === 0 ? 'start' : m === 60 ? 'end' : 'middle', 'font-size': FONT, fill: '#57544c', 'font-family': 'IBM Plex Mono, Consolas, monospace' });
      t.textContent = '+' + m + ' min';
    }
  }

  function linePath(line, upTo) {
    var base = TOP + line * GAP;
    var d = '';
    for (var s = 0; s <= upTo; s++) {
      var minute = line * 60 + (s / PER_LINE) * 60;
      var load = moment(minute).cpu;
      // A seismic trace: the swing grows with the load; big events reach the next lines.
      var swing = 0.9 + load * GAP * 1.9;
      var n = noise(line * 1000 + s) - 0.5;
      var sign = s % 2 ? 1 : -1;
      var y = base + sign * swing * (0.35 + Math.abs(n)) * (load > 0.12 ? 1 : 0.6) + n * 0.6;
      d += (s ? 'L' : 'M') + xOf(s).toFixed(1) + ' ' + y.toFixed(1);
    }
    return d;
  }

  var paths = [];
  for (var line = 0; line < LINES; line++) {
    var base = TOP + line * GAP;
    if (line % 2 === 0) {
      var label = el('text', { x: 0, y: base + 4, 'font-size': FONT, fill: '#68645c', 'font-family': 'IBM Plex Mono, Consolas, monospace' });
      label.textContent = (line < 10 ? '0' : '') + line + ':00';
    }
    var upTo = line === NOW_LINE ? NOW_SAMPLE : PER_LINE;
    paths.push(el('path', {
      d: linePath(line, upTo),
      fill: 'none',
      stroke: line % 2 ? '#24231f' : '#3d3b35',
      'stroke-width': 0.9,
      'stroke-linejoin': 'round'
    }));
  }

  // Events: circled in red ink, like a seismologist marks a quake.
  var marks = [];
  EVENTS.forEach(function (e) {
    var line = Math.floor(e.from / 60);
    var mid = (e.from + e.to) / 2 - line * 60;
    var cx = LEFT + (RIGHT - LEFT) * (mid / 60);
    var cy = TOP + line * GAP;
    var rx = Math.max(22, (RIGHT - LEFT) * ((e.to - e.from) / 60) / 2 + 14);
    marks.push(el('ellipse', { cx: cx, cy: cy, rx: rx, ry: 26, fill: 'none', stroke: '#b0172d', 'stroke-width': 1.6, transform: 'rotate(-3 ' + cx + ' ' + cy + ')' }));
    var tag = el('text', { x: Math.min(cx + rx + 6, W - 36), y: cy - 16, 'font-size': FONT + 1, fill: '#b0172d', 'font-family': 'IBM Plex Mono, Consolas, monospace', 'font-weight': 500 });
    tag.textContent = e.id;
    marks.push(tag);
  });

  // The pen, where the recording is now.
  var pen = el('circle', { cx: xOf(NOW_SAMPLE), cy: TOP + NOW_LINE * GAP, r: 4.5, fill: '#b0172d' });

  // On load, the pen writes the sheet line by line, then the events are circled.
  var drawn = Promise.resolve();
  if (!reduceMotion && typeof paths[0].animate === 'function') {
    var last;
    paths.forEach(function (p, i) {
      var len = p.getTotalLength();
      p.style.strokeDasharray = len;
      last = p.animate([{ strokeDashoffset: len }, { strokeDashoffset: 0 }], {
        duration: 520, delay: 120 + i * 55, easing: 'cubic-bezier(.4,0,.2,1)', fill: 'both'
      });
      last.finished.then(function () { p.style.strokeDasharray = ''; });
    });
    pen.style.opacity = '0';
    marks.forEach(function (m, i) {
      if (m.tagName === 'ellipse') {
        var len = m.getTotalLength();
        m.style.strokeDasharray = len;
        m.animate([{ strokeDashoffset: len }, { strokeDashoffset: 0 }], {
          duration: 460, delay: 1650 + i * 140, easing: 'ease-out', fill: 'both'
        });
      } else {
        m.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 300, delay: 1850 + i * 140, fill: 'both' });
      }
    });
    drawn = last.finished.then(function () {
      pen.style.opacity = '';
      pen.animate([{ r: 0 }, { r: 4.5 }], { duration: 300, easing: 'ease-out' });
    });
  }

  // The pen keeps writing while the page is open, one sample a second.
  if (!reduceMotion) drawn.then(function () {
    var nowSample = NOW_SAMPLE;
    var timer = setInterval(function () {
      if (document.hidden) return;
      nowSample += 1;
      if (nowSample >= PER_LINE) { clearInterval(timer); return; }
      paths[NOW_LINE].setAttribute('d', linePath(NOW_LINE, nowSample));
      pen.setAttribute('cx', xOf(nowSample));
    }, 1000);
  });

  // ---- the loupe and the readout ----

  var cross = plot.querySelector('.cross');
  var loupe = plot.querySelector('.loupe');
  var loupeSvg = loupe.querySelector('svg');
  var readout = plot.querySelector('.readout');
  var live = document.querySelector('[data-helicorder-live]');
  var picks = document.querySelectorAll('[data-pick]');
  var ZOOM = 2.6;

  function pad(n) { return (n < 10 ? '0' : '') + n; }
  function clock(minute) {
    var h = Math.floor(minute / 60);
    var m = Math.floor(minute % 60);
    var s = Math.floor((minute * 60) % 60);
    return pad(h) + ':' + pad(m) + ':' + pad(s);
  }
  function pct(v) { return (v * 100 >= 10 ? Math.round(v * 100) : (v * 100).toFixed(1)) + '%'; }

  function describe(minute) {
    var mo = moment(minute);
    var text = clock(minute) + ', CPU ' + pct(mo.cpu) + '. ' + mo.apps.map(function (a) { return a.name + ' ' + pct(a.load); }).join(', ') + '.';
    if (mo.event) text = mo.event.id + ': ' + mo.event.app + ', ' + mo.event.what + '. ' + text;
    return { mo: mo, text: text };
  }

  // Shows the loupe at a point of the sheet, in pixels from its top left corner.
  function show(px, py) {
    var rect = plot.getBoundingClientRect();
    var scale = rect.width / W;
    var vx = Math.min(RIGHT, Math.max(LEFT, px / scale));
    var line = Math.min(LINES - 1, Math.max(0, Math.round((py / scale - TOP) / GAP)));
    var minute = line * 60 + ((vx - LEFT) / (RIGHT - LEFT)) * 60;
    if (line === NOW_LINE && vx > xOf(NOW_SAMPLE)) minute = line * 60 + (NOW_SAMPLE / PER_LINE) * 60;
    var vy = TOP + line * GAP;

    plot.classList.add('active');
    cross.style.left = (vx * scale) + 'px';

    var size = loupe.offsetWidth;
    var r = size / 2 / (scale * ZOOM);
    loupeSvg.setAttribute('width', size);
    loupeSvg.setAttribute('height', size);
    loupeSvg.setAttribute('viewBox', (vx - r) + ' ' + (vy - r) + ' ' + (2 * r) + ' ' + (2 * r));
    // The loupe stays inside the sheet; near an edge it sits beside the point it shows.
    loupe.style.left = Math.max(size / 2, Math.min(rect.width - size / 2, vx * scale)) + 'px';
    loupe.style.top = (vy * scale) + 'px';

    var d = describe(minute);
    var head = d.mo.event ? '<span class="t">' + d.mo.event.id + ' · ' + d.mo.event.app + ', ' + d.mo.event.what + '</span>' : '';
    readout.innerHTML = head + '<b>' + clock(minute) + '</b> · CPU <b>' + pct(d.mo.cpu) + '</b><ol>' +
      d.mo.apps.map(function (a) { return '<li><span>' + a.name + '</span><span>' + pct(a.load) + '</span></li>'; }).join('') + '</ol>';
    var rx = vx * scale + size / 2 + 14;
    if (rx + readout.offsetWidth > rect.width) rx = vx * scale - size / 2 - 14 - readout.offsetWidth;
    if (rx < 4) rx = 4;
    var ry = vy * scale - readout.offsetHeight / 2;
    ry = Math.max(4, Math.min(rect.height - readout.offsetHeight - 4, ry));
    readout.style.left = rx + 'px';
    readout.style.top = ry + 'px';
    return d.text;
  }

  function hide() {
    plot.classList.remove('active');
    picks.forEach(function (b) { b.setAttribute('aria-pressed', 'false'); });
  }

  // The loupe draws the same ink, magnified.
  var use = document.createElementNS(NS, 'use');
  use.setAttribute('href', '#heli-ink');
  loupeSvg.appendChild(use);

  plot.addEventListener('pointermove', function (ev) {
    var rect = plot.getBoundingClientRect();
    show(ev.clientX - rect.left, ev.clientY - rect.top);
  });
  plot.addEventListener('pointerdown', function (ev) {
    var rect = plot.getBoundingClientRect();
    show(ev.clientX - rect.left, ev.clientY - rect.top);
  });
  plot.addEventListener('pointerleave', function (ev) {
    if (ev.pointerType === 'mouse') hide();
  });

  picks.forEach(function (button) {
    button.addEventListener('click', function () {
      var e = EVENTS.filter(function (x) { return x.id === button.getAttribute('data-pick'); })[0];
      if (!e) return;
      var line = Math.floor(e.from / 60);
      var mid = (e.from + e.to) / 2;
      var scale = plot.getBoundingClientRect().width / W;
      var text = show((LEFT + (RIGHT - LEFT) * ((mid - line * 60) / 60)) * scale, (TOP + line * GAP) * scale);
      picks.forEach(function (b) { b.setAttribute('aria-pressed', String(b === button)); });
      if (live) live.textContent = text;
    });
  });

  window.addEventListener('resize', hide);
})();
