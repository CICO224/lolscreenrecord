/* CLIPCO — Clips page: grid, folders, drag-to-folder, filters, the clip viewer (trim, share,
   vertical framing) and the right-click menu. */

/* ---------- library ---------- */
let clips = [], filter = 'all', current = -1;
async function loadClips() {
  [clips, folders] = await Promise.all([api.get('/api/clips'), api.get('/api/folders')]);
  if (folderSel && !folders.includes(folderSel)) folderSel = '';
  renderGrid(); renderRecent();
  api.get('/api/games').then(g => { gamesCache = g; if (clips.some(c => c.kind === 'game')) renderGrid(); renderLastMatch(g.filter(isMatch)); renderKeep(g); if ($('#editor').classList.contains('on') && !ED) showEditorHome(); });
  if ($('#matches').classList.contains('on')) loadMatches(false);
}

// a full game is called "Full game · ARAM · Lucian" unless you renamed it
function clipName(c) {
  const auto = /^Highlights \((\d+) moments?\)$/.exec(c.title || '');  // what the editor and the Smart clipper call them
  if (auto && c.champion) return `${c.champion} highlights`;
  if (c.kind !== 'game' || c.title !== 'Full game') return c.title;
  const g = c.game && gamesCache.find(x => x.key === c.game);
  return ['Full game', g ? queueLabel(g) : '', c.champion].filter(Boolean).join(' · ');
}
const clipGame = c => (c.game && gamesCache.find(x => x.key === c.game)) || null;
const thumbStyle = c => {
  // full games show the champion you played (your skin's splash art) instead of a frame of the video
  if (c.kind === 'game' && c.champion) {
    const g = clipGame(c);
    return `style="background-image:url('/splash/${encodeURIComponent(c.champion).replace(/'/g, '%27')}/${(g && g.skin_id) || 0}.jpg')${c.thumb ? `, url('/thumb/${encodeURIComponent(c.id.replace(/\.mp4$/, '.jpg')).replace(/'/g, '%27')}')` : ''}" data-splash="1"`;
  }
  return c.thumb ? `style="background-image:url('/thumb/${encodeURIComponent(c.id.replace(/\.mp4$/, '.jpg')).replace(/'/g, '%27')}')"` : '';
};
// on a full game's card: the result, game mode and your KDA
function gameBadge(c) {
  const g = c.kind === 'game' && clipGame(c); if (!g) return '';
  const res = g.result === 'win' ? '<b class="win">Victory</b>' : g.result === 'lose' ? '<b class="lose">Defeat</b>' : '';
  const kda = g.kills != null && (g.kills || g.deaths || g.assists) ? `${g.kills} / ${g.deaths} / ${g.assists}` : '';
  const mode = queueLabel(g);
  return res || kda || mode ? `<div class="gbadge">${res}<span>${[mode, kda].filter(Boolean).map(esc).join(' · ')}</span></div>` : '';
}
function card(c, i) {
  const g = clipGame(c);
  return `<div class="clip${c.fav ? ' is-fav' : ''}" data-i="${i}">
    <div class="thumb" ${thumbStyle(c)}><span class="kind ${badgeKind(c)}">${KICON(badgeKind(c))}${KIND[badgeKind(c)] || 'Clip'}</span>${gameBadge(c)}
      ${c.duration ? `<span class="dur">${mmss(c.duration)}</span>` : ''}
      <span class="tr">${c.liked ? `<button class="like" data-unlike title="Liked (click to remove)"><svg><use href="#i-heart"/></svg></button>` : ''}${c.fav ? `<button class="fav" data-unfav title="Favorite (click to remove)"><svg><use href="#i-star"/></svg></button>` : ''}${c.score && c.kind !== 'reel' ? `<span class="score${c.score >= HOT ? ' hot' : ''}" title="Highlight score">★ ${Math.round(c.score)}</span>` : ''}</span>
      <div class="play"><span><svg><use href="#i-play"/></svg></span></div></div>
    <div title="${esc(dates(c))} · ${esc(size(c.size))}"><b>${esc(clipName(c))}</b><small>${[clipName(c).startsWith(c.champion || '\u0000') ? '' : c.champion,
      plays(c), g ? queueLabel(g) : '', c.game_time != null ? 'at ' + mmss(c.game_time) : '', shortWhen(c.created)].filter(Boolean).map(esc).join(' · ')}</small></div></div>`;
}
// "3 plays" for highlight videos, from their title
const plays = c => { const m = /\((\d+) moments?\)/.exec(c.title || ''); return m ? `${m[1]} play${m[1] === '1' ? '' : 's'}` : ''; };
// "Today 3:35 pm", "Yesterday", "Mon", "30 Nov"
function shortWhen(t) {
  if (!t) return '';
  const d = new Date(t * 1000), days = Math.round((dayStart() - dayStart(d)) / 86400);
  if (days <= 0) return d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
  if (days === 1) return 'Yesterday';
  if (days < 7) return d.toLocaleDateString(undefined, { weekday: 'short' });
  return d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
}
let folders = [], folderSel = '';
async function loadFolders() { folders = await api.get('/api/folders'); if (folderSel && !folders.includes(folderSel)) folderSel = ''; renderFolders(); }
function renderFolders() {
  const n = f => clips.filter(c => c.folder === f).length;
  $('#folders').innerHTML = `<button class="fchip ${folderSel ? '' : 'on'}" data-fold="">${I('i-film')}All clips<small>${clips.length}</small></button>`
    + folders.map(f => `<button class="fchip ${folderSel === f ? 'on' : ''}" data-fold="${esc(f)}" title="Right-click to rename or delete">${I('i-folder')}${esc(f)}<small>${n(f)}</small></button>`).join('')
    + `<button class="fchip add" id="fold-new" title="New folder">＋ New folder</button>`;
}
async function newFolder(thenMove) {
  const name = await ask('New folder', '', 'Create', { icon: 'i-folder', placeholder: 'e.g. Best plays',
    text: 'Group clips in CLIPCO. Your video files stay where they are.',
    validate: v => folders.some(f => f.toLowerCase() === v.toLowerCase()) ? `There’s already a folder called “${v}”` : '' });
  if (!name) return null;
  const r = await api.post('/api/folders', { action: 'add', name });
  if (!r.ok) { toast('A folder with that name already exists', true); return null; }
  folders = r.folders;
  if (thenMove) await api.post('/api/clip/folder', { ids: thenMove, folder: name });
  toast(thenMove ? `Moved to ${name}` : `Folder “${name}” created`);
  await loadClips(); return name;
}
$('#folders').addEventListener('click', e => {
  if (e.target.closest('#fold-new')) return newFolder();
  const b = e.target.closest('[data-fold]'); if (!b) return;
  folderSel = b.dataset.fold; renderFolders(); renderGrid();
});
$('#folders').addEventListener('contextmenu', e => {
  const b = e.target.closest('[data-fold]'); if (!b || !b.dataset.fold) return;
  e.preventDefault(); e.stopPropagation();
  const f = b.dataset.fold;
  ctx.innerHTML = `<div class="ctx-title">${esc(f)}</div>
    <button data-fa="rename">${I('i-edit')}Rename Folder…</button>
    <hr><button data-fa="delete" class="danger">${I('i-trash')}Delete Folder…</button>`;
  ctx.classList.add('show');
  ctx.style.left = Math.min(e.clientX, innerWidth - ctx.offsetWidth - 8) + 'px'; ctx.style.top = Math.min(e.clientY, innerHeight - ctx.offsetHeight - 8) + 'px';
  $$('[data-fa]', ctx).forEach(x => x.onclick = async ev => {
    ev.stopPropagation(); hideCtx();
    if (x.dataset.fa === 'rename') {
      const nw = await ask('Rename folder', f, 'Rename', { icon: 'i-folder',
        validate: v => v !== f && folders.some(x => x.toLowerCase() === v.toLowerCase()) ? `There’s already a folder called “${v}”` : '' });
      if (!nw || nw === f) return;
      const r = await api.post('/api/folders', { action: 'rename', name: f, new: nw });
      if (!r.ok) return toast('A folder with that name already exists', true);
      if (folderSel === f) folderSel = nw;
    } else {
      const ok = await sheet(`Delete “${f}”?`, 'Only the folder is removed. Its clips stay in All clips.', [
        { label: 'Delete Folder', value: true, primary: true }, { label: 'Cancel', value: false }]);
      if (!ok) return;
      await api.post('/api/folders', { action: 'delete', name: f });
    }
    loadClips();
  });
}, true);
// drag a clip onto a folder to file it (pointer-based; native drag & drop is off)
let dragClip = null;
document.addEventListener('pointerdown', e => {
  const el = e.target.closest('#grid .clip'); if (!el || e.button !== 0 || e.target.closest('input')) return;
  dragClip = { i: +el.dataset.i, x: e.clientX, y: e.clientY, on: false, ghost: null };
});
document.addEventListener('pointermove', e => {
  if (!dragClip) return;
  if (!dragClip.on && Math.hypot(e.clientX - dragClip.x, e.clientY - dragClip.y) < 8) return;
  if (!dragClip.on) {
    dragClip.on = true;
    const g = dragClip.ghost = document.createElement('div');
    g.className = 'drag-ghost'; g.textContent = clips[dragClip.i].title; document.body.appendChild(g);
  }
  dragClip.ghost.style.left = e.clientX + 12 + 'px'; dragClip.ghost.style.top = e.clientY + 8 + 'px';
  const over = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-fold]');
  $$('.fchip.drop').forEach(x => x !== over && x.classList.remove('drop'));
  if (over) over.classList.add('drop');
});
document.addEventListener('pointerup', async e => {
  const d = dragClip; dragClip = null;
  if (!d || !d.on) return;
  d.ghost.remove(); $$('.fchip.drop').forEach(x => x.classList.remove('drop'));
  d.dropped = true; setTimeout(() => d.dropped = false, 0);
  window.__noClick = Date.now();
  const over = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-fold]'); if (!over) return;
  const c = clips[d.i], f = over.dataset.fold;
  if ((c.folder || '') === f) return;
  await api.post('/api/clip/folder', { ids: [c.id], folder: f });
  toast(f ? `Moved to ${f}` : 'Removed from folder'); loadClips();
});
document.addEventListener('dragstart', e => { if (!e.target.closest || !e.target.closest('input, textarea')) e.preventDefault(); });
const dayStart = (d = new Date()) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() / 1000;
function dateWindow() {
  const v = $('#f-date').value, today = dayStart();
  if (v === 'today') return [today, Infinity];
  if (v === 'yesterday') return [today - 86400, today];
  if (v === '7' || v === '30') return [today - (+v - 1) * 86400, Infinity];
  if (v === 'custom') {
    const f = $('#f-from').value, t = $('#f-to').value;
    return [f ? dayStart(new Date(f + 'T00:00')) : 0, t ? dayStart(new Date(t + 'T00:00')) + 86400 : Infinity];
  }
  return [0, Infinity];
}
function fillChampions() {
  const sel = $('#f-champ'), cur = sel.value;
  const champs = [...new Set(clips.map(c => c.champion).filter(Boolean))].sort();
  sel.innerHTML = '<option value="">All champions</option>' + champs.map(c => `<option value="${esc(c)}">${esc(c)}</option>`).join('');
  sel.value = champs.includes(cur) ? cur : '';
}
/* ---------- grouped by year, month and day (folds are remembered); each game's videos in one folder ---------- */
const TREE_KEY = 'cicora.tree';
const treeState = () => { try { return JSON.parse(localStorage.getItem(TREE_KEY) || '{}') || {}; } catch (_) { return {}; } };
const treeOpen = (key, dflt) => { const st = treeState(); return key in st ? !!st[key] : dflt; };
document.addEventListener('click', e => {
  const h = e.target.closest('[data-tk] > .thead'); if (!h) return;
  const sec = h.parentElement, open = sec.classList.contains('closed');
  sec.classList.toggle('closed', !open);
  const st = treeState(); st[sec.dataset.tk] = open;
  try { localStorage.setItem(TREE_KEY, JSON.stringify(st)); } catch (_) { }
});
const CHEV = '<svg class="i chev" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg>';
/* entries: [{ t: seconds, n: how many videos, html }] in display order -> years > months > days.
   The newest year and month start open (with their days); older ones start folded. */
