/* CLIPCO — Editor, part 2: music, the live Preview window (sync, drop finder, ducking, vertical crop),
   title card options (skin, rank) and the export. */

/* music under the highlight video */
let MUSIC = [];
const MSET = (() => { try { return JSON.parse(localStorage.getItem('clipco.music') || '{}'); } catch (_) { return {}; } })();
const saveMSet = () => { try { localStorage.setItem('clipco.music', JSON.stringify(MSET)); } catch (_) { } };
async function loadMusic(select) {
  MUSIC = await api.get('/api/music');
  const cur = select ?? MSET.id ?? '';
  $('#ed-music').innerHTML = '<option value="">No music</option>'
    + (MUSIC.some(m => m.builtin) ? `<optgroup label="CLIPCO tracks">${MUSIC.filter(m => m.builtin).map(m => `<option value="${esc(m.id)}">${esc(m.name)}</option>`).join('')}</optgroup>` : '')
    + (MUSIC.some(m => !m.builtin) ? `<optgroup label="Your music">${MUSIC.filter(m => !m.builtin).map(m => `<option value="${esc(m.id)}">${esc(m.name)}</option>`).join('')}</optgroup>` : '')
    + '<option value="__add">＋ Add your own song…</option>';
  $('#ed-music').value = MUSIC.some(m => m.id === cur) ? cur : '';
  syncMusic();
}
// each new video starts from Settings › Editor: the song, both volumes and the rank
function edDefaults() {
  MSET.volume = S.editor_music_volume ?? 60; MSET.game = S.editor_game_volume ?? 70; MSET.rank = S.editor_rank ?? true;
  $('#ed-rank').checked = MSET.rank;
  const id = S.editor_music || '';
  $('#ed-music').value = MUSIC.some(m => m.id === id) ? id : '';
  saveMSet(); syncMusic();
}
function syncMusic() {
  const id = $('#ed-music').value, m = MUSIC.find(x => x.id === id);
  $('#ed-mix').style.display = id ? 'inline-flex' : 'none';
  $('#ed-mdel').style.display = m && !m.builtin ? '' : 'none';
  $('#ed-mvol').value = MSET.volume ?? 60; $('#ed-gvol').value = MSET.game ?? 70;
  mixUI();
  MSET.id = id; saveMSet();
  pvSong(id);
}
function mixUI() {
  for (const k of ['mvol', 'gvol']) {
    const r = $('#ed-' + k); $('#ed-' + k + '-o').textContent = r.value + '%';
    r.style.background = `linear-gradient(to right, var(--accent) ${r.value}%, var(--fill-2) ${r.value}%)`;
  }
}
$('#ed-music').onchange = async e => {
  if (e.target.value !== '__add') { pvSync().from = 0; saveMSet(); return syncMusic(); }
  e.target.value = MSET.id || '';
  const r = await api.post('/api/music/add');
  if (r.cancelled) return;
  if (!r.ok) return toast('That file can’t be used as music', true);
  toast('Song added'); pvSync().from = 0; loadMusic(r.id);
};
// both sliders act on the preview while it plays, so you hear the mix as you set it
$('#ed-mvol').oninput = e => { MSET.volume = +e.target.value; saveMSet(); mixUI(); pvMix(); };
$('#ed-gvol').oninput = e => { MSET.game = +e.target.value; saveMSet(); mixUI(); pvMix(); };
['#ed-mvol', '#ed-gvol'].forEach(s => $(s).onchange = blurAfterDrag);
$('#ed-mdel').onclick = async () => {
  const id = $('#ed-music').value, m = MUSIC.find(x => x.id === id); if (!m) return;
  const ok = await sheet(`Remove “${m.name}”?`, 'It’s removed from CLIPCO’s music list. The original file on your PC isn’t touched.', [
    { label: 'Remove', value: true, primary: true }, { label: 'Cancel', value: false }]);
  if (!ok) return;
  pvPause(); await api.post('/api/music/remove', { id }); loadMusic('');
};

