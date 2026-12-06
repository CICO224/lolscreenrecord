/* CLIPCO — Matches page helpers: play sessions, win-rate & KDA trends, sortable champion table,
   deaths timeline, review notes summary, and jumping into Review at a specific time. */

const SESSION_GAP = 2 * 3600; // games less than 2 hours apart belong to one session
const champSort = { col: 'games', dir: -1 };
let champShowAll = false;

/* ---------- filter helpers ---------- */
function roleOf(g) {
  const me = ((g.board || {}).players || []).find(p => p.me);
  const pos = me && me.position;
  return pos && POS[pos] ? pos : '';
}

function matchDateMin(range, nowMs = Date.now()) {
  if (!range || range === 'all') return 0;
  const d = new Date(nowMs);
  const today = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() / 1000;
  if (range === 'today') return today;
  if (range === 'week') return today - 6 * 86400;
  if (range === 'month') return today - 29 * 86400;
  return 0;
}

/* ---------- play sessions ---------- */
function groupSessions(games) {
  const sessions = [];
  let cur = null;
  for (const g of games) {
    const start = g.started || 0, end = start + (g.game_seconds || 0);
    const prev = cur && cur.games[cur.games.length - 1];
    const gap = prev && prev.started && start ? prev.started - end : Infinity;
    if (!cur || gap > SESSION_GAP) {
      cur = { games: [], wins: 0, losses: 0, started: start, minStart: start, maxEnd: end };
      sessions.push(cur);
    }
    cur.games.push(g);
    if (g.result === 'win') cur.wins++;
    else if (g.result === 'lose') cur.losses++;
    if (start && (!cur.minStart || start < cur.minStart)) cur.minStart = start;
    if (end > cur.maxEnd) cur.maxEnd = end;
  }
  for (const s of sessions) s.span = s.minStart && s.maxEnd > s.minStart ? s.maxEnd - s.minStart : 0;
  return sessions;
}

function formatSpan(sec) {
  const totalMin = Math.round((sec || 0) / 60);
  if (totalMin <= 0) return '';
  const h = Math.floor(totalMin / 60), m = totalMin % 60;
  return h ? (m ? `${h}h ${m}m` : `${h}h`) : `${m}m`;
}

function sessionDayLabel(ts, nowMs = Date.now()) {
  if (!ts) return 'Earlier';
  const d = new Date(ts * 1000), day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const now = new Date(nowMs), today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diff = Math.round((today - day) / 86400000);
  if (diff <= 0) return 'Today';
  if (diff === 1) return 'Yesterday';
  return d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short', ...(d.getFullYear() !== now.getFullYear() ? { year: 'numeric' } : {}) });
}

function sessionHeaderHTML(s) {
  const day = sessionDayLabel(s.started);
  const parts = [];
  if (s.wins + s.losses > 0) parts.push(`<span class="msess-wl"><em class="w">${s.wins}W</em> <em class="l">${s.losses}L</em></span>`);
  else parts.push(`<span>${s.games.length} game${s.games.length === 1 ? '' : 's'}</span>`);
  const dur = formatSpan(s.span);
  if (dur) parts.push(`<span class="msess-dur">${esc(dur)}</span>`);
  return `<div class="msess"><b>${esc(day)}</b>${parts.map(p => `<span class="msess-dot">·</span>${p}`).join('')}</div>`;
}

/* ---------- game stats, trends SVG & sortable champion table ---------- */
function gameStats(g) {
  const me = ((g.board || {}).players || []).find(p => p.me) || {};
  const k = me.k ?? g.kills, d = me.d ?? g.deaths, a = me.a ?? g.assists, cs = me.cs ?? g.cs;
  const mins = g.game_seconds ? g.game_seconds / 60 : 0;
  return {
    k, d, a, cs, mins,
    kda: k != null ? (k + a) / Math.max(1, d) : null,
    res: g.result === 'win' || g.result === 'lose' ? g.result : null,
    champ: g.champion || me.champion || '',
    iconKey: me.champion_id || g.champion_id || g.champion || me.champion || '',
  };
}

// Last N games in chronological order (oldest -> newest): rolling 5-game win rate and per-game KDA
function computeTrends(shown, limit = 20) {
  const list = shown.slice(0, limit).reverse().map(gameStats);
  let maxKda = 5;
  const points = list.map((s, i) => {
    const winSlice = list.slice(Math.max(0, i - 4), i + 1).filter(x => x.res);
    const wr = winSlice.length ? Math.round(winSlice.filter(x => x.res === 'win').length / winSlice.length * 100) : null;
    if (s.kda != null && s.kda > maxKda) maxKda = s.kda;
    return { i, wr, kda: s.kda, champ: s.champ, res: s.res, k: s.k, d: s.d, a: s.a };
  });
  return { points, maxKda };
}

