/* CLIPCO — Editor: moments as blocks on the full game's timeline, inspector, playback controls,
   keyboard shortcuts, undo, fullscreen. */

/* ---------- editor: moments as blocks on the full game's timeline ---------- */
const KIND_COLORS = { kill: 'var(--green)', fight: 'var(--orange)', objective: 'var(--teal)', escape: 'var(--yellow)',
  death: 'var(--red)', assist: 'var(--blue)', manual: 'var(--purple)' };
const FILTERS = [['all', 'All'], ['picked', 'Picked'], ['kill', 'Kills'], ['fight', 'Teamfights'], ['objective', 'Objectives'],
  ['escape', 'Escapes'], ['assist', 'Assists'], ['death', 'Deaths'], ['manual', 'Mine']];
let ED = null; // { game, t0, moments, sel, filter, zoom }
// Settings › Editor off: games open in Review only, and the editor's preview player (a second video decoder) never loads
const edOn = () => typeof S === 'undefined' || S.editor !== false;
const edV = () => $('#ed-video');
{ const v = $('#ed-video'), play = v.play; v.play = function () { return play.call(this).catch(() => {}); }; } // pause() mid-start is fine
// what the export and the preview are made of: the picked moments, or, while exporting one by one, the current one
const edQueued = () => ED && ED.queue ? ED.moments.find(m => m.id === ED.queue[ED.qi]) || null : null;
const edOut = () => { if (!ED) return []; const q = edQueued(); return q ? [q] : ED.moments.filter(m => m.picked); };
const edDur = () => { const d = edV().duration; return isFinite(d) && d > 0 ? d : Math.max(60, ...(ED ? ED.moments.map(m => m.ve) : [60])); };

async function showEditorHome() {
  pvPause(); PV.t = 0; PV.segs = []; pvV().removeAttribute('src'); pvV().load();
  ED = null; edV().pause(); edV().removeAttribute('src'); edV().removeAttribute('poster');
  $('#ed-add').classList.remove('recording'); $('#ed-add').textContent = '● Start moment';
  edV().playbackRate = 1; $('#ed-speed').value = '1';
  if (edIsFull()) edFull(false);
  $('#ed-main').style.display = 'none'; $('#ed-back').style.display = 'none'; $('#ed-keys').style.display = 'none';
  $('#ed-mode').style.display = 'none'; $('#editor').classList.remove('quick', 'review'); RV = null; rvStrip();
  $('#ed-title').textContent = edOn() ? 'Editor' : 'Review';
  if (!gamesCache.length) gamesCache = await api.get('/api/games');
  const games = gamesCache.filter(g => isMatch(g) && (g.video || g.clips.length)).sort((a, b) => (b.started || 0) - (a.started || 0));
  const edits = gamesCache.filter(g => g.edit_of);
  // one card per game: the champion's splash in the skin you played, the result, mode, KDA and length
  const gameCard = g => {
    const res = g.result === 'win' ? '<span class="eres win">Victory</span>' : g.result === 'lose' ? '<span class="eres lose">Defeat</span>' : '';
    const n = (g.moments || []).length;
    const kda = g.kills != null && (g.kills || g.deaths || g.assists) ? `${g.kills} / ${g.deaths} / ${g.assists}` : '';
    const art = g.champion ? `style="background-image:url('/splash/${encodeURIComponent(g.champion).replace(/'/g, '%27')}/${g.skin_id || 0}.jpg')"` : '';
    const time = g.started ? new Date(g.started * 1000).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' }) : '';
    return `<button class="egame" data-open="${esc(g.key)}" ${g.video ? '' : 'disabled title="Recorded without Full game, so there is no full game to edit"'}>
      <div class="art" ${art}>${res}${g.game_seconds ? `<span class="edur">${mmss(g.game_seconds)}</span>` : ''}</div>
      <div class="meta"><b>${esc(g.champion || 'Match')}</b><small>${[queueLabel(g), kda].filter(Boolean).map(esc).join(' · ')}</small>
        <small class="dim">${g.video ? `${n} moment${n === 1 ? '' : 's'}` : 'No full recording'}${time ? ' · ' + esc(time) : ''}${g.pending ? ' · not kept yet' : ''}</small></div>
      ${g.video ? `<span class="eacts">${edOn() ? `<span class="eauto" data-auto="${esc(g.key)}" title="Make a highlight video of this game for you, like the Smart clipper does after a game">✨ Make a video</span>` : ''}
        <span class="eauto erev" data-review="${esc(g.key)}" title="Watch the game back with its kills, deaths, teamfights and objectives marked">▶ Review</span></span>` : ''}</button>`;
  };
  let html = '';
  if (games.length) {  // View menu (view-menu.js): under the year, month and day they were played, or one list
    html = gamesNested() ? `<div class="etree">${timeTree(games.map(g => ({ t: g.started, n: 1, html: gameCard(g) })), 'game', 'egames', 'e')}</div>`
      : `<div class="egames">${games.map(gameCard).join('')}</div>`;
  } else html = '<div class="list"><div class="empty">Play a game with Full game on (Settings › Recording) and it shows up here.</div></div>';
  if (edits.length && edOn()) html += `<h2 class="eday">Clips you’re editing</h2><div class="egames">${edits.map(g => `<button class="egame" data-open="${esc(g.key)}">
      <div class="art" ${g.champion ? `style="background-image:url('/splash/${encodeURIComponent(g.champion).replace(/'/g, '%27')}/${g.skin_id || 0}.jpg')"` : ''}></div>
      <div class="meta"><b>${esc(g.title || 'Clip')}</b><small>${esc(g.champion || '')}${g.started ? ' · ' + esc(when(g.started)) : ''}</small>
        <small class="dim">${(g.moments || []).length} part${(g.moments || []).length === 1 ? '' : 's'}</small></div></button>`).join('')}</div>`;
  $('#ed-pick').innerHTML = `<p class="ed-lede">${edOn() ? 'Pick a game to turn its best moments into a highlight video. To edit a single clip, right-click it in Clips → Edit in Editor.'
    : 'Pick a game to watch it back, with every kill, death, teamfight and objective marked.'}</p>` + html;
  $('#ed-pick').classList.toggle('as-list', gamesLayout() === 'list');
  $('#ed-pick').style.display = ''; $('#ed-view').style.display = '';
}
document.addEventListener('click', async e => {
  const auto = e.target.closest('[data-auto]');
  if (auto) {  // ✨ Make a video: the Smart clipper's video for this game, in the background
    e.stopPropagation();
    const r = await api.post('/api/smart/make', { game: auto.dataset.auto });
    toast(r.ok ? 'Making a highlight video of this game… it shows up in Clips when it’s ready' : 'This game has no full recording', !r.ok);
    return;
  }
  const b = e.target.closest('[data-open]'); if (b && !b.disabled) { if (edOn()) openEditor(b.dataset.open); else openReview(b.dataset.open); }
});

