/* CLIPCO — Shared helpers ($, api, esc, time formats, icons), navigation, toasts, the state poll
   that drives the Now page, and the ask()/sheet() dialogs. */

let previewLook = null; // ?theme=/?accent= in the URL pins the look (used for previews)
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const api = {
  get: p => fetch(p).then(r => r.json()),
  post: (p, b) => fetch(p, { method: 'POST', headers: { 'X-LolRec': '1', 'Content-Type': 'application/json' }, body: JSON.stringify(b || {}) }).then(r => r.json()),
};
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const mmss = s => { s = Math.max(0, Math.floor(s || 0)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const isToday = d => d.toDateString() === new Date().toDateString();
const isYesterday = d => { const y = new Date(); y.setDate(y.getDate() - 1); return d.toDateString() === y.toDateString(); };
const timeOf = d => d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
const when = t => { const d = new Date(t * 1000);
  if (isToday(d)) return 'Today ' + timeOf(d);
  if (isYesterday(d)) return 'Yesterday ' + timeOf(d);
  return d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' }) + ', ' + timeOf(d); };
const sameDay = (a, b) => new Date(a * 1000).toDateString() === new Date(b * 1000).toDateString();
// "Match Today 10:14 PM · Clipped 10:48 PM" (or just "Clipped …" for older clips)
const dates = c => c.match_started
  ? `Match ${when(c.match_started)} · Clipped ${sameDay(c.match_started, c.created) ? timeOf(new Date(c.created * 1000)) : when(c.created)}`
  : `Clipped ${when(c.created)}`;
const ago = t => { const d = Date.now() / 1000 - t; if (d < 60) return 'just now'; if (d < 3600) return `${Math.floor(d / 60)} min ago`; if (d < 86400) return `${Math.floor(d / 3600)} h ago`; return new Date(t * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }); };
const size = b => b > 1e9 ? (b / 1e9).toFixed(1) + ' GB' : b >= 1e6 ? Math.round(b / 1e6) + ' MB' : Math.max(1, Math.round(b / 1e3)) + ' KB';
const I = id => `<svg class="i"><use href="#${id}"/></svg>`;
const KICON = k => `<svg class="ki"><use href="#k-${['kill', 'death', 'assist', 'fight', 'objective', 'escape', 'manual', 'game', 'reel', 'video'].includes(k) ? k : 'clip'}"/></svg>`;
const KIND = { kill: 'Kill', death: 'Death', assist: 'Assist', manual: 'My clip', game: 'Full game', clip: 'Clip',
  fight: 'Teamfight', objective: 'Objective', escape: 'Escape', reel: 'Reel', video: 'Video' };
const HOT = 9; // score that earns the orange "hot" badge
// What CLIPCO made it as: a highlight video from the editor, a highlight reel, a full game,
// a clip you saved (shortcut or voice), or a Smart clipper clip.
function clipCat(c) {
  if (c.kind === 'game') return 'game';
  if (c.kind === 'reel') return c.made === 'editor' || !/^Highlight reel \(/.test(c.title || '') ? 'video' : 'reel';
  if (c.kind === 'manual') return 'mine';
  return 'smart';
}
const badgeKind = c => (clipCat(c) === 'video' ? 'video' : c.kind);
const matches = (c, f) => f === 'all' || (f === 'fav' ? !!c.fav : f === 'liked' ? !!c.liked : clipCat(c) === f);

/* ---------- navigation ---------- */
$$('nav button').forEach(b => b.onclick = () => go(b.dataset.page));
function go(page, keepEditor) {
  if (page === 'settings') { openSettings(); return; }  // Settings is a sheet over the current page
  if (typeof closeSettings === 'function') closeSettings();
  $$('nav button').forEach(b => b.classList.toggle('on', b.dataset.page === page));
  $$('section').forEach(s => s.classList.toggle('on', s.id === page));
  $('main').scrollTop = 0; $('main').classList.remove('scrolled', 'is-solid');
  if (page !== 'editor' && $('#ed-video')) { $('#ed-video').pause(); if (edIsFull()) edFull(false); edPark(); }
  if (page === 'editor') edUnpark();
  if (page === 'library') loadClips();
  if (page === 'matches') { if (!matchToOpen) openMatches.clear(); loadMatches(); } // every visit starts collapsed
  if (page === 'editor' && !keepEditor && !ED) showEditorHome();
}

/* ---------- toast ---------- */
let toastTimer;
function toast(text, err) {
  const t = $('#toast'); $('span', t).textContent = text; t.classList.toggle('err', !!err);
  t.classList.add('show'); clearTimeout(toastTimer); toastTimer = setTimeout(() => t.classList.remove('show'), 3200);
}

/* ---------- state polling (only while the window is visible) ---------- */
let lastNotice = null, libVersion = -1, feedKey = '', firstState = true, lastNav = null;
async function tick() {
  if (document.hidden) return;
  let s; try { s = await api.get('/api/state'); } catch { return; }
  inGameNow = !!s.in_game;
  render(s);
  voiceUI(s.voice);
  visionUI(s.vision);
}
// How often the window asks for the app's state: every second while you're looking at the window,
// every 3 s when it's in the background (notices and page changes still arrive quickly).
let inGameNow = false;
const tickDelay = () => (document.hasFocus() ? 1000 : 3000);  // live while you're looking at the window
// write a value only when it changed, so an idle window doesn't relayout every second
const setText = (el, v) => { if (el.textContent !== v) el.textContent = v; };
const setHTML = (el, v) => { if (el._h !== v) { el._h = v; el.innerHTML = v; } };
function render(s) {
  const orb = $('#orb'); orb.className = 'orb' + (s.recording ? ' rec' : s.in_game ? ' live' : '');
  let title, sub;
  if (!s.ready) { title = 'Starting…'; sub = 'Checking FFmpeg and your graphics card'; }
  else if (s.recording) {
    title = s.mode === 'clips' ? 'Recording highlights' : 'Recording game';
    const parts = [];
    if (s.champion) parts.push(s.champion);
    if (s.game_started) parts.push(mmss(Date.now() / 1000 - s.game_started) + ' in game');
    if (s.source) parts.push(s.source + (s.audio_scope === 'game' ? ' + League audio' : ''));
    sub = parts.join(' · ') || 'In game';
  } else if (s.in_game && s.skipped) { title = 'Not recording this game'; sub = `${s.skipped} is turned off in Settings › Recording`; }
  else if (s.in_game) { title = 'In game'; sub = s.enabled ? 'Starting capture…' : 'Auto-record is off — turn it on in Settings'; }
  else { title = 'Waiting for a match'; sub = s.enabled ? 'Recording starts automatically when your game loads' : 'Auto-record is off'; }
  setText($('#hero-title'), title); setText($('#hero-sub'), sub);
  // not in a game: no empty live feed, and a line saying what CLIPCO will do in your next game
  $('#home').classList.toggle('idle', !s.in_game && !s.recording && !(s.feed && s.feed.length));
  if (typeof S !== 'undefined' && S.rec_full !== undefined)
    setHTML($('#hero-modes'), s.in_game ? '' : [['rec_full', 'Full game'], ['rec_clips', 'Clips'], ['rec_auto', 'Smart clipper']]
      .map(([k, n]) => `<button class="mchip${S[k] ? ' on' : ''}" data-modes title="${S[k] ? 'On' : 'Off'}: change in Settings">${S[k] ? '✓ ' : ''}${n}</button>`).join(''));
  $('#save-btn').disabled = !s.recording; $('#save-btn').style.display = s.recording ? '' : 'none'; // only during a game
  $('#save-kbd').textContent = s.hotkey || '—';
  $('#save-kbd').style.display = s.hotkey && s.hotkey_ok ? '' : 'none';

  storageOver = s.storage_over || 0; // over the storage limit: ask what to delete (never during a game)
  $('#full-banner').classList.toggle('show', storageOver > 0 && !s.in_game);
  $('#full-text').textContent = `Storage full: your videos are ${size(storageOver)} over your limit.` + (s.storage_full === 'ask' ? '' : ' Only favorites and protected videos are left.');
  const up = s.update_progress;
  $('#update-banner').classList.toggle('show', !!(s.update || up));
  $('#update-banner').classList.toggle('busy', !!up);
  if (up) {
    const mb = b => (b / 1048576).toFixed(1);
    const pct = up.total ? Math.min(100, Math.floor(up.done / up.total * 100)) : null;
    $('#update-text').textContent = up.stage === 'install'
      ? `Installing CLIPCO ${up.version} — CLIPCO will close and reopen by itself…`
      : `Downloading CLIPCO ${up.version}… ` + (pct != null ? `${pct}% · ${mb(up.done)} of ${mb(up.total)} MB` : `${mb(up.done)} MB`);
    $('#update-bar').classList.toggle('indet', pct == null || up.stage === 'install');
    $('#update-fill').style.width = (up.stage === 'install' ? 100 : pct || 0) + '%';
  } else if (s.update) $('#update-text').textContent = `CLIPCO ${s.update.version} is available.`;
  if (s.version) $('#app-version').textContent = s.version;
  $('#banner').classList.toggle('show', !!s.error); $('#banner-text').textContent = s.error || '';
  showJob(up && s.job && s.job.label === up.label ? null : s.job); // the update banner shows its own progress

  setHTML($('#t-cpu'), `${s.cpu.toFixed(1)}<em>%</em>`);
  setHTML($('#t-mem'), `${s.memory}<em>MB</em>`);
  setHTML($('#t-buf'), s.recording ? (s.mode === 'clips' ? mmss(s.buffered) : mmss(s.buffered) + '<em>recorded</em>') : '—');
  setText($('#t-enc'), s.encoder || '—');
  setText($('#sb-status'), s.recording ? '● Recording' : s.in_game ? 'In game' : 'Idle');
  $('#sb-status').style.color = s.recording ? 'var(--red)' : '';
  setText($('#sb-cpu'), s.cpu.toFixed(1) + '%');
  const fmtMB = v => v >= 1024 ? (v / 1024).toFixed(2) + ' GB' : Math.round(v) + ' MB';
  setText($('#sb-mem'), fmtMB(s.memory));
  if (s.memory_parts) {  // hover: where it goes
    const p = s.memory_parts;
    $('#sb-mem').parentElement.title = `Background ${fmtMB(p.app)} · Recorder ${fmtMB(p.recorder)} · This window ${fmtMB(p.window)}`;
  }

  const key = JSON.stringify(s.feed.map(f => f.at));
  if (key !== feedKey) {
    feedKey = key;
    $('#feed').innerHTML = s.feed.length ? s.feed.map(f => `
      <div class="item ${f.kind}">${KICON(f.kind === 'info' ? 'objective' : f.kind === 'other' ? 'clip' : f.kind)}<span class="label">${esc(f.text)}</span>
      <span class="t">${f.time != null ? mmss(f.time) : ''}</span></div>`).join('')
      : '<div class="empty">Kills and objectives appear here during a game.</div>';
  }
  if (s.notice && s.notice.id !== lastNotice) {
    if (lastNotice !== null || !firstState) toast(s.notice.text, s.notice.error);
    lastNotice = s.notice.id;
  } else if (!s.notice) lastNotice = 0;
  if (s.library_version !== libVersion) { libVersion = s.library_version; loadClips(); }
  if (s.nav && s.nav.id !== lastNav) { if (lastNav !== null) go(s.nav.page || 'home'); lastNav = s.nav.id; }
  else if (!s.nav) lastNav = 0;
  firstState = false;
}
// the page toolbar (.title-row) is transparent at rest and frosted once the page has scrolled (is-solid)
$('main').addEventListener('scroll', e => { const y = e.target.scrollTop > 4; e.target.classList.toggle('scrolled', y); e.target.classList.toggle('is-solid', y); }, { passive: true });

$('#save-btn').onclick = async () => { const r = await api.post('/api/clip/save'); if (r.ok) toast('Saving clip…'); };

// "name this" dialog; resolves to the typed text, or null when cancelled.
// opts: { text, icon (symbol id), placeholder, validate(v) -> error message or '' }
/* background work (making a video, saving the game, uploading…): a progress bar on Now and in the sidebar */
function jobText(j) {
  if (j.progress == null) return '';
  const pct = Math.floor(j.progress * 100);
  // time left from the pace so far, once there's enough of it to go by
  const left = j.progress > .04 && j.elapsed > 4 ? j.elapsed * (1 - j.progress) / j.progress : null;
  const eta = left == null ? '' : left < 60 ? ` · about ${Math.max(5, Math.round(left / 5) * 5)} s left` : ` · about ${Math.round(left / 60)} min left`;
  return `${pct}%${eta}`;
}
function showJob(j) {
  const on = !!j, label = on ? j.label + (j.more ? ` (+${j.more} more)` : '') : '';
  const pct = on && j.progress != null ? Math.min(100, j.progress * 100) : null;
  for (const [box, bar] of [['#job-banner', '#job-bar'], ['#sb-job', '#sb-job-bar']]) {
    $(box).classList.toggle('show', on);
    $(bar).classList.toggle('indet', on && pct == null);
    $(bar + ' i').style.width = (pct || 0) + '%';
  }
  if (!on) return;
  const info = jobText(j);
  $('#job-text').textContent = label + (info ? ' ' + info : '');
  setText($('#sb-job-label'), j.label.replace(/…$/, ''));
  setText($('#sb-job-pct'), j.progress != null ? Math.floor(j.progress * 100) + '%' : '');
  $('#sb-job').title = label + (info ? ' — ' + info : '');
}

function ask(title, value = '', ok = 'OK', opts = {}) {
  return new Promise(resolve => {
    const box = $('#askbox'), inp = $('#ask-input'), okb = $('#ask-ok'), err = $('#ask-err');
    $('#ask-title').textContent = title;
    $('#ask-text').textContent = opts.text || ''; $('#ask-text').style.display = opts.text ? '' : 'none';
    $('#ask-ico').innerHTML = `<svg viewBox="0 0 24 24"><use href="#${opts.icon || 'i-edit'}"/></svg>`;
    inp.value = value; inp.placeholder = opts.placeholder || ''; okb.textContent = ok;
    const check = () => {
      const v = inp.value.trim(), msg = v ? (opts.validate ? opts.validate(v) : '') : '';
      err.textContent = msg; inp.classList.toggle('bad', !!msg); okb.disabled = (!v && !opts.optional) || !!msg;  // optional: an empty answer is fine
      return !okb.disabled;
    };
    const done = r => { box.classList.remove('show'); inp.oninput = box.onmousedown = $('#ask-form').onsubmit = $('#ask-cancel').onclick = inp.onkeydown = null; resolve(r); };
    inp.oninput = check; check();
    inp.onkeydown = e => { if (e.key === 'Escape') { e.preventDefault(); done(null); } };
    $('#ask-form').onsubmit = e => { e.preventDefault(); if (check()) done(inp.value.trim()); };
    $('#ask-cancel').onclick = () => done(null);
    box.onmousedown = e => { if (e.target === box) done(null); }; // click outside = cancel
    box.classList.add('show');
    setTimeout(() => { inp.focus(); inp.select(); }, 30);
  });
}
function sheet(title, text, buttons) {
  return new Promise(resolve => {
    $('#sheet-title').textContent = title; $('#sheet-text').textContent = text;
    $('#sheet-text').style.display = text === '' ? 'none' : '';
    $('#sheet-btns').innerHTML = buttons.map((b, i) => `<button class="btn ${b.primary ? 'primary' : ''}" data-i="${i}">${esc(b.label)}</button>`).join('');
    $$('#sheet-btns button').forEach(el => el.onclick = () => { $('#sheet').classList.remove('show'); resolve(buttons[+el.dataset.i].value); });
    $('#sheet').classList.add('show');
  });
}

// Sliders: dragging moves in 1% steps (smooth); the arrow keys move 5% at a time, Page Up/Down 25%,
// Home/End to the ends. Fires the slider's own input and change handlers, like a drag does.
document.addEventListener('keydown', e => {
  const r = e.target;
  if (!(r instanceof HTMLInputElement) || r.type !== 'range' || e.ctrlKey || e.metaKey || e.altKey) return;
  const min = +r.min || 0, max = r.max === '' ? 100 : +r.max, span = max - min;
  const by = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5, PageUp: 25, PageDown: -25 }[e.key];
  let v;
  if (by != null) v = +r.value + (span <= 1 ? by / 100 : by);
  else if (e.key === 'Home') v = min;
  else if (e.key === 'End') v = max;
  else return;
  e.preventDefault(); e.stopPropagation();
  v = Math.max(min, Math.min(max, v));
  if (v === +r.value) return;
  r.value = v;
  r.dispatchEvent(new Event('input', { bubbles: true }));
  // "change" (which saves a setting) once you stop pressing; the slider keeps focus for the next press
  clearTimeout(r._kbt);
  r._kbt = setTimeout(() => { r.dataset.kb = '1'; r.dispatchEvent(new Event('change', { bubbles: true })); delete r.dataset.kb; }, 350);
}, true);
// sliders that hand focus back to the editor after a drag keep it while you use the arrow keys
const blurAfterDrag = e => { if (!e.target.dataset.kb) e.target.blur(); };

/* ---------- Now: the technical numbers sit behind "Show details" ---------- */
{ const show = on => { $('#tiles').classList.toggle('show', on); $('#details-tog').textContent = on ? 'Hide details' : 'Show details'; };
  let on = false; try { on = localStorage.getItem('cicora.nowDetails') === '1'; } catch (_) { }
  show(on);
  $('#details-tog').onclick = () => { on = !on; show(on); try { localStorage.setItem('cicora.nowDetails', on ? '1' : '0'); } catch (_) { } }; }

// the mode chips on Now open Settings at the modes
document.addEventListener('click', e => {
  if (!e.target.closest('[data-modes]')) return;
  settingsAt([...$$('#settings h2')].find(x => x.textContent.trim().startsWith('Modes')));
});
