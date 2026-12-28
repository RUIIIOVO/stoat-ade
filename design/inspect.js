// The inspector is opt-in and only receives messages from the design board.
if (window.parent !== window && location.search.includes('board') && location.hash.includes('scene=')) {
  const outline = document.createElement('div');
  outline.style.cssText =
    'display:none;position:fixed;z-index:90;outline:1px solid var(--accent);background:color-mix(in srgb,var(--accent) 9%,transparent);pointer-events:none';
  document.body.append(outline);
  let inspecting = false,
    locked = null;
  const stop = (ev) => {
    ev.stopImmediatePropagation();
    ev.preventDefault();
  };
  function measure(node) {
    const box = node.getBoundingClientRect(),
      s = getComputedStyle(node);
    const name = node.dataset.act?.split(':')[0] || node.classList[0] || node.tagName.toLowerCase();
    const color = (rgb) =>
      rgb === 'rgba(0, 0, 0, 0)'
        ? '透明'
        : rgb.startsWith('rgb(')
          ? '#' +
            rgb
              .match(/\d+/g)
              .slice(0, 3)
              .map((a) => Number(a).toString(16).padStart(2, '0'))
              .join('')
              .toUpperCase()
          : rgb;
    const px = (n) => Math.round(n * 10) / 10;
    const result = {
      name,
      x: px(box.x),
      y: px(box.y),
      w: px(box.width),
      h: px(box.height),
      font: s.fontFamily.split(',')[0].replace(/"/g, ''),
      weight: s.fontWeight,
      size: s.fontSize,
      line: s.lineHeight,
      radius: s.borderRadius,
      pad: s.padding,
      gap: s.gap === 'normal' ? '—' : s.gap,
      margin: s.margin,
      ink: color(s.color),
      fill: color(s.backgroundColor),
    };
    Object.assign(outline.style, {
      display: 'block',
      top: box.y + 'px',
      left: box.x + 'px',
      width: box.width + 'px',
      height: box.height + 'px',
    });
    parent.postMessage({ type: 'stoat.measure', result, locked: !!locked }, '*');
  }
  window.addEventListener('message', (ev) => {
    if (ev.source !== parent || ev.data?.type !== 'stoat.inspect') return;
    inspecting = !!ev.data.on;
    locked = null;
    outline.style.display = 'none';
    if (inspecting) measure($('.settingsInner') || $('.composer') || $('.pane') || app);
  });
  window.addEventListener(
    'pointermove',
    (ev) => {
      if (!inspecting || locked) return;
      measure(ev.target.closest('button,.ic,input,select,textarea') || ev.target);
    },
    true,
  );
  window.addEventListener(
    'pointerdown',
    (ev) => {
      if (!inspecting) return;
      stop(ev);
      const node = ev.target.closest('button,input,select,textarea') || ev.target;
      locked = locked === node ? null : node;
      measure(node);
    },
    true,
  );
  window.addEventListener(
    'click',
    (ev) => {
      if (inspecting) stop(ev);
    },
    true,
  );
  window.addEventListener(
    'pointerover',
    (ev) => {
      if (inspecting) ev.stopImmediatePropagation();
    },
    true,
  );
  window.addEventListener(
    'scroll',
    () => {
      if (locked) measure(locked);
    },
    true,
  );
}