function timeTree(entries, unit, bodyClass, ns = '') {  // ns: each list folds on its own
  const years = new Map();
  for (const e of entries) {
    const d = new Date((e.t || 0) * 1000), y = d.getFullYear(), m = d.getMonth(), day = d.getDate();
    if (!years.has(y)) years.set(y, new Map());
    const months = years.get(y);
    if (!months.has(m)) months.set(m, new Map());
    const days = months.get(m);
    if (!days.has(day)) days.set(day, { t: e.t, list: [] });
    days.get(day).list.push(e);
  }
  const count = n => `${n} ${unit}${n === 1 ? '' : 's'}`, sum = l => l.reduce((a, e) => a + (e.n || 1), 0);
  const head = (lvl, label, n) => `<button class="thead ${lvl}">${CHEV}<b>${esc(label)}</b><small>${count(n)}</small></button>`;
  const firstY = years.keys().next().value, firstM = years.size ? years.get(firstY).keys().next().value : null;
  return [...years].map(([y, months]) => {
    const yOpen = treeOpen(`${ns}y${y}`, y === firstY);
    const mHtml = [...months].map(([m, days]) => {
      const newest = y === firstY && m === firstM, mk = `${ns}m${y}-${m + 1}`;
      const mName = new Date(y, m, 1).toLocaleDateString(undefined, { month: 'long' });
      const dHtml = [...days].map(([day, { t, list }]) => {
        const dk = `${ns}d${y}-${m + 1}-${day}`;
        return `<div class="tgroup d ${treeOpen(dk, true) ? '' : 'closed'}" data-tk="${dk}">${head('d', dayLabel(t), sum(list))}
          <div class="tbody ${bodyClass}">${list.map(e => e.html).join('')}</div></div>`;
      }).join('');
      const n = [...days.values()].reduce((a, d) => a + sum(d.list), 0);
      return `<div class="tgroup m ${treeOpen(mk, newest) ? '' : 'closed'}" data-tk="${mk}">${head('m', mName, n)}<div class="tbody">${dHtml}</div></div>`;
    }).join('');
    const n = [...months.values()].reduce((a, ds) => a + [...ds.values()].reduce((b, d) => b + sum(d.list), 0), 0);
    return `<div class="tgroup y ${yOpen ? '' : 'closed'}" data-tk="${ns}y${y}">${head('y', String(y), n)}<div class="tbody">${mHtml}</div></div>`;
  }).join('');
}
// the game a video's folder belongs to: its own match, or for a video made from a clip opened in the
// editor, that clip's match (older ones are found through the clip they were made from)
function folderGame(c) {
  let g = clipGame(c);
  if (g && g.edit_of) {
    const k = g.of_game || (clips.find(x => x.id === g.edit_of) || {}).game;
    g = k ? gamesCache.find(x => x.key === k) : null;
  }
  return g && isMatch(g) ? g : null;
}
// one game's full game and clips, together: a folder with the champion, result, mode and KDA
function gameFolder(g, items, open) {
  const full = items.find(([c]) => c.kind === 'game'), clipsN = items.length - (full ? 1 : 0);
  const res = g.result === 'win' ? '<span class="res win">Victory</span>' : g.result === 'lose' ? '<span class="res lose">Defeat</span>' : '';
  const kda = g.kills != null && (g.kills || g.deaths || g.assists) ? `${g.kills} / ${g.deaths} / ${g.assists}` : '';
  const what = [full ? 'Full game' : '', clipsN ? `${clipsN} clip${clipsN === 1 ? '' : 's'}` : ''].filter(Boolean).join(' + ');
  const art = g.champion ? `style="background-image:url('/splash/${encodeURIComponent(g.champion).replace(/'/g, '%27')}/${g.skin_id || 0}.jpg')"` : '';
  const time = g.started ? new Date(g.started * 1000).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' }) : '';
  items.sort((a, b) => (b[0].kind === 'game') - (a[0].kind === 'game') || (a[0].created || 0) - (b[0].created || 0));  // full game first, then in game order
  return `<div class="gfolder ${open ? '' : 'closed'}" data-tk="g${esc(g.key)}"><button class="thead g"><span class="gf-art" ${art}></span>
      <span class="gf-txt"><b>${esc(g.champion || 'Match')}${res}</b><small>${[queueLabel(g), kda, what, time].filter(Boolean).map(esc).join(' · ')}</small></span>${CHEV}</button>
    <div class="tbody cgrid">${items.map(([c, i]) => card(c, i)).join('')}</div></div>`;
}

