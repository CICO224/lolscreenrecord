/* CLIPCO — Clips multi-select: Ctrl/Cmd toggle, Shift range, and floating action bar. */

const clipSel = new Set();
let clipSelAnchor = null;

function computeRangeSelection(orderedIds, currentIds, anchorId, targetId, additive) {
  const b = orderedIds.indexOf(targetId);
  if (b < 0) return { next: new Set(currentIds), anchor: anchorId };
  const a = anchorId ? orderedIds.indexOf(anchorId) : -1;
  if (a < 0) {
    const next = additive ? new Set(currentIds) : new Set();
    next.add(targetId);
    return { next, anchor: targetId };
  }
  const slice = orderedIds.slice(Math.min(a, b), Math.max(a, b) + 1);
  const next = additive ? new Set(currentIds) : new Set();
  for (const id of slice) next.add(id);
  return { next, anchor: anchorId };
}

function visibleClipIds() {
  return $$('#grid .clip')
    .filter(el => !el.closest('.closed'))
    .map(el => el.dataset.id || (clips[+el.dataset.i] && clips[+el.dataset.i].id))
    .filter(Boolean);
}

function selectedClips() {
  return clips.filter(c => clipSel.has(c.id));
}

function closeSelFolderMenu() {
  const m = $('#sel-folder-menu');
  if (m) m.classList.remove('show');
}

function ensureSelBar() {
  let bar = $('#sel-bar');
  if (bar) return bar;
  document.body.insertAdjacentHTML('beforeend', `
    <div class="sel-bar" id="sel-bar" role="toolbar" aria-label="Selected clips">
      <span class="sel-count" id="sel-count"></span>
      <span class="sel-sep"></span>
      <button type="button" class="sel-act" id="sel-like">${I('i-heart')}<span>Like</span></button>
      <button type="button" class="sel-act" id="sel-fav">${I('i-star')}<span>Favorite</span></button>
      <div class="sel-fold-wrap">
        <button type="button" class="sel-act" id="sel-folder">${I('i-folder')}<span>Folder</span></button>
        <div class="ctx sel-fold-menu" id="sel-folder-menu" role="menu"></div>
      </div>
      <button type="button" class="sel-act danger" id="sel-delete">${I('i-trash')}<span>Delete</span></button>
      <span class="sel-sep"></span>
      <button type="button" class="sel-act sel-clear" id="sel-clear" title="Clear selection (Esc)">${I('i-x')}<span>Clear</span></button>
    </div>`);
  bar = $('#sel-bar');

  $('#sel-like').onclick = async () => {
    const items = selectedClips();
    if (!items.length) return;
    const on = !items.every(c => c.liked);
    for (const c of items) {
      if (!!c.liked !== on) {
        c.liked = on;
        await api.post('/api/clip/like', { id: c.id, liked: on });
      }
    }
    const n = items.length;
    toast(on ? `Liked ${n} clip${n === 1 ? '' : 's'}` : 'Likes removed');
    loadClips();
  };

  $('#sel-fav').onclick = async () => {
    const items = selectedClips();
    if (!items.length) return;
    const on = !items.every(c => c.fav);
    for (const c of items) {
      if (!!c.fav !== on) {
        c.fav = on;
        await api.post('/api/clip/favorite', { id: c.id, fav: on });
      }
    }
    toast(on ? 'Added to favorites' : 'Removed from favorites');
    loadClips();
  };

  $('#sel-folder').onclick = e => {
    e.stopPropagation();
    const menu = $('#sel-folder-menu');
    if (menu.classList.contains('show')) { closeSelFolderMenu(); return; }
    const items = selectedClips();
    if (!items.length) return;
    const inFolder = items.some(c => c.folder);
    menu.innerHTML =
      folders.map(f => `<button type="button" data-sf="folder" data-f="${esc(f)}">${I('i-folder')}${esc(f)}</button>`).join('') +
      (inFolder ? `<button type="button" data-sf="folder" data-f="">${I('i-film')}Remove from Folder</button>` : '') +
      (folders.length || inFolder ? '<hr>' : '') +
      `<button type="button" data-sf="newfolder">${I('i-plus')}New Folder…</button>`;
    menu.classList.add('show');
    $$('button[data-sf]', menu).forEach(b => b.onclick = async ev => {
      ev.stopPropagation();
      closeSelFolderMenu();
      const ids = selectedClips().map(c => c.id);
      if (!ids.length) return;
      if (b.dataset.sf === 'newfolder') {
        await newFolder(ids);
      } else {
        const f = b.dataset.f || '';
        await api.post('/api/clip/folder', { ids, folder: f });
        const n = ids.length;
        toast(f ? `Moved ${n} clip${n === 1 ? '' : 's'} to ${f}` : 'Removed from folder');
        loadClips();
      }
    });
  };

  $('#sel-delete').onclick = () => {
    const items = selectedClips();
    if (!items.length) return;
    closeSelFolderMenu();
    requestDeleteClips(items);
  };

  $('#sel-clear').onclick = clearClipSelection;
  return bar;
}

