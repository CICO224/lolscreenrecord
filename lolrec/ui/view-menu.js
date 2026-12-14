/* CLIPCO — the View menu (Cards or List, nested by date or not) on Clips and on Review/Editor's
   game list, and the right-click menu on a year, month or day header (fold it; on Clips, also
   delete everything in it). */

/* ---------- View: each page remembers its own, on this PC ---------- */
const VIEWS = {
  clips: { keys: ['clipco.clipsView', 'clipco.clipsLayout'], what: 'clips', nested: 'Nested by date and game',
    nestedTip: "Under year, month and day, with each game's videos in one folder", render: () => renderGrid() },
  games: { keys: ['clipco.gamesView', 'clipco.gamesLayout'], what: 'games', nested: 'Nested by date',
    nestedTip: 'Under the year, month and day they were played',
    render: () => { if (!ED && $('#ed-pick').style.display !== 'none') showEditorHome(); } },
};
const readPref = (key, allowed) => { try { const v = localStorage.getItem(key); return allowed.includes(v) ? v : allowed[0]; } catch (_) { return allowed[0]; } };
const viewPref = k => ({ view: readPref(VIEWS[k].keys[0], ['tree', 'grid']), layout: readPref(VIEWS[k].keys[1], ['cards', 'list']) });
const clipsNested = () => viewPref('clips').view === 'tree';
const clipsLayout = () => viewPref('clips').layout;
const gamesNested = () => viewPref('games').view === 'tree';
const gamesLayout = () => viewPref('games').layout;

function syncViewMenu(k) {
  const wrap = $(`.view-wrap[data-viewkey="${k}"]`); if (!wrap) return;
  const { view, layout } = viewPref(k);
  $$('[data-view]', wrap).forEach(b => b.classList.toggle('on', b.dataset.view === view));
  $$('[data-layout]', wrap).forEach(b => b.classList.toggle('on', b.dataset.layout === layout));
  $('.view-label', wrap).textContent = `${layout === 'list' ? 'List' : 'Cards'} · ${view === 'tree' ? 'Nested' : 'Flat'}`;
}
function setView(k, { view, layout }) {
  try {
    if (view) localStorage.setItem(VIEWS[k].keys[0], view);
    if (layout) localStorage.setItem(VIEWS[k].keys[1], layout);
  } catch (_) { }
  syncViewMenu(k);
  VIEWS[k].render();
}
const setClipsView = opt => setView('clips', opt);
const setGamesView = opt => setView('games', opt);
function closeViewMenus() {
  $$('.view-wrap').forEach(w => { $('.view-menu', w).classList.remove('show'); $('.view-btn', w).setAttribute('aria-expanded', 'false'); });
}
for (const wrap of $$('.view-wrap[data-viewkey]')) {
  const k = wrap.dataset.viewkey, v = VIEWS[k];
  wrap.innerHTML = `<button type="button" class="chip view-btn" aria-haspopup="true" aria-expanded="false" title="How your ${v.what} are laid out">
      <svg class="i"><use href="#i-film"/></svg><span class="view-label">View</span><svg class="f-type-chev"><use href="#i-down"/></svg></button>
    <div class="ctx view-menu" role="menu">
      <div class="ctx-title">Layout</div>
      <button type="button" data-layout="cards">Cards</button>
      <button type="button" data-layout="list" title="One per row, simple and compact">List</button>
      <hr><div class="ctx-title">Grouping</div>
      <button type="button" data-view="tree" title="${v.nestedTip}">${v.nested}</button>
      <button type="button" data-view="grid" title="Everything in one list, no date headers${k === 'clips' ? ' or game folders' : ''}">Not nested</button>
    </div>`;
  const btn = $('.view-btn', wrap), menu = $('.view-menu', wrap);
  btn.addEventListener('click', e => {
    e.stopPropagation();
    const open = !menu.classList.contains('show');
    closeViewMenus();
    menu.classList.toggle('show', open);
    btn.setAttribute('aria-expanded', String(open));
  });
  menu.addEventListener('click', e => {
    const b = e.target.closest('button'); if (!b) return;
    e.stopPropagation();
    setView(k, { view: b.dataset.view, layout: b.dataset.layout });
    closeViewMenus();
  });
  syncViewMenu(k);
}
document.addEventListener('mousedown', e => { if (!e.target.closest('.view-wrap')) closeViewMenus(); });
document.addEventListener('keydown', e => { if (e.key === 'Escape') closeViewMenus(); });
window.addEventListener('blur', closeViewMenus);

