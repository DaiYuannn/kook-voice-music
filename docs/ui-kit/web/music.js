// Only for DOM nodes owned by this view. No polling or audio controls.
window.createKookView = function (root) {
  const get = key => {
    const el = root.querySelector('[data-km="' + key + '"]');
    if (!el) throw Error('Missing data-km="' + key + '"');
    return el;
  };
  const title = get('title'), artist = get('artist'), fill = get('fill');
  const elapsed = get('elapsed'), total = get('total');
  const seconds = n => Number.isFinite(n) ? Math.max(0, Math.floor(n)) : 0;
  const format = n => Math.floor(n/60) + ':' + String(n%60).padStart(2,'0');
  const set = (el, text) => { if (el.textContent !== text) el.textContent = text; };
  let pending, frame = 0, lastRatio = -1, disposed = false;
  function draw() {
    frame = 0;
    if (document.hidden || !pending || disposed) return;
    const s = pending;
    pending = null;
    const duration = seconds(s.duration);
    const pos = Math.min(seconds(s.position), duration || Infinity);
    set(title, String(s.title || '暂无播放'));
    set(artist, String(s.artist || '—'));
    set(elapsed, format(pos));
    set(total, duration ? format(duration) : '--:--');
    const ratio = duration ? pos / duration : 0;
    if (ratio !== lastRatio) {
      fill.style.transform = 'scaleX(' + ratio + ')';
      lastRatio = ratio;
    }
  }
  function schedule() {
    if (!disposed && pending && !document.hidden && !frame)
      frame = requestAnimationFrame(draw);
  }
  document.addEventListener('visibilitychange', schedule);
  return {
    update(snapshot) { if (!disposed) { pending = snapshot; schedule(); } },
    dispose() {
      disposed = true;
      cancelAnimationFrame(frame);
      pending = null;
      document.removeEventListener('visibilitychange', schedule);
    }
  };
};
