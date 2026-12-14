/* CLIPCO — Matches page: scoreboards, op.gg-style filters and rows, op.gg profile links,
   keep/discard for "Ask me" mode, and the highlight-reel picker. */

/* ---------- matches ---------- */
let gamesCache = [];
const isMatch = g => !g.edit_of; // clips opened in the editor aren't matches
const POS = { TOP: 'Top', JUNGLE: 'Jungle', MIDDLE: 'Mid', BOTTOM: 'Bot', UTILITY: 'Support', '': '' };
const POS_ORDER = ['TOP', 'JUNGLE', 'MIDDLE', 'BOTTOM', 'UTILITY'];
const dd = (kind, key) => `/ddragon/${kind}/${encodeURIComponent(key).replace(/'/g, '%27')}`;
const bg = url => url ? `style="background-image:url('${url}')"` : '';
function scoreboard(g) {
  const b = g.board; if (!b || !b.players || !b.players.length) return '';
  const mins = Math.max(1, (g.game_seconds || 1200) / 60);
  const myTeam = (b.players.find(p => p.me) || {}).team || 'ORDER';
  const won = g.result === 'win';
  const teams = [myTeam, myTeam === 'ORDER' ? 'CHAOS' : 'ORDER'];
  const rate = p => (p.k + p.a) / Math.max(1, p.d);
  const perf = p => rate(p) * 2 + p.cs / mins * 0.3 + p.wards * 0.03 + p.k * 0.4;
  const hasVision = b.players.some(p => p.wards), hasRunes = b.players.some(p => p.keystone || p.secondary);
  return teams.map((t, idx) => {
    const ps = b.players.filter(p => p.team === t)
      .sort((x, y) => (POS_ORDER.indexOf(x.position) + 9) % 9 - (POS_ORDER.indexOf(y.position) + 9) % 9);
    if (!ps.length) return '';
    const teamWon = idx === 0 ? won : (g.result ? !won : null);
    const tk = ps.reduce((a, p) => a + p.k, 0); // the scoreboard's own totals (exact)
    const best = ps.reduce((m, p) => perf(p) > perf(m) ? p : m, ps[0]);
    const o = b.teams[t] || {};
    const obj = [['Kills', tk], ['Towers', o.towers], ['Inhibs', o.inhibitors], ['Dragons', o.dragons], ['Barons', o.barons],
      ['Heralds', o.heralds], ['Grubs', o.grubs], ['Atakhan', o.atakhan]]
      .filter(([k, v]) => v != null && (v > 0 || ['Kills', 'Towers', 'Dragons', 'Barons'].includes(k)))
      .map(([k, v]) => `<span>${k} <b>${v}</b></span>`).join('');
    const rows = ps.map(p => {
      const r = rate(p), kp = tk ? Math.round((p.k + p.a) / tk * 100) : 0;
      const cls = r >= 5 ? 'great' : r >= 3 ? 'good' : '';
      const slots = p.items.length === 7 ? p.items : [...p.items.slice(0, 6), null]; // [0-5 items, 6 trinket]
      const items = slots.slice(0, 6), trinket = slots[6];
      const badge = p === best && teamWon != null ? `<span class="badge-mvp ${teamWon ? '' : 'ace'}">${teamWon ? 'MVP' : 'ACE'}</span>` : '';
      return `<tr class="${p.me ? 'me' : ''}">
        <td><div class="bc"><div class="ch" ${bg(dd('champion', p.champion_id || p.champion))} title="${esc(p.champion)}"><span>${p.level ?? ''}</span></div>
          <div class="two"><i ${p.spells[0] ? bg(dd('spell', p.spells[0])) : ''}></i><i ${p.spells[1] ? bg(dd('spell', p.spells[1])) : ''}></i></div>
          ${hasRunes ? `<div class="two"><i class="rune" ${p.keystone ? bg(dd('rune', p.keystone)) : ''}></i><i class="rune" ${p.secondary ? bg(dd('rune', p.secondary)) : ''}></i></div>` : ''}</div></td>
        <td class="who-cell"><b>${p.tag && !p.bot ? `<button class="plink" data-opgg="${esc(JSON.stringify([p.name, p.tag, g.region || '']))}" title="Open ${esc(p.name)}#${esc(p.tag)} on op.gg">${esc(p.name)}</button>` : esc(p.name || p.champion)}${p.bot ? ' (bot)' : ''}${badge}</b><small>${esc(p.champion)}${POS[p.position] ? ' · ' + POS[p.position] : ''}</small></td>
        <td class="kda-cell"><b>${p.k} / ${p.d} / ${p.a}</b><small class="${cls}">${p.d ? r.toFixed(2) + ':1' : 'Perfect'} KDA</small></td>
        <td>${kp}%</td>
        <td class="cs-cell">${p.cs}<small>${(p.cs / mins).toFixed(1)}/min</small></td>
        ${hasVision ? `<td>${p.wards}</td>` : ''}
        <td><div class="it">${items.map(i => `<i ${i ? bg(dd('item', i)) : ''}></i>`).join('')}<i class="trinket" ${trinket ? bg(dd('item', trinket)) : ''}></i></div></td>
      </tr>`;
    }).join('');
    const label = teamWon == null ? '' : teamWon ? 'Victory' : 'Defeat';
    return `<div class="team ${teamWon === false ? 'lose' : 'win'}"><div class="team-head"><b>${label}</b>${t === 'ORDER' ? 'Blue side' : 'Red side'}<div class="obj">${obj}</div></div>
      <table class="board"><thead><tr><th>Champion</th><th>Player</th><th>KDA</th><th>KP</th><th>CS</th>${hasVision ? '<th>Vision</th>' : ''}<th>Items</th></tr></thead><tbody>${rows}</tbody></table></div>`;
  }).join('');
}
const openBoards = new Set();
document.addEventListener('click', e => {
  const b = e.target.closest('[data-board]'); if (!b) return;
  const key = b.dataset.board, box = b.nextElementSibling;
  const open = !b.classList.contains('open');
  b.classList.toggle('open', open); box.style.display = open ? '' : 'none';
  if (open) openBoards.add(key); else openBoards.delete(key);
});
function renderLastMatch(games) {
  const g = games[0], el = $('#last-match');
  if (!g || !g.started || Date.now() / 1000 - g.started > 12 * 3600) { el.style.display = 'none'; return; }
  const res = g.result === 'win' ? '<span class="pill win">Victory</span>' : g.result === 'lose' ? '<span class="pill lose">Defeat</span>' : '';
  el.style.display = '';
  el.innerHTML = `<div class="champ" ${g.champion ? bg(dd('champion', g.champion_id || g.champion)) : ''}></div>
    <div class="txt"><div style="display:flex;gap:8px;align-items:center"><b>Last match</b>${res}</div>
      <small>${esc(g.champion || '')}${g.kills != null ? ` · ${g.kills} / ${g.deaths} / ${g.assists}` : ''} · ${g.clips.length} clip${g.clips.length === 1 ? '' : 's'} · ${esc(when(g.started))}</small></div>
    ${g.video ? `<button class="btn" data-editor="${esc(g.key)}">Open editor</button>` : ''}
    ${g.board ? '<button class="btn" id="see-board">View scoreboard</button>' : ''}`;
  const btn = $('#see-board'); if (btn) btn.onclick = () => { matchToOpen = g.key; go('matches'); };
}
// Kill participation (green) and deaths (red) over the game, from 30 s snapshots.
function sparkline(tl) {
  if (!tl || tl.length < 2) return '';
  const W = 160, H = 34, minT = tl[0].t, spanT = Math.max(1, tl[tl.length - 1].t - minT);
  const maxY = Math.max(1, ...tl.map(p => p.k + p.a), ...tl.map(p => p.d));
  const line = f => tl.map((p, i) => `${i ? 'L' : 'M'}${((p.t - minT) / spanT * (W - 2) + 1).toFixed(1)} ${(H - 2 - f(p) / maxY * (H - 4)).toFixed(1)}`).join(' ');
  return `<div class="stat"><small>Kills + assists / deaths</small><svg class="spark" viewBox="0 0 ${W} ${H}">
    <path d="${line(p => p.k + p.a)}" fill="none" stroke="var(--green)" stroke-width="2" stroke-linejoin="round"/>
    <path d="${line(p => p.d)}" fill="none" stroke="var(--red)" stroke-width="2" stroke-linejoin="round"/></svg></div>`;
}
// match filters, op.gg style: queue tabs, role, date range, champion, recording toggle, result
const MF = { group: 'all', champ: '', result: 'all', rec: false, date: 'all', role: '' };
const GROUPS = [['all', 'All'], ['solo', 'Ranked Solo/Duo'], ['flex', 'Ranked Flex'], ['normal', 'Normal'], ['aram', 'ARAM'], ['arena', 'Arena'], ['other', 'Other']];
const groupOf = g => g.queue_group || (g.mode === 'ARAM' ? 'aram' : g.mode === 'CHERRY' ? 'arena' : 'other');
const matchVisible = g => (MF.group === 'all' || groupOf(g) === MF.group)
  && (!MF.champ || g.champion === MF.champ)
  && (MF.result === 'all' || g.result === MF.result)
  && (!MF.rec || !!g.video)
  && (MF.date === 'all' || (g.started || 0) >= matchDateMin(MF.date))
  && (!MF.role || roleOf(g) === MF.role);
