/* CLIPCO — the game's kills, deaths, assists, teamfights and objectives: markers along the editor's
   timeline (hover one for a still of that moment), and Review, the editor without the editing:
   the video, the markers and a list of what happened, to jump straight to it. */

const OBJ_NAMES = { dragon: 'Dragon', baron: 'Baron', herald: 'Rift Herald', grubs: 'Void Grubs', atakhan: 'Atakhan', tower: 'Tower', inhib: 'Inhibitor' };
const OBJ_GLYPH = { dragon: 'D', baron: 'B', herald: 'H', grubs: 'G', atakhan: 'A', tower: 'T', inhib: 'I' };
const RV_FILTERS = [['all', 'All'], ['fight', 'Teamfights'], ['kill', 'Kills'], ['death', 'Deaths'], ['assist', 'Assists'], ['objective', 'Objectives'], ['note', 'Your notes']];
const RV_LEAD = { kill: 4, assist: 4, death: 6, objective: 4, fight: 3, other: 3, escape: 4, note: 0 }; // jump a little before it happens
let RV = null; // { key, items, src, approx, filter }
const edReview = () => $('#editor').classList.contains('review');

async function rvLoad() {
  if (!ED) return;
  const key = ED.game.key;
  RV = { key, items: [], src: null, filter: (RV && RV.filter) || 'all', loading: true };
  rvDraw();
  let r = {};
  try { r = await api.get('/api/review?game=' + encodeURIComponent(key)); } catch (_) { }
  if (!ED || ED.game.key !== key) return;
  RV = { ...rvBuild(r || {}), key, filter: RV.filter };
  rvDraw();
  ntLoad(key, (r || {}).notes, RV.off);  // your marks and drawings join the list
}

// game time -> time in the full-game video
function rvOffset(r) {
  if (r.clock0 != null) return { off: r.clock0 - ED.t0 };
  const d = (ED.game.moments || []).filter(m => m.game_time != null && m.kind !== 'manual')
    .map(m => (m.key ?? m.start) - m.game_time - ED.t0).sort((a, b) => a - b);
  if (d.length) return { off: d[d.length >> 1] };
  return { off: (ED.game.started || ED.t0) - ED.t0, approx: true }; // the recording starts about when the game does
}