function renderClipSelectionUI() {
  const grid = $('#grid');
  const valid = new Set(grid ? $$('.clip', grid).map(el => el.dataset.id || (clips[+el.dataset.i] && clips[+el.dataset.i].id)).filter(Boolean) : clips.map(c => c.id));
  for (const id of [...clipSel]) { if (!valid.has(id)) clipSel.delete(id); }
  if (clipSelAnchor && !valid.has(clipSelAnchor)) clipSelAnchor = null;

  if (grid) {
    grid.classList.toggle('selecting', clipSel.size > 0);
    $$('.clip', grid).forEach(el => {
      const id = el.dataset.id || (clips[+el.dataset.i] && clips[+el.dataset.i].id);
      el.classList.toggle('selected', !!id && clipSel.has(id));
    });
  }

  const bar = ensureSelBar();
  const items = selectedClips();
  const on = items.length > 0;
  bar.classList.toggle('show', on);
  if (!on) { closeSelFolderMenu(); return; }

  if (window.clipHoverStop) window.clipHoverStop();
  $('#sel-count').textContent = `${items.length} selected`;
  const allLiked = items.every(c => c.liked);
  const allFav = items.every(c => c.fav);
  $('#sel-like').classList.toggle('on', allLiked);
  $('#sel-like span').textContent = allLiked ? 'Unlike' : 'Like';
  $('#sel-fav').classList.toggle('on', allFav);
  $('#sel-fav span').textContent = allFav ? 'Unfavorite' : 'Favorite';
}

function clearClipSelection() {
  if (!clipSel.size && !clipSelAnchor) return;
  clipSel.clear();
  clipSelAnchor = null;
  closeSelFolderMenu();
  renderClipSelectionUI();
}

function handleClipSelectClick(e, cardEl) {
  const inGrid = !!cardEl.closest('#grid');
  const mod = e.ctrlKey || e.metaKey;
  const shift = e.shiftKey;
  if (!inGrid || (!mod && !shift)) {
    if (clipSel.size) clearClipSelection();
    return false;
  }
  const c = clips[+cardEl.dataset.i];
  if (!c) return false;
  e.preventDefault();
  e.stopPropagation();

  if (shift) {
    const res = computeRangeSelection(visibleClipIds(), clipSel, clipSelAnchor, c.id, mod);
    clipSel.clear();
    for (const id of res.next) clipSel.add(id);
    clipSelAnchor = res.anchor;
  } else {
    if (clipSel.has(c.id)) clipSel.delete(c.id);
    else clipSel.add(c.id);
    clipSelAnchor = c.id;
  }
  renderClipSelectionUI();
  return true;
}

window.isClipSelected = id => clipSel.has(id);
window.hasClipSelection = () => clipSel.size > 0;
window.selectedClipIds = () => [...clipSel];
window.syncClipSelection = renderClipSelectionUI;
window.clearClipSelection = clearClipSelection;
window.handleClipSelectClick = handleClipSelectClick;
window.clipSelectRemove = ids => {
  let changed = false;
  for (const id of ids) {
    if (clipSel.delete(id)) changed = true;
    if (clipSelAnchor === id) clipSelAnchor = null;
  }
  if (changed) renderClipSelectionUI();
};

document.addEventListener('mousedown', e => {
  if (!e.target.closest('.sel-fold-wrap')) closeSelFolderMenu();
});
document.addEventListener('keydown', e => {
  if (e.key !== 'Escape') return;
  const menu = $('#sel-folder-menu');
  if (menu && menu.classList.contains('show')) { closeSelFolderMenu(); return; }
  if (!clipSel.size) return;
  if ($('#viewer.show') || $('#ctx.show') || $('#cmdk.show') || $('#askbox.show') || $('#sheet.show') || $('#f-type-menu.show')) return;
  if ($('#library') && $('#library').classList.contains('on')) clearClipSelection();
});
$$('nav button').forEach(b => b.addEventListener('click', () => {
  if (b.dataset.page !== 'library') clearClipSelection();
}));