function renderMatchFilters(all) {
  const count = k => k === 'all' ? all.length : all.filter(g => groupOf(g) === k).length;
  if (MF.group !== 'all' && !count(MF.group)) MF.group = 'all';
  const champs = [...new Set(all.map(g => g.champion).filter(Boolean))].sort();
  if (MF.champ && !champs.includes(MF.champ)) MF.champ = '';
  const roles = POS_ORDER.filter(r => all.some(g => roleOf(g) === r));
  if (MF.role && !roles.includes(MF.role)) MF.role = '';
  $('#mfilters').innerHTML = `<div class="chips qtabs">${GROUPS.filter(([k]) => k === 'all' || count(k)).map(([k, l]) =>
      `<button class="chip ${MF.group === k ? 'on' : ''}" data-mg="${k}">${l}<span class="n">${count(k)}</span></button>`).join('')}</div>
    <span class="spacer"></span>
    ${roles.length ? `<select class="pop" id="mf-role" title="Role"><option value="">All roles</option>${roles.map(r => `<option value="${r}" ${MF.role === r ? 'selected' : ''}>${POS[r]}</option>`).join('')}</select>` : ''}
    <select class="pop" id="mf-date" title="Date range">${[['all', 'All time'], ['today', 'Today'], ['week', 'This week'], ['month', 'This month']]
      .map(([k, l]) => `<option value="${k}" ${MF.date === k ? 'selected' : ''}>${l}</option>`).join('')}</select>
    <select class="pop" id="mf-champ" title="Champion"><option value="">All champions</option>${champs.map(c => `<option ${MF.champ === c ? 'selected' : ''}>${esc(c)}</option>`).join('')}</select>
    <button class="chip mf-tog ${MF.rec ? 'on' : ''}" data-mrec="1" title="Show only matches with a full-game recording">${I('i-cam')}Has recording</button>
    <div class="chips" id="mf-result">${[['all', 'All'], ['win', 'Wins'], ['lose', 'Losses']].map(([k, l]) => `<button class="chip ${MF.result === k ? 'on' : ''}" data-mr="${k}">${l}</button>`).join('')}</div>`;
  renderMatchSummary(all.filter(matchVisible));
}
document.addEventListener('click', e => {
  const t = e.target.closest('[data-mg], [data-mr], [data-mrec]'); if (!t) return;
  if (t.dataset.mg) MF.group = t.dataset.mg;
  else if (t.dataset.mr) MF.result = t.dataset.mr;
  else MF.rec = !MF.rec;
  loadMatches(false);
});
document.addEventListener('change', e => {
  if (e.target.id === 'mf-champ') { MF.champ = e.target.value; loadMatches(false); }
  else if (e.target.id === 'mf-date') { MF.date = e.target.value; loadMatches(false); }
  else if (e.target.id === 'mf-role') { MF.role = e.target.value; loadMatches(false); }
});
const queueLabel = g => g.queue_name || modeName(g);
const MODES = { CLASSIC: "Summoner's Rift", ARAM: 'ARAM', CHERRY: 'Arena', URF: 'URF', ARURF: 'ARURF',
  ONEFORALL: 'One for All', NEXUSBLITZ: 'Nexus Blitz', ULTBOOK: 'Ultimate Spellbook', PRACTICETOOL: 'Practice Tool', TUTORIAL: 'Tutorial' };