/* ---------- preview window: the export, played live, with the music synced under it ---------- */
const pvV = () => $('#pv-video');
{ const v = $('#pv-video'), play = v.play; v.play = function () { return play.call(this).catch(() => {}); }; }
const pvAudio = new Audio(); pvAudio.preload = 'auto';
const PV = { t: 0, playing: false, seg: -1, clock: 0, base: 0, segs: [], total: 0, wave: null, waveId: null, drag: null };
// where the song sits, per game: when it comes in ("at") and how far into the song it starts ("from")
function pvSync() {
  MSET.sync = MSET.sync || {};
  const q = edQueued(), k = ED ? ED.game.key + (q ? '#' + q.id : '') : '_'; // one by one: each moment has its own
  return MSET.sync[k] = MSET.sync[k] || { at: 0, from: 0 };
}
// the picked moments in export order (same merge as the export), after the title card
function pvBuild() {
  const segs = [];
  let t = 0;
  if (!ED) return { segs, total: 0 };
  const picked = edOut().map(m => ({ a: m.vs, b: m.ve, kind: m.kind })).sort((x, y) => x.a - y.a);
  const merged = [];
  for (const r of picked) { const l = merged[merged.length - 1]; if (l && r.a <= l.b + 1) l.b = Math.max(l.b, r.b); else merged.push({ ...r }); }
  if (merged.length && $('#ed-intro').checked) { segs.push({ card: true, from: 0, len: 3 }); t = 3; }
  for (const r of merged) { segs.push({ a: r.a, b: r.b, kind: r.kind, from: t, len: r.b - r.a }); t += r.b - r.a; }
  return { segs, total: t };
}
const pvOpen = () => !$('#ed-pv').classList.contains('collapsed');
function drawPreview() {
  if (!ED) return;
  const { segs, total } = pvBuild();
  const changed = JSON.stringify(segs) !== JSON.stringify(PV.segs);
  PV.segs = segs; PV.total = total;
  if (changed && PV.playing) pvEnter(Math.min(PV.t, Math.max(0, total - 0.05)));
  if (changed) { pvLoudness(); PV.dropIdx = -1; }
  PV.t = Math.min(PV.t, total);
  $('#pv-screen').classList.toggle('empty', !segs.length);
  const pct = t => total ? t / total * 100 : 0;
  $('#pv-vid').innerHTML = segs.map(s => s.card
    ? `<div class="pv-seg card" style="left:${pct(s.from)}%;width:${pct(s.len)}%" title="Title card">${s.len / (total || 1) > .06 ? 'Title' : ''}</div>`
    : `<div class="pv-seg" style="left:${pct(s.from)}%;width:${pct(s.len)}%;--c:${KIND_COLORS[s.kind] || 'var(--graphite)'}" title="${mmss(s.len)}">${s.len / (total || 1) > .035 ? KICON(s.kind) : ''}</div>`).join('');
  // the title card's look, as the export draws it
  const g = ED.game, card = $('#pv-card');
  const res = g.result === 'win' ? 'win' : g.result === 'lose' ? 'lose' : '';
  card.querySelector('small').textContent = res === 'win' ? 'VICTORY' : res === 'lose' ? 'DEFEAT' : 'HIGHLIGHTS';
  card.querySelector('small').className = res;
  card.querySelector('b').textContent = g.champion || 'Highlights';
  card.querySelector('em').textContent = queueLabel(g).toUpperCase();
  const rk = showRank() ? rankText(g.rank) : '';
  card.querySelector('u').textContent = rk; card.style.setProperty('--tc', TIER_CSS[(g.rank || {}).tier?.toUpperCase()] || '#e5e5ea');
  card.querySelector('span').textContent = [g.kills != null ? `${g.kills} / ${g.deaths} / ${g.assists}` : '',
    g.started ? new Date(g.started * 1000).toLocaleDateString(undefined, { weekday: 'short', day: '2-digit', month: 'short', year: 'numeric' }) : ''].filter(Boolean).join('  ·  ') || 'CLIPCO';
  card.style.setProperty('--art', g.champion ? `url('/splash/${encodeURIComponent(g.champion).replace(/'/g, '%27')}/${g.skin_id || 0}.jpg')` : '#0c0a15');
  pvDrawSong(); pvFrame(); pvTick();
}
// the picked plays' key seconds on the export's clock (what a song drop can snap onto)
function pvKeys() {
  const out = [], picked = ED ? edOut() : [];
  for (const s of PV.segs) {
    if (s.card) continue;
    for (const m of picked) if (m.vk >= s.a && m.vk <= s.b) out.push({ t: s.from + m.vk - s.a, m });
  }
  return out;
}
const cssVar = n => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
function pvDrawSong() {
  const id = $('#ed-music').value, s = pvSync(), total = PV.total;
  const on = !!id && total > 0;
  $('#pv-mus').classList.toggle('has', on);
  $('#pv-ov').classList.toggle('on', on && !!PV.wave && PV.waveId === id);
  $('#pv-fields').classList.toggle('off', !id);
  if (!on) return;
  s.at = Math.max(0, Math.min(s.at, Math.max(0, total - 0.5)));
  const song = $('#pv-song');
  song.style.left = s.at / total * 100 + '%'; song.style.width = (total - s.at) / total * 100 + '%';
  song.classList.toggle('trimmed', s.at > 0 && s.from > 0);
  $('#pv-name').textContent = (MUSIC.find(m => m.id === id) || {}).name || '';
  if (document.activeElement !== $('#pv-at')) $('#pv-at').value = mmss1(s.at);
  if (document.activeElement !== $('#pv-from')) $('#pv-from').value = mmss1(s.from);
  // the whole lane: the song's waveform where it sits under the video, dim where it's cut off,
  // the plays as faint lines and the song's drops as ⚡ ticks
  const lane = $('#pv-mus'), cv = $('#pv-wave'), w = lane.clientWidth, h = lane.clientHeight, dpr = devicePixelRatio || 1;
  if (!w) return;
  cv.width = w * dpr; cv.height = h * dpr;
  const c = cv.getContext('2d'); c.scale(dpr, dpr); c.clearRect(0, 0, w, h);
  const pps = w / total, off = s.at - s.from, accent = cssVar('--accent') || '#007aff';
  const wv = PV.wave;
  if (wv && PV.waveId === id) {
    c.fillStyle = accent;
    for (let x = Math.max(0, Math.floor(off * pps)); x < w; x++) {
      const st = x / pps - off; if (st < 0) continue;
      const a = st % wv.dur, e = a + 1 / pps; let peak = 0;
      for (let i = Math.floor(a * wv.rate), n = Math.max(i + 1, Math.floor(e * wv.rate)); i < n; i++) peak = Math.max(peak, wv.peaks[i % wv.peaks.length] || 0);
      c.globalAlpha = x / pps < s.at ? .2 : .6;
      const y = Math.max(1, peak * (h - 16)); c.fillRect(x, h - 4 - y, 1, y);
    }
    c.fillStyle = '#fff'; c.globalAlpha = .45;  // your plays, as thin white lines
    for (const k of pvKeys()) c.fillRect(Math.round(k.t * pps), 0, 1, h);
    c.globalAlpha = 1; c.fillStyle = '#ffd60a'; c.font = '600 10px system-ui'; c.textAlign = 'center';
    const near = d => PV.segs.some(sg => Math.abs(sg.from - (d + off)) < .08 || Math.abs(sg.from + sg.len - (d + off)) < .08);
    for (const d of new Set([...songDrops(), ...songDrops(40, 1.5).filter(near)])) {  // big drops + the ones your cuts land on
      const x = (d + off) * pps; if (x < 0 || x > w) continue;
      c.globalAlpha = d + off >= s.at ? 1 : .35;
      c.fillRect(Math.round(x), 4, 1.5, h - 8); c.fillText('⚡', x, 12);
    }
  }
  if (PV.snap != null) { c.globalAlpha = 1; c.fillStyle = '#ffd60a'; c.fillRect(Math.round(PV.snap * pps) - 1, 0, 2, h); }
  pvDrawOverview();
}
// the whole song in a thin strip, with a box around the part that plays
function pvDrawOverview() {
  const wv = PV.wave, s = pvSync(), box = $('#pv-ov');
  if (!box.classList.contains('on') || !wv) return;
  const cv = $('#pv-ovc'), w = box.clientWidth, h = box.clientHeight, dpr = devicePixelRatio || 1;
  if (!w) return;
  cv.width = w * dpr; cv.height = h * dpr;
  const c = cv.getContext('2d'); c.scale(dpr, dpr); c.clearRect(0, 0, w, h);
  c.fillStyle = cssVar('--text-3') || '#888'; c.globalAlpha = .55;
  const per = wv.peaks.length / w;
  for (let x = 0; x < w; x++) {
    let p = 0; for (let i = Math.floor(x * per), e = Math.max(i + 1, Math.floor((x + 1) * per)); i < e; i++) p = Math.max(p, wv.peaks[i] || 0);
    const y = Math.max(1, p * (h - 6)); c.fillRect(x, (h - y) / 2, 1, y);
  }
  const len = Math.min(wv.dur, PV.total - s.at);
  $('#pv-ovwin').style.left = Math.min(1, s.from / wv.dur) * 100 + '%';
  $('#pv-ovwin').style.width = Math.min(1 - Math.min(1, s.from / wv.dur), len / wv.dur) * 100 + '%';
  $('#pv-ovlen').textContent = mmss(wv.dur);
}
async function pvSong(id) {
  pvAudio.pause();
  if (!id) { PV.wave = null; PV.waveId = null; pvAudio.removeAttribute('src'); drawPreview(); return; }
  const url = '/music/' + encodeURIComponent(id);
  if (pvAudio.dataset.id !== id) { pvAudio.src = url; pvAudio.dataset.id = id; }
  drawPreview();
  if (PV.waveId === id) return;
  try {
    const buf = await (await fetch(url)).arrayBuffer();
    const ac = new (window.OfflineAudioContext || window.webkitOfflineAudioContext)(1, 2, 44100);
    const audio = await ac.decodeAudioData(buf);
    const rate = 50, ch = audio.getChannelData(0), step = audio.sampleRate / rate, n = Math.ceil(ch.length / step);
    const peaks = new Float32Array(n); let max = 0;
    for (let i = 0; i < n; i++) { let p = 0; for (let j = Math.floor(i * step), e = Math.min(ch.length, Math.floor((i + 1) * step)); j < e; j += 4) p = Math.max(p, Math.abs(ch[j])); peaks[i] = p; max = Math.max(max, p); }
    if (max) for (let i = 0; i < n; i++) peaks[i] /= max;
    if ($('#ed-music').value === id) { PV.wave = { peaks, rate, dur: audio.duration }; PV.waveId = id; pvDrawSong(); }
  } catch (_) { /* no waveform, the song still plays */ }
}
const segAt = t => { const i = PV.segs.findIndex(s => t < s.from + s.len); return i < 0 ? PV.segs.length - 1 : i; };
function pvEnter(t) {
  PV.t = t; PV.seg = segAt(t);
  const s = PV.segs[PV.seg], v = pvV(), card = $('#pv-card');
  card.classList.remove('show');
  if (!s) return;
  if (s.card) {
    card.style.animationDelay = -(t - s.from) + 's'; void card.offsetWidth; card.classList.add('show');
    card.style.animationPlayState = PV.playing ? 'running' : 'paused';
    v.pause(); PV.base = t; PV.clock = performance.now();
  } else {
    v.currentTime = s.a + (t - s.from);
    if (PV.playing) v.play(); else v.pause();
  }
}
function pvPlay() {
  if (!PV.segs.length) return toast('Add moments to your video first');
  edV().pause();
  if (PV.t >= PV.total - 0.05) PV.t = 0;
  pvGraph(); AX.gr = 0;
  PV.playing = true; pvEnter(PV.t); pvMix();
  cancelAnimationFrame(PV.raf); PV.raf = requestAnimationFrame(pvLoop); pvTick();
}
function pvPause() {
  PV.playing = false; pvV().pause(); pvAudio.pause(); cancelAnimationFrame(PV.raf);
  $('#pv-card').style.animationPlayState = 'paused'; pvTick();
}
function pvLoop(now) {
  if (!PV.playing) return;
  const dt = Math.min(0.1, ((now || performance.now()) - (PV.last || now || 0)) / 1000) || 0.016; PV.last = now;
  pvDuck(dt);
  const s = PV.segs[PV.seg], v = pvV();
  if (!s) return pvPause();
  if (s.card) {
    PV.t = PV.base + (performance.now() - PV.clock) / 1000;
    if (PV.t >= s.from + s.len) pvEnter(s.from + s.len);
  } else if (!v.seeking) {
    PV.t = s.from + Math.max(0, v.currentTime - s.a);
    if (v.currentTime >= s.b - 0.03 || v.ended) {
      if (PV.seg + 1 >= PV.segs.length) { PV.t = PV.total; pvPause(); return; }
      pvEnter(s.from + s.len);
    }
  }
  pvMusic(); pvMix(); pvTick();
  PV.raf = requestAnimationFrame(pvLoop);
}
// keep the song where it belongs on the video's clock; it waits while the video seeks between moments
function pvMusic() {
  const sync = pvSync(), a = pvAudio, s = PV.segs[PV.seg];
  if (!$('#ed-music').value || !a.src || !isFinite(a.duration) || !a.duration) return;
  const waiting = s && !s.card && (pvV().seeking || pvV().readyState < 3);
  if (!PV.playing || PV.t < sync.at || waiting) { if (!a.paused) a.pause(); return; }
  const want = (sync.from + PV.t - sync.at) % a.duration;
  if (a.paused) { a.currentTime = want; a.play().catch(() => { }); }
  else if (Math.abs(a.currentTime - want) > 0.12) a.currentTime = want;
  pvMix();
}
// the export's mix: music fades in where it starts and out over the last 2.5 s, and dips under big plays
const AX = { ctx: null, gr: 0, mean: null, loud: {} };
function pvGraph() {
  if (AX.ctx) { if (AX.ctx.state === 'suspended') AX.ctx.resume(); return; }
  try {
    const ctx = new (window.AudioContext || window.webkitAudioContext)();
    const g = ctx.createMediaElementSource(pvV()), m = ctx.createMediaElementSource(pvAudio);
    AX.game = ctx.createGain(); AX.music = ctx.createGain(); AX.an = ctx.createAnalyser(); AX.an.fftSize = 2048;
    g.connect(AX.an); g.connect(AX.game).connect(ctx.destination); m.connect(AX.music).connect(ctx.destination);
    AX.buf = new Float32Array(AX.an.fftSize); AX.ctx = ctx;
    pvV().volume = 1; pvAudio.volume = 1;
  } catch (_) { AX.ctx = null; }
}
const duckOn = () => $('#pv-duck').checked && !!$('#ed-music').value;
// same rule as the export: the game's sound, scaled so its average sits at -18 dB,
// pushes the music down once it's 2 dB louder than that (threshold 0.16, ratio 10)
function pvDuck(dt) {
  let want = 0;
  const s = PV.segs[PV.seg];
  if (AX.ctx && duckOn() && PV.playing && s && !s.card && !pvV().paused) {
    AX.an.getFloatTimeDomainData(AX.buf);
    let sum = 0; for (const x of AX.buf) sum += x * x;
    const pw = sum / AX.buf.length;
    const known = AX.loud[PV.loudKey];
    if (known == null && pw > 1e-9) AX.mean = AX.mean == null ? pw : AX.mean + (pw - AX.mean) * Math.min(1, dt / 6);
    const mean = known != null ? (known > -80 ? 10 ** (known / 10) : 0) : AX.mean; // a silent game never ducks, as in the export
    if (mean && pw > 1e-10) {
      const rel = 10 * Math.log10(pw / mean) - 18, thr = 20 * Math.log10(0.16);
      if (rel > thr) want = (rel - thr) * (1 - 1 / 10);
    }
  }
  const k = 1 - Math.exp(-dt / (want > AX.gr ? 0.015 : 0.45));
  AX.gr += (want - AX.gr) * k;
  $('#pv-mus').classList.toggle('ducked', AX.gr > 1.5);
}
function pvMix() {
  const sync = pvSync(), mv = (MSET.volume ?? 60) / 100, gv = (MSET.game ?? 70) / 100;
  const hasM = !!$('#ed-music').value;
  const fin = sync.from > 0 ? 0.3 : 1, since = PV.t - sync.at, left = PV.total - PV.t;
  const fade = Math.max(0, Math.min(1, since / fin, left / 2.5));
  const game = hasM ? gv : 1, music = mv * fade * 10 ** (-AX.gr / 20);
  if (AX.ctx) { AX.game.gain.value = game; AX.music.gain.value = music; }
  else { pvV().volume = Math.min(1, game); pvAudio.volume = Math.max(0, Math.min(1, music)); }
}
// the game's average loudness over the picked moments, measured like the export does
function pvLoudness() {
  if (!ED || !PV.segs.length) return;
  const ranges = PV.segs.filter(s => !s.card).map(s => [+s.a.toFixed(2), +s.b.toFixed(2)]);
  const key = ED.game.key + JSON.stringify(ranges);
  PV.loudKey = key;
  if (key in AX.loud) return;
  clearTimeout(pvLoudness.t);
  pvLoudness.t = setTimeout(async () => {
    const r = await api.post('/api/loudness', { game: ED.game.key, ranges }).catch(() => null);
    if (r && r.db != null) AX.loud[key] = r.db;
  }, 800);
}
function pvTick() {
  const total = PV.total;
  $('#pv-phead').style.left = (total ? Math.min(1, PV.t / total) * 100 : 0) + '%';
  $('#pv-time').textContent = `${mmss(PV.t)} / ${mmss(total)}`;
  const icon = PV.playing ? '<svg class="i" viewBox="0 0 24 24"><path d="M8 5v14M16 5v14" stroke-width="2.4"/></svg>' : '<svg class="i"><use href="#i-play"/></svg>';
  if ($('#pv-play').dataset.on !== String(PV.playing)) { $('#pv-play').innerHTML = icon; $('#pv-play').dataset.on = PV.playing; }
  $('#pv-screen').classList.toggle('playing', PV.playing);
}
function pvSeek(t) {
  t = Math.max(0, Math.min(PV.total, t));
  pvEnter(t); if (PV.playing) { pvAudio.pause(); pvMusic(); }
  pvTick();
}
$('#pv-play').onclick = $('#pv-big').onclick = () => PV.playing ? pvPause() : pvPlay();
pvV().addEventListener('click', () => { if ($('#pv-screen').dataset.dragged) { delete $('#pv-screen').dataset.dragged; return; } PV.playing ? pvPause() : pvPlay(); });
$('#pv-restart').onclick = () => pvSeek(0);
$('#pv-here').onclick = () => { if (!$('#ed-music').value) return toast('Pick a song first'); pvSync().at = Math.min(PV.t, Math.max(0, PV.total - 0.5)); saveMSet(); pvDrawSong(); if (PV.playing) { pvAudio.pause(); pvMusic(); } };
// timeline: click or drag to scrub. The song: drag it left to play a later part of it, right to bring it in
// later (its ⚡ drops snap onto your plays); its left edge cuts the start so the music comes in later
const pvTime = x => { const r = $('#pv-tl').getBoundingClientRect(); return Math.max(0, Math.min(1, (x - r.left) / r.width)) * PV.total; };
const songDur = () => (PV.wave && PV.waveId === $('#ed-music').value ? PV.wave.dur : Infinity);
function pvRead(text) { const r = $('#pv-read'); r.textContent = text || ''; r.classList.toggle('on', !!text); }
function pvMoveSong(d, dt) {
  const sync = pvSync(), pps = $('#pv-tl').clientWidth / PV.total;
  let off = d.at - d.from + dt; PV.snap = null; let hit = null;
  if (!d.free) {  // snap a drop onto a play when it's within 8 px
    let best = 8 / pps;
    for (const k of pvKeys()) for (const dr of songDrops()) {
      const g = Math.abs(dr + off - k.t);
      if (g < best && k.t >= (d.trimmed ? d.at : 0)) { best = g; hit = { k, dr }; }
    }
    if (hit) { off = hit.k.t - hit.dr; PV.snap = hit.k.t; }
  }
  off = Math.max(-(songDur() - 1), Math.min(PV.total - 0.5, off));
  if (d.trimmed && d.at - off >= 0) { sync.at = d.at; sync.from = d.at - off; }
  else { sync.at = Math.max(0, off); sync.from = Math.max(0, -off); }
  pvRead(`Song plays from ${mmss1(sync.from)}` + (sync.at > 0.05 ? ` · comes in at ${mmss1(sync.at)}` : '')
    + (hit ? ` · ⚡ drop on ${hit.k.m.title ? '“' + hit.k.m.title + '”' : 'your play'}` : ''));
}
$('#pv-tl').addEventListener('pointerdown', e => {
  if (!PV.total || e.button !== 0) return;
  const sync = pvSync(), song = e.target.closest('.pv-song');
  $('#pv-tl').setPointerCapture(e.pointerId);
  PV.drag = song ? { kind: e.target.closest('[data-pvedge]') ? 'edge' : 'move', x: e.clientX, at: sync.at, from: sync.from,
    trimmed: sync.at > 0 && sync.from > 0, moved: false } : { kind: 'seek' };
  if (!song) pvSeek(pvTime(e.clientX));
});
$('#pv-tl').addEventListener('pointermove', e => {
  const d = PV.drag; if (!d) return;
  if (d.kind === 'seek') return pvSeek(pvTime(e.clientX));
  if (!d.moved && Math.abs(e.clientX - d.x) < 3) return;
  d.moved = true; d.free = e.altKey; $('#pv-tl').classList.add('dragging');
  const sync = pvSync(), dt = (e.clientX - d.x) / $('#pv-tl').clientWidth * PV.total;
  if (d.kind === 'move') pvMoveSong(d, dt);
  else {
    const off = d.at - d.from;
    sync.at = Math.max(0, Math.max(off, Math.min(PV.total - 0.5, d.at + dt))); sync.from = sync.at - off;
    pvRead(sync.at > 0.05 ? `Music comes in at ${mmss1(sync.at)} (song at ${mmss1(sync.from)})` : 'Music plays from the start');
  }
  pvDrawSong();
});
const pvDrop = e => {
  const d = PV.drag; if (!d) return; PV.drag = null; PV.snap = null; pvRead(''); $('#pv-tl').classList.remove('dragging');
  if (d.kind === 'seek') return;
  if (!d.moved) { pvSeek(pvTime(e.clientX)); return; }  // a plain click on the song just moves the playhead
  saveMSet(); pvDrawSong(); if (PV.playing) { pvAudio.pause(); pvMusic(); }
};
['pointerup', 'pointercancel'].forEach(ev => $('#pv-tl').addEventListener(ev, pvDrop));
// the whole-song strip: drag the box (or click anywhere) to choose which part of the song plays
$('#pv-ov').addEventListener('pointerdown', e => {
  if (e.button !== 0 || !PV.wave) return;
  const box = $('#pv-ov'), r = box.getBoundingClientRect(), sync = pvSync(), dur = PV.wave.dur;
  const inWin = e.target === $('#pv-ovwin');
  box.setPointerCapture(e.pointerId);
  if (!inWin) { sync.from = Math.max(0, Math.min(dur - 1, (e.clientX - r.left) / r.width * dur - (PV.total - sync.at) / 2)); pvDrawSong(); }
  const d = { x: e.clientX, from: sync.from };
  const mv = ev => { sync.from = Math.max(0, Math.min(dur - 1, d.from + (ev.clientX - d.x) / r.width * dur)); pvRead(`Song plays from ${mmss1(sync.from)}`); pvDrawSong(); };
  const up = () => { box.removeEventListener('pointermove', mv); box.removeEventListener('pointerup', up); box.removeEventListener('pointercancel', up);
    pvRead(''); saveMSet(); if (PV.playing) { pvAudio.pause(); pvMusic(); } };
  box.addEventListener('pointermove', mv); box.addEventListener('pointerup', up); box.addEventListener('pointercancel', up);
});
$('#pv-mus').addEventListener('wheel', e => {
  if (!e.target.closest('.pv-song')) return;
  e.preventDefault(); const sync = pvSync();
  sync.from = Math.max(0, +(sync.from + (e.deltaY > 0 ? 0.1 : -0.1) * (e.shiftKey ? 10 : 1)).toFixed(2));
  saveMSet(); pvDrawSong(); if (PV.playing) pvMusic();
}, { passive: false });
for (const [id, k] of [['#pv-at', 'at'], ['#pv-from', 'from']]) {
  $(id).addEventListener('change', e => {
    const v = parseTime(e.target.value); const sync = pvSync();
    if (!isFinite(v) || v < 0) { toast('Type a time like 0:05 or 1:02.5', true); } else { sync[k] = v; saveMSet(); }
    e.target.blur(); pvDrawSong(); if (PV.playing) { pvAudio.pause(); pvMusic(); }
  });
  $(id).addEventListener('keydown', e => { e.stopPropagation(); if (e.key === 'Enter') e.target.blur(); });
}
$('#pv-duck').checked = MSET.duck ?? true;
$('#pv-duck').onchange = e => { MSET.duck = e.target.checked; saveMSet(); e.target.blur(); };
// the song's drops: where it suddenly gets much louder (the beat or chorus coming in)
function songDrops(max = 6, gap = 4) {
  const w = PV.wave; if (!w) return [];
  const ck = max + ':' + gap; w.dropsBy = w.dropsBy || {};
  if (w.dropsBy[ck]) return w.dropsBy[ck];
  const r = w.rate, n = w.peaks.length, sum = new Float64Array(n + 1);
  for (let i = 0; i < n; i++) sum[i + 1] = sum[i] + w.peaks[i] * w.peaks[i];
  const avg = (a, b) => (sum[b] - sum[a]) / (b - a);
  const cand = [];
  for (let i = 2 * r; i < n - r; i += 2) {
    const before = avg(i - 2 * r, i), after = avg(i, i + r);
    if (after > 0.2) cand.push([i / r, after - before]);
  }
  cand.sort((a, b) => b[1] - a[1]);
  const picked = [];
  for (const [t, sc] of cand) { if (sc <= 0.02 || picked.length >= max) break; if (picked.every(p => Math.abs(p - t) > gap)) picked.push(t); }
  return w.dropsBy[ck] = picked;
}
/* Beat sync (beta): cut your moments on the song's drops. Every drop is tried as the one the first
   moment starts on; the start whose cuts land on the most drops wins, preferring moments that already
   fit from one drop to another. Then each moment is trimmed or lengthened (keeping its key second in
   view) so it ends right on its drop. */
