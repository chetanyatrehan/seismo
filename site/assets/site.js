// Copy buttons: a button with data-copy="<id>" copies the text of the element with that id.
(function () {
  'use strict';
  document.querySelectorAll('[data-copy]').forEach(function (button) {
    button.addEventListener('click', function () {
      var source = document.getElementById(button.getAttribute('data-copy'));
      if (!source || !navigator.clipboard) return;
      navigator.clipboard.writeText(source.textContent.trim()).then(function () {
        var was = button.textContent;
        button.textContent = 'Copied';
        setTimeout(function () { button.textContent = was; }, 1400);
      });
    });
  });
})();

// The rule above each section becomes a short seismic trace with one burst, picked in red
// ink the way a seismologist marks a wave's arrival ("P"). Each section's burst sits in a
// different place, the same on every visit. Without JavaScript the plain rule stays.
(function () {
  'use strict';
  var NS = 'http://www.w3.org/2000/svg';
  function noise(i) {
    var x = Math.sin(i * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  }
  document.querySelectorAll('.section').forEach(function (section, n) {
    var at = 0.12 + ((n * 0.37 + 0.21) % 0.7); // where the burst starts, 0 to 1
    var d = '';
    for (var i = 0; i <= 400; i++) {
      var t = i / 400;
      var into = (t - at) / 0.09;
      var amp = into > 0 && into < 1 ? 11 * Math.exp(-into * 3.2) * Math.min(1, into * 12) : 0.6;
      var y = 15 + (i % 2 ? 1 : -1) * amp * (0.45 + noise(n * 1000 + i) * 0.55);
      d += (i ? 'L' : 'M') + (t * 1000).toFixed(1) + ' ' + y.toFixed(1);
    }
    var rule = document.createElement('div');
    rule.className = 'trace-rule';
    rule.setAttribute('aria-hidden', 'true');
    var svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 1000 30');
    svg.setAttribute('preserveAspectRatio', 'none');
    var path = document.createElementNS(NS, 'path');
    path.setAttribute('d', d);
    path.setAttribute('fill', 'none');
    path.setAttribute('stroke', '#57544c');
    path.setAttribute('stroke-width', '1');
    path.setAttribute('vector-effect', 'non-scaling-stroke');
    var pick = document.createElementNS(NS, 'line');
    pick.setAttribute('x1', at * 1000);
    pick.setAttribute('x2', at * 1000);
    pick.setAttribute('y1', '0');
    pick.setAttribute('y2', '30');
    pick.setAttribute('stroke', '#b0172d');
    pick.setAttribute('stroke-width', '1.5');
    pick.setAttribute('vector-effect', 'non-scaling-stroke');
    svg.appendChild(path);
    svg.appendChild(pick);
    rule.appendChild(svg);
    var label = document.createElement('span');
    label.className = 'pick';
    var minutes = (n * 17 + 4) % 60;
    var seconds = (n * 29 + 11) % 60;
    label.textContent = 'P ' + (minutes < 10 ? '0' : '') + minutes + ':' + (seconds < 10 ? '0' : '') + seconds;
    label.style.left = 'calc(' + (at * 100).toFixed(2) + '% + 6px)';
    rule.appendChild(label);
    section.insertBefore(rule, section.firstChild);
    section.classList.add('traced');
  });
})();
