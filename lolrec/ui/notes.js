/* CLIPCO — your notes in Review: mark a part you didn't like (M, or Mark: once at the start, again at
   the end), and draw on the paused video (D, or Draw) — arrows and circles where you should have been.
   They're kept with the game, show on the timeline and in "What happened", and a drawing shows again
   whenever the video passes its moment. */

let NT = { key: null, notes: [], off: null, pending: null, draw: null };
const NT_COLORS = ['#ff453a', '#ffd60a', '#ffffff', '#0a84ff'];
const ntCanvas = $('#nt-canvas'), ntCtx = ntCanvas.getContext('2d');

/* ---------- loading, saving, and showing them in Review's list and timeline ---------- */
function ntLoad(key, notes, off) {
  NT = { key, notes: Array.isArray(notes) ? notes : [], off, pending: null, draw: null };
  ntMarkBtn(); ntMerge(); ntShowAt();
}
async function ntSave() {
  if (!NT.key) return;
  const r = await api.post('/api/game/notes', { game: NT.key, notes: NT.notes });
  if (!r.ok) return toast('Couldn’t save your note', true);
  NT.notes = r.notes; ntMerge();
}
const ntLabel = n => n.text || (n.kind === 'draw' ? 'Drawing' : n.kind === 'good' ? 'Good play' : 'Marked a mistake');
// notes join Review's list (and filter, timeline and jumping) as their own kind, "note"
function ntMerge() {
  if (!RV || !ED || RV.key !== NT.key) return;
  RV.items = RV.items.filter(i => i.cat !== 'note');
  for (const n of NT.notes) {
    RV.items.push({ v: n.t, end: n.end, gt: NT.off != null ? n.t - NT.off : null, cat: 'note', note: n, text: ntLabel(n),
      sub: n.end != null ? `${Math.max(1, Math.round(n.end - n.t))} seconds marked` : n.kind === 'draw' ? `${n.strokes.length} stroke${n.strokes.length === 1 ? '' : 's'}` : '' });
  }
  RV.items.sort((a, b) => a.v - b.v || (a.cat === 'fight' ? -1 : 1));
  rvDraw();
}
async function ntDelete(id) {
  NT.notes = NT.notes.filter(n => n.id !== id);
  await ntSave(); ntShowAt(); toast('Note removed');
}
const ntId = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 6);

/* ---------- Mark: a part you didn't like ---------- */
function ntMarkBtn() {
  const b = $('#nt-mark'); if (!b) return;
  b.classList.toggle('active', NT.pending != null);
  b.innerHTML = `<svg class="i"><use href="#i-flag"/></svg> ${NT.pending != null ? 'End mark' : 'Mark'}`;
  b.title = NT.pending != null ? `Marking from ${mmss(NT.pending)}: press again where it ends (M)` : 'Mark a part you didn’t like: press at the start, again at the end (M)';
}
async function ntMark() {
  if (!ED) return;
  const t = edV().currentTime;
  if (NT.pending == null) { NT.pending = t; ntMarkBtn(); toast('Marking… press Mark again where it ends'); return; }
  let a = Math.min(NT.pending, t), b = Math.max(NT.pending, t);
  if (b - a < 1) b = a + 5; // pressed twice in a row: the next 5 seconds
  NT.pending = null; ntMarkBtn();
  edV().pause();
  const text = await ask('What went wrong here?', '', 'Save', { icon: 'i-warn', placeholder: 'e.g. Bad positioning, missed the hook…',
    text: `${mmss(a)}–${mmss(b)} in the video. Leave it empty to just mark it.`, optional: true });
  if (text === null) return;
  NT.notes.push({ id: ntId(), kind: 'mistake', t: +a.toFixed(2), end: +b.toFixed(2), text });
  await ntSave(); toast('Marked');
}

