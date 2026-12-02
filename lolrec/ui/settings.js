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
function applyControls(style) {
  document.documentElement.classList.toggle('winctl', style === 'windows');
}
function applyLook(appearance, accent) {
  if (previewLook) ({ theme: appearance, accent } = { theme: previewLook.theme || appearance, accent: previewLook.accent || accent });
  const el = document.documentElement;
  if (appearance && appearance !== 'auto') el.dataset.theme = appearance; else delete el.dataset.theme;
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
  $('#row-reel').style.display = S.mode === 'clips' ? '' : 'none'; // the editor makes reels by hand
  if (!new URLSearchParams(location.search).get('chrome')) applyControls(S.window_controls);
  $$('#accents button').forEach(b => b.classList.toggle('on', b.dataset.accent === (S.accent || 'blue')));
  { const hex = /^#[0-9a-f]{6}$/i.test(S.accent || ''), sw = $('#accent-custom');
    sw.classList.toggle('on', hex); sw.style.setProperty('--c', hex ? S.accent : '');
    if (!hex) sw.style.removeProperty('--c');
    if (hex) $('#accent-pick').value = S.accent;
    if (document.activeElement !== $('#accent-hex')) $('#accent-hex').value = hex ? S.accent.toUpperCase() : ''; }
  $$('input[type=checkbox][data-k]').forEach(i => i.checked = !!S[i.dataset.k]);
  if (document.activeElement !== $('#game-vol')) $('#game-vol').value = S.game_volume;
  $('#game-vol-val').textContent = S.game_volume + '%';
  $$('.seg[data-k]').forEach(g => $$('button', g).forEach(b => b.classList.toggle('on', String(S[g.dataset.k]) === b.dataset.v)));
  $$('.stepper').forEach(st => $('span', st).textContent = S[st.dataset.k] + ' s');
  $('#sel-encoder').innerHTML = '<option value="auto">Automatic</option>' + (O.encoders || []).map(e => `<option value="${e.id}">${esc(e.name)}</option>`).join('');
  $('#sel-monitor').innerHTML = Array.from({ length: O.monitors || 1 }, (_, i) => `<option value="${i}">Display ${i + 1}${i ? '' : ' (main)'}</option>`).join('');
  $('#sel-mic').innerHTML = '<option value="">None</option>' + (O.microphones || []).map(m => `<option value="${esc(m)}">${esc(m)}</option>`).join('');
  if ($('#sel-region').options.length === 1 && O.regions) $('#sel-region').insertAdjacentHTML('beforeend', Object.entries(O.regions).map(([k, v]) => `<option value="${k}">${esc(v)}</option>`).join(''));
  $$('select[data-k]').forEach(s => s.value = String(S[s.dataset.k]));
  { // a limit that isn't one of the presets shows as "Custom" with its value
    const sel = $('select[data-k="storage_limit_gb"]'), preset = [...sel.options].some(o => o.value === String(S.storage_limit_gb));
    if (!preset) sel.value = 'custom';
    $('#custom-gb').style.display = preset ? 'none' : 'inline-flex';
    if (!preset && document.activeElement !== $('#custom-gb-in')) $('#custom-gb-in').value = S.storage_limit_gb;
  }
  $('#out-dir').textContent = S.output_dir; $('#out-dir').title = S.output_dir;
  $('#hotkey').textContent = S.hotkey || 'None';
  $('#hk-note').innerHTML = S.hotkey && !O.hotkey_ok ? '<span class="warn">This shortcut is used by another app. Pick another one.</span>' : 'Works while the game is focused';
  $('#sens-foot').textContent = {
    best: 'Only standout plays: multikills, shutdowns, outplays, steals and won teamfights.',
    balanced: 'Every kill plus anything exciting. Quiet moments are skipped.',
    everything: 'Anything you were part of, including assists in fights and your team’s objectives.',
  }[S.sensitivity];
  $('#region-auto').textContent = O.detected_region ? `Automatic (${O.regions[O.detected_region] || O.detected_region})` : 'Automatic';
  $('#mode-foot').textContent = {
    editor: 'Records every game in full and marks the key moments. Afterwards, open the editor, pick the moments you want and export one highlight video. If you pick nothing, you still have the full game.',
    clips: 'Keeps the last couple of minutes in a small rolling buffer and saves each highlight as its own clip. Uses the least disk space.',
    full: 'Records the whole match into one video. The shortcut still saves instant replays.',
    both: 'Records the whole match and also saves highlight clips. Both come from one encoder, so it costs no extra CPU.',
  }[S.mode];
}
$$('input[type=checkbox][data-k]').forEach(i => i.onchange = () => set(i.dataset.k, i.checked));
$('#game-vol').oninput = e => { $('#game-vol-val').textContent = e.target.value + '%'; };
$('#game-vol').onchange = e => set('game_volume', +e.target.value);
$$('.seg[data-k]').forEach(g => g.onclick = e => { const b = e.target.closest('button'); if (b) set(g.dataset.k, g.dataset.k === 'fps' ? +b.dataset.v : b.dataset.v); });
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
$('#quit').onclick = async () => { await api.post('/api/quit'); document.body.innerHTML = '<div style="margin:auto;color:var(--text-2)">CLIPCO has quit. You can close this window.</div>'; setTimeout(() => window.close(), 600); };

// Hotkey recorder: click, then press a combination (Esc cancels, Backspace clears).
const hk = $('#hotkey');
hk.onclick = () => { hk.classList.add('listening'); hk.textContent = 'Press keys…'; };
hk.addEventListener('blur', () => { if (hk.classList.contains('listening')) { hk.classList.remove('listening'); renderSettings(); } });
hk.addEventListener('keydown', e => {
  if (!hk.classList.contains('listening')) return;
  e.preventDefault();
  if (e.key === 'Escape') { hk.blur(); return; }
  if (e.key === 'Backspace') { hk.classList.remove('listening'); set('hotkey', ''); return; }
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
  let key = e.code.startsWith('Key') ? e.code.slice(3) : e.code.startsWith('Digit') ? e.code.slice(5) : /^F\d+$/.test(e.key) ? e.key : ({ Home: 'Home', End: 'End', Insert: 'Insert', PageUp: 'PageUp', PageDown: 'PageDown', Pause: 'Pause' })[e.key];
  if (!key) return;
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean);
  if (!mods.length && !/^F\d+$/.test(key)) { hk.textContent = 'Add Ctrl, Alt or Shift'; return; }
  hk.classList.remove('listening');
  set('hotkey', [...mods, key].join('+'));
});
