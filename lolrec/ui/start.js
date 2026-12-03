/* Cicora — start-up. Loaded last, so every page's code exists before anything runs. */

(function loop() { tick().finally(() => setTimeout(loop, tickDelay())); })();
{ const q = new URLSearchParams(location.search);
  if (q.get('theme') || q.get('accent')) { previewLook = { theme: q.get('theme'), accent: q.get('accent') }; applyLook(); }
  if (q.get('chrome')) { document.documentElement.classList.add('native'); applyControls(q.get('chrome')); } } // screenshots
setTimeout(() => {  // deep links: #library, #matches, #editor, #settings, #editor/<match key>
  if (['library', 'matches', 'editor', 'settings'].includes(location.hash.slice(1))) go(location.hash.slice(1));
  if (location.hash.startsWith('#editor/')) {  // deep link: #editor/<match key>
    const key = decodeURIComponent(location.hash.slice(8));
    Promise.all([api.get('/api/clips'), api.get('/api/games')]).then(([c, g]) => { clips = c; gamesCache = g; openEditor(key); });
  }
}, 0);
document.addEventListener('visibilitychange', tick);
window.addEventListener('focus', tick);  // back to the window: catch up straight away
tick();
window.addEventListener('pywebviewready', setupNativeWindow);
setupNativeWindow();
loadMusic().then(() => S.hotkey !== undefined && renderSettings());  // fills the default-music picker
loadSettings().then(maybeWelcome); // editor shortcuts and the rest of your settings; the first-run question