function beatSync() {
  const drops = songDrops(40, 1.5).slice().sort((a, b) => a - b);
  const picked = edOut().slice().sort((a, b) => a.vs - b.vs);
  if (drops.length < 2 || !picked.length) return null;
  const groups = [];  // overlapping moments play as one, like in the export
  for (const m of picked) { const g = groups[groups.length - 1]; if (g && m.vs <= g.b + 1) { g.ms.push(m); g.b = Math.max(g.b, m.ve); } else groups.push({ ms: [m], a: m.vs, b: m.ve }); }
  const dur = edDur(), card = $('#ed-intro').checked ? 3 : 0;
  for (const [i, g] of groups.entries()) {
    const k0 = Math.min(...g.ms.map(m => m.vk)), k1 = Math.max(...g.ms.map(m => m.vk));
    g.L = g.b - g.a;
    g.min = Math.max(3, Math.min(g.L, (k1 + 2) - Math.max(g.a, k0 - 3)));                  // keep the play itself
    const roomL = Math.max(0, g.a - (i ? groups[i - 1].b + 1.5 : 0)), roomR = Math.max(0, (groups[i + 1] ? groups[i + 1].a - 1.5 : dur) - g.b);
    g.max = g.L + Math.min(12, roomR + Math.min(roomL, 4));                                // a little more of the fight
    g.k0 = k0; g.k1 = k1;
  }
  let best = null;
  for (const d0 of drops) {
    const off = card - d0, at = d => d + off;  // the song's time -> the video's
    let t = card, hits = 0, cost = 0; const lens = [];
    for (const g of groups) {
      let pick = null;
      for (const d of drops) { const v = at(d) - t; if (v >= g.min - 1e-6 && v <= g.max + 1e-6 && (!pick || Math.abs(v - g.L) < Math.abs(pick - g.L))) pick = v; }
      if (pick != null) { hits++; cost += Math.abs(pick - g.L); lens.push(pick); t += pick; } else { lens.push(g.L); t += g.L; }
    }
    const score = hits * 10 - cost * .4;
    if (!best || score > best.score) best = { score, d0, off, lens, hits };
  }
  if (!best || !best.hits) return { hits: 0, cuts: groups.length };
  edSnap();
  groups.forEach((g, i) => {
    let delta = best.lens[i] - g.L; if (Math.abs(delta) < 0.02) return;
    const first = g.ms.reduce((x, m) => m.vs < x.vs ? m : x), last = g.ms.reduce((x, m) => m.ve > x.ve ? m : x);
    if (delta < 0) {  // shorter: take it from the build-up first, then from the end
      const fromStart = Math.min(-delta, Math.max(0, (g.k0 - 3) - g.a));
      const a = g.a + fromStart, b = g.b - (-delta - fromStart);
      for (const m of g.ms) { m.vs = Math.max(m.vs, a); m.ve = Math.max(m.vs + 0.5, Math.min(m.ve, b)); }
    } else {          // longer: more after the play first, then a little more build-up
      const roomR = Math.max(0, (groups[i + 1] ? groups[i + 1].a - 1.5 : dur) - g.b), addR = Math.min(delta, roomR);
      last.ve += addR; first.vs = Math.max(0, first.vs - (delta - addR));
    }
  });
  const sync = pvSync(); sync.at = Math.max(0, best.off); sync.from = Math.max(0, -best.off);
  saveMSet(); drawEditor(); saveMoments();
  return { hits: best.hits, cuts: groups.length };
}
// your best play: the picked moment with the highest score, at its key second in the video
function bestPlay() {
  let best = null; const out = edOut();
  for (const s of PV.segs) {
    if (s.card) continue;
    for (const m of ED.moments) {
      if (!out.includes(m) || m.vk < s.a || m.vk > s.b) continue;
      if (!best || (m.score || 0) > (best.m.score || 0)) best = { m, t: s.from + m.vk - s.a };
    }
  }
  if (!best) { const s = PV.segs.find(x => !x.card); if (s) best = { m: null, t: s.from + Math.min(s.len / 2, 3) }; }
  return best;
}
$('#pv-beat').onclick = () => {
  if (!$('#ed-music').value) return toast('Pick a song first');
  if (!edOut().length) return toast('Add moments to your video first');
  if (!PV.wave) return toast('Still reading the song, try again in a second');
  const r = beatSync();
  if (!r) return toast('This song has no clear drops to cut on', true);
  if (!r.hits) return toast('None of your moments could be cut on a drop. Try another song', true);
  toast(`${r.hits} of ${r.cuts} cut${r.cuts > 1 ? 's' : ''} now land on a drop · Ctrl+Z to undo`);
  pvSeek(0); if (!PV.playing) pvPlay(); else { pvAudio.pause(); pvMusic(); }
};
$('#pv-drop').onclick = () => {
  if (!$('#ed-music').value) return toast('Pick a song first');
  if (!PV.segs.length) return toast('Add moments to your video first');
  const drops = songDrops();
  if (!drops.length) return toast(PV.wave ? 'This song has no clear drop — drag it into place instead' : 'Still reading the song, try again in a second', !!PV.wave);
  const play = bestPlay(), sync = pvSync();
  PV.dropIdx = (PV.dropIdx ?? -1) + 1;
  const d = drops[PV.dropIdx % drops.length];
  if (d >= play.t) { sync.at = 0; sync.from = d - play.t; } else { sync.at = play.t - d; sync.from = 0; }
  saveMSet(); pvDrawSong();
  toast(`Drop at ${mmss(d)} in the song now hits on ${play.m ? '“' + play.m.title + '”' : 'your first moment'}${drops.length > 1 ? ' · click again for another drop' : ''}`);
  pvSeek(Math.max(0, play.t - 3)); if (!PV.playing) pvPlay(); else { pvAudio.pause(); pvMusic(); }
};
/* vertical 9:16 export: the preview shows the crop; drag it or use the slider to choose what stays in frame */
const isVert = () => $('#ed-format').value === 'vertical';
$('#ed-format').value = MSET.format === 'vertical' ? 'vertical' : 'landscape';
$('#ed-format').onchange = e => { MSET.format = e.target.value; saveMSet(); e.target.blur(); pvFrame(); requestAnimationFrame(pvDrawSong); };
function pvFrame() {
  const vert = isVert(), f = pvSync().focus ?? 0.5, v = pvV();
  $('#pv-screen').classList.toggle('vert', vert);
  $('#pv-crop').classList.toggle('on', vert);
  edSplitUI();
  if (document.activeElement !== $('#pv-focus')) $('#pv-focus').value = Math.round(f * 100);
  // export crop: left = clamp(iw*f - cw/2); as object-position that is left / (iw - cw)
  const r = v.videoWidth && v.videoHeight ? Math.min(1, v.videoHeight * 9 / 16 / v.videoWidth) : 0.316;
  const pos = r >= 1 ? 50 : Math.max(0, Math.min(1, (f - r / 2) / (1 - r))) * 100;
  v.style.objectPosition = vert ? `${pos}% 50%` : '';
}
$('#pv-focus').oninput = e => { pvSync().focus = +e.target.value / 100; saveMSet(); pvFrame(); };
$('#pv-focus').onchange = blurAfterDrag;
pvV().addEventListener('loadedmetadata', pvFrame);
$('#pv-screen').addEventListener('pointerdown', e => {
  if (!isVert() || e.target.closest('.pv-big')) return;
  const el = $('#pv-screen'), x0 = e.clientX, f0 = pvSync().focus ?? 0.5; let moved = false;
  el.setPointerCapture(e.pointerId);
  el.onpointermove = ev => { if (Math.abs(ev.clientX - x0) > 3) moved = true; if (!moved) return;
    pvSync().focus = Math.max(0, Math.min(1, f0 - (ev.clientX - x0) / el.clientWidth * 0.35)); pvFrame(); };
  el.onpointerup = el.onpointercancel = () => { el.onpointermove = el.onpointerup = el.onpointercancel = null; if (moved) { saveMSet(); el.dataset.dragged = '1'; } };
});
// collapse / expand: remembered, and a hidden preview stops playing
function pvShow(open) {
  $('#ed-pv').classList.toggle('collapsed', !open);
  try { localStorage.setItem('clipco.pvOpen', open ? '1' : '0'); } catch (_) { }
  if (!open) pvPause(); else requestAnimationFrame(pvDrawSong);
}
$('#pv-tog').onclick = () => pvShow(!pvOpen());
try { if (localStorage.getItem('clipco.pvOpen') === '0') $('#ed-pv').classList.add('collapsed'); } catch (_) { }
edV().addEventListener('play', () => { if (PV.playing) pvPause(); });
window.addEventListener('resize', () => { if (ED && pvOpen()) pvDrawSong(); });
// the export's name: a single moment is named after itself
function outName() {
  const picked = edOut();
  return picked.length === 1 ? picked[0].title : ED && ED.game.edit_of ? (ED.game.title || 'Clip') : 'Highlights';
}
// rank on the title card: only for ranked games, and only if you want it there
const TIER_CSS = { IRON: '#a19d94', BRONZE: '#cd8b5a', SILVER: '#c3ccd6', GOLD: '#f0c04a', PLATINUM: '#4fd1c5', EMERALD: '#3ddc84',
  DIAMOND: '#7cb2ff', MASTER: '#c77dff', GRANDMASTER: '#ff6b6b', CHALLENGER: '#ffe07a' };