function modeName(g) {
  if (g.mode) return MODES[g.mode] || g.mode.charAt(0) + g.mode.slice(1).toLowerCase();
  const ps = (g.board || {}).players || [];
  if (ps.length && ps.every(p => !p.position || p.position === 'NONE')) return 'ARAM';
  return ps.length ? "Summoner's Rift" : 'Match';
}
const openMatches = new Set();
let matchToOpen = null; // "View scoreboard" on Now opens that match
function collapseMatches(except) {
  $$('#match-list .mrow.open').forEach(r => { if (r === except) return; r.classList.remove('open'); r.nextElementSibling.style.display = 'none'; });
  openMatches.clear();
}
document.addEventListener('click', e => {
  if (!$('#matches').classList.contains('on')) return;
  const row = e.target.closest('#match-list .mrow');
  // a click on a row (not on a player link or button inside it) opens it and closes the rest
  if (row && (e.target.closest('[data-match]') || !e.target.closest('button, a, input, select'))) {
    const key = row.querySelector('[data-match]').dataset.match, open = !row.classList.contains('open');
    collapseMatches(row);
    row.classList.toggle('open', open); row.nextElementSibling.style.display = open ? '' : 'none';
    if (open) openMatches.add(key);
    return;
  }
  // a click anywhere outside the open match closes it (menus, dialogs and the clip player don't count)
  if (!e.target.closest('#match-list .mdetail, .ctx, .sheet, #viewer, #askbox, .menu, #toast')) collapseMatches();
});
async function loadMatches(refreshClips = true) {
  if (refreshClips) {
    const rawClips = await api.get('/api/clips');
    clips = typeof filterPendingDeletes === 'function' ? filterPendingDeletes(rawClips) : rawClips;
  }
  const all = (gamesCache = await api.get('/api/games')).filter(isMatch);
  renderLastMatch(all); renderMatchFilters(all);
  const games = all.filter(matchVisible);
  if (matchToOpen) { openMatches.clear(); openMatches.add(matchToOpen); matchToOpen = null; }
  const index = Object.fromEntries(clips.map((c, i) => [c.id, i]));
  const renderRow = g => {
    const ps = (g.board || {}).players || [];
    const me = ps.find(p => p.me) || {};
    const result = g.result === 'win' ? 'win' : g.result === 'lose' ? 'lose' : 'unknown';
    const mins = Math.max(1, (g.game_seconds || 0) / 60);
    const k = me.k ?? g.kills, d = me.d ?? g.deaths, a = me.a ?? g.assists, cs = me.cs ?? g.cs;
    const ratio = k != null ? (k + a) / Math.max(1, d) : null;
    const cls = ratio >= 5 ? 'great' : ratio >= 3 ? 'good' : '';
    const teamKills = me.team ? ps.filter(p => p.team === me.team).reduce((t, p) => t + p.k, 0) : 0;
    const kp = teamKills ? Math.round((k + a) / teamKills * 100) : null;
    const slots = me.items && me.items.length === 7 ? me.items : [...(g.items || []).map(i => i.id).slice(0, 6), null];
    while (slots.length < 7) slots.splice(slots.length - 1, 0, null);
    const champ = me.champion_id || g.champion_id || me.champion || g.champion;
    const vision = ps.some(p => p.wards) ? (me.wards ?? g.wards) : null;
    const teams = ['ORDER', 'CHAOS'].map(t => ps.filter(p => p.team === t));
    const ten = ps.length ? `<div class="ten">${[0, 1, 2, 3, 4].map(i => teams.map(tp => tp[i] ? `<div class="${tp[i].me ? 'me' : ''}" title="${esc(tp[i].name)} · ${esc(tp[i].champion)}"><i ${bg(dd('champion', tp[i].champion_id || tp[i].champion))}></i>${tp[i].tag && !tp[i].bot ? `<button class="plink" data-opgg="${esc(JSON.stringify([tp[i].name, tp[i].tag, g.region || '']))}">${esc(tp[i].name)}</button>` : `<span>${esc(tp[i].name || tp[i].champion)}</span>`}</div>` : '<div></div>').join('')).join('')}</div>` : '<div></div>';
    const gameClips = (g.clips || []).filter(id => id in index);
    const strip = gameClips.map(id => card(clips[index[id]], index[id])).join('');
    const rowClips = gameClips.map(id => [clips[index[id]], index[id]]).filter(([c]) => c.kind !== 'game');
    const fullIdx = g.video && g.video in index ? index[g.video] : clips.findIndex(c => c.kind === 'game' && c.game === g.key);
    const reelable = gameClips.filter(id => !['reel', 'game'].includes(clips[index[id]].kind));
    const notesTxt = formatNotesSummary(g.notes_summary);
    const thumbs = rowClips.slice(0, 5).map(([c, idx]) =>
      `<button class="mthumb" data-mclip="${idx}" ${thumbStyle(c)} title="${esc([clipName(c), c.game_time != null ? 'at ' + mmss(c.game_time) : ''].filter(Boolean).join(' · '))}"><span class="mp">${I('i-play')}</span></button>`).join('')
      + (rowClips.length > 5 ? `<button class="mthumb-more" data-mmore="${esc(g.key)}" title="Show all ${rowClips.length} clips">+${rowClips.length - 5}</button>` : '');
    const notesEl = notesTxt ? (g.video
      ? `<button class="mnotes" data-rjump="${esc(g.key)}" data-rt="${g.notes_summary.first ?? 0}" data-rpause="1" title="Open Review at your first note">${I('i-flag')}<span>${esc(notesTxt)}</span></button>`
      : `<span class="mnotes static">${I('i-flag')}<span>${esc(notesTxt)}</span></span>`) : '';
    const hasMedia = rowClips.length || g.video || fullIdx >= 0 || notesTxt;
    const mediaBar = hasMedia ? `<div class="mrow-media">${thumbs ? `<div class="mthumbs">${thumbs}</div>` : ''}${notesEl}<span class="spacer"></span>
      ${g.video ? `<button class="btn sm" data-mrev="${esc(g.key)}" title="Watch this game in Review">${I('i-play')}Review</button>` : ''}
      ${fullIdx >= 0 ? `<button class="btn sm" data-playfull="${fullIdx}" title="Play the full-game recording">${I('i-film')}Play full game</button>` : ''}</div>` : '';
    const open = openMatches.has(g.key);
    const stats = [
      g.level && ['Level', g.level], ratio != null && ['KDA', ratio.toFixed(2)],
      cs != null && g.game_seconds && ['CS / min', (cs / mins).toFixed(1)], vision != null && ['Vision', vision]]
      .filter(Boolean).map(([l, v]) => `<div class="stat"><small>${l}</small><b>${esc(v)}</b></div>`).join('');
    return `<div class="mrow ${result} ${open ? 'open' : ''} ${hasMedia ? 'has-media' : ''}">
        <div class="mbar"></div>
        <div class="info"><div class="mode">${esc(queueLabel(g))}</div><div>${esc(ago(g.started))}</div><hr>
          <div class="res">${result === 'win' ? 'Victory' : result === 'lose' ? 'Defeat' : 'Played'}</div><div>${g.game_seconds ? mmss(g.game_seconds) : '—'}</div></div>
        <div class="me-box"><div class="me-top">
            <div class="ch" ${champ ? bg(dd('champion', champ)) : ''} title="${esc(g.champion || '')}"><span>${me.level ?? g.level ?? ''}</span></div>
            <div class="two"><i ${me.spells && me.spells[0] ? bg(dd('spell', me.spells[0])) : ''}></i><i ${me.spells && me.spells[1] ? bg(dd('spell', me.spells[1])) : ''}></i></div>
            ${me.keystone || me.secondary ? `<div class="two"><i class="rune" ${me.keystone ? bg(dd('rune', me.keystone)) : ''}></i><i class="rune" ${me.secondary ? bg(dd('rune', me.secondary)) : ''}></i></div>` : ''}
          </div>
          <div class="it">${slots.slice(0, 6).map(i => `<i ${i ? bg(dd('item', i)) : ''}></i>`).join('')}<i class="trinket" ${slots[6] ? bg(dd('item', slots[6])) : ''}></i></div></div>
        <div class="kda">${k != null ? `<b>${k} / <em>${d}</em> / ${a}</b><small class="${cls}">${d ? ratio.toFixed(2) + ':1' : 'Perfect'} KDA</small>` : '<small>No stats</small>'}</div>
        <div class="nums">${kp != null ? `<div>P/Kill <b>${kp}%</b></div>` : ''}${cs != null ? `<div>CS ${cs} (${(cs / mins).toFixed(1)})</div>` : ''}${vision != null ? `<div>Vision ${vision}</div>` : ''}<div>${(g.moments || []).length ? `${g.moments.length} moment${g.moments.length === 1 ? '' : 's'}` : `${(g.clips || []).length} clip${(g.clips || []).length === 1 ? '' : 's'}`}</div></div>
        ${ten}
        <button class="chev" data-match="${esc(g.key)}" title="Details"><svg class="i"><use href="#i-down"/></svg></button>
        ${mediaBar}
      </div>
      <div class="mdetail card-grid" style="${open ? '' : 'display:none'}">
        <div class="d-card md-head">
          <div class="md-champ"><span class="ch" ${champ ? bg(dd('champion', champ)) : ''}></span>
            <div class="md-who"><b>${esc(g.champion || 'Match')}</b><small>${esc(queueLabel(g))}${k != null ? ` · ${k} / ${d} / ${a}` : ''}</small></div>
            <span class="md-res ${result}">${result === 'win' ? 'Victory' : result === 'lose' ? 'Defeat' : 'Played'}</span></div>
          <div class="stats">${stats}${sparkline(g.timeline)}<span class="spacer"></span>
          ${g.pending ? `<button class="btn" data-keep="${esc(g.key)}" data-val="0">Discard</button><button class="btn" data-keep="${esc(g.key)}" data-val="1">Keep</button>` : ''}
          ${g.video ? `<button class="btn" data-mrev="${esc(g.key)}">${I('i-play')}Review</button>` : ''}
          ${fullIdx >= 0 ? `<button class="btn" data-playfull="${fullIdx}">${I('i-film')}Play full game</button>` : ''}
          ${g.video ? `<button class="btn primary" data-editor="${esc(g.key)}">Open editor${(g.moments || []).length ? ` · ${g.moments.length} moments` : ''}</button>` : ''}
          ${reelable.length >= 2 ? `<button class="btn" data-reel="${esc(g.key)}">Make highlight reel…</button>` : ''}</div></div>
        <div class="d-card md-deaths">${renderDeathsTimeline(g)}</div>
        ${g.board ? `<div class="d-card md-board"><h3>Scoreboard</h3><div class="boards">${scoreboard(g)}</div></div>` : ''}
        ${strip ? `<div class="d-card md-clips"><h3>Clips</h3><div class="strip">${strip}</div></div>` : ''}
      </div>`;
  };
  $('#match-list').innerHTML = games.length
    ? groupSessions(games).map(s => sessionHeaderHTML(s) + s.games.map(renderRow).join('')).join('')
    : all.length ? '<div class="list"><div class="empty">No matches with these filters.</div></div>'
    : '<div class="list"><div class="empty">Your matches show up here after your next game, with the result, KDA and every clip from it.</div></div>';
}
/* ---------- op.gg profile links ---------- */
document.addEventListener('click', e => {
  const b = e.target.closest('[data-opgg]'); if (!b) return;
  e.stopPropagation();
  const [name, tag, region] = JSON.parse(b.dataset.opgg);
  api.post('/api/open-profile', { name, tag, region }).then(r => { if (!r.ok) toast('Couldn’t open that profile', true); });
});

