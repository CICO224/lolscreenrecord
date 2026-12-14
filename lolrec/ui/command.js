/* CLIPCO — Ctrl+K: jump anywhere or do anything by typing (pages, settings, modes, games, clips). */

document.body.insertAdjacentHTML('beforeend', `<div class="cmdk" id="cmdk"><div class="cmdk-box" role="dialog" aria-label="Search and actions">
  <label class="cmdk-in"><svg class="i"><use href="#i-search"/></svg><input id="cmdk-q" placeholder="Type a page, a setting, a champion or an action…" spellcheck="false" autocomplete="off"></label>
  <div class="cmdk-list" id="cmdk-list"></div>
  <div class="cmdk-foot"><span><kbd>↑</kbd><kbd>↓</kbd> choose</span><span><kbd>Enter</kbd> do it</span><span><kbd>Esc</kbd> close</span></div></div></div>`);

const CMDK = { items: [], shown: [], sel: 0 };
const cmdkOpen = () => $('#cmdk').classList.contains('show');

const cmdkSettingsPage = h2 => settingsAt(h2);  // open Settings at a section (and unfold it if it's folded)

async function cmdkBuild() {
  const out = [], add = (group, label, run, words = '') => out.push({ group, label, run, hay: (label + ' ' + words).toLowerCase() });
  for (const [page, name, words] of [['home', 'Now', 'status recording home'], ['library', 'Clips', 'library videos'], ['matches', 'Matches', 'scoreboard history stats'],
    ['editor', 'Editor', 'edit make video timeline'], ['settings', 'Settings', 'preferences options']])
    add('Go to', name, () => go(page), words);
  for (const h2 of $$('#settings h2')) {
    const name = (h2.firstChild.textContent || '').trim(); if (!name) continue;
    const words = $$('.label', h2.nextElementSibling || h2).map(l => l.firstChild && l.firstChild.textContent).join(' ');
    add('Settings', name, () => cmdkSettingsPage(h2), words);
  }
  for (const [k, name] of [['rec_full', 'Full game'], ['rec_clips', 'Clips'], ['rec_auto', 'Smart clipper']])
    add('Modes', `Turn ${name} ${S[k] ? 'off' : 'on'}`, () => set(k, !S[k]).then(() => toast(`${name} is ${S[k] ? 'on' : 'off'}`)), 'mode record');
  for (const [p, name] of [['punchy', 'Short & punchy'], ['balanced', 'Balanced'], ['everything', 'Everything']])
    add('Smart clipper', `Style: ${name}`, async () => { const r = await api.post('/api/settings', PRESETS.smart.list[p]); S = r.settings; O = r.options; renderSettings(); toast(`Smart clipper: ${name}`); }, 'smart clipper preset highlight video');
  if ($('#save-btn').style.display !== 'none') add('Actions', 'Save a clip now', () => $('#save-btn').click(), 'clip save record');
  add('Actions', 'Show my recordings in Explorer', () => api.post('/api/reveal'), 'folder files open');
  add('Actions', 'Free up space…', () => openCleanup(), 'storage delete disk');
  add('Actions', 'Check for updates', () => { go('settings'); showPane('about'); checkUpdates(true); }, 'update version beta');
  add('Actions', 'Make my Best of the week video', async () => { const r = await api.post('/api/weekly'); toast(r.ok ? 'Making your Best of the week video…' : 'Not enough plays in the last 7 days yet', !r.ok); }, 'weekly montage');
  for (const [v, name] of [['dark', 'Dark mode'], ['light', 'Light mode'], ['auto', 'Appearance: match Windows']]) add('Look', name, () => set('appearance', v), 'theme appearance');
  for (const [opt, name] of [[{ layout: 'cards' }, 'Cards'], [{ layout: 'list' }, 'List'], [{ view: 'tree' }, 'Nested by date and game'], [{ view: 'grid' }, 'Not nested']])
    { add('Clips', `Clips view: ${name}`, () => { go('library'); setClipsView(opt); }, 'clips layout timeline grid list view nested flat'); add('Games', `Game list view: ${name.replace(' and game', '')}`, () => { go('editor'); setGamesView(opt); }, 'review editor games layout list view nested flat'); }
  add('Look', S.density === 'compact' ? 'Comfortable layout' : 'Compact layout', () => set('density', S.density === 'compact' ? 'comfortable' : 'compact'), 'density spacing');
  // your games: make a video, or open one in the editor
  try { if (!gamesCache.length) gamesCache = await api.get('/api/games'); } catch (_) { }
  const games = gamesCache.filter(g => isMatch(g) && g.video).sort((a, b) => (b.started || 0) - (a.started || 0)).slice(0, 20);
  for (const g of games) {
    const what = [g.champion || 'Match', g.result === 'win' ? 'Victory' : g.result === 'lose' ? 'Defeat' : '', queueLabel(g), g.started ? dayLabel(g.started) : ''].filter(Boolean).join(' · ');
    add('Games', `Make a video: ${what}`, async () => { const r = await api.post('/api/smart/make', { game: g.key }); toast(r.ok ? 'Making a highlight video of this game… it shows up in Clips when it’s ready' : 'This game has no full recording', !r.ok); }, 'highlight smart');
    add('Games', `Edit in the editor: ${what}`, () => openEditor(g.key), 'editor timeline');
  }
  return out;
}