function openEditor(key) {
  const g = gamesCache.find(x => x.key === key);
  if (!g || !g.video) return toast('This match has no full-game recording', true);
  const t0 = g.video_t0 || 0;
  ED = { game: g, t0, sel: null, filter: 'all', zoom: 1, moments: (g.moments || []).map(m => ({ ...m, picked: !!m.picked,
    vs: Math.max(0, m.start - t0), ve: Math.max(0.5, m.end - t0), vk: Math.max(0, (m.key ?? m.start) - t0) })) };
  ED.moments.sort((a, b) => a.vs - b.vs);
  $('#ed-title').textContent = g.edit_of ? g.title || 'Clip' : `${g.champion || 'Match'} · ${g.result === 'win' ? 'Victory' : g.result === 'lose' ? 'Defeat' : 'Game'}`;
  $('#ed-export').textContent = (g.edit_of ? 'Export video' : 'Export highlight video') + (isVert() ? ' · 9:16' : '');
  edDefaults(); loadSkins(); loadRank(); edKeyTitles();
  ED.undo = []; ED.loop = false; $('#ed-out-name').value = '';
  $('#ed-back').textContent = g.edit_of ? '‹ Editor' : '‹ All games';
  $('#ed-pick').style.display = 'none'; $('#ed-view').style.display = 'none'; $('#ed-main').style.display = ''; $('#ed-back').style.display = ''; $('#ed-keys').style.display = '';
  $('#ed-mode').style.display = g.edit_of || !edOn() ? 'none' : '';
  const first = ED.moments[0];
  edV().poster = `/frame/${encodeURIComponent(g.key)}/${Math.floor(first ? first.vk : 5)}.jpg`; // a still until it plays
  edV().src = '/media/' + encodeURIComponent(g.video);
  pvPause(); PV.t = 0; PV.segs = []; if (edOn()) pvV().src = edV().src;
  if (!$('#editor').classList.contains('on')) go('editor', true);
  drawEditor(); rvLoad();
  edSetView(!edOn() ? 'review' : g.edit_of ? 'fine' : edViewPref());  // a single clip opens on the timeline
}
// back to the game list, or to Clips when a full game was opened from there to review
$('#ed-back').onclick = () => { const from = ED && ED.from; showEditorHome(); if (from) go(from); };

/* ---------- Quick (watch, pick a song, export) or Fine-tune (the full timeline) ---------- */
const edViewPref = () => { try { const v = localStorage.getItem('cicora.edView'); return v === 'fine' ? v : 'quick'; } catch (_) { return 'quick'; } };
function edSetView(v, remember) {
  const quick = v === 'quick', review = v === 'review';
  $('#editor').classList.toggle('quick', quick);
  $('#editor').classList.toggle('review', review);  // Review: just the game and what happened in it
  $$('#ed-mode button').forEach(b => b.classList.toggle('on', b.dataset.v === v));
  if (remember && !review) try { localStorage.setItem('cicora.edView', v); } catch (_) { }
  if (quick) { edV().pause(); $('#ed-pv').classList.remove('collapsed'); }  // the preview is the quick view
  if (review) { pvPause(); if (ED) { ED.sel = null; ED.loop = false; if (ED.rec != null) markMoment(); } rvDraw(); }
  rvFit();
  edQuickNote();
  requestAnimationFrame(() => { if (!quick && ED) drawEditor(); window.dispatchEvent(new Event('resize')); });  // redraw what was hidden (the timeline needs its width)
}
function edQuickNote() {
  if (!ED) return;
  const n = edOut().length;
  $('#ed-qnote').innerHTML = n
    ? `<b>✨ CLIPCO picked ${n} moment${n === 1 ? '' : 's'} for this video.</b><span>Press play to watch it, pick a song, then export.</span><button class="linkish" data-v="fine">Change the picks in Fine-tune ›</button>`
    : `<b>No moments are picked yet.</b><span>Choose the plays you want on the timeline.</span><button class="linkish" data-v="fine">Open Fine-tune ›</button>`;
}
$('#ed-mode').onclick = e => { const b = e.target.closest('button'); if (b) edSetView(b.dataset.v, true); };
$('#ed-qnote').onclick = e => { const b = e.target.closest('[data-v]'); if (b) edSetView(b.dataset.v, true); };