/* ---------- ask mode: keep or discard a game ---------- */
document.addEventListener('click', async e => {
  const b = e.target.closest('[data-keep]'); if (!b) return;
  e.stopPropagation();
  const [key, keep] = [b.dataset.keep, b.dataset.val === '1'];
  if (!keep) {
    const ok = await sheet('Discard this game?', 'Its full recording and clips are deleted. The scoreboard stays in Matches.', [
      { label: 'Discard', value: true, primary: true }, { label: 'Cancel', value: false }]);
    if (!ok) return;
  }
  const r = await api.post('/api/game/keep', { game: key, keep });
  toast(r.ok ? (keep ? 'Kept' : 'Discarded') : 'Couldn’t do that', !r.ok);
  loadClips();
});
function renderKeep(games) {
  const g = games.find(x => x.pending), el = $('#keep-card');
  if (!g) { el.style.display = 'none'; return; }
  el.style.display = '';
  el.innerHTML = `<div class="champ" ${g.champion ? bg(dd('champion', g.champion_id || g.champion)) : ''}></div>
    <div class="txt"><b>Keep your ${esc(g.champion || '')} game?</b><small>${g.result === 'win' ? 'Victory' : g.result === 'lose' ? 'Defeat' : 'Game'}${g.kills != null ? ` · ${g.kills} / ${g.deaths} / ${g.assists}` : ''} · ${esc(when(g.started))} · ${(g.moments || []).length} moments</small></div>
    ${g.video ? `<button class="btn" data-editor="${esc(g.key)}">Open editor</button>` : ''}
    <button class="btn" data-keep="${esc(g.key)}" data-val="0">Discard</button>
    <button class="btn primary" data-keep="${esc(g.key)}" data-val="1">Keep</button>`;
}