function renderGrid() {
  fillChampions(); renderFolders();
  const q = ($('#search').value || '').trim().toLowerCase();
  const hay = c => [clipName(c), c.champion, KIND[badgeKind(c)], ...(c.tags || []), dates(c), c.id].join(' ').toLowerCase();
  const [from, to] = dateWindow(), champ = $('#f-champ').value, play = $('#f-play').value;
  const at = c => c.match_started || c.created || 0;
  const list = clips.map((c, i) => [c, i]).filter(([c]) => matches(c, filter) && (!q || q.split(/\s+/).every(w => hay(c).includes(w)))
    && at(c) >= from && at(c) < to && (!champ || c.champion === champ) && (!folderSel || c.folder === folderSel)
    && (!play || c.kind === play || (c.tags || []).some(t => playTag(t) === play)));
  const sort = $('#f-sort').value;
  const by = { new: c => -(c.created || 0), old: c => c.created || 0, score: c => -(c.score || 0), long: c => -(c.duration || 0), big: c => -(c.size || 0) }[sort];
  list.sort((a, b) => by(a[0]) - by(b[0]));
  const active = $('#f-date').value !== 'any' || champ || play || sort !== 'new' || q;
  $('#f-reset').style.display = active ? '' : 'none';
  { // one Filter button: shows how many filters are on, and opens by itself while any are
    const n = [$('#f-date').value !== 'any', champ, play, sort !== 'new'].filter(Boolean).length;
    $('#f-tog-txt').textContent = n ? `Filter · ${n}` : 'Filter';
    $('#f-tog').classList.toggle('on', !!n);
    if (n) $('#fbar').classList.add('open');
  }
  $('#f-count').textContent = clips.length ? `${list.length} of ${clips.length} clip${clips.length === 1 ? '' : 's'}` : '';
  // newest/oldest first: under the year, month and day of the game, with each game's videos in one folder
  const byDay = sort === 'new' || sort === 'old';
  $('#grid').classList.toggle('tree', byDay && !!list.length);
  let entries = list.map(([c, i]) => ({ t: at(c), n: 1, html: card(c, i), c, i }));
  if (byDay) {
    const groups = new Map();
    for (const e of entries) { const g = folderGame(e.c); if (g) { if (!groups.has(g.key)) groups.set(g.key, []); groups.get(g.key).push(e); } }
    let firstFolder = true;
    entries = entries.flatMap(e => {
      const g = folderGame(e.c), grp = g && groups.get(g.key);
      if (!grp) return [e];                    // videos from no game stay plain cards
      if (grp[0] !== e) return [];             // the folder sits where its game's first video was
      const open = treeOpen(`g${g.key}`, firstFolder); firstFolder = false;
      return [{ t: e.t, n: grp.length, html: gameFolder(g, grp.map(x => [x.c, x.i]), open) }];
    });
  }
  $('#grid').innerHTML = list.length ? (byDay ? timeTree(entries, 'video', 'cgrid') : entries.map(e => e.html).join(''))
    : `<div class="list" style="grid-column:1/-1"><div class="empty">${folderSel && !clips.some(c => c.folder === folderSel) ? 'This folder is empty. Drag clips onto it, or right-click a clip → Move to Folder.' : clips.length ? 'Nothing here yet.' : 'Your clips will show up here after your first game.'}</div></div>`;
}
// a highlight's tags ("Triple kill", "Teamfight won 3–1", "Baron steal"…) -> the kind of play
function playTag(t) {
  t = String(t).toLowerCase();
  return /teamfight|ace/.test(t) ? 'fight' : /kill|shutdown|outplay/.test(t) ? 'kill' : /dragon|baron|herald|grub|atakhan|tower|inhibitor|victory|steal|secured/.test(t) ? 'objective'
    : /escape/.test(t) ? 'escape' : /assist/.test(t) ? 'assist' : /death/.test(t) ? 'death' : '';
}
// "Today", "Yesterday", "Monday" (this week), "Mon, 24 Nov", "Mon, 24 Nov 2025"
function dayLabel(ts) {
  if (!ts) return 'Earlier';
  const d = new Date(ts * 1000), day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const now = new Date(), today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diff = Math.round((today - day) / 86400000);
  if (diff <= 0) return 'Today';
  if (diff === 1) return 'Yesterday';
  if (diff < 7) return d.toLocaleDateString(undefined, { weekday: 'long' });
  return d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short', ...(d.getFullYear() !== now.getFullYear() ? { year: 'numeric' } : {}) });
}
function renderRecent() {
  // your latest highlight video (from the last week) gets the spotlight; the rest go underneath
  const hi = clips.findIndex(c => clipCat(c) === 'video' && Date.now() / 1000 - (c.created || 0) < 7 * 86400), hv = clips[hi];
  const box = $('#hl-card');
  box.style.display = hv ? '' : 'none';
  if (hv) box.innerHTML = `<div class="clip hl" data-i="${hi}"><div class="thumb" ${thumbStyle(hv)}>${hv.duration ? `<span class="dur">${mmss(hv.duration)}</span>` : ''}
      <div class="play"><span><svg><use href="#i-play"/></svg></span></div></div></div>
    <div class="hl-txt"><small class="eyebrow">✨ Your latest highlight video</small><b>${esc(clipName(hv))}</b>
      <span>${[plays(hv), hv.duration ? mmss(hv.duration) + ' long' : '', shortWhen(hv.created)].filter(Boolean).map(esc).join(' · ')}</span>
      <div class="hl-btns"><button class="btn primary" data-hl-watch><svg class="i"><use href="#i-play"/></svg>Watch</button>
        <button class="btn" data-hl-all>All highlight videos</button></div></div>`;
  const rest = clips.map((c, i) => [c, i]).filter(([, i]) => i !== hi).slice(0, 4);
  $('#recent').innerHTML = rest.length ? rest.map(([c, i]) => card(c, i)).join('')
    : '<div class="list"><div class="empty">No clips yet. Play a game and your best moments show up here.</div></div>';
}
document.addEventListener('click', e => {
  if (e.target.closest('[data-hl-watch]')) { $('#hl-card .clip').click(); return; }
  if (e.target.closest('[data-hl-all]')) { go('library'); const b = $('#filter [data-f="video"]'); if (b) b.click(); }
});
$$('#filter button').forEach(b => b.onclick = () => {
  filter = b.dataset.f; $$('#filter button').forEach(x => x.classList.toggle('on', x === b)); renderGrid();
});
document.addEventListener('click', e => {
  const u = e.target.closest('[data-unfav], [data-unlike]'); if (!u) return;
  e.stopPropagation(); const c = clips[+u.closest('.clip').dataset.i]; if (c) clipAction(c, u.dataset.unlike != null ? 'like' : 'fav');
}, true);
document.addEventListener('click', e => {
  const c = e.target.closest('.clip'); if (!c || e.target.closest('input.rn')) return;
  if (window.__noClick && Date.now() - window.__noClick < 300) return; // that was a drag onto a folder
  const cl = clips[+c.dataset.i], g = cl && cl.kind === 'game' && clipGame(cl);
  if (g && g.video === cl.id) return openReview(g.key, 'library');  // a full game opens in Review
  openViewer(+c.dataset.i);
});
$('#open-folder').onclick = () => api.post('/api/reveal');
$('#search').addEventListener('input', renderGrid);
$('#f-date').onchange = () => {
  const custom = $('#f-date').value === 'custom';
  $('#f-range').style.display = custom ? 'inline-flex' : 'none';
  if (custom && !$('#f-from').value) {
    const iso = d => new Date(d.getTime() - d.getTimezoneOffset() * 6e4).toISOString().slice(0, 10);
    $('#f-to').value = iso(new Date()); $('#f-from').value = iso(new Date(Date.now() - 7 * 864e5));
  }
  renderGrid();
};
['#f-from', '#f-to', '#f-champ', '#f-play', '#f-sort'].forEach(id => $(id).onchange = renderGrid);
$('#f-reset').onclick = () => {
  $('#f-date').value = 'any'; $('#f-range').style.display = 'none'; $('#f-champ').value = ''; $('#f-play').value = ''; $('#f-sort').value = 'new'; $('#search').value = '';
  renderGrid();
};