// Leaving the Editor page unloads both video players (the editor's and the Preview's): a loaded
// full game holds a video decoder and its frame buffers. Coming back reloads them where you were.
function edPark() {
  if (!ED || ED.parked) return;
  pvPause(); pvAudio.pause();
  ED.parked = { t: edV().currentTime || 0, src: edV().getAttribute('src') };
  for (const v of [edV(), pvV()]) { v.removeAttribute('src'); v.load(); }
}
function edUnpark() {
  if (!ED || !ED.parked) return;
  const { t, src } = ED.parked; ED.parked = null;
  if (!src) return;
  edV().src = src; if (edOn()) pvV().src = src;
  edV().addEventListener('loadedmetadata', () => { edV().currentTime = t; }, { once: true });
  PV.seg = -1; pvEnter(Math.min(PV.t, PV.total || 0));
}
function edSnap() {
  if (!ED) return;
  ED.undo.push(JSON.stringify({ m: ED.moments, sel: ED.sel }));
  if (ED.undo.length > 80) ED.undo.shift();
}
function edUndo() {
  if (!ED || !ED.undo.length) return toast('Nothing to undo');
  const st = JSON.parse(ED.undo.pop()); ED.moments = st.m; ED.sel = st.sel; drawEditor(); saveMoments();
}
function edAction(a) {
  if (ED.sel == null) return;
  const m = ED.moments[ED.sel], v = edV(), t = v.currentTime, D = edDur();
  if (a === 'play') { v.currentTime = m.vs; ED.playTo = ED.loop ? null : m.ve; v.play(); return; }
  if (a === 'loop') { ED.loop = !ED.loop; if (ED.loop) { v.currentTime = m.vs; v.play(); } drawInspector(); return; }
  edSnap();
  switch (a) {
    case 'in': if (t >= m.ve - .5) return toast('Move the playhead before the end first', true); m.vs = t; break;
    case 'out': if (t <= m.vs + .5) return toast('Move the playhead after the start first', true); m.ve = t; break;
    case 's-': m.vs = Math.max(0, m.vs - .5); break;
    case 's+': m.vs = Math.min(m.ve - .5, m.vs + .5); break;
    case 'e-': m.ve = Math.max(m.vs + .5, m.ve - .5); break;
    case 'e+': m.ve = Math.min(D, m.ve + .5); break;
    case 'pick': m.picked = !m.picked; break;
    case 'split': {
      if (t <= m.vs + .5 || t >= m.ve - .5) { ED.undo.pop(); return toast('Put the playhead inside the selected moment to split it', true); }
      const b = { ...m, id: Math.random().toString(16).slice(2, 12), vs: t, vk: t, title: m.title + ' (2)' };
      m.ve = t; ED.moments.splice(ED.sel + 1, 0, b); break;
    }
    case 'dup': {
      const b = { ...m, id: Math.random().toString(16).slice(2, 12), title: m.title + ' (copy)' };
      ED.moments.splice(ED.sel + 1, 0, b); ED.sel += 1; break;
    }
    case 'del': ED.moments.splice(ED.sel, 1); ED.sel = null; break;
  }
  if (a === 'in' || a === 's-' || a === 's+') v.currentTime = m.vs;
  if (a === 'out' || a === 'e-' || a === 'e+') v.currentTime = Math.max(m.vs, m.ve - .05);
  ED.moments.sort((x, y) => x.vs - y.vs);
  if (ED.sel != null && a !== 'del') ED.sel = ED.moments.indexOf(m) + (a === 'dup' ? 1 : 0);
  drawEditor(); saveMoments();
}
function saveMoments() {
  clearTimeout(saveMoments.t);
  saveMoments.t = setTimeout(() => api.post('/api/moments', { game: ED.game.key,
    moments: ED.moments.map(m => ({ id: m.id, start: m.vs + ED.t0, end: m.ve + ED.t0, key: m.vk + ED.t0, title: m.title,
      kind: m.kind, kinds: m.kinds, score: m.score, tags: m.tags, game_time: m.game_time, picked: m.picked })) }), 400);
}
const has = (m, k) => m.kind === k || (m.kinds || []).includes(k); // a moment can hold a kill and a death
const visible = m => ED.filter === 'all' || (ED.filter === 'picked' ? m.picked : has(m, ED.filter));