/* ---------- reel editor ---------- */
document.addEventListener('click', async e => {
  const b = e.target.closest('[data-reel]'); if (!b) return;
  e.stopPropagation();
  const g = gamesCache.find(x => x.key === b.dataset.reel); if (!g) return;
  const index = Object.fromEntries(clips.map((c, i) => [c.id, i]));
  let rows = g.clips.filter(id => id in index).map(id => clips[index[id]])
    .filter(c => !['reel', 'game'].includes(c.kind))
    .sort((a, b) => (a.game_time ?? a.created) - (b.game_time ?? b.created))
    .map(c => ({ c, on: true }));
  const draw = () => {
    $('#sheet-text').innerHTML = `<span style="display:block;margin-bottom:8px">Untick plays to leave them out; use the arrows to change the order.</span>
      <div class="reel-list">${rows.map((r, i) => `<div class="reel-row ${r.on ? '' : 'off'}">
        <input type="checkbox" data-on="${i}" ${r.on ? 'checked' : ''}><div class="t" ${thumbStyle(r.c)}></div>
        <div class="n">${esc(r.c.title)}<small>${[r.c.game_time != null ? 'at ' + mmss(r.c.game_time) : '', mmss(r.c.duration)].filter(Boolean).join(' · ')}</small></div>
        <button class="icon-btn" data-mv="${i}:-1" title="Move up"><svg class="i"><use href="#i-up"/></svg></button>
        <button class="icon-btn" data-mv="${i}:1" title="Move down"><svg class="i"><use href="#i-down"/></svg></button></div>`).join('')}</div>
      <label style="display:flex;align-items:center;gap:10px"><span class="switch"><input type="checkbox" id="reel-intro" checked><i></i></span>Start with a title card (${esc(g.champion || '')} · result · KDA · date)</label>`;
    $$('[data-on]').forEach(x => x.onchange = () => { rows[+x.dataset.on].on = x.checked; draw(); });
    $$('[data-mv]').forEach(x => x.onclick = () => {
      const [i, d] = x.dataset.mv.split(':').map(Number), j = i + d;
      if (j < 0 || j >= rows.length) return;
      [rows[i], rows[j]] = [rows[j], rows[i]]; draw();
    });
  };
  $('#sheet .box').classList.add('wide');
  const result = sheet('Make a highlight reel', '', [
    { label: 'Make reel', value: 'go', primary: true }, { label: 'Cancel', value: null }]);
  draw();
  const go = await result;
  $('#sheet .box').classList.remove('wide');
  if (go !== 'go') return;
  const ids = rows.filter(r => r.on).map(r => r.c.id);
  if (ids.length < 1) return toast('Pick at least one play', true);
  const r = await api.post('/api/reel', { game: g.key, ids, intro: $('#reel-intro')?.checked ?? true });
  toast(r.ok ? 'Making your reel — you’ll get a notification' : 'Couldn’t start the reel', !r.ok);
});