/* ---------- viewer ---------- */
function openViewer(i) {
  const c = clips[i]; if (!c) return;
  current = i;
  $('#player').src = '/media/' + encodeURIComponent(c.id);
  $('#v-name').value = clipName(c);
  $('#v-meta').textContent = [c.champion, c.game_time != null ? 'at ' + mmss(c.game_time) : '', dates(c), size(c.size)].filter(Boolean).join(' · ');
  $('#v-delete').dataset.confirm = '';
  $('#v-delete').style.color = '';
  $('#v-fav').classList.toggle('on', !!c.fav);
  $('#v-like').classList.toggle('on', !!c.liked);
  endTrim(); $('#share-menu').classList.remove('show');
  $('#viewer').classList.add('show');
}
// watched a clip to the end (most of it actually played, not skipped to the end): a small "I liked this"
let watchedOnce = '';
$('#player').addEventListener('timeupdate', () => {
  const p = $('#player'), c = clips[current];
  if (!c || watchedOnce === c.id || !p.duration || p.currentTime < p.duration - 1) return;
  let played = 0; for (let k = 0; k < p.played.length; k++) played += p.played.end(k) - p.played.start(k);
  if (played < p.duration * 0.8) return;
  watchedOnce = c.id; api.post('/api/clip/watched', { id: c.id });
});
function closeViewer() { watchedOnce = ''; endTrim(); endFraming(); $('#share-menu').classList.remove('show'); $('#viewer').classList.remove('show'); const p = $('#player'); p.pause(); p.removeAttribute('src'); p.load(); current = -1; }

