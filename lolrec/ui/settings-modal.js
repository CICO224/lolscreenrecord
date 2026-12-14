/* CLIPCO — Settings as a sheet over the current page: opens from the sidebar button, Ctrl+, or settingsAt();
   Esc, the close button or a click on the scrim closes it. A search box filters every row by its label. */

const setBox = $('#settings'), setSearch = $('#set-search');
const settingsOpen = () => setBox.classList.contains('on');
let setReturn = null;

function openSettings() {
  if (settingsOpen()) return;
  setReturn = document.activeElement;
  setBox.classList.add('on');
  loadSettings(); loadStorage(); checkUpdates(false);
  setTimeout(() => setSearch.focus({ preventScroll: true }), 30);
}
function closeSettings() {
  if (!settingsOpen()) return;
  clearSettingsSearch();
  setBox.classList.remove('on');
  if (setReturn && setReturn.isConnected) setReturn.blur();
  setReturn = null;
}

/* ---------- search: hides rows (and their headings, lists and panes) that don't match ---------- */
const setMiss = (el, miss) => el.classList.toggle('set-miss', miss);
const rowText = it => ($('.label', it) || it).textContent + ' ' + $$('.pills button', it).map(b => b.textContent).join(' ');
function filterSettings(q) {
  q = q.trim().toLowerCase();
  const box = $('.set-modal');
  box.classList.toggle('searching', !!q);
  let anyPane = false;
  for (const pane of $$('#settings .pane')) {
    const paneHit = !q || (pane.dataset.title || '').toLowerCase().includes(q);
    const groups = [];
    let cur = null;
    for (const el of pane.children) {
      if (el.classList.contains('pane-head')) continue;
      if (el.tagName === 'H2') groups.push(cur = { h: el, els: [] });
      else (cur || groups[groups.push(cur = { h: null, els: [] }) - 1]).els.push(el);
    }
    let paneVisible = false;
    for (const g of groups) {
      const headHit = !q || paneHit || (g.h && g.h.textContent.toLowerCase().includes(q));
      let groupVisible = false;
      for (const el of g.els) {
        const rows = el.classList.contains('item') ? [el] : $$('.item', el);
        let any = false;
        for (const it of rows) { const hit = headHit || rowText(it).toLowerCase().includes(q); setMiss(it, !hit); any = any || hit; }
        const keep = rows.length ? any : headHit;  // lists need a matching row; notes follow their heading
        setMiss(el, !keep);
        groupVisible = groupVisible || keep;
      }
      if (g.h) setMiss(g.h, !groupVisible);
      paneVisible = paneVisible || groupVisible;
    }
    setMiss(pane, !paneVisible); anyPane = anyPane || paneVisible;
  }
  $('#set-none').hidden = anyPane || !q;
  if (q) $('#set-scroll').scrollTop = 0;
}
function clearSettingsSearch() {
  if (!setSearch.value && !$('.set-modal').classList.contains('searching')) return;
  setSearch.value = '';
  filterSettings('');
}
setSearch.addEventListener('input', () => filterSettings(setSearch.value));

/* ---------- open / close ---------- */
$('#set-close').onclick = closeSettings;
setBox.addEventListener('mousedown', e => { if (e.target === setBox) closeSettings(); });  // the scrim
document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key === ',') { e.preventDefault(); settingsOpen() ? closeSettings() : openSettings(); return; }
  if (e.key !== 'Escape' || !settingsOpen()) return;
  // something on top of Settings (a confirm, the command bar, the tour) takes the Esc first
  if ($('.sheet.show, .cmdk.show, .tour.show, .ctx.show, #settings .keycap.listening')) return;
  if (e.target === setSearch && setSearch.value) { clearSettingsSearch(); return; }
  e.preventDefault(); closeSettings();
});
