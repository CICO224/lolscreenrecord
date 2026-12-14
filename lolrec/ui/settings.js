/* CLIPCO — Settings page: storage overview, updates, every setting, save folder, quit, hotkey recorder. */

/* ---------- storage overview ---------- */
const STORE_COLORS = { 'Clips': 'var(--accent)', 'Reels': 'var(--purple)', 'Full games': 'var(--orange)', 'Exports': 'var(--teal)' };
async function loadStorage() {
  const st = await api.get('/api/storage');
  const used = st.categories.reduce((a, c) => a + c.bytes, 0);
  const total = Math.max(used + st.free, 1);
  $('#storage-bar').innerHTML = st.categories.map(c => `<i style="width:${c.bytes / total * 100}%;background:${STORE_COLORS[c.name]}" title="${c.name}"></i>`).join('');
  $('#storage-legend').innerHTML = st.categories.map(c => `<span style="--c:${STORE_COLORS[c.name]}">${c.name} · ${size(c.bytes)} (${c.count})</span>`).join('') + `<span style="--c:var(--seg)">Free on disk · ${size(st.free)}</span>`;
  $('#storage-free').textContent = `${size(used)} used` + (st.limit_gb ? ` of your ${st.limit_gb} GB limit` : '');
  GAME_EST = st.game_size ? { ...st.game_size, free: st.free } : null; gbEstimate();
}
/* how many full games each storage limit holds, from the size of your own recent full games */
let GAME_EST = null;
function gbEstimate() {
  const e = GAME_EST, note = $('#gb-est'), pill = $('#gb-pill'); if (!note) return;
  if (!e || !e.bytes) { note.textContent = pill.textContent = ''; return; }
  const n = gb => Math.max(0, Math.floor(gb * 1024 ** 3 / e.bytes)), games = k => `${k} full game${k === 1 ? '' : 's'}`;
  for (const o of $$('select[data-k="storage_limit_gb"] option')) {
    const gb = +o.value;
    if (!o.dataset.label) o.dataset.label = o.textContent;
    o.textContent = gb > 0 ? `${o.dataset.label} · about ${games(n(gb))}` : o.dataset.label;
  }
  const each = `${size(e.bytes)} each`, mins = Math.round(e.seconds / 60);
  // the count sits next to the title; how it was worked out goes on the line under it
  pill.textContent = S.storage_limit_gb > 0 ? `≈ ${games(n(S.storage_limit_gb))}` : `Room for ≈ ${games(Math.floor(e.free / e.bytes))}`;
  pill.title = 'How many full games fit, going by your recent games';
  note.textContent = (e.measured ? `Your last ${e.measured === 1 ? 'game was' : e.measured + ' games were'} about ${mins} min and ${each}`
    : `About ${size(e.bytes)} for a ${mins}-minute game at your video quality`) + ' · ';
}
$$('[data-clean]').forEach(b => b.onclick = async () => {
  const what = b.dataset.clean;
  const label = { game: 'all full-game recordings', reel: 'all highlight reels', exports: 'all Discord/vertical exports' }[what];
  const ok = await sheet(`Delete ${label}?`, 'Favorites are kept. This can’t be undone.', [
    { label: 'Delete', value: true, primary: true }, { label: 'Cancel', value: false }]);
  if (!ok) return;
  const r = await api.post('/api/storage/clean', { what });
  toast(`Deleted ${r.removed} file${r.removed === 1 ? '' : 's'}`); loadStorage(); loadClips();
});

/* ---------- updates ---------- */
async function checkUpdates(manual) {
  $('#update-status').textContent = 'Checking…';
  const r = await api.post('/api/update/check');
  if (!r.enabled) { $('#update-status').textContent = 'Automatic updates turn on once CLIPCO is published online'; return; }
  $('#update-status').textContent = r.update ? `Version ${r.update.version} is available` : 'You’re up to date';
  if (manual && !r.update) toast('You’re on the latest version');
}
$('#update-check').onclick = () => checkUpdates(true);
$$('[data-link]').forEach(b => b.onclick = () => api.post('/api/open-link', { which: b.dataset.link }));
// the supporters' names in About (from supporters.json on GitHub; plain text only)
let supLoaded = false;
async function loadSupporters() {
  if (supLoaded) return; supLoaded = true;
  const box = $('#supporters'); if (!box) return;
  let names = [];
  try { names = (await api.get('/api/supporters')).supporters || []; } catch (e) { supLoaded = false; }
  box.replaceChildren(...(names.length ? names.map(n => { const s = document.createElement('span'); s.textContent = n; return s; })
    : [Object.assign(document.createElement('span'), { className: 'sup-empty', textContent: 'No one yet. Be the first!' })]));
  setText($('#sup-note'), names.length ? `Thank you to all ${names.length} of you for keeping CLIPCO going` : 'Thank you to everyone who keeps CLIPCO going');
}
$('#update-now').onclick = async () => {
  $('#update-now').disabled = true;
  const r = await api.post('/api/update/install');
  $('#update-now').disabled = false;
  if (!r.ok) return toast('Can’t update during a game', true);
  $('#update-banner').classList.add('busy'); $('#update-bar').classList.add('indet');
  $('#update-text').textContent = 'Starting the download…';
};