function rvBuild(r) {
  const items = [], me = r.me_team, events = r.events || [];
  let approx = false, src = r.source, off = null;
  if (events.length) {
    const o = rvOffset(r); approx = !!o.approx; off = o.off;
    for (const e of events) {
      const v = e.t + o.off, ally = me ? e.team === me : null;
      if (v < 0) continue;
      if (e.type === 'kill') {
        const cat = e.me || 'other', helpers = (e.assists || []).filter(a => a && !(e.me && a === ED.game.champion));
        const text = e.me === 'kill' ? `You killed ${e.victim}` : e.me === 'death' ? `${e.killer === 'Minion' || e.killer === 'Turret' ? `A ${e.killer.toLowerCase()}` : e.killer} killed you`
          : e.me === 'assist' ? `You helped kill ${e.victim}` : `${e.killer} killed ${e.victim}`;
        items.push({ v, gt: e.t, cat, ally: e.me === 'death' ? false : e.me ? true : ally, champ: e.me === 'death' ? e.killer : e.victim, text,
          sub: helpers.length ? 'with ' + helpers.join(', ') : '', kill: true, team: e.team });
      } else {
        const name = e.type === 'dragon' && e.sub ? `${e.sub} Dragon` : OBJ_NAMES[e.type] || 'Objective';
        const building = e.type === 'tower' || e.type === 'inhib';
        const text = building
          ? (ally == null ? `${name} destroyed` : ally ? `Your team took an enemy ${name.toLowerCase()}` : `You lost a ${name.toLowerCase()}`)
          : e.me === 'kill' ? `You ${e.stolen ? 'stole' : 'took'} ${name}` : `${ally == null ? (e.killer || 'A team') : ally ? 'Your team' : 'The enemy'} ${e.stolen ? 'stole' : 'took'} ${name}`;
        items.push({ v, gt: e.t, cat: 'objective', ally, obj: e.type, mine: e.me === 'kill', text, sub: e.stolen ? 'Stolen!' : '' });
      }
    }
    // teamfights: three or more champion kills, none more than 15 s apart
    const kills = items.filter(i => i.kill).sort((a, b) => a.v - b.v);
    let run = [];
    const flush = () => {
      if (run.length >= 3) {
        const ours = me ? run.filter(k => k.team === me).length : 0, theirs = run.length - ours;
        const text = !me ? `Teamfight · ${run.length} kills` : ours > theirs ? `Teamfight won ${ours}–${theirs}` : ours < theirs ? `Teamfight lost ${ours}–${theirs}` : `Teamfight traded ${ours}–${theirs}`;
        const you = run.filter(k => k.cat !== 'other').map(k => k.cat);
        items.push({ v: run[0].v, end: run[run.length - 1].v, gt: run[0].gt, cat: 'fight', text, ally: me ? ours >= theirs : null,
          sub: you.length ? [you.filter(c => c === 'kill').length && `${you.filter(c => c === 'kill').length} kill${you.filter(c => c === 'kill').length > 1 ? 's' : ''}`,
            you.filter(c => c === 'assist').length && `${you.filter(c => c === 'assist').length} assist${you.filter(c => c === 'assist').length > 1 ? 's' : ''}`,
            you.includes('death') && 'you died'].filter(Boolean).join(', ').replace(/^./, c => c.toUpperCase()) : 'You weren’t in it' });
      }
      run = [];
    };
    for (const k of kills) { if (run.length && k.v - run[run.length - 1].v > 15) flush(); run.push(k); }
    flush();
  } else {
    // recorded before CLIPCO kept every kill and objective: the moments it found
    src = src || 'moments';
    for (const m of ED.moments) {
      if (m.kind === 'manual') continue;
      const cat = ['kill', 'death', 'assist', 'objective', 'fight', 'escape'].includes(m.kind) ? m.kind : 'other';
      items.push({ v: m.vk, end: cat === 'fight' ? m.ve : undefined, gt: m.game_time, cat, text: m.title, moment: true,
        ally: cat === 'death' ? false : true, mine: true });
    }
  }
  items.sort((a, b) => a.v - b.v || (a.cat === 'fight' ? -1 : 1));
  return { items, src, approx, off, fallback: !events.length };
}

const rvShown = () => !RV ? [] : RV.items.filter(i => RV.filter === 'all' || i.cat === RV.filter);
const rvMine = i => i.cat === 'kill' || i.cat === 'death' || i.cat === 'assist';
const rvRing = i => i.cat === 'note' ? (i.note.kind === 'draw' ? 'var(--yellow)' : i.note.kind === 'good' ? 'var(--green)' : 'var(--red)') : i.cat === 'kill' ? 'var(--green)' : i.cat === 'death' ? 'var(--red)' : i.cat === 'assist' ? 'var(--blue)'
  : i.cat === 'fight' ? 'var(--orange)' : i.ally === false ? 'var(--red)' : i.ally ? 'var(--blue)' : 'var(--graphite)';
function rvIcon(i, big) {
  if (i.cat === 'note') return `<svg class="i nt-ic"><use href="#i-${i.note.kind === 'draw' ? 'edit' : 'flag'}"/></svg>`;
  if (i.champ && !i.moment) return `<img src="${dd('champion', i.champ)}" alt="" loading="lazy" onerror="this.style.visibility='hidden'">`;
  if (i.cat === 'objective' && i.obj) return `<span class="glyph">${OBJ_GLYPH[i.obj]}</span>`;
  return KICON(i.cat === 'other' ? 'kill' : i.cat);
}

