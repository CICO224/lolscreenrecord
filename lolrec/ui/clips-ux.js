/* CLIPCO — Clips UX: Type filter dropdown, undoable deletes, and hover preview. */

/* ---------- A. Filter bar: All / Liked / Favorites + Type dropdown ---------- */
const CLIP_TYPES = {
  video: 'Highlight videos',
  smart: 'Smart clips',
  mine: 'My clips',
  game: 'Full games',
  reel: 'Reels',
};

function closeTypeMenu() {
  const menu = $('#f-type-menu'), btn = $('#f-type-btn');
  if (menu) menu.classList.remove('show');
  if (btn) btn.setAttribute('aria-expanded', 'false');
}

// counts on the filter chips (All / Liked / Favorites / Type), from the whole library
function updateFilterCounts() {
  if (!$('#filter')) return;
  const cnt = k => clips.reduce((t, c) => t + (matches(c, k) ? 1 : 0), 0);
  $$('#filter > button[data-f]').forEach(b => { const n = b.querySelector('.n'); if (n) n.textContent = clips.length ? cnt(b.dataset.f) : ''; });
  const tn = $('#f-type-n');
  if (tn) tn.textContent = clips.length ? Object.keys(CLIP_TYPES).reduce((t, k) => t + cnt(k), 0) : '';
}

function setClipFilter(f) {
  filter = f || 'all';
  const isType = Object.prototype.hasOwnProperty.call(CLIP_TYPES, filter);
  $$('#filter > button[data-f]').forEach(b => b.classList.toggle('on', b.dataset.f === filter));
  const btn = $('#f-type-btn'), lbl = $('#f-type-label');
  if (btn) {
    btn.classList.toggle('on', isType);
    if (lbl) lbl.textContent = isType ? CLIP_TYPES[filter] : 'Type';
    $$('#f-type-menu [data-f]').forEach(b => b.classList.toggle('on', b.dataset.f === filter));
  } else {
    // fallback if index.html still has flat buttons
    $$('#filter button[data-f]').forEach(b => b.classList.toggle('on', b.dataset.f === filter));
  }
  closeTypeMenu();
  renderGrid();
}

{
  const bar = $('#filter');
  if (bar) {
    bar.addEventListener('click', e => {
      const tbtn = e.target.closest('#f-type-btn');
      if (tbtn) {
        e.stopPropagation();
        const menu = $('#f-type-menu');
        if (!menu) return;
        const open = !menu.classList.contains('show');
        menu.classList.toggle('show', open);
        tbtn.setAttribute('aria-expanded', String(open));
        return;
      }
      const opt = e.target.closest('button[data-f]');
      if (!opt) return;
      e.stopPropagation();
      setClipFilter(opt.dataset.f);
    });
  }
  document.addEventListener('mousedown', e => { if (!e.target.closest('.f-type-wrap')) closeTypeMenu(); });
  document.addEventListener('keydown', e => { if (e.key === 'Escape') closeTypeMenu(); });
  window.addEventListener('blur', closeTypeMenu);
  const mainEl = $('main');
  if (mainEl) mainEl.addEventListener('scroll', closeTypeMenu, { passive: true });
}

/* ---------- B. Undoable deletes (6 s window, keepalive flush on close) ---------- */
const UNDO_MS = 6000;
const pendingDeleteIds = new Set();
const pendingBatches = [];

function ensureUndoToast() {
  let el = $('#undo-toast');
  if (!el) {
    document.body.insertAdjacentHTML('beforeend',
      '<div class="undo-toast" id="undo-toast" role="status" aria-live="polite"><i></i><span id="undo-text"></span><button type="button" class="undo-btn" id="undo-btn">Undo</button></div>');
    el = $('#undo-toast');
    $('#undo-btn').onclick = undoLatestDelete;
  }
  return el;
}

function syncUndoToast() {
  const el = ensureUndoToast();
  const top = pendingBatches[pendingBatches.length - 1];
  if (!top) { el.classList.remove('show'); return; }
  $('#undo-text').textContent = top.label;
  el.classList.add('show');
}

function filterPendingDeletes(list) {
  return pendingDeleteIds.size ? list.filter(c => !pendingDeleteIds.has(c.id)) : list;
}

async function commitDeleteBatch(batch) {
  const idx = pendingBatches.indexOf(batch);
  if (idx >= 0) pendingBatches.splice(idx, 1);
  if (batch.flushed) return;
  batch.flushed = true;
  clearTimeout(batch.timer);
  syncUndoToast();
  try {
    for (const id of batch.ids) await api.post('/api/clip/delete', { id });
  } finally {
    for (const id of batch.ids) pendingDeleteIds.delete(id);
    loadClips();
  }
}

function undoLatestDelete() {
  const batch = pendingBatches.pop();
  if (!batch || batch.flushed) { syncUndoToast(); return; }
  clearTimeout(batch.timer);
  batch.flushed = true;
  const have = new Set(clips.map(c => c.id));
  for (const id of batch.ids) pendingDeleteIds.delete(id);
  for (const c of batch.items) { if (!have.has(c.id)) clips.push(c); }
  clips.sort((a, b) => (b.created || 0) - (a.created || 0));
  syncUndoToast();
  renderGrid();
  renderRecent();
  toast(batch.items.length === 1 ? 'Restored' : `Restored ${batch.items.length} videos`);
}