/* ---------- Draw: on the paused video ---------- */
// the picture inside the video element (it's letterboxed to fit), in the canvas's pixels
function ntRect() {
  const v = edV(), W = ntCanvas.width, H = ntCanvas.height, vw = v.videoWidth || 16, vh = v.videoHeight || 9;
  const s = Math.min(W / vw, H / vh), w = vw * s, h = vh * s;
  return { x: (W - w) / 2, y: (H - h) / 2, w, h };
}
function ntFit() {  // the canvas covers the video element exactly, at the screen's pixel density
  const v = edV(), dpr = window.devicePixelRatio || 1;
  Object.assign(ntCanvas.style, { left: v.offsetLeft + 'px', top: v.offsetTop + 'px', width: v.offsetWidth + 'px', height: v.offsetHeight + 'px' });
  const W = Math.round(v.offsetWidth * dpr), H = Math.round(v.offsetHeight * dpr);
  if (ntCanvas.width !== W || ntCanvas.height !== H) { ntCanvas.width = W; ntCanvas.height = H; }
}
function ntPaint(strokes) {
  ntFit();
  ntCtx.clearRect(0, 0, ntCanvas.width, ntCanvas.height);
  const r = ntRect(), k = r.w / 960; // widths are for a 960 px wide picture
  for (const s of strokes || []) {
    const P = []; for (let i = 0; i + 1 < s.p.length; i += 2) P.push([r.x + s.p[i] * r.w, r.y + s.p[i + 1] * r.h]);
    if (P.length < 2) continue;
    ntCtx.strokeStyle = s.c; ntCtx.lineWidth = s.w * k; ntCtx.lineCap = ntCtx.lineJoin = 'round';
    ntCtx.shadowColor = 'rgba(0,0,0,.55)'; ntCtx.shadowBlur = 4 * k;
    ntCtx.beginPath(); ntCtx.moveTo(...P[0]); for (const p of P.slice(1)) ntCtx.lineTo(...p); ntCtx.stroke();
    if (s.a) {  // the arrowhead, along the last bit of the line
      const [x1, y1] = P[P.length - 1], [x0, y0] = P[Math.max(0, P.length - 4)], ang = Math.atan2(y1 - y0, x1 - x0), L = (14 + s.w * 2) * k;
      ntCtx.beginPath(); ntCtx.moveTo(x1, y1); ntCtx.lineTo(x1 - L * Math.cos(ang - .45), y1 - L * Math.sin(ang - .45));
      ntCtx.moveTo(x1, y1); ntCtx.lineTo(x1 - L * Math.cos(ang + .45), y1 - L * Math.sin(ang + .45)); ntCtx.stroke();
    }
  }
}
function ntDrawStart() {
  if (!ED || NT.draw) return;
  edV().pause();
  NT.draw = { t: edV().currentTime, strokes: [], color: NT.color || NT_COLORS[0], arrow: !!NT.arrow, cur: null };
  $('#ed-stage').classList.add('drawing');
  ntTools(); ntPaint([]);
}
function ntDrawEnd(save) {
  const d = NT.draw; if (!d) return;
  NT.draw = null; $('#ed-stage').classList.remove('drawing');
  if (save && d.strokes.length) {
    NT.notes.push({ id: ntId(), kind: 'draw', t: +d.t.toFixed(2), strokes: d.strokes });
    ntSave().then(() => toast('Drawing saved — it shows again whenever the video gets here'));
  }
  ntShowAt();
}
function ntTools() {
  const d = NT.draw;
  $('#nt-tools').innerHTML = NT_COLORS.map(c => `<button class="nt-sw ${d.color === c ? 'on' : ''}" data-ntc="${c}" style="--c:${c}" title="Color"></button>`).join('')
    + `<span class="nt-sep"></span><button class="btn nt-b ${d.arrow ? '' : 'on'}" data-nta="pen" title="Draw freely"><svg class="i"><use href="#i-edit"/></svg> Pen</button>`
    + `<button class="btn nt-b ${d.arrow ? 'on' : ''}" data-nta="arrow" title="Draw an arrow">➜ Arrow</button>`
    + `<span class="nt-sep"></span><button class="btn nt-b" data-nta="undo" title="Undo the last stroke (Ctrl+Z)">↶</button>`
    + `<button class="btn nt-b" data-nta="clear" title="Clear">Clear</button><span class="nt-sep"></span>`
    + `<button class="btn nt-b" data-nta="cancel">Cancel</button><button class="btn primary nt-b" data-nta="done">Done</button>`;
}
$('#nt-tools').addEventListener('click', e => {
  const d = NT.draw; if (!d) return;
  const c = e.target.closest('[data-ntc]'), a = e.target.closest('[data-nta]');
  if (c) { d.color = NT.color = c.dataset.ntc; ntTools(); return; }
  if (!a) return;
  const act = a.dataset.nta;
  if (act === 'pen' || act === 'arrow') { d.arrow = NT.arrow = act === 'arrow'; ntTools(); }
  else if (act === 'undo') { d.strokes.pop(); ntPaint(d.strokes); }
  else if (act === 'clear') { d.strokes = []; ntPaint([]); }
  else ntDrawEnd(act === 'done');
});
// points as 0..1 of the picture, so the drawing fits any window size
function ntPoint(e) {
  const b = ntCanvas.getBoundingClientRect(), dpr = ntCanvas.width / b.width, r = ntRect();
  const x = ((e.clientX - b.left) * dpr - r.x) / r.w, y = ((e.clientY - b.top) * dpr - r.y) / r.h;
  return [Math.min(1, Math.max(0, +x.toFixed(3))), Math.min(1, Math.max(0, +y.toFixed(3)))];
}
ntCanvas.addEventListener('pointerdown', e => {
  const d = NT.draw; if (!d || e.button !== 0) return;
  e.preventDefault(); ntCanvas.setPointerCapture(e.pointerId);
  d.cur = { p: ntPoint(e), c: d.color, w: 5, a: d.arrow };
  d.strokes.push(d.cur);
});
ntCanvas.addEventListener('pointermove', e => {
  const d = NT.draw; if (!d || !d.cur) return;
  const [x, y] = ntPoint(e), p = d.cur.p;
  if (d.cur.a) d.cur.p = [p[0], p[1], x, y];  // an arrow: straight, from where you pressed
  else if (Math.hypot(x - p[p.length - 2], y - p[p.length - 1]) > .003 && p.length < 790) p.push(x, y);
  ntPaint(d.strokes);
});
const ntUp = () => { const d = NT.draw; if (!d || !d.cur) return; if (d.cur.p.length < 4) d.strokes.pop(); d.cur = null; ntPaint(d.strokes); };
ntCanvas.addEventListener('pointerup', ntUp);
ntCanvas.addEventListener('pointercancel', ntUp);