const isRanked = g => !!g && ['solo', 'flex'].includes(g.queue_group);
const rankText = r => r && r.tier ? `${r.tier.toUpperCase()}${r.division ? ' ' + r.division : ''}  ·  ${r.lp || 0} LP` : '';
const showRank = () => !!ED && isRanked(ED.game) && $('#ed-intro').checked && $('#ed-rank').checked;
$('#ed-rank').checked = MSET.rank ?? true;
async function loadRank() {
  const g = ED && ED.game, wrap = $('#ed-rank-wrap');
  wrap.style.display = isRanked(g) && $('#ed-intro').checked ? 'inline-flex' : 'none';
  if (!isRanked(g)) return;
  if (!g.rank && $('#ed-rank').checked) {
    const r = await api.post('/api/rank', { game: g.key }).catch(() => null);
    if (r && r.rank && ED && ED.game === g) g.rank = r.rank;
  }
  const t = $('#ed-rank-txt');
  t.textContent = !$('#ed-rank').checked ? '' : g.rank ? rankText(g.rank).replace(/ {2}/g, ' ') : '· open League to read your rank';
  wrap.style.setProperty('--tc', g.rank ? TIER_CSS[g.rank.tier.toUpperCase()] || '' : '');
  if (ED && ED.game === g) drawPreview();
}
$('#ed-rank').onchange = e => { MSET.rank = e.target.checked; saveMSet(); e.target.blur(); loadRank(); };
$('#ed-intro').addEventListener('change', loadRank);
// which skin's splash art the title card uses (detected in game, or chosen here)
async function loadSkins() {
  const box = $('#ed-skin'), g = ED && ED.game, champ = g && g.champion;
  if (!champ || !$('#ed-intro').checked) { box.style.display = 'none'; return; }
  const list = loadSkins.cache[champ] || (loadSkins.cache[champ] = await api.get('/skins/' + encodeURIComponent(champ)).catch(() => []));
  if (!list.length || !ED || ED.game !== g) { box.style.display = 'none'; return; }
  const cur = list.some(s => s.num === g.skin_id) ? g.skin_id : 0;
  $('#ed-skin-sel').innerHTML = list.map(s => `<option value="${s.num}">${esc(s.name)}</option>`).join('');
  $('#ed-skin-sel').value = String(cur);
  $('#ed-skin-img').style.backgroundImage = `url('/splash/${encodeURIComponent(champ).replace(/'/g, '%27')}/${cur}.jpg')`;
  box.style.display = 'inline-flex';
}
loadSkins.cache = {};
$('#ed-skin-sel').onchange = async e => {
  const g = ED.game, num = +e.target.value;
  $('#ed-skin-img').style.backgroundImage = `url('/splash/${encodeURIComponent(g.champion).replace(/'/g, '%27')}/${num}.jpg')`;
  const r = await api.post('/api/game/skin', { game: g.key, skin: num });
  if (r.ok) { g.skin_id = num; drawPreview(); toast('Title card skin changed'); } else toast('Couldn’t change the skin', true);
};
$('#ed-intro').addEventListener('change', loadSkins);
/* export: one video from every picked moment, or one video per moment. One by one, the editor
   takes you through the moments (each with its own music timing); "same format for all" exports
   them all straight away with the settings you have now. */