function flushPendingDeletes() {
  const reqs = [];
  while (pendingBatches.length) {
    const batch = pendingBatches.pop();
    if (batch.flushed) continue;
    batch.flushed = true;
    clearTimeout(batch.timer);
    for (const id of batch.ids) {
      try {
        reqs.push(fetch('/api/clip/delete', {
          method: 'POST',
          headers: { 'X-LolRec': '1', 'Content-Type': 'application/json' },
          body: JSON.stringify({ id }),
          keepalive: true,
        }).catch(() => {}).finally(() => pendingDeleteIds.delete(id)));
      } catch (_) {}
    }
  }
  syncUndoToast();
  return Promise.all(reqs);
}
window.addEventListener('pagehide', flushPendingDeletes);
window.addEventListener('beforeunload', flushPendingDeletes);

async function requestDeleteClips(items, opts = {}) {
  const list = (items || []).filter(Boolean);
  if (!list.length) return false;
  const fullCount = list.filter(c => c.kind === 'game').length;
  const n = list.length;
  const vids = `${n} video${n === 1 ? '' : 's'}`;

  // keep an extra confirmation for full-game recordings or deleting > 10 videos at once
  if (!opts.confirmed && (fullCount > 0 || n > 10)) {
    const title = opts.confirmTitle || (n === 1 ? `Delete “${clipName(list[0])}”?` : `Delete ${vids}?`);
    let body = opts.confirmBody;
    if (!body) {
      const clipsN = n - fullCount;
      if (fullCount && clipsN) body = `${fullCount === 1 ? 'The full game' : `${fullCount} full games`} and ${clipsN} clip${clipsN === 1 ? '' : 's'} will be deleted from your PC.`;
      else if (fullCount) body = `${fullCount === 1 ? 'This full-game recording' : `${fullCount} full-game recordings`} will be deleted from your PC.`;
      else body = `All ${n} videos will be deleted from your PC.`;
    }
    const ok = await sheet(title, body, [
      { label: n === 1 ? 'Delete' : `Delete ${vids}`, value: true, primary: true },
      { label: 'Cancel', value: false },
    ]);
    if (!ok) return false;
  }

  if (window.clipHoverStop) window.clipHoverStop();
  const ids = list.map(c => c.id);
  const idSet = new Set(ids);
  for (const id of ids) pendingDeleteIds.add(id);
  clips = clips.filter(c => !idSet.has(c.id));
  if (window.clipSelectRemove) window.clipSelectRemove(ids);
  if (opts.onHidden) opts.onHidden();

  const label = n === 1 ? `Deleted “${clipName(list[0])}”` : `Deleted ${vids}`;
  const batch = { ids, items: list, label, flushed: false, timer: null };
  batch.timer = setTimeout(() => commitDeleteBatch(batch), UNDO_MS);
  pendingBatches.push(batch);
  renderGrid();
  renderRecent();
  syncUndoToast();
  return true;
}

/* ---------- C. Hover preview: muted video on card after ~400 ms ---------- */
function previewStartTime(c, duration) {
  if (!duration || !Number.isFinite(duration)) return 0;
  if (typeof c.key === 'number' && c.key > 0 && c.key < duration - 1) return Math.max(0, c.key - 1);
  if (duration > 6 && c.kind !== 'reel') return Math.max(0, duration * 0.4);
  return 0;
}

{
  let timer = null, live = null;
  let lastScrollTop = 0, lastScrollAt = 0, scrollingUntil = 0;

  const stop = () => {
    clearTimeout(timer); timer = null;
    if (live) {
      live.pause(); live.removeAttribute('src'); live.load(); live.remove(); live = null;
    }
  };

  const canPreview = () => {
    if (document.hidden) return false;
    if (Date.now() < scrollingUntil) return false;
    if (typeof current === 'number' && current >= 0) return false;
    if (window.hasClipSelection && window.hasClipSelection()) return false;
    return true;
  };

  const mainEl = $('main');
  if (mainEl) {
    mainEl.addEventListener('scroll', () => {
      const now = Date.now(), top = mainEl.scrollTop;
      const dy = Math.abs(top - lastScrollTop), dt = Math.max(1, now - lastScrollAt);
      const speed = dy / dt; // px per ms
      lastScrollTop = top; lastScrollAt = now;
      if (speed > 0.6 || dy > 40) {
        scrollingUntil = now + 300;
        stop();
      } else {
        scrollingUntil = now + 180;
        if (timer) { clearTimeout(timer); timer = null; }
      }
    }, { passive: true });
  }

  document.addEventListener('mouseover', e => {
    const th = e.target.closest && e.target.closest('.clip .thumb');
    if (!th || (live && th.contains(live))) return;
    stop();
    if (!canPreview()) return;
    const cardEl = th.parentElement;
    const c = cardEl && clips[+cardEl.dataset.i];
    if (!c || c.kind === 'game') return; // skip full-game recordings
    timer = setTimeout(() => {
      timer = null;
      if (!th.isConnected || !canPreview()) return;
      const v = document.createElement('video');
      v.className = 'hover-vid';
      v.muted = true;
      v.loop = true;
      v.playsInline = true;
      v.preload = 'auto';
      v.src = '/media/' + encodeURIComponent(c.id);
      live = v;
      v.addEventListener('loadedmetadata', () => {
        if (live !== v) return;
        const start = previewStartTime(c, v.duration);
        if (start > 0) v.currentTime = start;
      }, { once: true });
      v.addEventListener('playing', () => { if (live === v) v.classList.add('on'); }, { once: true });
      th.appendChild(v);
      v.play().catch(() => {});
    }, 400);
  });

  document.addEventListener('mouseout', e => {
    const th = e.target.closest && e.target.closest('.clip .thumb');
    if (th && !th.contains(e.relatedTarget)) stop();
  });
  document.addEventListener('visibilitychange', () => { if (document.hidden) stop(); });
  window.clipHoverStop = stop;
}