/* ---------- right-click a year, month or day: fold it, or (on Clips) delete everything in it ---------- */
// the header's tree key: "y2026", "m2026-12" or "d2026-12-7" (the game list adds an "e" in front)
function dateGroupInfo(sec) {
  const m = /^e?([ymd])(\d+)(?:-(\d+))?(?:-(\d+))?$/.exec(sec.dataset.tk || ''); if (!m) return null;
  const [, lvl, y, mo, d] = m;
  if (lvl === 'y') return { word: 'Year', label: y };
  if (lvl === 'm') return { word: 'Month', label: new Date(+y, +mo - 1, 1).toLocaleDateString(undefined, { month: 'long', year: 'numeric' }) };
  return { word: 'Day', label: new Date(+y, +mo - 1, +d).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' }) };
}
function showDateCtx(sec, x, y) {
  const info = dateGroupInfo(sec); if (!info) return hideCtx();
  const onClips = !!sec.closest('#grid');
  const items = onClips ? $$('.clip', sec).map(el => clips[+el.dataset.i]).filter(Boolean) : [];
  const n = onClips ? items.length : $$('.egame', sec).length;
  const unit = onClips ? 'video' : 'game', count = `${n} ${unit}${n === 1 ? '' : 's'}`;
  const closed = sec.classList.contains('closed');
  ctx.innerHTML = `<div class="ctx-title"></div>
    <button data-dg="fold">${I(closed ? 'i-down' : 'i-up')}${closed ? 'Expand' : 'Collapse'}</button>
    ${onClips && n ? `<hr><button data-dg="delete" class="danger">${I('i-trash')}Delete Whole ${info.word}…</button>` : ''}`;
  $('.ctx-title', ctx).textContent = `${info.label} · ${count}`;
  ctx.classList.add('show');
  ctx.style.left = Math.min(x, innerWidth - ctx.offsetWidth - 8) + 'px';
  ctx.style.top = Math.min(y, innerHeight - ctx.offsetHeight - 8) + 'px';
  $$('[data-dg]', ctx).forEach(b => b.onclick = async ev => {
    ev.stopPropagation(); hideCtx();
    if (b.dataset.dg === 'fold') return $('.thead', sec).click();  // same as clicking it, so the fold is remembered
    const favs = items.filter(c => c.fav).length, full = items.filter(c => c.kind === 'game').length;
    const notes = [full ? `${full} full game${full === 1 ? '' : 's'}` : '', favs ? `${favs} favorite${favs === 1 ? '' : 's'}` : ''].filter(Boolean);
    const ok = await sheet(`Delete everything from ${info.label}?`,
      `All ${count}${notes.length ? `, including ${notes.join(' and ')},` : ''} will be deleted from your PC. You can undo for a few seconds.`, [
        { label: `Delete ${count}`, value: true, primary: true }, { label: 'Cancel', value: false }]);
    if (ok) requestDeleteClips(items, { confirmed: true });
  });
}
// runs before the clip menu in clips.js, which would otherwise close the menu on a header
document.addEventListener('contextmenu', e => {
  const h = e.target.closest && e.target.closest('#grid .tgroup > .thead, #ed-pick .tgroup > .thead'); if (!h) return;
  e.preventDefault(); e.stopPropagation();
  showDateCtx(h.parentElement, e.clientX, e.clientY);
}, true);