function drawEditor() {
  if (!ED) return;
  const dur = edDur(), inner = $('#ed-inner');
  inner.style.width = (ED.zoom * 100) + '%';
  // filter chips with counts
  const count = f => f === 'all' ? ED.moments.length : f === 'picked' ? ED.moments.filter(m => m.picked).length : ED.moments.filter(m => has(m, f)).length;
  $('#ed-filters').innerHTML = FILTERS.filter(([f]) => ['all', 'picked'].includes(f) || count(f)).map(([f, label]) =>
    `<button class="chip ${ED.filter === f ? 'on' : ''}" data-filter="${f}" style="--c:${KIND_COLORS[f] || 'var(--graphite)'}">${KIND_COLORS[f] ? `<span style="color:${ED.filter === f ? 'inherit' : KIND_COLORS[f]}">${KICON(f)}</span>` : ''}${label}<small>${count(f)}</small></button>`).join('');
  // ruler: a label every 1/2/5/10 minutes depending on zoom
  const pxPerSec = $('#ed-scroll').clientWidth * ED.zoom / dur;
  const step = [1, 2, 5, 10, 30, 60, 120, 300, 600].find(st => st * pxPerSec >= 70) || 600;
  let r = '';
  const minor = { 1: .2, 2: .5, 5: 1, 10: 2, 30: 5, 60: 10, 120: 20, 300: 60, 600: 60 }[step];
  for (let t = minor, i = 1; t < dur; t = minor * ++i) if (Math.abs(t / step - Math.round(t / step)) > 1e-6) r += `<b class="mn" style="left:${t / dur * 100}%"></b>`;
  $('#ed-track').style.setProperty('--gx', step * pxPerSec + 'px');
  $('#ed-track').style.setProperty('--gm', minor * pxPerSec + 'px');
  for (let t = 0; t <= dur; t += step) r += `<b style="left:${t / dur * 100}%"></b><span style="left:${t / dur * 100}%${t === 0 ? ';transform:none' : t + step > dur ? ';transform:translateX(-100%)' : ''}">${mmss(t)}</span>`;
  $('#ed-ruler').innerHTML = r;
  // blocks: icon only, packed into as many lanes as needed so none overlap on screen
  const shown = ED.moments.map((m, i) => [m, i]).filter(([m]) => visible(m));
  const ends = [], LANE = 36, MINW = 24;
  $('#ed-track').innerHTML = shown.map(([m, i]) => {
    const x = m.vs * pxPerSec, w = Math.max(MINW, (m.ve - m.vs) * pxPerSec);
    let lane = ends.findIndex(e => e <= x - 3); if (lane < 0) { lane = ends.length; ends.push(0); }
    ends[lane] = x + w;
    const tip = `${m.title}${m.game_time != null ? ' · at ' + mmss(m.game_time) : ''} · ${(m.ve - m.vs).toFixed(1)} s${m.picked ? ' · in your video' : ''}`;
    return `<div class="blk ${m.picked ? 'picked' : ''} ${ED.sel === i ? 'cur' : ''} ${w < 40 ? 'narrow' : ''}" data-bi="${i}" title="${esc(tip)}"
      style="left:${m.vs / dur * 100}%;width:${(m.ve - m.vs) / dur * 100}%;top:${7 + lane * LANE}px;--c:${KIND_COLORS[m.kind] || 'var(--graphite)'}">
      <span class="tick" data-tick="${i}"></span>${KICON(m.kind)}
      <span class="eh l" data-edge="l"></span><span class="eh r" data-edge="r"></span></div>`;
  }).join('') || `<div class="ed-hint" style="padding:16px 14px">No ${FILTERS.find(f => f[0] === ED.filter)[1].toLowerCase()} here.</div>`;
  if (ED.rec != null) {
    const a = Math.min(ED.rec, edV().currentTime), b = Math.max(ED.rec, edV().currentTime);
    $('#ed-track').insertAdjacentHTML('beforeend', `<div class="blk rec" style="left:${a / dur * 100}%;width:${Math.max(.2, (b - a) / dur * 100)}%;top:7px"><span>${mmss(b - a)}</span></div>`);
  }
  $('#ed-track').style.height = (14 + Math.max(1, ends.length) * LANE - 6) + 'px';
  drawInspector(); drawSummary(); edTick(); rvStrip();
}
const mmss1 = t => `${mmss(t)}.${Math.floor(((t || 0) % 1) * 10)}`;
function drawInspector() {
  const m = ED.sel != null ? ED.moments[ED.sel] : null, box = $('#ed-insp');
  if (!m) { box.innerHTML = `<span class="ed-hint">Click a moment to edit it, double-click to add it to your video. Drag its edges to trim, or press ${esc(keyName(edKeymap().mark))} to mark your own.</span>`; return; }
  const types = [['kill', 'Kill'], ['fight', 'Teamfight'], ['objective', 'Objective'], ['escape', 'Escape'], ['assist', 'Assist'], ['death', 'Death'], ['manual', 'My moment']];
  const S_ = d => `<svg viewBox="0 0 24 24"><path d="${d}"/></svg>`;
  const km = edKeymap(), kk = a => km[a] ? ` (${esc(keyName(km[a]))})` : '';
  box.innerHTML = `<div class="ins-top">
      <span class="kbadge" style="--c:${KIND_COLORS[m.kind] || 'var(--graphite)'}">${KICON(m.kind)}</span>
      <input class="name" id="ed-name" value="${esc(m.title)}" spellcheck="false" title="Rename this moment">
      <select class="pop" id="ed-kind" title="Moment type">${types.map(([k, l]) => `<option value="${k}" ${m.kind === k ? 'selected' : ''}>${l}</option>`).join('')}</select>
      <span class="meta">${(m.ve - m.vs).toFixed(1)} s${m.game_time != null ? ' · at ' + mmss(m.game_time) + ' in game' : ''}${m.score ? ' · ★' + Math.round(m.score) : ''}</span>
    </div>
    <div class="cats" title="Categories this moment shows up under in the filters">${types.map(([k, l]) => {
      const on = has(m, k);
      return `<button class="cat ${on ? 'on' : ''}" data-cat="${k}" style="--c:${KIND_COLORS[k]}" title="${on ? (m.kind === k ? 'Main type' : 'Click to remove') : 'Click to add'}">${KICON(k)}${l}${on && m.kind !== k ? ' ×' : ''}</button>`; }).join('')}</div>
    <div class="ins-tools">
      <div class="grp"><button class="tb" data-ia="play" title="Play this moment">${S_('M8 5v14l11-7z')}Play</button>
        <button class="tb ${ED.loop ? 'on' : ''}" data-ia="loop" title="Loop this moment">${S_('M17 2l3 3-3 3M4 11V9a4 4 0 0 1 4-4h12M7 22l-3-3 3-3M20 13v2a4 4 0 0 1-4 4H4')}Loop</button></div>
      <div class="grp">
        <button class="tb" data-ia="in" title="Start at the playhead${kk('in')}">${S_('M6 4v16M10 12h10M14 8l-4 4 4 4')}Start here</button>
        <span class="tc"><button class="tb" data-ia="s-" title="Start 0.5 s earlier">−</button><small>IN</small><input class="tin" data-t="vs" value="${mmss1(m.vs)}" title="Start (type a time like 1:23.5)"><button class="tb" data-ia="s+" title="Start 0.5 s later">+</button></span>
        <span class="tc"><button class="tb" data-ia="e-" title="End 0.5 s earlier">−</button><small>OUT</small><input class="tin" data-t="ve" value="${mmss1(m.ve)}" title="End (type a time like 1:40)"><button class="tb" data-ia="e+" title="End 0.5 s later">+</button></span>
        <span class="tc"><small>LENGTH</small><input class="tin" data-t="len" value="${(m.ve - m.vs).toFixed(1)}s" title="Length in seconds — type e.g. 20"></span>
        <button class="tb" data-ia="out" title="End at the playhead${kk('out')}">End here${S_('M18 4v16M4 12h10M10 8l4 4-4 4')}</button></div>
      <div class="grp"><button class="tb" data-ia="split" title="Split at the playhead${kk('split')}">${S_('M6 7a2.6 2.6 0 1 0 0 .01M6 17a2.6 2.6 0 1 0 0 .01M8.2 8.4L20 18M8.2 15.6L20 6')}Split</button>
        <button class="tb" data-ia="dup" title="Duplicate">${S_('M8 8h11v11H8zM5 16V5h11')}Duplicate</button></div>
      <span class="spacer"></span>
      <button class="btn ${m.picked ? '' : 'primary'}" data-ia="pick" title="Add to / remove from your video${kk('pick')}">${m.picked ? '✓ In your video' : '＋ Add to video'}</button>
      <button class="icon-btn" data-ia="del" title="Delete moment${kk('del')}" style="color:var(--red)"><svg class="i"><use href="#i-trash"/></svg></button>
    </div>`;
}
function drawSummary() {
  const picked = edOut(), q = edQueued();
  const total = picked.reduce((a, m) => a + m.ve - m.vs, 0) + (picked.length && $('#ed-intro').checked ? 3 : 0);
  $('#ed-sum').innerHTML = q
    ? `<span class="qtag">${ED.qi + 1} of ${ED.queue.length}</span><b>${esc(q.title)}</b> · <b>${mmss(total)}</b>`
    : picked.length > 1 && edEach()
    ? `<b>${picked.length} moments</b>, each its own video`
    : picked.length
    ? `<b>${picked.length} moment${picked.length === 1 ? '' : 's'}</b> in your video · <b>${mmss(total)}</b> long`
    : 'Pick moments to build a highlight video. Pick nothing and you keep the full game.';
  $('#ed-export').disabled = !picked.length;
  edSplitUI();
  $('#ed-out-name').placeholder = outName();
  drawPreview();
}
function edTick() {
  if (!ED) return;
  const v = edV(), dur = edDur();
  $('#ed-phead').style.left = (v.currentTime / dur * 100) + '%';
  $('#ed-time').textContent = `${mmss(v.currentTime)} / ${mmss(isFinite(v.duration) ? v.duration : 0)}`;
  $('#ed-play').innerHTML = v.paused ? '<svg class="i"><use href="#i-play"/></svg>' : '<svg class="i" viewBox="0 0 24 24"><path d="M8 5v14M16 5v14" stroke-width="2.4"/></svg>';
  if (ED.playTo != null && v.currentTime >= ED.playTo) { v.pause(); ED.playTo = null; }
  if (ED.loop && ED.sel != null && !v.paused) { const m = ED.moments[ED.sel]; if (m && (v.currentTime >= m.ve || v.currentTime < m.vs - 1)) v.currentTime = m.vs; }
}
['timeupdate', 'play', 'pause'].forEach(ev => edV().addEventListener(ev, edTick));
edV().addEventListener('durationchange', drawEditor);
edV().addEventListener('loadedmetadata', () => { if (ED && edV().currentTime === 0) edV().currentTime = ED.moments.length ? ED.moments[0].vs + 0.1 : 0.1; });
edV().addEventListener('click', () => edV().paused ? edV().play() : edV().pause());
$('#ed-play').onclick = () => edV().paused ? edV().play() : edV().pause();
const edSeek = d => { const v = edV(); v.currentTime = Math.max(0, Math.min(edDur(), v.currentTime + d)); edTick(); };
const FRAME = 1 / 60;
/* step buttons: click for one step, hold to keep stepping (faster the longer you hold) */
function holdStep(btn, step, first = 350, every = 60) {
  let t = null;
  const stop = () => { clearTimeout(t); t = null; };
  btn.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    btn.setPointerCapture(e.pointerId);
    step();
    let gap = every, n = 0;
    const again = () => { step(); n++; if (n % 10 === 0) gap = Math.max(every / 3, gap * 0.75); t = setTimeout(again, gap); };
    t = setTimeout(again, first);
  });
  ['pointerup', 'pointercancel', 'lostpointercapture'].forEach(ev => btn.addEventListener(ev, stop));
  btn.addEventListener('click', e => { if (e.detail === 0) step(); }); // Enter/Space on the focused button
}
holdStep($('#ed-fb'), () => { edV().pause(); edSeek(-FRAME); });
holdStep($('#ed-ff'), () => { edV().pause(); edSeek(FRAME); });
holdStep($('#ed-back5'), () => edSeek(-5), 400, 220);
holdStep($('#ed-fwd5'), () => edSeek(5), 400, 220);
$('#ed-speed').onchange = e => { edV().playbackRate = +e.target.value; };
/* preview volume: slider next to the speaker, remembered on this PC (doesn't change the export) */
function edVolUI() {
  const v = edV(), off = v.muted || v.volume === 0;
  $('#ed-mute').classList.toggle('active', off);
  $('#ed-mute').title = off ? 'Unmute' : 'Mute';
  $('#ed-mute').innerHTML = `<svg class="i" viewBox="0 0 24 24"><path d="M4 9h4l5-4v14l-5-4H4z${off ? 'M17 9l5 6M22 9l-5 6' : v.volume < 0.5 ? 'M17 9a4 4 0 0 1 0 6' : 'M17 9a4 4 0 0 1 0 6M19.5 6.5a8 8 0 0 1 0 11'}"/></svg>`;
  $('#ed-vol').value = off ? 0 : Math.round(v.volume * 100);
  $('#ed-vol').style.setProperty('--p', $('#ed-vol').value + '%');
  try { localStorage.setItem('edVol', JSON.stringify({ v: v.volume, m: v.muted })); } catch (_) { }
}
try { const s = JSON.parse(localStorage.getItem('edVol') || 'null'); if (s) { edV().volume = Math.min(1, Math.max(0, +s.v || 0)); edV().muted = !!s.m; } } catch (_) { }
$('#ed-mute').onclick = () => { const v = edV(); if (v.volume === 0) { v.volume = 0.5; v.muted = false; } else v.muted = !v.muted; edVolUI(); };
$('#ed-vol').oninput = e => { const v = edV(); v.volume = +e.target.value / 100; v.muted = v.volume === 0; edVolUI(); };
$('#ed-vol').addEventListener('wheel', e => { e.preventDefault(); const v = edV(); v.volume = Math.min(1, Math.max(0, v.volume + (e.deltaY < 0 ? 0.05 : -0.05))); v.muted = v.volume === 0; edVolUI(); }, { passive: false });
$('#ed-vol').onchange = blurAfterDrag; // keep Space/arrows for the editor
edV().addEventListener('volumechange', edVolUI);
edVolUI();
$('#ed-undo').onclick = edUndo;
// zoom around a point of the timeline: the mouse (Ctrl+scroll) or the playhead (the − / + buttons)
function edZoom(z, clientX) {
  const sc = $('#ed-scroll'), r = sc.getBoundingClientRect(), inner = $('#ed-inner');
  const x = clientX != null ? clientX - r.left : edV().currentTime / edDur() * inner.offsetWidth - sc.scrollLeft;
  const frac = (sc.scrollLeft + x) / inner.offsetWidth;
  ED.zoom = Math.min(16, Math.max(1, z)); drawEditor();
  sc.scrollLeft = frac * inner.offsetWidth - x;
}
$('#ed-zin').onclick = () => edZoom(ED.zoom * 2);
$('#ed-zout').onclick = () => edZoom(ED.zoom / 2);
$('#ed-scroll').addEventListener('wheel', e => { if (!e.ctrlKey || !ED) return; e.preventDefault(); edZoom(ED.zoom * (e.deltaY < 0 ? 1.25 : .8), e.clientX); }, { passive: false });
function followHead() { const sc = $('#ed-scroll'); sc.scrollLeft = edV().currentTime / edDur() * sc.scrollWidth - sc.clientWidth / 2; }
$('#ed-filters').addEventListener('click', e => { const c = e.target.closest('[data-filter]'); if (c) { ED.filter = c.dataset.filter; drawEditor(); } });
$('#ed-intro').onchange = () => ED && drawSummary();