/* ---------- the strip of markers along the timeline ---------- */
function rvStrip() {
  const strip = $('#ed-evs'); if (!strip) return;
  if (!ED || !RV || !RV.items.length) { strip.innerHTML = ''; strip.classList.toggle('empty', true); return; }
  strip.classList.remove('empty');
  const dur = edDur(), pxPerSec = $('#ed-scroll').clientWidth * ED.zoom / dur, pct = v => Math.min(100, v / dur * 100);
  // in Review, the category you picked in the list is all the timeline shows too
  const f = edReview() && RV.filter !== 'all' ? RV.filter : null, ok = it => !f || it.cat === f;
  let html = '';
  RV.items.forEach((it, i) => {
    if (it.cat === 'fight' && ok(it)) html += `<div class="evfight" style="left:${pct(it.v - 2)}%;width:${Math.max(.3, pct(it.end + 2) - pct(it.v - 2))}%" data-ev="${i}"></div>`;
  });
  // your notes: a band over each part you marked, a pencil where you drew
  RV.items.forEach((it, i) => {
    if (it.cat !== 'note' || !ok(it)) return;
    if (it.end != null) html += `<div class="evnote ${it.note.kind}" style="left:${pct(it.v)}%;width:${Math.max(.3, pct(it.end) - pct(it.v))}%" data-ev="${i}"></div>`;
    else html += `<b class="evobj evdraw" data-ev="${i}" style="left:${pct(it.v)}%"><svg class="i"><use href="#i-edit"/></svg></b>`;
  });
  // your kills, deaths and assists: portraits, in two rows so close ones don't cover each other
  const ends = [-1e9, -1e9], SZ = 24;
  RV.items.forEach((it, i) => {
    if (!ok(it) || (!rvMine(it) && !(it.mine && it.cat === 'objective' && it.moment))) return;
    const x = it.v * pxPerSec;
    let row = ends.findIndex(e => e <= x - SZ / 2 - 2); if (row < 0) row = ends[0] <= ends[1] ? 0 : 1;
    ends[row] = x + SZ / 2;
    html += `<button class="evm ${it.cat}" data-ev="${i}" style="left:${pct(it.v)}%;top:${3 + row * 22}px;--c:${rvRing(it)}">${rvIcon(it)}</button>`;
  });
  // everyone else's kills (dots) and objectives (small team-colored tags) underneath
  RV.items.forEach((it, i) => {
    if (!ok(it)) return;
    if (it.cat === 'other') html += `<i class="evdot ${it.ally === false ? 'enemy' : it.ally ? 'ally' : ''}" data-ev="${i}" style="left:${pct(it.v)}%"></i>`;
    else if (it.cat === 'objective' && !it.moment) html += `<b class="evobj ${it.ally === false ? 'enemy' : it.ally ? 'ally' : ''} ${it.mine ? 'mine' : ''}" data-ev="${i}" style="left:${pct(it.v)}%">${OBJ_GLYPH[it.obj] || '•'}</b>`;
    else if (it.moment && !rvMine(it) && it.cat !== 'fight') html += `<button class="evm sm ${it.cat}" data-ev="${i}" style="left:${pct(it.v)}%;top:5px;--c:${rvRing(it)}">${rvIcon(it)}</button>`;
  });
  strip.innerHTML = html;
}