/* ---------- settings ---------- */
let S = {}, O = {};
async function loadSettings() { const r = await api.get('/api/settings'); S = r.settings; O = r.options; renderSettings(); }
async function set(k, v) {
  const r = await api.post('/api/settings', { [k]: v }); S = r.settings; O = r.options; renderSettings();
}
// two separate choices: the caption buttons (window_controls) and the look (ui_style: data-style="mac|windows").
// An unset look follows the buttons, so older settings keep the look they had.
const uiStyle = () => (S.ui_style === 'mac' || S.ui_style === 'windows' ? S.ui_style : S.window_controls) === 'windows' ? 'windows' : 'mac';
function applyControls(buttons) { document.documentElement.classList.toggle('winctl', buttons === 'windows'); }
function applyStyle(style) { document.documentElement.dataset.style = style === 'windows' ? 'windows' : 'mac'; }
// the resolved light/dark goes on <html> as data-appearance (the tokens in base.css key off it)
const sysDark = matchMedia('(prefers-color-scheme: dark)');
function syncAppearance() {
  const el = document.documentElement;
  el.dataset.appearance = el.dataset.theme === 'dark' || (el.dataset.theme !== 'light' && sysDark.matches) ? 'dark' : 'light';
}
sysDark.addEventListener('change', () => { syncAppearance(); applyBackdrop(); });
// remembered for theme-boot.js, so the next start doesn't flash the default look
function cacheLook() {
  if (previewLook) return;
  lsSet('clipco.look', JSON.stringify({ theme: S.appearance, style: uiStyle(), buttons: S.window_controls, density: S.density, accent: /^#/.test(S.accent || '') ? '' : S.accent }));
}
function applyLook(appearance, accent) {
  if (previewLook) ({ theme: appearance, accent } = { theme: previewLook.theme || appearance, accent: previewLook.accent || accent });
  const el = document.documentElement;
  if (appearance && appearance !== 'auto') el.dataset.theme = appearance; else delete el.dataset.theme;
  syncAppearance();
  const hex = /^#[0-9a-f]{6}$/i.test(accent || '');
  if (accent && accent !== 'blue') el.dataset.accent = hex ? 'custom' : accent; else delete el.dataset.accent;
  if (hex) {
    const [r, g, b] = [1, 3, 5].map(i => parseInt(accent.slice(i, i + 2), 16));
    el.style.setProperty('--accent', accent);
    el.style.setProperty('--on-accent', .2126 * r + .7152 * g + .0722 * b > 165 ? '#1d1d1f' : '#ffffff');
  } else { el.style.removeProperty('--accent'); el.style.removeProperty('--on-accent'); }
}
function setAccentHex(v) {
  v = (v || '').trim(); if (!v.startsWith('#')) v = '#' + v;
  if (/^#[0-9a-f]{3}$/i.test(v)) v = '#' + [...v.slice(1)].map(c => c + c).join('');
  if (!/^#[0-9a-f]{6}$/i.test(v)) return toast('Use a hex color like #FF66AA', true);
  v = v.toLowerCase(); applyLook(S.appearance, v); set('accent', v);
}
$('#accent-pick').addEventListener('input', e => applyLook(S.appearance, e.target.value));
$('#accent-pick').addEventListener('change', e => setAccentHex(e.target.value));
$('#accent-hex').addEventListener('change', e => setAccentHex(e.target.value));
$('#accent-hex').addEventListener('keydown', e => { if (e.key === 'Enter') e.target.blur(); });
$$('#accents button').forEach(b => b.onclick = () => { applyLook(S.appearance, b.dataset.accent); set('accent', b.dataset.accent); });
function renderSettings() {
  applyLook(S.appearance, S.accent);
  { // Editor off: the page is just Review
    const on = S.editor !== false, nav = $('nav [data-page="editor"] span');
    if (nav) { nav.textContent = on ? 'Editor' : 'Review'; nav.previousElementSibling.innerHTML = `<use href="#i-${on ? 'cut' : 'look'}"/>`; }
    $$('[data-pane="editor"] .item').forEach((it, i) => { if (i) it.style.display = on ? '' : 'none'; });
    if (typeof ED !== 'undefined' && !ED && $('#editor').classList.contains('on')) showEditorHome();
  }
  document.documentElement.classList.toggle('compact', S.density === 'compact');
  document.documentElement.dataset.density = S.density === 'compact' ? 'compact' : 'comfortable';
  cacheLook();
  // the Smart clipper's own settings: dimmed (still editable) while it's off
  // a mode's own settings only show while it's on
  // a mode's own settings open inside its card while it's on
  $('#clips-card').classList.toggle('open', !!S.rec_clips);
  $('#smart-card').classList.toggle('open', !!S.rec_auto);
  $$('.pill[data-pk]').forEach(b => { b.classList.toggle('on', !!S[b.dataset.pk]); b.setAttribute('aria-pressed', !!S[b.dataset.pk]); });
  { // what it has learned: kinds you like more or less than average
    const t = O.taste || {}, names = { kill: 'kills', fight: 'teamfights', objective: 'objectives', escape: 'escapes', assist: 'assists', death: 'deaths' };
    const more = Object.keys(t).filter(k => t[k] >= 1.15).map(k => names[k]), less = Object.keys(t).filter(k => t[k] <= 0.87).map(k => names[k]);
    const why = [more.length && `You like ${more.join(', ')} more`, less.length && `${less.join(', ')} less`].filter(Boolean).join('; ');
    const km = O.keep_model || {}, disliked = (km.examples || 0) - (km.liked || 0);
    const model = km.trained
      ? `Your model guesses right ${Math.round(km.accuracy * 100)}% of the time on plays it hasn't learned from (always guessing the same would get ${Math.round((km.baseline || 0) * 100)}%). Learned from ${km.examples} plays, ${km.liked} liked${km.with_vision ? `, ${km.with_vision} seen by the vision model` : ''}`
      : km.examples ? `Your model starts once it has 5 liked and 5 disliked plays (so far ${km.liked} liked, ${disliked} disliked)` : '';
    $('#taste-note').textContent = !S.learn ? 'Off: every kind of play is scored the same'
      : [why, model, 'Favorites, sharing, trimming, renaming, folders, watching to the end and clips you keep count as likes; deletes as dislikes'].filter(Boolean).join('. ');
    $('#taste-reset').style.display = S.learn && (Object.keys(t).length || km.examples) ? '' : 'none';
    $('#weekly-now').style.display = S.weekly ? '' : 'none';
  }
  { const sel = $('#def-music'), want = S.editor_music || '';  // the songs, for the default-music picker
    sel.innerHTML = '<option value="">No music</option>' + MUSIC.map(m => `<option value="${esc(m.id)}">${esc(m.name)}</option>`).join('')
      + (want && !MUSIC.some(m => m.id === want) ? `<option value="${esc(want)}">${esc(want)}</option>` : ''); }
  for (const r of $$('input[data-rk]')) { if (document.activeElement !== r) r.value = S[r.dataset.rk]; $('#' + r.id + '-val').textContent = S[r.dataset.rk] + '%'; }
  if (!new URLSearchParams(location.search).get('chrome')) applyControls(S.window_controls);
  applyStyle(uiStyle());
  applyBackdrop();
  $$('#accents button').forEach(b => b.classList.toggle('on', b.dataset.accent === (S.accent || 'blue')));
  { const hex = /^#[0-9a-f]{6}$/i.test(S.accent || ''), sw = $('#accent-custom');
    sw.classList.toggle('on', hex); sw.style.setProperty('--c', hex ? S.accent : '');
    if (!hex) sw.style.removeProperty('--c');
    if (hex) $('#accent-pick').value = S.accent;
    if (document.activeElement !== $('#accent-hex')) $('#accent-hex').value = hex ? S.accent.toUpperCase() : ''; }
  $$('input[type=checkbox][data-k]').forEach(i => i.checked = !!S[i.dataset.k]);
  if (document.activeElement !== $('#game-vol')) $('#game-vol').value = S.game_volume;
  $('#game-vol-val').textContent = S.game_volume + '%';
  $$('.seg[data-k]').forEach(g => $$('button', g).forEach(b => b.classList.toggle('on', String(g.dataset.k === 'ui_style' ? uiStyle() : S[g.dataset.k]) === b.dataset.v)));
  $$('.stepper').forEach(st => $('span', st).textContent = S[st.dataset.k] + ' s');
  $('#sel-encoder').innerHTML = '<option value="auto">Automatic</option>' + (O.encoders || []).map(e => `<option value="${e.id}">${esc(e.name)}</option>`).join('');
  $('#sel-monitor').innerHTML = Array.from({ length: O.monitors || 1 }, (_, i) => `<option value="${i}">Display ${i + 1}${i ? '' : ' (main)'}</option>`).join('');
  $('#sel-mic').innerHTML = '<option value="">None</option>' + (O.microphones || []).map(m => `<option value="${esc(m)}">${esc(m)}</option>`).join('');
  if ($('#sel-region').options.length === 1 && O.regions) $('#sel-region').insertAdjacentHTML('beforeend', Object.entries(O.regions).map(([k, v]) => `<option value="${k}">${esc(v)}</option>`).join(''));
  $('#sel-vmic').innerHTML = '<option value="">Same as recording</option>' + (O.microphones || []).map(m => `<option value="${esc(m)}">${esc(m)}</option>`).join('');
  $('#row-vmic').style.display = S.voice_clip ? '' : 'none';
  $('#voice-foot').style.display = S.voice_clip ? '' : 'none';
  $$('select[data-k]').forEach(s => s.value = String(S[s.dataset.k]));
  { // a limit that isn't one of the presets shows as "Custom" with its value
    const sel = $('select[data-k="storage_limit_gb"]'), preset = [...sel.options].some(o => o.value === String(S.storage_limit_gb));
    if (!preset) sel.value = 'custom';
    $('#custom-gb').style.display = preset ? 'none' : 'inline-flex';
    if (!preset && document.activeElement !== $('#custom-gb-in')) $('#custom-gb-in').value = S.storage_limit_gb;
    gbEstimate();
  }
  $('#out-dir').textContent = S.output_dir; $('#out-dir').title = S.output_dir;
  $('#hotkey').textContent = S.hotkey || 'None';
  $('#hk-note').innerHTML = S.hotkey && !O.hotkey_ok ? '<span class="warn">This shortcut is used by another app. Pick another one.</span>' : 'Works while the game is focused';
  const levelText = { best: 'Only standout plays: multikills, shutdowns, outplays, steals and won teamfights.',
    balanced: 'Every kill plus anything exciting. Quiet moments are skipped.',
    everything: 'Anything you were part of, including assists in fights and your team’s objectives.' };
  $('#sens-foot').textContent = levelText[S.sensitivity];
  $('#smart-foot').textContent = levelText[S.smart_sensitivity]
    + ' The video uses your Editor music and title card settings.' + (S.rec_full ? ' In the editor, moments at this level come pre-picked.' : '');
  $('#region-auto').textContent = O.detected_region ? `Automatic (${O.regions[O.detected_region] || O.detected_region})` : 'Automatic';
  $('#full-note').textContent = {
    ask: 'Nothing is deleted. After the game, CLIPCO asks you what to delete',
    oldest: 'The oldest videos are deleted automatically',
    biggest: 'The biggest videos (usually full games) are deleted automatically',
    clips: 'Only clips are deleted, oldest first. Full games and highlight videos stay',
  }[S.storage_full] || '';
  $('#row-full').style.display = S.storage_limit_gb ? '' : 'none';
  drawKeymap();
  $('#mode-foot').textContent = [
    S.rec_full && 'Every game is recorded in full, with markers for its key moments and your saved clips.',
    S.rec_clips && `Highlights are saved as clips, and so is anything you save with ${S.hotkey || 'the shortcut'} or by saying “clip that”.`,
    !S.rec_clips && S.rec_full && `${S.hotkey || 'The shortcut'} and “clip that” add a marker for the editor.`,
    S.rec_auto && 'After each game, the Smart clipper makes a highlight video with the title card and your music (Settings › Editor).',
    !S.rec_full && 'Without Full game, only a couple of minutes are kept in a small rolling buffer, so it uses the least disk space.',
  ].filter(Boolean).join(' ');
}
$$('input[type=checkbox][data-k]').forEach(i => i.onchange = () => set(i.dataset.k, i.checked));
$('#taste-reset').onclick = async () => {
  const ok = await sheet('Forget what it learned?', 'Every kind of play is scored the same again, and it starts learning from scratch.', [
    { label: 'Reset', value: true, primary: true }, { label: 'Cancel', value: false }]);
  if (ok) { await api.post('/api/taste/reset'); await loadSettings(); toast('Starting fresh'); }
};
$('#weekly-now').onclick = async () => {
  const r = await api.post('/api/weekly');
  toast(r.ok ? 'Making your Best of the week video from the last 7 days…' : 'Not enough plays in the last 7 days yet', !r.ok);
};
$$('.pill[data-pk]').forEach(b => b.onclick = () => { b.classList.toggle('on'); set(b.dataset.pk, !S[b.dataset.pk]); });
$$('input[data-rk]').forEach(r => { r.oninput = () => { $('#' + r.id + '-val').textContent = r.value + '%'; }; r.onchange = () => set(r.dataset.rk, +r.value); });
$('#game-vol').oninput = e => { $('#game-vol-val').textContent = e.target.value + '%'; };
$('#game-vol').onchange = e => set('game_volume', +e.target.value);
$$('.seg[data-k]').forEach(g => g.onclick = e => {
  const b = e.target.closest('button'); if (!b) return;
  // changing the buttons while the look still follows them: pin the look first, so only the buttons move
  if (g.dataset.k === 'window_controls' && !S.ui_style) api.post('/api/settings', { ui_style: uiStyle() });
  set(g.dataset.k, g.dataset.k === 'fps' ? +b.dataset.v : b.dataset.v);
});
$$('.stepper').forEach(st => {
  const [minus, plus] = $$('button', st);
  const step = d => { const k = st.dataset.k, v = Math.min(+st.dataset.max, Math.max(+st.dataset.min, S[k] + d * +st.dataset.step)); if (v !== S[k]) set(k, v); };
  minus.onclick = () => step(-1); plus.onclick = () => step(1);
});
$$('select[data-k]').forEach(s => s.onchange = () => {
  if (s.value === 'custom') { $('#custom-gb').style.display = 'inline-flex'; $('#custom-gb-in').value = S.storage_limit_gb || 30; $('#custom-gb-in').focus(); $('#custom-gb-in').select(); return; }
  set(s.dataset.k, ['monitor', 'storage_limit_gb', 'auto_delete_days'].includes(s.dataset.k) ? +s.value : s.value);
});
$('#custom-gb-in').addEventListener('change', e => {
  const gb = Math.round(+e.target.value);
  if (gb >= 1 && gb <= 2000) { set('storage_limit_gb', gb); toast(`Storage limit set to ${gb} GB`); }
  else toast('Pick a size between 1 and 2000 GB', true);
});
$('#custom-gb-in').addEventListener('keydown', e => { if (e.key === 'Enter') e.target.blur(); });
$('#pick-folder').onclick = async () => {
  const btn = $('#pick-folder'); btn.disabled = true; btn.textContent = 'Choosing…';
  let r; try { r = await api.post('/api/pick-folder'); } finally { btn.disabled = false; btn.textContent = 'Change…'; }
  if (!r.chosen || r.chosen === r.current) return;
  const move = await sheet('Save clips to this folder?', r.chosen, [
    { label: 'Move my existing clips there too', value: true, primary: true },
    { label: 'Only save new clips there', value: false },
    { label: 'Cancel', value: null },
  ]);
  if (move === null) return;
  const res = await api.post('/api/output-folder', { path: r.chosen, move });
  if (!res.ok) return toast('Can’t use that folder', true);
  S = res.settings; renderSettings();
  toast(move ? 'Moving your clips…' : 'New clips will be saved there');
  loadClips();
};
$('#quit').onclick = async () => { if (typeof flushPendingDeletes === 'function') await flushPendingDeletes(); await api.post('/api/quit'); document.body.innerHTML = '<div style="margin:auto;color:var(--text-2)">CLIPCO has quit. You can close this window.</div>'; setTimeout(() => window.close(), 600); };

// Hotkey recorder: click, then press a combination (Esc cancels, Backspace clears).
// While it listens, CLIPCO lets go of the current shortcut, so pressing it here doesn't save a clip.
const hk = $('#hotkey');
const hkResume = () => api.post('/api/hotkey/pause', { paused: false }).then(loadSettings);
hk.onclick = async () => {
  if (hk.classList.contains('listening')) return;
  hk.classList.add('listening'); hk.textContent = 'Press keys…';
  await api.post('/api/hotkey/pause', { paused: true });
};
hk.addEventListener('blur', () => { if (hk.classList.contains('listening')) { hk.classList.remove('listening'); renderSettings(); hkResume(); } });
hk.addEventListener('keydown', e => {
  if (!hk.classList.contains('listening')) return;
  e.preventDefault();
  if (e.key === 'Escape') { hk.blur(); return; }
  if (e.key === 'Backspace') { hk.classList.remove('listening'); set('hotkey', '').then(hkResume); return; }
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
  let key = e.code.startsWith('Key') ? e.code.slice(3) : e.code.startsWith('Digit') ? e.code.slice(5) : /^F\d+$/.test(e.key) ? e.key : ({ Home: 'Home', End: 'End', Insert: 'Insert', PageUp: 'PageUp', PageDown: 'PageDown', Pause: 'Pause' })[e.key];
  if (!key) return;
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean);
  if (!mods.length && !/^F\d+$/.test(key)) { hk.textContent = 'Add Ctrl, Alt or Shift'; return; }
  hk.classList.remove('listening');
  const combo = [...mods, key].join('+');
  if (combo === S.hotkey) toast(`Kept ${combo}`);
  set('hotkey', combo).then(hkResume);
  hk.blur();
});

/* ---------- editor shortcuts ---------- */
function drawKeymap() {
  const km = edKeymap(), listening = $('#ed-keymap .keycap.listening');
  if (listening && document.activeElement === listening) return;
  const changed = ED_ACTIONS.some(([a, , d]) => km[a] !== d);
  $('#ed-keymap').innerHTML = ED_ACTIONS.map(([a, label]) => `<div class="item"><div class="label">${esc(label)}</div>
    <button class="keycap" data-ek="${a}">${esc(keyName(km[a]))}</button></div>`).join('')
    + `<div class="item"><div class="label">Undo<small>Always Ctrl+Z</small></div><button class="btn" id="keys-reset" ${changed ? '' : 'disabled'}>Reset all</button></div>`;
}
function saveKeymap(km) {
  const diff = Object.fromEntries(ED_ACTIONS.filter(([a, , d]) => km[a] !== d).map(([a]) => [a, km[a]]));
  set('editor_keys', Object.keys(diff).length ? JSON.stringify(diff) : '').then(() => { drawKeymap(); edKeyTitles(); });
}
$('#ed-keymap').addEventListener('click', e => {
  if (e.target.id === 'keys-reset') return saveKeymap(Object.fromEntries(ED_ACTIONS.map(([a, , d]) => [a, d])));
  const b = e.target.closest('[data-ek]'); if (!b) return;
  b.classList.add('listening'); b.textContent = 'Press a key…'; b.focus();
});
$('#ed-keymap').addEventListener('focusout', e => { if (e.target.classList.contains('listening')) { e.target.classList.remove('listening'); drawKeymap(); } });
$('#ed-keymap').addEventListener('keydown', e => {
  const b = e.target.closest('[data-ek].listening'); if (!b) return;
  e.preventDefault(); e.stopPropagation();
  if (['Control', 'Shift', 'Alt', 'Meta', 'Tab'].includes(e.key)) return;
  if (e.key === 'Escape') { b.blur(); return; }
  if (e.ctrlKey || e.altKey || e.metaKey) { b.textContent = 'Use a key without Ctrl or Alt'; return; }
  const km = edKeymap(), a = b.dataset.ek, key = e.key === 'Backspace' ? '' : normKey(e.key);
  const other = key && Object.keys(km).find(x => x !== a && km[x] === key);
  if (other) { km[other] = ''; toast(`${keyName(key)} was “${ED_ACTIONS.find(x => x[0] === other)[1]}” — that one has no key now`); }
  km[a] = key; b.classList.remove('listening'); b.blur(); saveKeymap(km);
});

/* ---------- storage full: pick what to delete ---------- */
let storageOver = 0, cleanupReq = 0;
const KIND_NAMES = { game: 'Full game', reel: 'Highlight video' };
async function openCleanup(sort) {
  const req = ++cleanupReq;
  const box = $('#cleanup');
  await loadSettings(); // the limit may have just changed
  if (req !== cleanupReq) return;
  sort = sort || (S.storage_full && S.storage_full !== 'ask' ? S.storage_full : 'oldest');
  $$('#clean-sort button').forEach(b => b.classList.toggle('on', b.dataset.v === sort));
  let list = (await api.get('/api/clips')).filter(c => !c.fav);
  if (req !== cleanupReq) return;
  if (sort === 'clips') list = list.filter(c => !KIND_NAMES[c.kind]);
  list.sort(sort === 'biggest' ? (a, b) => b.size - a.size : (a, b) => a.created - b.created);
  let need = storageOver;
  const pick = new Set(list.filter(c => need > 0 && (need -= c.size, true)).map(c => c.id));
  $('#clean-text').textContent = storageOver > 0
    ? `Your videos are ${size(storageOver)} over your ${S.storage_limit_gb} GB limit. The ones ticked would bring you back under it — change them however you like. Favorites aren’t listed.`
    : 'You’re within your storage limit. Tick anything you don’t need anymore. Favorites aren’t listed.';
  $('#clean-list').innerHTML = list.length ? list.map(c => `<label class="clean-row"><input type="checkbox" data-del="${esc(c.id)}" ${pick.has(c.id) ? 'checked' : ''}>
      <div class="t" ${thumbStyle(c)}></div><span class="txt"><b>${esc(clipName(c))}</b><small>${KIND_NAMES[c.kind] || 'Clip'} · ${esc(when(c.created))}</small></span>
      <span class="sz">${size(c.size)}</span></label>`).join('') : '<div class="empty">Nothing to delete here.</div>';
  const sum = () => {
    const chosen = list.filter(c => $(`[data-del="${CSS.escape(c.id)}"]`).checked), bytes = chosen.reduce((a, c) => a + c.size, 0);
    $('#clean-sum').textContent = chosen.length ? `${size(bytes)}` + (storageOver > 0 ? (bytes >= storageOver ? ' · enough' : ` · still ${size(storageOver - bytes)} over`) : '') : '';
    $('#clean-go').disabled = !chosen.length;
    $('#clean-go').textContent = chosen.length ? `Delete ${chosen.length} video${chosen.length === 1 ? '' : 's'}` : 'Delete';
    return chosen;
  };
  $('#clean-list').onchange = sum; sum();
  $('#clean-go').onclick = async () => {
    const chosen = sum(); if (!chosen.length) return;
    $('#clean-go').disabled = true;
    for (const c of chosen) await api.post('/api/clip/delete', { id: c.id });
    box.classList.remove('show');
    toast(`Deleted ${chosen.length} video${chosen.length === 1 ? '' : 's'} · ${size(chosen.reduce((a, c) => a + c.size, 0))} freed`);
    loadClips(); if ($('#settings').classList.contains('on')) loadStorage();
  };
  box.classList.add('show');
}
$('#clean-sort').onclick = e => { const b = e.target.closest('button'); if (b) openCleanup(b.dataset.v); };
$('#clean-cancel').onclick = () => $('#cleanup').classList.remove('show');
$('#cleanup').addEventListener('mousedown', e => { if (e.target.id === 'cleanup') $('#cleanup').classList.remove('show'); });
$('#full-fix').onclick = () => openCleanup();
$('#free-up').onclick = () => openCleanup();

// voice clipping: download progress, then whether it's listening (from the 1 s state poll)
function voiceUI(v) {
  const n = $('#voice-note'); if (!n || !v) return;
  const base = 'Say “clip that” or “ClipCo, clip that” in game to save a clip';
  n.classList.toggle('warn', !!(S.voice_clip && (v.status === 'error' || v.error)));
  n.textContent = !S.voice_clip ? base
    : v.status === 'downloading' ? `Downloading the speech recognizer… ${Math.round(v.progress * 100)}%`
    : v.status === 'error' ? `Couldn’t download it: ${v.error}. Turn it off and on to try again`
    : v.error ? `Stopped listening: ${v.error}`
    : !v.mic ? 'No microphone found. Plug one in and restart CLIPCO'
    : v.listening ? `Listening to ${v.mic}. Say “clip that”`
    : `Ready. Listens to ${v.mic} during games`;
}

// vision model: download progress, then what it costs (from the 1 s state poll)
function visionUI(v) {
  const n = $('#vision-note'); if (!n) return;
  const base = 'Looks at a few frames of each play after the game (skipping the scoreboard and shop) to see how much is happening, and helps it learn what you like';
  n.classList.toggle('warn', !!(S.vision && v && v.status === 'error'));
  n.textContent = !S.vision || !v ? base + '. About 190 MB while it runs, only after a game, then it closes; 130 MB download the first time'
    : v.status === 'downloading' ? `Downloading the vision model… ${Math.round(v.progress * 100)}%`
    : v.status === 'error' ? `Couldn’t download it: ${v.error}. Turn it off and on to try again`
    : 'Ready. Runs after each game for about 1.5 seconds per play, using about 190 MB, then closes';
}

/* ---------- simple first, advanced one click away ----------
   Presets: one word sets several settings; Custom opens the detailed controls.
   More options: rows marked .adv stay folded until opened (remembered per section).
   Whole sections marked h2.adv-sec fold the same way. A dot marks anything changed from the
   recommended setting, and each section can go back to it. */
const PRESETS = {
  smart: { box: '#smart-custom', note: '#smart-preset-note', list: {
    punchy: { smart_sensitivity: 'best', smart_kills: true, smart_fights: true, smart_objectives: true, smart_escapes: false,
      smart_assists: false, smart_deaths: false, smart_length: 60, smart_tight: true, smart_beat: true },
    balanced: { smart_sensitivity: 'balanced', smart_kills: true, smart_fights: true, smart_objectives: true, smart_escapes: true,
      smart_assists: false, smart_deaths: false, smart_length: 120, smart_tight: true, smart_beat: true },
    everything: { smart_sensitivity: 'everything', smart_kills: true, smart_fights: true, smart_objectives: true, smart_escapes: true,
      smart_assists: true, smart_deaths: false, smart_length: 0, smart_tight: true, smart_beat: true } },
    notes: { punchy: 'About 1 minute of your standout plays, cut to the beat',
      balanced: 'About 2 minutes: every kill and anything exciting',
      everything: 'Every play you were part of, no length limit',
      custom: 'Your own mix of plays, length and cuts' } },
  video: { box: '#video-custom', note: '#video-preset-note', list: {
    light: { quality: 'low', fps: 30 }, balanced: { quality: 'standard', fps: 30 }, best: { quality: 'high', fps: 60 } },
    notes: { light: 'Smaller files, easy on older PCs', balanced: 'Sharp video at 30 fps, recommended',
      best: 'Sharpest video at a smooth 60 fps, bigger files', custom: 'Your own resolution, frame rate and encoder' } },
};
const customOpen = {};
const presetOf = name => Object.keys(PRESETS[name].list).find(p => Object.entries(PRESETS[name].list[p]).every(([k, v]) => S[k] === v)) || 'custom';
$$('.seg[data-preset]').forEach(g => g.onclick = async e => {
  const b = e.target.closest('button'); if (!b) return;
  const name = g.dataset.preset, p = b.dataset.p;
  if (p === 'custom') { customOpen[name] = true; renderSettings(); return; }
  customOpen[name] = false;
  const r = await api.post('/api/settings', PRESETS[name].list[p]); S = r.settings; O = r.options; renderSettings();
});

// settings that are personal taste, not "recommended or not": no dot, no reset
const NO_DOT = new Set(['accent', 'appearance', 'density', 'window_controls', 'ui_style', 'window_material', 'launch_at_login', 'output_dir', 'editor_keys',
  'update_channel', 'onboarded', 'microphone', 'voice_mic', 'monitor', 'region', 'editor_music', 'hotkey', 'enabled',
  'rec_full', 'rec_clips', 'rec_auto', 'mode']);
const keyOf = el => el.dataset.k || el.dataset.pk || el.dataset.rk || (el.id === 'game-vol' ? 'game_volume' : null);
const isChanged = k => k && !NO_DOT.has(k) && O.defaults && k in O.defaults && String(S[k]) !== String(O.defaults[k]);
const keysIn = el => [...new Set($$('[data-k],[data-pk],[data-rk],#game-vol', el).map(keyOf).filter(k => k && !NO_DOT.has(k) && O.defaults && k in O.defaults))];
const lsGet = k => { try { return localStorage.getItem(k); } catch (_) { return null; } };
const lsSet = (k, v) => { try { localStorage.setItem(k, v); } catch (_) { } };
const moreState = () => { try { return JSON.parse(lsGet('cicora.more') || '{}'); } catch (_) { return {}; } };
const secName = el => { let h = el.closest('.modes') || el.closest('.list'); while (h && h.tagName !== 'H2') h = h.previousElementSibling; return h ? h.firstChild.textContent.trim() : 'Settings'; };

// one "More options" toggle under each group of advanced rows, and a fold on each advanced section
function buildMore() {
  const conts = new Set($$('#settings .item.adv').map(r => r.parentElement));
  for (const c of conts) {
    if ($(':scope > .more-row', c)) continue;
    const row = document.createElement('div'); row.className = 'more-row';
    row.innerHTML = '<button class="more-tog"><span></span><svg class="i" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg></button><span class="spacer"></span><button class="btn reset-sec">Reset to recommended</button>';
    const foot = $(':scope > .sub-foot', c); c.insertBefore(row, foot || null);
    $('.more-tog', row).onclick = () => { const st = moreState(), k = secName(c) + (c.closest('.mode-card') ? ':' + c.closest('.mode-card').id : '');
      st[k] = !c.classList.contains('more-open'); lsSet('cicora.more', JSON.stringify(st)); renderLevels(); };
    $('.reset-sec', row).onclick = async () => {
      const box = c.closest('.list'), keys = keysIn(box).filter(isChanged); if (!keys.length) return;
      const ok = await sheet('Go back to the recommended settings?', `${keys.length} setting${keys.length === 1 ? '' : 's'} in ${secName(c)} change back. Nothing else is touched.`,
        [{ label: 'Reset', value: true, primary: true }, { label: 'Cancel', value: false }]);
      if (!ok) return;
      const r = await api.post('/api/settings', Object.fromEntries(keys.map(k => [k, O.defaults[k]])));
      S = r.settings; O = r.options; Object.keys(customOpen).forEach(n => customOpen[n] = false); renderSettings(); toast('Back to the recommended settings');
    };
  }
  for (const h of $$('#settings h2.adv-sec')) {
    if (h.dataset.built) continue; h.dataset.built = 1;
    h.insertAdjacentHTML('beforeend', '<button class="sec-tog"><span>Show</span><svg class="i" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg></button><small class="adv-tag">Advanced</small>');
    h.onclick = () => { const st = moreState(), k = 'sec:' + h.firstChild.textContent.trim(); st[k] = !h.classList.contains('open'); lsSet('cicora.more', JSON.stringify(st)); renderLevels(); };
  }
}

function renderLevels() {
  if (!O.defaults) return;
  buildMore();
  const st = moreState(), all = lsGet('cicora.moreAll') === '1';
  for (const [name, P] of Object.entries(PRESETS)) {
    const cur = customOpen[name] ? 'custom' : presetOf(name);
    $$(`.seg[data-preset="${name}"] button`).forEach(b => b.classList.toggle('on', b.dataset.p === cur));
    $(P.box).classList.toggle('open', cur === 'custom');
    $(P.note).textContent = P.notes[cur];
  }
  for (const r of $$('#settings .more-row')) {
    const c = r.parentElement, k = secName(c) + (c.closest('.mode-card') ? ':' + c.closest('.mode-card').id : '');
    const open = true;  // each pane is short enough to show everything (no "More options" fold)
    c.classList.toggle('more-open', open);
    const hidden = $$(':scope > .item.adv', c).filter(x => x.style.display !== 'none');
    const changed = hidden.flatMap(x => keysIn(x)).filter(isChanged).length;
    $('.more-tog span', r).textContent = open ? 'Fewer options' : `More options${changed ? ` · ${changed} changed` : ''}`;
    const resettable = keysIn(c.closest('.list')).some(isChanged);
    $('.reset-sec', r).style.display = resettable ? '' : 'none'; r.style.display = resettable ? '' : 'none';
  }
  for (const h of $$('#settings h2.adv-sec')) {
    const open = true;
    h.classList.toggle('open', open); $('.sec-tog span', h).textContent = open ? 'Hide' : 'Show';
    for (let el = h.nextElementSibling; el && el.tagName !== 'H2'; el = el.nextElementSibling) el.classList.toggle('sec-hidden', !open);
  }
  // a dot on anything that isn't the recommended setting
  for (const it of $$('#settings .item')) it.classList.toggle('changed', keysIn(it).some(isChanged));
  // updates: which channel
  $('#chan-note').textContent = S.update_channel === 'beta'
    ? 'Beta: new features first, before everyone else gets them. They can have rough edges'
    : 'Stable: tested releases. Switch to Beta to try new features early';
}
// draw the levels after every settings render
{ const base = renderSettings; renderSettings = function () { base(); renderLevels(); }; }
$('[data-k="update_channel"]').addEventListener('click', () => setTimeout(() => checkUpdates(false), 400));

/* ---------- first run: how do you want to use it? ---------- */
async function maybeWelcome() {
  if (!S.onboarded) $('#welcome').classList.add('show');
}
$$('#welcome [data-wel]').forEach(b => b.onclick = async () => {
  const simple = b.dataset.wel === 'simple';
  const changes = simple ? { rec_full: true, rec_clips: false, rec_auto: true, ...PRESETS.smart.list.balanced, onboarded: true }
    : { rec_full: true, rec_clips: true, rec_auto: true, onboarded: true };
  lsSet('cicora.moreAll', simple ? '0' : '1'); lsSet('cicora.more', '{}');
  lsSet('cicora.edView', simple ? 'quick' : 'fine');
  const r = await api.post('/api/settings', changes); S = r.settings; O = r.options; renderSettings();
  $('#welcome').classList.remove('show');
  toast(simple ? 'All set. Play a game and your highlight video is made for you' : 'All set. Everything is in Settings');
  if (lsGet('cicora.tour') !== '1') startTour();  // then a quick look around
});

/* ---------- panes: a category list in the Settings sheet, one pane at a time ---------- */
const PANE_ORDER = ['general', 'recording', 'video', 'shortcuts', 'editor', 'storage', 'appearance', 'about'];
const paneTile = (p, big) => `<span class="ptile${big ? ' big' : ''}" style="--c:${p.dataset.color}"><svg class="i"><use href="#${p.dataset.icon}"/></svg></span>`;
function buildPanes() {
  const tabs = $('#set-tabs'); if (tabs.children.length) return;
  const panes = PANE_ORDER.map(k => $(`#settings .pane[data-pane="${k}"]`)).filter(Boolean);
  panes.forEach(p => p.parentElement.appendChild(p));  // in tab order
  tabs.innerHTML = panes.map(p => `<button role="tab" data-pane="${p.dataset.pane}">${paneTile(p)}<span>${esc(p.dataset.title)}</span></button>`).join('');
  for (const p of panes) p.insertAdjacentHTML('afterbegin', `<div class="pane-head">${paneTile(p, true)}<div><b>${esc(p.dataset.title)}</b><small>${esc(p.dataset.desc)}</small></div></div>`);
  tabs.onclick = e => { const b = e.target.closest('[data-pane]'); if (b) showPane(b.dataset.pane); };
  showPane(lsGet('cicora.setPane') || 'general');
}
function showPane(name, target) {
  if (!$(`#settings .pane[data-pane="${name}"]`)) name = 'general';
  if (typeof clearSettingsSearch === 'function') clearSettingsSearch();
  $$('#settings .pane').forEach(p => p.classList.toggle('on', p.dataset.pane === name));
  $$('#set-tabs button').forEach(b => { b.classList.toggle('on', b.dataset.pane === name); b.setAttribute('aria-selected', b.dataset.pane === name); });
  lsSet('cicora.setPane', name);
  if (name === 'about') loadSupporters();
  if (!target) { $('#set-scroll').scrollTop = 0; return; }
  if (target.classList.contains('adv-sec') && !target.classList.contains('open')) target.click();
  setTimeout(() => target.scrollIntoView({ block: 'start', behavior: 'smooth' }), 40);
}
// open Settings at a section or row (Ctrl+K, the editor's shortcuts link, the mode chips on Now)
function settingsAt(el) {
  go('settings');
  const p = el && el.closest('.pane');
  showPane(p ? p.dataset.pane : 'general', el && el.tagName === 'H2' && el.dataset.same ? null : el);
}
buildPanes();