function cmdkRender() {
  const q = $('#cmdk-q').value.trim().toLowerCase(), words = q.split(/\s+/).filter(Boolean);
  let list = CMDK.items.filter(it => words.every(w => it.hay.includes(w)));
  if (words.length) list.sort((a, b) => (b.label.toLowerCase().startsWith(words[0]) - a.label.toLowerCase().startsWith(words[0])) || a.label.length - b.label.length);
  else list = list.filter(it => it.group !== 'Games' || /^Make/.test(it.label)).slice(0, 40);
  if (q) list.push({ group: 'Clips', label: `Search clips for “${$('#cmdk-q').value.trim()}”`, run: () => { go('library'); $('#search').value = $('#cmdk-q').value.trim(); $('#search').dispatchEvent(new Event('input')); } });
  CMDK.shown = list.slice(0, 60); CMDK.sel = Math.min(CMDK.sel, Math.max(0, CMDK.shown.length - 1));
  let last = null;
  $('#cmdk-list').innerHTML = CMDK.shown.map((it, i) => {
    const head = it.group !== last ? `<div class="cmdk-g">${esc(it.group)}</div>` : ''; last = it.group;
    return head + `<button class="cmdk-it${i === CMDK.sel ? ' on' : ''}" data-i="${i}">${esc(it.label)}</button>`;
  }).join('') || '<div class="cmdk-none">Nothing matches</div>';
  const on = $('#cmdk-list .on'); if (on) on.scrollIntoView({ block: 'nearest' });
}
async function cmdkShow() {
  $('#cmdk').classList.add('show'); $('#cmdk-q').value = ''; CMDK.sel = 0; $('#cmdk-q').focus();
  CMDK.items = await cmdkBuild(); cmdkRender();
}
const cmdkHide = () => { $('#cmdk').classList.remove('show'); };
function cmdkRun(i) { const it = CMDK.shown[i]; if (!it) return; cmdkHide(); it.run(); }

document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'k') {
    e.preventDefault(); e.stopPropagation(); cmdkOpen() ? cmdkHide() : cmdkShow(); return;
  }
  if (!cmdkOpen()) return;
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); cmdkHide(); }
  else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault(); e.stopPropagation();
    CMDK.sel = Math.max(0, Math.min(CMDK.shown.length - 1, CMDK.sel + (e.key === 'ArrowDown' ? 1 : -1))); cmdkRender();
  } else if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); cmdkRun(CMDK.sel); }
}, true);
$('#cmdk-q').addEventListener('input', () => { CMDK.sel = 0; cmdkRender(); });
$('#cmdk-list').addEventListener('click', e => { const b = e.target.closest('[data-i]'); if (b) cmdkRun(+b.dataset.i); });
$('#cmdk-list').addEventListener('mousemove', e => { const b = e.target.closest('[data-i]'); if (b && +b.dataset.i !== CMDK.sel) { CMDK.sel = +b.dataset.i; $$('#cmdk-list .cmdk-it').forEach((x, i) => x.classList.toggle('on', i === CMDK.sel)); } });
$('#cmdk').addEventListener('mousedown', e => { if (e.target.id === 'cmdk') cmdkHide(); });
$('#cmdk-hint').onclick = () => cmdkShow();