/* hover a marker, or anywhere along the ruler: a still of that moment and what happened */
const evTip = (() => { const d = document.createElement('div'); d.id = 'ev-tip'; d.innerHTML = '<div class="img"><img alt=""></div><b></b><small></small>'; document.body.appendChild(d); return d; })();
let tipT = null, tipFrame = -1;
function rvTip(x, y, v, it) {
  if (!ED) return;
  const f = it ? Math.floor(Math.max(0, it.v - 1)) : Math.round(v / 2) * 2; // along the ruler: a still every 2 s
  evTip.querySelector('b').textContent = it ? it.text : mmss(v);
  evTip.querySelector('small').textContent = it ? [it.gt != null ? mmss(it.gt) + ' in game' : mmss(it.v), it.sub].filter(Boolean).join(' · ') : '';
  evTip.classList.toggle('plain', !it);
  if (f !== tipFrame) {
    clearTimeout(tipT); evTip.classList.add('loading');
    tipT = setTimeout(() => { tipFrame = f; const img = evTip.querySelector('img'); img.onload = () => evTip.classList.remove('loading'); img.src = `/frame/${encodeURIComponent(ED.game.key)}/${f}.jpg`; }, it ? 0 : 140);
  }
  evTip.classList.add('on');
  const w = evTip.offsetWidth, h = evTip.offsetHeight;
  evTip.style.left = Math.max(8, Math.min(innerWidth - w - 8, x - w / 2)) + 'px';
  evTip.style.top = Math.max(8, y - h - 14) + 'px';
}
const rvTipOff = () => { evTip.classList.remove('on'); clearTimeout(tipT); };
document.addEventListener('pointermove', e => { if (evTip.classList.contains('on') && !e.target.closest('#ed-inner')) rvTipOff(); }, { passive: true });
$('#ed-inner').addEventListener('pointermove', e => {
  if (!ED || e.buttons) return rvTipOff();
  const m = e.target.closest('[data-ev]'), r = $('#ed-inner').getBoundingClientRect();
  if (m && RV && RV.items[+m.dataset.ev]) { const b = m.getBoundingClientRect(); return rvTip(b.left + b.width / 2, r.top, 0, RV.items[+m.dataset.ev]); }
  if (e.target.closest('#ed-ruler, #ed-evs')) return rvTip(e.clientX, r.top, timeAt(e.clientX));
  rvTipOff();
});
$('#ed-inner').addEventListener('pointerleave', rvTipOff);
$('#ed-inner').addEventListener('pointerdown', rvTipOff, true);
$('#ed-inner').addEventListener('click', e => {
  const m = e.target.closest('#ed-evs [data-ev]'); if (!m || !RV) return;
  rvJump(RV.items[+m.dataset.ev], edReview());
});
function rvJump(it, play) {
  if (!it || !ED) return;
  const v = edV(); v.currentTime = Math.max(0, it.v - (RV_LEAD[it.cat] ?? 3));
  RV.cur = it; edTick(); rvMarkNow(true);
  if (ED.zoom > 1) followHead();
  if (play) v.play();
}