/* favorite */
$('#v-fav').onclick = async () => {
  const c = clips[current]; if (!c) return;
  c.fav = !c.fav; $('#v-fav').classList.toggle('on', c.fav);
  await api.post('/api/clip/favorite', { id: c.id, fav: c.fav });
  toast(c.fav ? 'Added to favorites' : 'Removed from favorites');
};
/* like: "more like this", without keeping it forever */
$('#v-like').onclick = async () => {
  const c = clips[current]; if (!c) return;
  c.liked = !c.liked; $('#v-like').classList.toggle('on', c.liked);
  await api.post('/api/clip/like', { id: c.id, liked: c.liked });
  toast(c.liked ? 'Liked — you’ll get more plays like this' : 'Like removed');
};

/* trim: drag the yellow handles, playback loops inside the selection */
const player = $('#player');
let trim = null; // {a, b} in seconds while trimming
function endTrim() { trim = null; $('#trim').classList.remove('show'); $('#v-trim').classList.remove('active'); }
function drawTrim() {
  if (!trim || !player.duration) return;
  const d = player.duration, sel = $('#sel');
  sel.style.left = (trim.a / d * 100) + '%'; sel.style.right = (100 - trim.b / d * 100) + '%';
  $('#ph').style.left = (player.currentTime / d * 100) + '%';
  $('#trim-info').textContent = `${mmss(trim.a)} – ${mmss(trim.b)}  ·  ${(trim.b - trim.a).toFixed(1)} s`;
}
$('#v-trim').onclick = () => {
  if (trim) return endTrim();
  if (!player.duration) return;
  trim = { a: 0, b: player.duration };
  $('#trim').classList.add('show'); $('#v-trim').classList.add('active'); drawTrim();
};
$('#trim-cancel').onclick = endTrim;
$('#trim-save').onclick = async () => {
  const c = clips[current]; if (!c || !trim) return;
  const r = await api.post('/api/clip/trim', { id: c.id, start: trim.a, end: trim.b });
  toast(r.ok ? 'Saving trimmed copy…' : 'Pick at least half a second', !r.ok);
  if (r.ok) endTrim();
};
player.addEventListener('timeupdate', () => {
  if (!trim) return;
  if (player.currentTime > trim.b || player.currentTime < trim.a - 0.25) player.currentTime = trim.a;
  drawTrim();
});
$('#track').addEventListener('pointerdown', e => {
  if (!trim) return;
  const rect = $('#track').getBoundingClientRect(), d = player.duration;
  const at = x => Math.min(d, Math.max(0, (x - rect.left) / rect.width * d));
  const t0 = at(e.clientX);
  const which = e.target.dataset.h || (Math.abs(t0 - trim.a) < Math.abs(t0 - trim.b) ? 'a' : 'b');
  const move = ev => {
    const t = at(ev.clientX);
    if (which === 'a') trim.a = Math.min(t, trim.b - 0.5); else trim.b = Math.max(t, trim.a + 0.5);
    player.currentTime = which === 'a' ? trim.a : Math.max(trim.a, trim.b - 1.5);
    drawTrim();
  };
  move(e);
  $('#track').setPointerCapture(e.pointerId);
  $('#track').onpointermove = move;
  $('#track').onpointerup = () => { $('#track').onpointermove = null; };
});

/* share */
$('#v-share').onclick = e => { e.stopPropagation(); $('#share-menu').classList.toggle('show'); };
document.addEventListener('click', e => { if (!e.target.closest('.menu-wrap')) $('#share-menu').classList.remove('show'); });
$$('#share-menu button').forEach(b => b.onclick = async () => {
  $('#share-menu').classList.remove('show');
  const c = clips[current]; if (!c) return;
  const preset = b.dataset.preset;
  if (preset === 'vertical') return startFraming();
  if (preset === 'upload') {
    if (c.size > 200e6) return toast('Over 200 MB — make a Discord-ready copy and upload that', true);
    const ok = await sheet('Upload this clip?', 'It goes to catbox.moe, a free file host. Anyone with the link can watch it, and the link doesn’t expire.', [
      { label: 'Upload and copy link', value: true, primary: true }, { label: 'Cancel', value: false }]);
    if (!ok) return;
    const r = await api.post('/api/clip/upload', { id: c.id });
    return toast(r.ok ? 'Uploading — the link will be copied when it’s done' : 'Couldn’t start the upload', !r.ok);
  }
  const r = await api.post('/api/clip/export', { id: c.id, preset });
  if (preset === 'copy') toast(r.ok ? 'Copied — paste it into Discord or a chat (Ctrl+V)' : 'Couldn’t copy the clip', !r.ok);
  else toast(r.ok ? 'Making a Discord-ready copy — you’ll get a notification' : 'Couldn’t start the export', !r.ok);
});