// scrub on the ruler or empty track; select / pick / trim blocks
function timeAt(x) { const r = $('#ed-inner').getBoundingClientRect(); return Math.max(0, Math.min(1, (x - r.left) / r.width)) * edDur(); }
$('#ed-inner').addEventListener('pointerdown', e => {
  if (!ED) return;
  if (e.target.closest('#ed-evs [data-ev]')) return;  // a game event: jumps there (review.js)
  const v = edV(), blk = e.target.closest('.blk');
  if (e.target.dataset.tick != null) { edSnap(); const m = ED.moments[+e.target.dataset.tick]; m.picked = !m.picked; drawEditor(); saveMoments(); return; }
  if (blk) {
    const i = +blk.dataset.bi, m = ED.moments[i], edge = e.target.dataset.edge;
    const was = ED.sel; ED.sel = i;
    if (!edge) { if (was !== i || v.paused) v.currentTime = m.vs; drawEditor(); return; }
    edSnap();
    e.target.setPointerCapture(e.pointerId);
    e.target.onpointermove = ev => {
      const t = timeAt(ev.clientX);
      if (edge === 'l') m.vs = Math.max(0, Math.min(t, m.ve - 1)); else m.ve = Math.min(edDur(), Math.max(t, m.vs + 1));
      v.currentTime = edge === 'l' ? m.vs : m.ve; drawEditor();
    };
    e.target.onpointerup = () => { e.target.onpointermove = null; saveMoments(); };
    drawEditor(); return;
  }
  const el = e.currentTarget; el.setPointerCapture(e.pointerId);
  const seek = x => { v.currentTime = timeAt(x); edTick(); };
  seek(e.clientX);
  el.onpointermove = ev => seek(ev.clientX); el.onpointerup = () => { el.onpointermove = null; };
});
$('#ed-inner').addEventListener('dblclick', e => {
  const blk = e.target.closest('.blk'); if (!blk || !ED) return;
  ED.sel = +blk.dataset.bi; edAction('pick');
});
$('#ed-insp').addEventListener('change', e => {
  if (ED.sel == null) return;
  const m = ED.moments[ED.sel];
  edSnap();
  if (e.target.id === 'ed-name') m.title = e.target.value.trim().slice(0, 120) || m.title;
  if (e.target.dataset.t) {
    const t = parseTime(e.target.value), D = edDur(), f = e.target.dataset.t;
    if (!isFinite(t)) { ED.undo.pop(); toast('Type a time like 1:23.5, or seconds like 20', true); return drawInspector(); }
    if (f === 'vs') m.vs = Math.max(0, Math.min(t, m.ve - .5));
    if (f === 've') m.ve = Math.min(D, Math.max(t, m.vs + .5));
    if (f === 'len') m.ve = Math.min(D, m.vs + Math.max(.5, t));
    edV().currentTime = f === 'vs' ? m.vs : Math.max(m.vs, m.ve - .05);
    ED.moments.sort((x, y) => x.vs - y.vs); ED.sel = ED.moments.indexOf(m);
  }
  if (e.target.id === 'ed-kind') { // the main type replaces the old one (it used to pile up)
    const old = m.kind; m.kind = e.target.value;
    m.kinds = [...new Set([m.kind, ...(m.kinds || []).filter(k => k !== old)])];
  }
  drawEditor(); saveMoments();
});
$('#ed-insp').addEventListener('keydown', e => { if ((e.target.id === 'ed-name' || e.target.dataset.t) && e.key === 'Enter') e.target.blur(); });
// "1:23.5", "83.5", "83.5s" -> seconds
const parseTime = v => { v = String(v).trim().replace(/s$/i, ''); if (!v) return NaN;
  const parts = v.split(':').map(Number); return parts.some(isNaN) ? NaN : parts.reduce((a, x) => a * 60 + x, 0); };