/* a drawing shows from its moment for 4 seconds of playback (and while paused there) */
function ntShowAt() {
  if (NT.draw) return;
  const on = ED && edReview() && NT.key === (ED && ED.game.key);
  const t = on ? edV().currentTime : -1;
  const n = on ? [...NT.notes].reverse().find(n => n.kind === 'draw' && t >= n.t - .3 && t <= n.t + 4) : null;
  ntCanvas.classList.toggle('show', !!n);
  if (n && NT.shown !== n.id + ntCanvas.offsetWidth) { NT.shown = n.id + ntCanvas.offsetWidth; ntPaint(n.strokes); }
  if (!n) NT.shown = null;
}
edV().addEventListener('timeupdate', ntShowAt);
edV().addEventListener('seeked', ntShowAt);
window.addEventListener('resize', () => { NT.shown = null; if (NT.draw) ntPaint(NT.draw.strokes); else ntShowAt(); });

$('#nt-mark').onclick = () => ntMark();
$('#nt-draw').onclick = () => NT.draw ? ntDrawEnd(true) : ntDrawStart();
// D draws, Esc cancels a drawing, Ctrl+Z undoes a stroke (M marks: it's the editor's "mark" key)
document.addEventListener('keydown', e => {
  if (!ED || !edReview() || !$('#editor').classList.contains('on') || e.target.closest('input, textarea, select')) return;
  if (NT.draw) {  // while drawing, the video's keys are off: Esc cancels, Enter saves, Ctrl+Z undoes a stroke
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); ntDrawEnd(false); }
    else if (e.key === 'Enter') { e.preventDefault(); ntDrawEnd(true); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); NT.draw.strokes.pop(); ntPaint(NT.draw.strokes); }
    else if (e.key === ' ' || e.key.startsWith('Arrow')) e.preventDefault();
    return;
  }
  if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === 'd' && !Object.values(edKeymap()).includes('d')) { e.preventDefault(); ntDrawStart(); }
}, true);