/* vertical framing: drag a 9:16 window over the video */
let focus = 0.5;
function drawFrame() {
  const v = player, box = v.getBoundingClientRect();
  if (!v.videoWidth) return;
  // the displayed video area inside the element (object-fit: contain)
  const scale = Math.min(box.width / v.videoWidth, box.height / v.videoHeight);
  const vw = v.videoWidth * scale, vh = v.videoHeight * scale, ox = (box.width - vw) / 2, oy = (box.height - vh) / 2;
  const fw = Math.min(vw, vh * 9 / 16);
  const left = Math.max(0, Math.min(vw - fw, focus * vw - fw / 2));
  const win = $('#frame-win');
  Object.assign(win.style, { left: ox + left + 'px', width: fw + 'px', top: oy + 'px', bottom: (box.height - oy - vh) + 'px' });
  Object.assign($('#shade-l').style, { left: ox + 'px', width: left + 'px', top: oy + 'px', bottom: (box.height - oy - vh) + 'px' });
  Object.assign($('#shade-r').style, { left: ox + left + fw + 'px', width: (vw - left - fw) + 'px', top: oy + 'px', bottom: (box.height - oy - vh) + 'px' });
  win._geom = { ox, vw, fw };
}
function startFraming() {
  endTrim(); focus = 0.5;
  $('#framer').classList.add('show'); $('#vert-bar').classList.add('show'); drawFrame();
}
function endFraming() { $('#framer').classList.remove('show'); $('#vert-bar').classList.remove('show'); }
$('#frame-win').addEventListener('pointerdown', e => {
  const win = $('#frame-win'), g = win._geom; if (!g) return;
  const box = player.getBoundingClientRect(), grab = e.clientX - (box.left + parseFloat(win.style.left));
  win.setPointerCapture(e.pointerId);
  win.onpointermove = ev => {
    const left = Math.max(0, Math.min(g.vw - g.fw, ev.clientX - box.left - g.ox - grab));
    focus = (left + g.fw / 2) / g.vw; drawFrame();
  };
  win.onpointerup = () => { win.onpointermove = null; };
});
window.addEventListener('resize', () => { if ($('#framer').classList.contains('show')) drawFrame(); });
$('#vert-cancel').onclick = endFraming;
$('#vert-go').onclick = async () => {
  const c = clips[current]; if (!c) return;
  const r = await api.post('/api/clip/export', { id: c.id, preset: 'vertical', focus });
  endFraming();
  toast(r.ok ? 'Making your vertical video…' : 'Couldn’t start the export', !r.ok);
};
$('#v-close').onclick = closeViewer;
$('#viewer').onclick = e => { if (e.target.id === 'viewer') closeViewer(); };
document.addEventListener('keydown', e => {
  if (current < 0 || document.activeElement === $('#v-name') || hk.classList.contains('listening')) return;
  if (e.key === 'Escape') { if (trim) endTrim(); else closeViewer(); }
  if (e.key === 'ArrowRight' && e.altKey) openViewer(Math.min(clips.length - 1, current + 1));
  if (e.key === 'ArrowLeft' && e.altKey) openViewer(Math.max(0, current - 1));
});
$('#v-name').addEventListener('keydown', e => { if (e.key === 'Enter') e.target.blur(); if (e.key === 'Escape') { e.target.value = clips[current].title; e.target.blur(); } });
$('#v-name').addEventListener('blur', async e => {
  const c = clips[current]; if (!c || e.target.value.trim() === clipName(c) || !e.target.value.trim()) return;
  c.title = e.target.value.trim(); await api.post('/api/clip/rename', { id: c.id, title: c.title });
});
$('#v-editor').onclick = () => editClip(clips[current]);
$('#v-reveal').onclick = () => api.post('/api/reveal', { id: clips[current].id });
$('#v-delete').onclick = async e => {
  const b = e.currentTarget;
  if (!b.dataset.confirm) { b.dataset.confirm = '1'; b.style.color = 'var(--red)'; b.title = 'Click again to delete'; toast('Click delete again to confirm'); return; }
  const id = clips[current].id; closeViewer();
  await api.post('/api/clip/delete', { id }); toast('Deleted'); loadClips();
};

