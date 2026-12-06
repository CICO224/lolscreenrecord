/* CLIPCO — the first-run walkthrough: a few steps that each light up the part of the app they're about.
   Runs once after the welcome question (and again from Settings > About). Esc or "Skip" ends it. */

const TOUR = [
  { page: 'home', at: '#home .hero', title: 'It records by itself',
    text: () => 'When a League game loads, CLIPCO starts recording, and it stops when the game ends. Play in Borderless or Windowed mode.' },
  { page: 'home', at: ['#save-btn', '#home .hero'], title: 'Save a moment yourself',
    text: () => `Press ${S.hotkey ? `<kbd>${esc(S.hotkey)}</kbd>` : 'your shortcut'} in game (or say “clip that”) to keep what just happened.` },
  { page: 'library', at: 'nav [data-page="library"]', title: 'Your plays land in Clips',
    text: () => 'Your best moments are saved for you. ♥ Like the plays you enjoy and CLIPCO learns to find more like them; ★ Favorite keeps one forever.' },
  { page: 'matches', at: 'nav [data-page="matches"]', title: 'Every game, ready to review',
    text: () => 'Matches has your stats and every recorded game. Open one in Review to watch it back with each kill, death and fight marked, and draw on it.' },
  { page: 'home', at: '.side-status', title: 'Videos it’s making show here',
    text: () => 'Saving a game or making a highlight video takes a moment: the progress shows here on every page. That’s it, have fun!' },
];
let tourAt = -1;

function startTour() {
  tourAt = 0;
  $('#tour').classList.add('show');
  tourShow();
}
function endTour() {
  tourAt = -1;
  $('#tour').classList.remove('show');
  lsSet('cicora.tour', '1');
}
function tourShow() {
  const st = TOUR[tourAt]; if (!st) return endTour();
  go(st.page);
  // after the page has drawn: light up the target and put the card beside it
  requestAnimationFrame(() => requestAnimationFrame(() => {
    if (tourAt < 0 || TOUR[tourAt] !== st) return;
    // the first of the step's targets that's on screen (the Save button only shows in game)
    const el = [].concat(st.at).map(s => $(s)).find(e => e && e.offsetParent), hole = $('#tour-hole'), card = $('#tour-card');
    $('#tour-title').textContent = st.title;
    $('#tour-text').innerHTML = st.text();
    $('#tour-step').textContent = `${tourAt + 1} of ${TOUR.length}`;
    $('#tour-back').style.visibility = tourAt ? '' : 'hidden';
    $('#tour-next').textContent = tourAt === TOUR.length - 1 ? 'Done' : 'Next';
    const r = el ? el.getBoundingClientRect() : null;
    hole.style.display = r ? '' : 'none';
    $('#tour').classList.toggle('dim', !r);  // nothing to light up: dim it all
    if (r) Object.assign(hole.style, { left: r.left - 6 + 'px', top: r.top - 6 + 'px', width: r.width + 12 + 'px', height: r.height + 12 + 'px' });
    // the card: right of the target if there's room, else below it, else above; always on screen
    const cw = card.offsetWidth, ch = card.offsetHeight, W = innerWidth, H = innerHeight, gap = 16;
    let x = W / 2 - cw / 2, y = H / 2 - ch / 2;
    if (r) {
      if (r.right + gap + cw < W) { x = r.right + gap; y = r.top; }
      else if (r.bottom + gap + ch < H) { x = r.left; y = r.bottom + gap; }
      else { x = r.left; y = r.top - gap - ch; }
    }
    card.style.left = Math.max(12, Math.min(W - cw - 12, x)) + 'px';
    card.style.top = Math.max(12, Math.min(H - ch - 12, y)) + 'px';
    $('#tour-next').focus();
  }));
}
$('#tour-next').onclick = () => { tourAt++; tourShow(); };
$('#tour-back').onclick = () => { if (tourAt > 0) { tourAt--; tourShow(); } };
$('#tour-skip').onclick = endTour;
document.addEventListener('keydown', e => {
  if (tourAt < 0) return;
  if ($('#cmdk.show') || $('#sheet.show') || $('#askbox.show')) return;
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'k') { e.preventDefault(); e.stopImmediatePropagation(); return; }  // the palette listens on document too
  if (e.key === 'Escape') endTour();
  else if (e.key === 'ArrowRight' || e.key === 'Enter') $('#tour-next').click();
  else if (e.key === 'ArrowLeft') $('#tour-back').click();
  else return;
  e.preventDefault(); e.stopPropagation();
}, true);
window.addEventListener('resize', () => { if (tourAt >= 0) tourShow(); });
$('#tour-again').onclick = startTour;