/* ---------- Review: the list of what happened ---------- */
function rvDraw() {
  rvStrip();
  if (!RV) return;
  const count = f => RV.items.filter(i => i.cat === f).length;
  $('#rv-filters').innerHTML = RV_FILTERS.filter(([f]) => f === 'all' || count(f)).map(([f, l]) =>
    `<button class="chip ${RV.filter === f ? 'on' : ''}" data-rvf="${f}">${l}${f === 'all' ? '' : `<small>${count(f)}</small>`}</button>`).join('');
  const k = count('kill'), d = count('death'), a = count('assist'), fights = count('fight');
  $('#rv-sum').textContent = RV.loading ? 'Loading…' : !RV.items.length ? '' : RV.fallback ? `${RV.items.length} play${RV.items.length > 1 ? 's' : ''}`
    : `${k} / ${d} / ${a}${fights ? ` · ${fights} teamfight${fights > 1 ? 's' : ''}` : ''}`;
  const list = rvShown();
  $('#rv-list').innerHTML = RV.loading ? '' : list.length ? list.map(it => {
    const i = RV.items.indexOf(it);
    return `<button class="rv-item ${it.cat} ${it.cat === 'other' ? 'dim' : ''}" data-rvi="${i}" style="--c:${rvRing(it)}">
      <span class="t">${mmss(it.gt != null ? it.gt : it.v)}</span>
      <span class="ic ${it.cat === 'objective' && !it.moment ? 'obj' : ''}">${rvIcon(it)}</span>
      <span class="tx"><b>${esc(it.text)}</b>${it.sub ? `<small>${esc(it.sub)}</small>` : ''}</span>${it.cat === 'note' ? `<span class="nt-del" data-ntdel="${esc(it.note.id)}" title="Remove this note">×</span>` : ''}</button>`;
  }).join('') : `<div class="ed-hint" style="padding:16px">${RV.items.length ? 'Nothing like that this game.' : 'No kills or objectives were found for this game.'}</div>`;
  $('#rv-note').innerHTML = RV.fallback && !RV.loading
    ? 'This game was recorded before CLIPCO kept every kill and objective, so you see the plays it found. Open the League client and come back to see the whole game.'
    : RV.approx ? 'Times are from the League client and may be a few seconds off.' : '';
  rvMarkNow(false);
}
$('#rv-filters').onclick = e => { const b = e.target.closest('[data-rvf]'); if (b && RV) { RV.filter = b.dataset.rvf; rvDraw(); } };
$('#rv-list').onclick = e => {
  const del = e.target.closest('[data-ntdel]'); if (del) { e.stopPropagation(); return ntDelete(del.dataset.ntdel); }
  const b = e.target.closest('[data-rvi]'); if (!b || !RV) return;
  const it = RV.items[+b.dataset.rvi];
  rvJump(it, !(it && it.cat === 'note' && it.note.kind === 'draw'));  // a drawing: stop on it
};
// the event you're watching is highlighted in the list (and kept in view while it plays)
function rvMarkNow(scroll) {
  if (!RV || !ED || !edReview()) return;
  const t = edV().currentTime, list = rvShown();
  let now = null;
  for (const it of list) { if (it.v - (RV_LEAD[it.cat] ?? 3) <= t + .3) now = it; else break; }
  if (now && now.end == null && t > now.v + 12 && now !== RV.cur) now = null;
  const i = now ? RV.items.indexOf(now) : -1;
  if (i === RV.nowI && !scroll) return;
  RV.nowI = i;
  $$('#rv-list .rv-item').forEach(b => b.classList.toggle('now', +b.dataset.rvi === i));
  const el = i >= 0 && $(`#rv-list [data-rvi="${i}"]`);
  if (el) { const L = $('#rv-list'), top = el.offsetTop - L.offsetTop; if (top < L.scrollTop || top > L.scrollTop + L.clientHeight - el.offsetHeight) L.scrollTop = top - L.clientHeight / 3; }
}
edV().addEventListener('timeupdate', () => rvMarkNow(false));
function rvStep(dir) {
  const t = edV().currentTime, list = rvShown().filter(i => RV.filter !== 'all' || i.cat !== 'other');
  const at = it => it.v - (RV_LEAD[it.cat] ?? 3);
  const hit = dir > 0 ? list.find(it => at(it) > t + .5) : [...list].reverse().find(it => at(it) < t - 1.5);
  if (hit) rvJump(hit, !edV().paused || dir > 0);
}

/* the list folds away to give the video the room (remembered), and Review fills the window: no empty space under it */
const rvSetOpen = open => {
  $('#editor').classList.toggle('rv-closed', !open);
  try { localStorage.setItem('cicora.rvOpen', open ? '1' : '0'); } catch (_) { }
  requestAnimationFrame(() => { rvFit(); if (ED) drawEditor(); });
};
try { $('#editor').classList.toggle('rv-closed', localStorage.getItem('cicora.rvOpen') === '0'); } catch (_) { }
$('#rv-hide').onclick = () => rvSetOpen(false);
$('#rv-show').onclick = () => rvSetOpen(true);
function rvFit() {
  const fs = $('#ed-fs');
  if (!edReview() || fs.classList.contains('full')) { fs.style.height = ''; return; }
  const top = fs.getBoundingClientRect().top + $('main').scrollTop - $('main').getBoundingClientRect().top;
  fs.style.height = Math.max(420, $('main').clientHeight - top - 16) + 'px';
}
window.addEventListener('resize', () => { clearTimeout(rvFit.t); rvFit.t = setTimeout(() => { rvFit(); if (ED && edReview()) rvStrip(); }, 80); });

/* open a full game straight in Review (from Clips, or the Editor's game cards) */
function openReview(key, from) {
  const g = gamesCache.find(x => x.key === key);
  if (!g || !g.video) return toast('This match has no full-game recording', true);
  openEditor(key);
  if (!ED) return;
  ED.from = from || null;
  if (from === 'library') $('#ed-back').textContent = '‹ Clips';
  edSetView('review');
}
document.addEventListener('click', e => {
  const r = e.target.closest('[data-review]'); if (!r) return;
  e.stopPropagation(); openReview(r.dataset.review);
}, true);