/* ---------- context menu ---------- */
const ctx = $('#ctx');
function hideCtx() { ctx.classList.remove('show'); }
function whenLoaded(fn) { const p = $('#player'); if (p.readyState >= 1) fn(); else p.addEventListener('loadedmetadata', fn, { once: true }); }
// rename a clip on its card: the title turns into a text field
let ctxEl = null;
function renameInPlace(c, i) {
  const el = (ctxEl && ctxEl.isConnected && +ctxEl.dataset.i === i) ? ctxEl
    : $(`#grid .clip[data-i="${i}"]`) || $(`.clip[data-i="${i}"]`);
  const b = el && $('b', el);
  if (!b) { openViewer(i); const n = $('#v-name'); n.focus(); n.select(); return; }
  const inp = document.createElement('input');
  inp.className = 'rn'; inp.value = clipName(c); inp.maxLength = 120; inp.spellcheck = false;
  b.replaceWith(inp); inp.focus(); inp.select();
  let finished = false;
  const finish = async save => {
    if (finished) return; finished = true;
    const v = inp.value.trim();
    if (save && v && v !== clipName(c)) {
      await api.post('/api/clip/rename', { id: c.id, title: v });
      c.title = v; toast('Renamed');
    }
    loadClips();
  };
  inp.onkeydown = e => { e.stopPropagation(); if (e.key === 'Enter') finish(true); if (e.key === 'Escape') finish(false); };
  inp.onblur = () => finish(true);
}
document.addEventListener('dblclick', e => { // double-click a clip's name to rename it
  const b = e.target.closest('.clip > div:last-child > b'); if (!b) return;
  const el = b.closest('.clip'), i = +el.dataset.i; if (!clips[i]) return;
  e.stopPropagation(); ctxEl = el; renameInPlace(clips[i], i);
});
async function editClip(c) {
  const r = await api.post('/api/clip/edit', { id: c.id });
  if (!r.ok) return toast('Couldn’t open that clip in the editor', true);
  gamesCache = await api.get('/api/games'); closeViewer(); openEditor(r.game);
}
async function clipAction(c, act, arg) {
  const i = clips.indexOf(c);
  switch (act) {
    case 'play': return openViewer(i);
    case 'review': return openReview(c.game, 'library');
    case 'editor': return openEditor(c.game);
    case 'editclip': return editClip(c);
    case 'folder':
      await api.post('/api/clip/folder', { ids: [c.id], folder: arg || '' });
      toast(arg ? `Moved to ${arg}` : 'Removed from folder'); return loadClips();
    case 'newfolder': return newFolder([c.id]);
    case 'fav':
      c.fav = !c.fav; await api.post('/api/clip/favorite', { id: c.id, fav: c.fav });
      toast(c.fav ? 'Added to favorites' : 'Removed from favorites'); return loadClips();
    case 'like':
      c.liked = !c.liked; await api.post('/api/clip/like', { id: c.id, liked: c.liked });
      toast(c.liked ? 'Liked — you’ll get more plays like this' : 'Like removed'); return loadClips();
    case 'rename': return renameInPlace(c, i);
    case 'trim': openViewer(i); return whenLoaded(() => $('#v-trim').click());
    case 'vertical': openViewer(i); return whenLoaded(startFraming);
    case 'copy': case 'discord': {
      const r = await api.post('/api/clip/export', { id: c.id, preset: act });
      if (act === 'discord') toast(r.ok ? 'Making a Discord-ready copy…' : 'Couldn’t start the export', !r.ok);
      else toast(r.ok ? 'Copied — paste it into Discord or a chat (Ctrl+V)' : 'Couldn’t copy the clip', !r.ok);
      return;
    }
    case 'upload': {
      if (c.size > 200e6) return toast('Over 200 MB — make a Discord-ready copy and upload that', true);
      const ok = await sheet('Upload this clip?', 'It goes to catbox.moe, a free file host. Anyone with the link can watch it, and the link doesn’t expire.', [
        { label: 'Upload and copy link', value: true, primary: true }, { label: 'Cancel', value: false }]);
      if (!ok) return;
      const r = await api.post('/api/clip/upload', { id: c.id });
      return toast(r.ok ? 'Uploading — the link will be copied when it’s done' : 'Couldn’t start the upload', !r.ok);
    }
    case 'reveal': return api.post('/api/reveal', { id: c.id });
    case 'delete': {
      const ok = await sheet(`Delete “${clipName(c)}”?`, 'The video is deleted from your PC. This can’t be undone.', [
        { label: 'Delete', value: true, primary: true }, { label: 'Cancel', value: false }]);
      if (!ok) return;
      await api.post('/api/clip/delete', { id: c.id }); toast('Deleted'); return loadClips();
    }
  }
}
function showCtx(c, x, y) {
  ctx.innerHTML = `
    <div class="ctx-title">${esc(clipName(c))}</div>
    ${c.kind === 'game' && clipGame(c) && clipGame(c).video === c.id ? `<button data-a="review">${I('i-play')}Review Game</button>` : ''}
    <button data-a="play">${I('i-play')}${c.kind === 'game' ? 'Play Video' : 'Play'}</button>
    ${edOn() ? `<button data-a="editclip">${I('i-cut')}${c.kind === 'game' ? 'Open Match in Editor' : 'Edit in Editor'}</button>` : ''}
    <button data-a="like">${I('i-heart')}${c.liked ? 'Remove Like' : 'Like'}</button>
    <button data-a="fav">${I('i-star')}${c.fav ? 'Remove from Favorites' : 'Add to Favorites'}</button>
    <hr>
    <button data-a="rename">${I('i-edit')}Rename…</button>
    <button data-a="trim">${I('i-cut')}Trim…</button>
    <div data-a="share" class="mi has-sub" role="menuitem">${I('i-share')}Share<span class="chev">›</span>
      <div class="ctx sub">
        <button data-a="copy">${I('i-share')}Copy Clip</button>
        <button data-a="discord">${I('i-save')}Discord-Ready Copy</button>
        <button data-a="vertical">${I('i-film')}Vertical for TikTok…</button>
        <button data-a="upload">${I('i-link')}Upload &amp; Copy Link…</button>
      </div></div>
    <div class="mi has-sub" role="menuitem">${I('i-folder')}Move to Folder<span class="chev">›</span>
      <div class="ctx sub">
        ${folders.map(f => `<button data-a="folder" data-f="${esc(f)}" ${c.folder === f ? 'disabled' : ''}>${I('i-folder')}${esc(f)}${c.folder === f ? ' ✓' : ''}</button>`).join('')}
        ${c.folder ? `<button data-a="folder" data-f="">${I('i-film')}Remove from Folder</button>` : ''}
        ${folders.length || c.folder ? '<hr>' : ''}<button data-a="newfolder">${I('i-plus')}New Folder…</button>
      </div></div>
    <hr>
    <button data-a="reveal">${I('i-folder')}Show in Explorer</button>
    <hr>
    <button data-a="delete" class="danger">${I('i-trash')}Delete…</button>`;
  placeCtx(x, y);
  $$('button[data-a]', ctx).forEach(b => b.onclick = e => {
    e.stopPropagation();
    hideCtx(); clipAction(c, b.dataset.a, b.dataset.f);
  });
}
// show the menu at the pointer (kept on screen) and wire its submenus
function placeCtx(x, y) {
  ctx.classList.add('show');
  const w = ctx.offsetWidth, h = ctx.offsetHeight;
  ctx.style.left = Math.min(x, innerWidth - w - 8) + 'px';
  ctx.style.top = Math.min(y, innerHeight - h - 8) + 'px';
  const flip = x + w * 2 + 10 > innerWidth;
  $$('.has-sub', ctx).forEach(mi => {
    const sub = $('.sub', mi);
    mi.onmouseenter = () => {
      clearTimeout(mi._t);
      $$('.has-sub', ctx).forEach(o => { if (o !== mi) { clearTimeout(o._t); o.classList.remove('open'); $('.sub', o).classList.remove('show'); } });
      sub.classList.toggle('flip', flip);
      mi.classList.add('open'); sub.classList.add('show'); sub.style.left = flip ? 'auto' : ''; sub.style.right = flip ? 'calc(100% + 2px)' : '';
      const r = sub.getBoundingClientRect(); if (r.bottom > innerHeight - 8) sub.style.top = `${innerHeight - 8 - r.bottom}px`;
    };
    // close a moment later, so moving diagonally into the submenu doesn't lose it
    mi.onmouseleave = () => { clearTimeout(mi._t); mi._t = setTimeout(() => { mi.classList.remove('open'); sub.classList.remove('show'); sub.style.top = ''; }, 450); };
    mi.onclick = e => { e.stopPropagation(); mi.onmouseenter(); };
  });
}
// right-click a game's folder: the match, and everything in the folder at once
function showGameCtx(sec, x, y) {
  const g = gamesCache.find(k => 'g' + k.key === sec.dataset.tk); if (!g) return hideCtx();
  const items = $$('.clip', sec).map(el => clips[+el.dataset.i]).filter(Boolean);  // what the folder shows
  const full = items.find(c => c.kind === 'game'), allFav = items.length && items.every(c => c.fav), allLiked = items.length && items.every(c => c.liked);
  const closed = sec.classList.contains('closed'), inFolder = items.some(c => c.folder);
  const res = g.result === 'win' ? 'Victory' : g.result === 'lose' ? 'Defeat' : '';
  ctx.innerHTML = `
    <div class="ctx-title">${esc([g.champion || 'Match', res].filter(Boolean).join(' · '))}</div>
    ${g.video ? `<button data-g="review">${I('i-play')}Review Game</button>` : ''}
    ${full ? `<button data-g="play">${I('i-play')}Play Full Game</button>` : ''}
    ${g.video && edOn() ? `<button data-g="editor">${I('i-cut')}Open Match in Editor</button>` : ''}
    <button data-g="fold">${I(closed ? 'i-down' : 'i-up')}${closed ? 'Expand' : 'Collapse'}</button>
    <hr>
    <button data-g="like">${I('i-heart')}${allLiked ? 'Remove All Likes' : 'Like All'}</button>
    <button data-g="fav">${I('i-star')}${allFav ? 'Remove All from Favorites' : 'Add All to Favorites'}</button>
    <div class="mi has-sub" role="menuitem">${I('i-folder')}Move All to Folder<span class="chev">›</span>
      <div class="ctx sub">
        ${folders.map(f => `<button data-g="folder" data-f="${esc(f)}">${I('i-folder')}${esc(f)}</button>`).join('')}
        ${inFolder ? `<button data-g="folder" data-f="">${I('i-film')}Remove from Folder</button>` : ''}
        ${folders.length || inFolder ? '<hr>' : ''}<button data-g="newfolder">${I('i-plus')}New Folder…</button>
      </div></div>
    <hr>
    <button data-g="reveal">${I('i-folder')}Show in Explorer</button>
    <hr>
    <button data-g="delete" class="danger">${I('i-trash')}Delete ${items.length === 1 ? 'Video' : `All ${items.length} Videos`}…</button>`;
  placeCtx(x, y);
  $$('button[data-g]', ctx).forEach(b => b.onclick = e => { e.stopPropagation(); hideCtx(); gameAction(g, sec, items, full, b.dataset.g, b.dataset.f); });
}
async function gameAction(g, sec, items, full, act, arg) {
  const ids = items.map(c => c.id), n = ids.length, vids = `${n} video${n === 1 ? '' : 's'}`;
  switch (act) {
    case 'review': return openReview(g.key, 'library');
    case 'editor': return openEditor(g.key);
    case 'play': return openViewer(clips.indexOf(full));
    case 'fold': return $('.thead', sec).click();
    case 'fav': {
      const on = !items.every(c => c.fav);
      for (const c of items) if (!!c.fav !== on) await api.post('/api/clip/favorite', { id: c.id, fav: on });
      toast(on ? 'Added to favorites' : 'Removed from favorites'); return loadClips();
    }
    case 'like': {
      const on = !items.every(c => c.liked);
      for (const c of items) if (!!c.liked !== on) await api.post('/api/clip/like', { id: c.id, liked: on });
      toast(on ? `Liked ${vids}` : 'Likes removed'); return loadClips();
    }
    case 'folder':
      await api.post('/api/clip/folder', { ids, folder: arg || '' });
      toast(arg ? `Moved ${vids} to ${arg}` : 'Removed from folder'); return loadClips();
    case 'newfolder': return newFolder(ids);
    case 'reveal': return api.post('/api/reveal', { id: (full || items[0] || {}).id || '' });
    case 'delete': {
      const k = n - (full ? 1 : 0);
      const ok = await sheet(`Delete ${n === 1 ? 'this video' : `all ${n} videos`} from this game?`,
        `${full ? 'The full game and ' : ''}${k} clip${k === 1 ? '' : 's'} will be deleted from your PC. This can’t be undone.`, [
        { label: `Delete ${vids}`, value: true, primary: true }, { label: 'Cancel', value: false }]);
      if (!ok) return;
      for (const id of ids) await api.post('/api/clip/delete', { id });
      toast(`Deleted ${vids}`); return loadClips();
    }
  }
}
document.addEventListener('contextmenu', e => {
  if (e.target.closest('input, textarea')) return; // keep copy/paste in text fields
  e.preventDefault();
  const el = e.target.closest('.clip');
  ctxEl = el;
  const gf = !el && e.target.closest('.gfolder > .thead');
  if (el && clips[+el.dataset.i]) showCtx(clips[+el.dataset.i], e.clientX, e.clientY);
  else if (gf) showGameCtx(gf.parentElement, e.clientX, e.clientY); else hideCtx();
});
document.addEventListener('mousedown', e => { if (!e.target.closest('#ctx')) hideCtx(); });
document.addEventListener('keydown', e => { if (e.key === 'Escape') hideCtx(); });
window.addEventListener('blur', hideCtx);
$('main').addEventListener('scroll', hideCtx, { passive: true });