function renderTrendsSvg(shown) {
  const { points, maxKda } = computeTrends(shown, 20);
  if (points.length < 2) return '';
  const W = 220, H = 52, px = 6, py = 6, n = points.length;
  const xAt = i => px + (i / (n - 1)) * (W - px * 2);
  const yWr = v => H - py - (v / 100) * (H - py * 2);
  const yKda = v => H - py - (Math.min(v, maxKda) / maxKda) * (H - py * 2);
  const path = (key, yFn) => {
    let d = '', open = false;
    for (const p of points) {
      if (p[key] == null) { open = false; continue; }
      d += `${open ? 'L' : 'M'}${xAt(p.i).toFixed(1)} ${yFn(p[key]).toFixed(1)} `;
      open = true;
    }
    return d.trim();
  };
  const wrD = path('wr', yWr), kdaD = path('kda', yKda);
  if (!wrD && !kdaD) return '';
  const dots = points.map(p => {
    const tip = [p.champ, p.res === 'win' ? 'Win' : p.res === 'lose' ? 'Loss' : '',
      p.k != null ? `${p.k}/${p.d}/${p.a} (${p.kda.toFixed(1)} KDA)` : '',
      p.wr != null ? `${p.wr}% recent WR` : ''].filter(Boolean).join(' · ');
    const x = xAt(p.i).toFixed(1);
    return (p.wr != null ? `<circle cx="${x}" cy="${yWr(p.wr).toFixed(1)}" r="2.2" fill="var(--blue)"><title>${esc(tip)}</title></circle>` : '')
      + (p.kda != null ? `<circle cx="${x}" cy="${yKda(p.kda).toFixed(1)}" r="2.2" fill="var(--orange)"><title>${esc(tip)}</title></circle>` : '');
  }).join('');
  return `<div class="ms-trend">
    <div class="ms-thead"><span>Last ${n} games</span><span class="leg"><i class="b"></i>Win rate</span><span class="leg"><i class="o"></i>KDA</span></div>
    <svg class="trend-svg" viewBox="0 0 ${W} ${H}" aria-label="Win rate and KDA trend">
      <line x1="${px}" y1="${yWr(50).toFixed(1)}" x2="${W - px}" y2="${yWr(50).toFixed(1)}" stroke="var(--hairline)" stroke-dasharray="3 3"/>
      ${wrD ? `<path d="${wrD}" fill="none" stroke="var(--blue)" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>` : ''}
      ${kdaD ? `<path d="${kdaD}" fill="none" stroke="var(--orange)" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" opacity=".9"/>` : ''}
      ${dots}
    </svg></div>`;
}

function computeChampStats(shown) {
  const map = {};
  for (const g of shown) {
    const s = gameStats(g);
    if (!s.champ) continue;
    const c = map[s.champ] ||= { name: s.champ, iconKey: s.iconKey, games: 0, wins: 0, losses: 0, k: 0, d: 0, a: 0, statN: 0, cs: 0, mins: 0 };
    c.games++;
    if (s.res === 'win') c.wins++;
    else if (s.res === 'lose') c.losses++;
    if (s.k != null) { c.k += s.k; c.d += s.d; c.a += s.a; c.statN++; }
    if (s.cs != null && s.mins > 0) { c.cs += s.cs; c.mins += s.mins; }
  }
  return Object.values(map).map(c => ({
    ...c,
    wr: c.wins + c.losses ? (c.wins / (c.wins + c.losses)) * 100 : null,
    kda: c.statN ? (c.k + c.a) / Math.max(1, c.d) : null,
    csMin: c.mins > 0 ? c.cs / c.mins : null,
  }));
}

function sortChampStats(rows, col = champSort.col, dir = champSort.dir) {
  return [...rows].sort((a, b) => {
    const av = a[col], bv = b[col];
    if (av == null && bv == null) return 0;
    if (av == null) return 1;
    if (bv == null) return -1;
    const cmp = typeof av === 'string' ? av.localeCompare(bv) : av - bv;
    return cmp !== 0 ? cmp * dir : (b.games - a.games) || ((b.wr ?? -1) - (a.wr ?? -1));
  });
}

function renderChampTable(shown) {
  const rows = sortChampStats(computeChampStats(shown));
  if (!rows.length) return '';
  const visible = champShowAll ? rows : rows.slice(0, 5);
  const th = (col, label, num) => `<th class="${num ? 'num' : ''} ${champSort.col === col ? 'on' : ''}" data-csort="${col}">${label}${champSort.col === col ? (champSort.dir < 0 ? ' ▾' : ' ▴') : ''}</th>`;
  const body = visible.map(c => {
    const wrCls = c.wr == null ? '' : c.wr >= 50 ? 'good' : 'bad';
    const kdaCls = c.kda == null ? '' : c.kda >= 5 ? 'great' : c.kda >= 3 ? 'good' : '';
    const avg = c.statN ? `${(c.k / c.statN).toFixed(1)} / ${(c.d / c.statN).toFixed(1)} / ${(c.a / c.statN).toFixed(1)}` : '';
    return `<tr class="${MF.champ === c.name ? 'active' : ''}">
      <td><button class="ct-ch" data-cfilt="${esc(c.name)}" title="${MF.champ === c.name ? 'Clear champion filter' : 'Filter by ' + esc(c.name)}"><i ${bg(dd('champion', c.iconKey))}></i><b>${esc(c.name)}</b></button></td>
      <td class="num">${c.games}</td>
      <td class="num"><b class="${wrCls}">${c.wr != null ? Math.round(c.wr) + '%' : '—'}</b>${c.wins + c.losses ? `<small>${c.wins}W ${c.losses}L</small>` : ''}</td>
      <td class="num"><b class="${kdaCls}">${c.kda != null ? c.kda.toFixed(2) + ':1' : '—'}</b>${avg ? `<small>${avg}</small>` : ''}</td>
      <td class="num">${c.csMin != null ? c.csMin.toFixed(1) : '—'}</td>
    </tr>`;
  }).join('');
  return `<div class="ms-ctable-wrap"><table class="ctable"><thead><tr>
      ${th('name', 'Champion', false)}${th('games', 'Games', true)}${th('wr', 'Win rate', true)}${th('kda', 'KDA', true)}${th('csMin', 'CS / min', true)}
    </tr></thead><tbody>${body}</tbody></table>
    ${rows.length > 5 ? `<button class="ctable-more" data-cmore="1">${champShowAll ? 'Show top 5' : `Show all (${rows.length})`}</button>` : ''}</div>`;
}

function renderMatchSummary(shown) {
  const el = $('#msum');
  if (!shown.length) { el.style.display = 'none'; return; }
  const stats = shown.map(gameStats);
  const w = stats.filter(s => s.res === 'win').length, l = stats.filter(s => s.res === 'lose').length;
  const wr = w + l ? Math.round(w / (w + l) * 100) : null;
  const withKda = stats.filter(s => s.k != null);
  const tot = withKda.reduce((t, s) => [t[0] + s.k, t[1] + s.d, t[2] + s.a], [0, 0, 0]);
  const avg = i => withKda.length ? (tot[i] / withKda.length).toFixed(1) : '—';
  const ratio = withKda.length ? ((tot[0] + tot[2]) / Math.max(1, tot[1])).toFixed(2) : null;
  el.style.display = '';
  el.innerHTML = `<div class="ms-top">
      <div class="ring" style="--p:${wr ?? 0}"><span>${wr != null ? wr + '%' : '—'}</span></div>
      <div class="ms-main"><small>${shown.length} game${shown.length === 1 ? '' : 's'} · ${w}W ${l}L</small>
        <b>${avg(0)} / <em>${avg(1)}</em> / ${avg(2)}</b><small class="${ratio >= 3 ? 'good' : ''}">${ratio != null ? ratio + ':1 KDA' : 'No stats yet'}</small></div>
      ${renderTrendsSvg(shown)}
    </div>${renderChampTable(shown)}`;
}

/* ---------- deaths timeline & review notes ---------- */
function extractDeaths(g) {
  if (!Array.isArray(g.dead) || !g.dead.length) return [];
  const baseClock = g.clock0 != null ? g.clock0 : (g.started || 0);
  const baseVideo = g.video_t0 != null ? g.video_t0 : (g.started || 0);
  return g.dead.map(d => {
    const start = Array.isArray(d) ? d[0] : d;
    const end = Array.isArray(d) ? d[1] : null;
    if (!isFinite(start)) return null;
    return {
      gt: Math.max(0, start - baseClock),
      vt: g.video ? Math.max(0, start - baseVideo - 6) : null,
      dur: end != null && end > start ? Math.round(end - start) : null,
    };
  }).filter(Boolean).sort((a, b) => a.gt - b.gt);
}

function renderDeathsTimeline(g) {
  const deaths = extractDeaths(g);
  if (!deaths.length) return `<div class="deaths-box"><span class="deaths-lbl">${KICON('death')}Deaths</span><span class="deaths-none">No deaths</span></div>`;
  const chips = deaths.map(d => {
    const durTxt = d.dur ? `Dead ${d.dur}s · ` : '';
    return d.vt != null
      ? `<button class="death-chip" data-rjump="${esc(g.key)}" data-rt="${d.vt.toFixed(2)}" title="${durTxt}Jump to ${mmss(d.gt)} (−6 s) in Review">${mmss(d.gt)}</button>`
      : `<span class="death-chip static" title="${durTxt}No recording for this match">${mmss(d.gt)}</span>`;
  }).join('');
  return `<div class="deaths-box"><span class="deaths-lbl">${KICON('death')}Deaths (${deaths.length})</span><div class="deaths-list">${chips}</div></div>`;
}

function formatNotesSummary(ns) {
  if (!ns) return '';
  const parts = [];
  if (ns.mistakes > 0) parts.push(`${ns.mistakes} mistake${ns.mistakes === 1 ? '' : 's'} marked`);
  if (ns.good > 0) parts.push(`${ns.good} good play${ns.good === 1 ? '' : 's'}`);
  if (ns.drawings > 0) parts.push(`${ns.drawings} drawing${ns.drawings === 1 ? '' : 's'}`);
  return parts.join(' · ');
}

/* ---------- open Review at a specific video timestamp ---------- */
let rvSeekToken = 0;
function openReviewAt(key, videoSec, opts = {}) {
  const from = opts.from || 'matches';
  openReview(key, from);
  if (from === 'matches' && $('#ed-back')) $('#ed-back').textContent = '‹ Matches';
  if (videoSec == null || !isFinite(videoSec) || typeof edV !== 'function') return;
  const v = edV(), token = ++rvSeekToken;
  const seek = () => {
    if (token !== rvSeekToken || !ED || !ED.game || ED.game.key !== key) return;
    const dur = isFinite(v.duration) && v.duration > 0 ? v.duration : Infinity;
    v.currentTime = Math.max(0, Math.min(dur, videoSec));
    if (typeof edTick === 'function') edTick();
    if (typeof rvMarkNow === 'function') rvMarkNow(true);
    if (opts.play) v.play();
  };
  if (v.readyState >= 1) seek();
  else v.addEventListener('loadedmetadata', seek, { once: true });
}

/* ---------- event handlers for trends, champion table, clips & review jumps ---------- */
document.addEventListener('click', e => {
  const sort = e.target.closest('[data-csort]');
  if (sort) {
    const col = sort.dataset.csort;
    if (champSort.col === col) champSort.dir *= -1;
    else { champSort.col = col; champSort.dir = col === 'name' ? 1 : -1; }
    renderMatchSummary(gamesCache.filter(isMatch).filter(matchVisible));
    return;
  }
  if (e.target.closest('[data-cmore]')) {
    champShowAll = !champShowAll;
    renderMatchSummary(gamesCache.filter(isMatch).filter(matchVisible));
    return;
  }
  const cfilt = e.target.closest('[data-cfilt]');
  if (cfilt) {
    MF.champ = MF.champ === cfilt.dataset.cfilt ? '' : cfilt.dataset.cfilt;
    loadMatches(false);
    return;
  }
  const clipBtn = e.target.closest('[data-mclip]');
  if (clipBtn) { e.stopPropagation(); openViewer(+clipBtn.dataset.mclip); return; }
  const fullBtn = e.target.closest('[data-playfull]');
  if (fullBtn) { e.stopPropagation(); openViewer(+fullBtn.dataset.playfull); return; }
  const revBtn = e.target.closest('[data-mrev]');
  if (revBtn) { e.stopPropagation(); openReviewAt(revBtn.dataset.mrev, null, { from: 'matches' }); return; }
  const jumpBtn = e.target.closest('[data-rjump]');
  if (jumpBtn) {
    e.stopPropagation();
    openReviewAt(jumpBtn.dataset.rjump, +jumpBtn.dataset.rt, { from: 'matches', play: !jumpBtn.dataset.rpause });
    return;
  }
  const moreBtn = e.target.closest('[data-mmore]');
  if (moreBtn) {
    e.stopPropagation();
    const row = moreBtn.closest('.mrow'), key = moreBtn.dataset.mmore;
    if (row && !row.classList.contains('open')) {
      collapseMatches(row); row.classList.add('open'); row.nextElementSibling.style.display = ''; openMatches.add(key);
    }
    const strip = row && row.nextElementSibling && row.nextElementSibling.querySelector('.strip');
    if (strip) strip.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  }
});