$('#ed-insp').addEventListener('click', e => {
  const c = e.target.closest('[data-cat]');
  if (c && ED.sel != null) { // add or remove a category; the main type always stays
    const m = ED.moments[ED.sel], k = c.dataset.cat;
    if (k === m.kind) return toast('That’s the main type — pick another type first to change it');
    edSnap();
    const ks = new Set(m.kinds || [m.kind]); ks.add(m.kind);
    if (has(m, k)) ks.delete(k); else ks.add(k);
    m.kinds = [...ks]; drawEditor(); saveMoments(); return;
  }
  const a = e.target.closest('[data-ia]'); if (a) edAction(a.dataset.ia);
});
function markMoment() {
  const t = edV().currentTime || 0, btn = $('#ed-add');
  if (ED.rec == null) {                  // 1st press: the moment starts here
    ED.rec = t; btn.classList.add('recording'); btn.textContent = '■ Stop moment';
    if (edV().paused) edV().play();
    drawEditor(); return;
  }
  edSnap();
  let a = Math.min(ED.rec, t), b = Math.max(ED.rec, t);   // 2nd press: it ends here
  if (b - a < 1) b = Math.min(edDur(), a + 1);
  ED.rec = null; btn.classList.remove('recording'); btn.textContent = '● Start moment';
  const id = Math.random().toString(16).slice(2, 12);
  ED.moments.push({ id, title: 'My moment', kind: 'manual', kinds: ['manual'], score: null, tags: [],
    vs: a, ve: b, vk: (a + b) / 2, game_time: null, picked: true });
  ED.moments.sort((x, y) => x.vs - y.vs);
  ED.sel = ED.moments.findIndex(m => m.id === id);
  edV().pause(); drawEditor(); saveMoments(); toast(`Moment saved (${(b - a).toFixed(1)} s) — rename it below`);
  setTimeout(() => { const n = $('#ed-name'); if (n) { n.focus(); n.select(); } }, 50);
}
$('#ed-add').onclick = markMoment;
edV().addEventListener('timeupdate', () => { if (ED && ED.rec != null) drawEditor(); });
function stepMoment(dir) {
  const t = edV().currentTime, list = ED.moments.map((m, i) => [m, i]).filter(([m]) => visible(m));
  const hit = dir > 0 ? list.find(([m]) => m.vs > t + .5) : [...list].reverse().find(([m]) => m.vs < t - 1);
  if (hit) { ED.sel = hit[1]; edV().currentTime = hit[0].vs; drawEditor(); if (ED.zoom > 1) followHead(); }
}
/* keyboard shortcuts: every action can be rebound in Settings → Editor shortcuts */
const ED_ACTIONS = [
  ['play', 'Play / pause', ' '], ['back', 'Back 5 s (hold Shift: 1 s)', 'ArrowLeft'], ['fwd', 'Forward 5 s (hold Shift: 1 s)', 'ArrowRight'],
  ['fprev', 'Previous frame', ','], ['fnext', 'Next frame', '.'], ['mark', 'Start / stop a new moment', 'm'],
  ['next', 'Next moment', 'n'], ['prev', 'Previous moment', 'b'], ['pick', 'Add to / remove from video', 'p'],
  ['in', 'Start the moment at the playhead', 'i'], ['out', 'End the moment at the playhead', 'o'],
  ['split', 'Split the moment at the playhead', 's'], ['loop', 'Loop the moment', 'l'],
  ['del', 'Delete the moment', 'Delete'], ['full', 'Fullscreen', 'f'],
];
function edKeymap() {
  let mine = {};
  try { mine = JSON.parse((typeof S !== 'undefined' && S.editor_keys) || '{}') || {}; } catch (_) { }
  return Object.fromEntries(ED_ACTIONS.map(([a, , d]) => [a, typeof mine[a] === 'string' ? mine[a] : d]));
}
const normKey = k => k.length === 1 ? k.toLowerCase() : k;
const keyName = k => !k ? '—' : ({ ' ': 'Space', ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓' })[k] || (k.length === 1 ? k.toUpperCase() : k);
// tooltips show whatever keys you picked
function edKeyTitles() {
  const km = edKeymap(), k = a => km[a] ? ` (${keyName(km[a])})` : '';
  $('#ed-play').title = 'Play/Pause' + k('play'); $('#ed-back5').title = 'Back 5 s' + k('back'); $('#ed-fwd5').title = 'Forward 5 s' + k('fwd');
  $('#ed-fb').title = 'Previous frame' + k('fprev'); $('#ed-ff').title = 'Next frame' + k('fnext');
  $('#ed-full').title = (edIsFull() ? 'Exit fullscreen' : 'Fullscreen') + k('full');
  $('#ed-add').title = 'Mark where your moment starts, then press again where it ends' + k('mark');
  $('#ed-keys').title = ED_ACTIONS.map(([a, label]) => `${keyName(km[a]).padEnd(7)} ${label}`).join('\n') + '\nCtrl+Z  Undo\n\nClick to change them';
}
$('#ed-keys').onclick = () => settingsAt($('#keys-h'));
document.addEventListener('keydown', e => {
  if (!ED || !$('#editor').classList.contains('on') || e.target.closest('input, textarea') || current >= 0) return;
  const v = edV();
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); if (!edReview()) edUndo(); return; }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.target.closest('select')) return;
  const km = edKeymap(), key = normKey(e.key);
  const act = Object.keys(km).find(a => km[a] === key) || (key === 'Backspace' && !Object.values(km).includes('Backspace') && km.del === 'Delete' ? 'del' : null);
  if (!act) {
    if (e.key === 'Escape' && edIsFull()) edFull(false);
    else if (e.key === 'Escape' && ED.sel != null) { ED.sel = null; ED.loop = false; drawEditor(); }
    return;
  }
  if (edReview()) {  // Review has nothing to edit: N/B jump between what happened
    if (act === 'next' || act === 'prev') { rvStep(act === 'next' ? 1 : -1); return; }
    if (act === 'mark') { ntMark(); return; }  // M marks a part you didn't like
    if (!['play', 'back', 'fwd', 'fprev', 'fnext', 'full'].includes(act)) return;
  }
  if (act === 'play' || act === 'back' || act === 'fwd' || act === 'del') e.preventDefault();
  switch (act) {
    case 'play': v.paused ? v.play() : v.pause(); break;
    case 'back': edSeek(e.shiftKey ? -1 : -5); break;
    case 'fwd': edSeek(e.shiftKey ? 1 : 5); break;
    case 'fprev': v.pause(); edSeek(-FRAME); break;
    case 'fnext': v.pause(); edSeek(FRAME); break;
    case 'mark': markMoment(); break;
    case 'next': stepMoment(1); break;
    case 'prev': stepMoment(-1); break;
    case 'full': edFull(); break;
    default: edAction(act); // pick, in, out, split, loop, del
  }
});

/* fullscreen editor: the app window fills the screen and the stage fills the window */
function edIsFull() { return $('#ed-fs').classList.contains('full'); }
function edFull(on = !edIsFull()) {
  if (on === edIsFull()) return;
  $('#ed-fs').classList.toggle('full', on);
  rvFit();  // Review sizes itself to the window; fullscreen fills the screen instead
  const b = $('#ed-full');
  b.classList.toggle('active', on);
  edKeyTitles();
  const pw = window.pywebview && window.pywebview.api;
  if (pw && pw.fullscreen) pw.fullscreen(on).catch(() => {});
  else if (on && !document.fullscreenElement) document.documentElement.requestFullscreen?.().catch(() => {});
  else if (!on && document.fullscreenElement) document.exitFullscreen().catch(() => {});
  if (ED && ED.zoom > 1) followHead();
}
$('#ed-full').onclick = () => edFull();
document.addEventListener('fullscreenchange', () => { if (!document.fullscreenElement && edIsFull() && !window.pywebview) edFull(false); });