$('#f-tog').onclick = () => $('#fbar').classList.toggle('open');

/* ---------- hover a clip for a moment: it plays, muted, right on its card (one at a time) ---------- */
{ let timer = null, live = null;
  const stop = () => { clearTimeout(timer); timer = null; if (live) { live.pause(); live.removeAttribute('src'); live.load(); live.remove(); live = null; } };
  document.addEventListener('mouseover', e => {
    const th = e.target.closest && e.target.closest('.clip .thumb'); if (!th || th.contains(live)) return;
    stop();
    const c = clips[+th.parentElement.dataset.i]; if (!c || c.kind === 'game') return;  // not whole games
    timer = setTimeout(() => {
      live = document.createElement('video'); live.className = 'hover-vid'; live.muted = true; live.loop = true; live.playsInline = true;
      live.preload = 'auto'; live.src = '/media/' + encodeURIComponent(c.id);
      live.addEventListener('loadedmetadata', () => { if (live && live.duration > 8 && c.kind !== 'reel') live.currentTime = Math.max(0, live.duration * .35); }, { once: true });
      live.addEventListener('playing', () => live && live.classList.add('on'), { once: true });
      th.appendChild(live); live.play().catch(() => {});
    }, 450);
  });
  document.addEventListener('mouseout', e => { const th = e.target.closest && e.target.closest('.clip .thumb'); if (th && !th.contains(e.relatedTarget)) stop(); });
  document.addEventListener('visibilitychange', () => { if (document.hidden) stop(); });
  window.clipHoverStop = stop; }