function edPayload(ms, title, batch) {
  // moments in game order; overlapping ranges merge so nothing plays twice
  const rs = ms.map(m => [m.vs, m.ve]).sort((a, b) => a[0] - b[0]);
  const merged = [];
  for (const r of rs) { const last = merged[merged.length - 1]; if (last && r[0] <= last[1] + 1) last[1] = Math.max(last[1], r[1]); else merged.push([...r]); }
  const sync = pvSync();
  const music = $('#ed-music').value ? { id: $('#ed-music').value, volume: (MSET.volume ?? 60) / 100, game: (MSET.game ?? 70) / 100,
    at: sync.at, start: sync.from, duck: $('#pv-duck').checked } : null;
  return { game: ED.game.key, ranges: merged, intro: $('#ed-intro').checked, title, music,
    vertical: isVert() ? (sync.focus ?? 0.5) : null, mode: queueLabel(ED.game), rank: showRank(), batch };
}
const edEach = () => $('#ed-split').value === 'each' && ED.moments.filter(m => m.picked).length > 1;
function edSplitUI() {
  const n = ED ? ED.moments.filter(m => m.picked).length : 0, q = ED && ED.queue;
  $('#ed-split-wrap').style.display = n > 1 && !q ? '' : 'none';
  $('#ed-same-wrap').style.display = n > 1 && !q && $('#ed-split').value === 'each' ? '' : 'none';
  $('#ed-q').style.display = q ? '' : 'none';
  $('#ed-export').textContent = q ? `Export ${ED.qi + 1} of ${q.length}${ED.qi + 1 < q.length ? ' · next' : ''}`
    : edEach() ? `Export ${n} videos${$('#ed-same').checked ? '' : ' one by one'}`
    : (ED && ED.game.edit_of ? 'Export video' : 'Export highlight video') + (isVert() ? ' · 9:16' : '');
}
$('#ed-split').value = MSET.split === 'each' ? 'each' : 'one';
$('#ed-same').checked = !!MSET.same;
$('#ed-split').onchange = e => { MSET.split = e.target.value; saveMSet(); e.target.blur(); if (ED) drawSummary(); };
$('#ed-same').onchange = e => { MSET.same = e.target.checked; saveMSet(); e.target.blur(); if (ED) drawSummary(); };
function edQueueShow() { // put the queue's current moment in the editor and the preview
  const m = edQueued(); if (!m) return edQueueEnd();
  pvPause(); PV.t = 0;
  ED.sel = ED.moments.indexOf(m); ED.loop = false; edV().pause(); edV().currentTime = m.vs;
  $('#ed-out-name').value = '';
  drawEditor(); if (ED.zoom > 1) followHead();
  if (!pvOpen()) pvShow(true);
  $('#ed-pv').scrollIntoView({ block: 'nearest', behavior: 'smooth' });
}
function edQueueEnd(msg) {
  const done = ED && ED.qDone;
  if (ED) { ED.queue = null; ED.sel = null; }
  $('#ed-out-name').value = '';
  drawEditor();
  if (msg !== false) toast(done ? `${done} video${done === 1 ? ' is' : 's are'} exporting — you’ll get a notification for each` : 'Nothing exported');
}
$('#ed-q-skip').onclick = () => { ED.qi++; ED.qi < ED.queue.length ? edQueueShow() : edQueueEnd(); };
$('#ed-q-stop').onclick = () => edQueueEnd();
$('#ed-export').onclick = async () => {
  pvPause();
  const picked = ED.moments.filter(m => m.picked).sort((a, b) => a.vs - b.vs);
  if (ED.queue) { // one by one: export this moment, then show the next
    const m = edQueued();
    const r = await api.post('/api/highlights', edPayload([m], $('#ed-out-name').value.trim() || outName()));
    if (!r.ok) return toast('Couldn’t start the export', true);
    ED.qDone++; ED.qi++;
    if (ED.qi < ED.queue.length) { toast(`Exporting “${m.title}” · now set up ${ED.qi + 1} of ${ED.queue.length}`); edQueueShow(); }
    else edQueueEnd();
    return;
  }
  if (edEach()) {
    if (!$('#ed-same').checked) {
      ED.queue = picked.map(m => m.id); ED.qi = 0; ED.qDone = 0;
      toast(`Moment 1 of ${picked.length}: set it up in the preview, then export`);
      return edQueueShow();
    }
    const base = $('#ed-out-name').value.trim();
    let ok = 0;
    for (const [i, m] of picked.entries()) {
      const r = await api.post('/api/highlights', edPayload([m], base ? `${base} ${i + 1}` : m.title, [i + 1, picked.length]));
      if (r.ok) ok++;
    }
    return toast(ok ? `Making ${ok} videos, one after another — you’ll get a notification when they’re done` : 'Couldn’t start the export', !ok);
  }
  const r = await api.post('/api/highlights', edPayload(picked, $('#ed-out-name').value.trim() || outName()));
  toast(r.ok ? 'Making your highlight video — you’ll get a notification' : 'Couldn’t start the export', !r.ok);
};
document.addEventListener('click', e => { const b = e.target.closest('[data-editor]'); if (b) { e.stopPropagation(); openEditor(b.dataset.editor); } });
