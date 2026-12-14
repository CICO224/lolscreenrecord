/* CLIPCO — Clips page View menu (Cards or List, nested by date and game or not) and the
   right-click menu on a year, month or day header (fold it, or delete everything in it). */

/* ---------- View: remembered on this PC ---------- */
const CLIPS_VIEW_KEY = 'clipco.clipsView', CLIPS_LAYOUT_KEY = 'clipco.clipsLayout';
const readPref = (key, allowed) => { try { const v = localStorage.getItem(key); return allowed.includes(v) ? v : allowed[0]; } catch (_) { return allowed[0]; } };
const clipsView = () => readPref(CLIPS_VIEW_KEY, ['tree', 'grid']);
const clipsLayout = () => readPref(CLIPS_LAYOUT_KEY, ['cards', 'list']);
const clipsNested = () => clipsView() === 'tree';

function syncViewMenu() {
  const view = clipsView(), layout = clipsLayout();
  $$('#view-menu [data-view]').forEach(b => b.classList.toggle('on', b.dataset.view === view));
  $$('#view-menu [data-layout]').forEach(b => b.classList.toggle('on', b.dataset.layout === layout));
  const lbl = $('#view-label');
  if (lbl) lbl.textContent = `${layout === 'list' ? 'List' : 'Cards'} · ${view === 'tree' ? 'Nested' : 'Flat'}`;
}
function setClipsView({ view, layout }) {
  try {
    if (view) localStorage.setItem(CLIPS_VIEW_KEY, view);
    if (layout) localStorage.setItem(CLIPS_LAYOUT_KEY, layout);
  } catch (_) { }
  syncViewMenu();
  renderGrid();
}
function closeViewMenu() {
  const menu = $('#view-menu'), btn = $('#view-btn');
  if (menu) menu.classList.remove('show');
  if (btn) btn.setAttribute('aria-expanded', 'false');
}
{
  const btn = $('#view-btn'), menu = $('#view-menu');
  if (btn && menu) {
    btn.addEventListener('click', e => {
      e.stopPropagation();
      const open = !menu.classList.contains('show');
      menu.classList.toggle('show', open);
      btn.setAttribute('aria-expanded', String(open));
    });
    menu.addEventListener('click', e => {
      const b = e.target.closest('button'); if (!b) return;
      e.stopPropagation();
      setClipsView({ view: b.dataset.view, layout: b.dataset.layout });
      closeViewMenu();
    });
  }
  document.addEventListener('mousedown', e => { if (!e.target.closest('.view-wrap')) closeViewMenu(); });
  document.addEventListener('keydown', e => { if (e.key === 'Escape') closeViewMenu(); });
  window.addEventListener('blur', closeViewMenu);
  syncViewMenu();
}

/* ---------- right-click a year, month or day: fold it, or delete everything in it ---------- */
// the header's tree key: "y2026", "m2026-12" or "d2026-12-7"
function dateGroupInfo(sec) {
  const m = /^([ymd])(\d+)(?:-(\d+))?(?:-(\d+))?$/.exec(sec.dataset.tk || ''); if (!m) return null;
  const [, lvl, y, mo, d] = m;
  if (lvl === 'y') return { word: 'Year', label: y };
  const month = new Date(+y, +mo - 1, 1).toLocaleDateString(undefined, { month: 'long', year: 'numeric' });
  if (lvl === 'm') return { word: 'Month', label: month };
  return { word: 'Day', label: new Date(+y, +mo - 1, +d).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' }) };
}
function showDateCtx(sec, x, y) {
  const info = dateGroupInfo(sec); if (!info) return hideCtx();
  const items = $$('.clip', sec).map(el => clips[+el.dataset.i]).filter(Boolean);
  const n = items.length, vids = `${n} video${n === 1 ? '' : 's'}`;
  const closed = sec.classList.contains('closed');
  ctx.innerHTML = `<div class="ctx-title"></div>
    <button data-dg="fold">${I(closed ? 'i-down' : 'i-up')}${closed ? 'Expand' : 'Collapse'}</button>
    ${n ? `<hr><button data-dg="delete" class="danger">${I('i-trash')}Delete Whole ${info.word}…</button>` : ''}`;
  $('.ctx-title', ctx).textContent = `${info.label} · ${vids}`;
  ctx.classList.add('show');
  ctx.style.left = Math.min(x, innerWidth - ctx.offsetWidth - 8) + 'px';
  ctx.style.top = Math.min(y, innerHeight - ctx.offsetHeight - 8) + 'px';
  $$('[data-dg]', ctx).forEach(b => b.onclick = async ev => {
    ev.stopPropagation(); hideCtx();
    if (b.dataset.dg === 'fold') return $('.thead', sec).click();  // same as clicking it, so the fold is remembered
    const favs = items.filter(c => c.fav).length, full = items.filter(c => c.kind === 'game').length;
    const notes = [full ? `${full} full game${full === 1 ? '' : 's'}` : '', favs ? `${favs} favorite${favs === 1 ? '' : 's'}` : ''].filter(Boolean);
    const ok = await sheet(`Delete everything from ${info.label}?`,
      `All ${vids}${notes.length ? `, including ${notes.join(' and ')},` : ''} will be deleted from your PC. You can undo for a few seconds.`, [
        { label: `Delete ${vids}`, value: true, primary: true }, { label: 'Cancel', value: false }]);
    if (ok) requestDeleteClips(items, { confirmed: true });
  });
}
// runs before the clip menu in clips.js, which would otherwise close the menu on a header
document.addEventListener('contextmenu', e => {
  const h = e.target.closest && e.target.closest('#grid .tgroup > .thead'); if (!h) return;
  e.preventDefault(); e.stopPropagation();
  showDateCtx(h.parentElement, e.clientX, e.clientY);
}, true);
