/* CLIPCO — The frameless app window's own title bar, buttons and resize edges (CLIPCO.exe only). */

/* ---------- native window chrome (only inside CLIPCO.exe's own window) ---------- */
function setupNativeWindow() {
  const win = window.pywebview && window.pywebview.api;
  if (!win || document.documentElement.classList.contains('native')) return;
  const root = document.documentElement;
  root.classList.add('native');
  // drag the window by the sidebar header and the page titles
  $$('.traffic, .brand, .brand b, .brand .logo, .nav-h, .title-row, .title-row h1, .title-row .spacer, aside').forEach(el => el.classList.add('drag'));
  $$('[data-win]').forEach(b => b.onclick = async e => {
    e.stopPropagation();
    if (b.dataset.win === 'close' && typeof flushPendingDeletes === 'function') await flushPendingDeletes();
    const r = await win[b.dataset.win]();
    if (b.dataset.win === 'zoom') root.classList.toggle('zoomed', !!r);
  });
  document.addEventListener('dblclick', async e => {
    if (!e.target.classList.contains('drag') || e.target.closest('button')) return;
    root.classList.toggle('zoomed', !!(await win.zoom()));
  });
  const syncZoom = async () => { try { root.classList.toggle('zoomed', !!(await win.is_zoomed())); } catch (_) { } };
  let zt; window.addEventListener('resize', () => { clearTimeout(zt); zt = setTimeout(syncZoom, 120); });
  syncZoom();
  window.addEventListener('blur', () => root.classList.add('inactive'));
  window.addEventListener('focus', () => root.classList.remove('inactive'));
  // resize from the edges and corners (frameless windows have no native border)
  $$('[data-rz]').forEach(h => h.addEventListener('pointerdown', async e => {
    e.preventDefault();
    const edge = h.dataset.rz, dpr = window.devicePixelRatio || 1;
    const [x0, y0, w0, h0] = await win.bounds();
    const sx = e.screenX, sy = e.screenY;
    let pending = null, busy = false;
    h.setPointerCapture(e.pointerId);
    const apply = async () => {
      if (busy || !pending) return;
      busy = true; const b = pending; pending = null;
      await win.set_bounds(...b); busy = false; apply();
    };
    h.onpointermove = ev => {
      const dx = (ev.screenX - sx) * dpr, dy = (ev.screenY - sy) * dpr;
      let x = x0, y = y0, w = w0, hh = h0;
      if (edge.includes('e')) w = w0 + dx;
      if (edge.includes('s')) hh = h0 + dy;
      if (edge.includes('w')) { w = Math.max(860, w0 - dx); x = x0 + w0 - w; }
      if (edge.includes('n')) { hh = Math.max(560, h0 - dy); y = y0 + h0 - hh; }
      pending = [x, y, w, hh]; apply();
    };
    h.onpointerup = () => { h.onpointermove = null; };
  }));
}

/* ---------- Windows 11 material (Settings › Appearance › Window material) ---------- */
// Mica with the Windows style, Acrylic with macOS; the app says which one it could show ("none" if it can't)
let backdropLast = '';
async function applyBackdrop() {
  const win = window.pywebview && window.pywebview.api, root = document.documentElement;
  if (!win || !win.backdrop || typeof S === 'undefined' || !S) return;
  const args = [root.dataset.style, root.dataset.appearance === 'dark', S.window_material !== false], key = args.join();
  if (key === backdropLast) return;
  backdropLast = key;
  // (if the call fails, keep what the app put on the page when it opened)
  try { root.dataset.backdrop = await win.backdrop(...args); } catch (_) { backdropLast = ''; }
  const now = $('#mat-now'), b = root.dataset.backdrop;
  if (now) now.textContent = b === 'mica' ? 'Now: Mica' : b === 'acrylic' ? 'Now: Acrylic'
    : !args[2] ? 'Now: off' : 'Now: not showing (needs Windows 11 and Graphics acceleration on; reopen the window after turning it on)';
}
