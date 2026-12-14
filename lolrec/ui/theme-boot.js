/* CLIPCO — runs in <head> before first paint: puts the last saved look (skin, light/dark, density, accent)
   on <html> so the window doesn't flash the default one. settings.js keeps "clipco.look" up to date. */
(function () {
  var r = document.documentElement, look = {};
  try { look = JSON.parse(localStorage.getItem('clipco.look') || '{}'); } catch (e) { }
  var pinned = look.theme === 'dark' || look.theme === 'light';
  if (pinned) r.dataset.theme = look.theme;
  r.dataset.appearance = look.theme === 'dark' || (!pinned && matchMedia('(prefers-color-scheme: dark)').matches) ? 'dark' : 'light';
  r.dataset.style = look.style === 'windows' ? 'windows' : 'mac';
  r.dataset.density = look.density === 'compact' ? 'compact' : 'comfortable';
  if (look.density === 'compact') r.classList.add('compact');
  if ((look.buttons || look.style) === 'windows') r.classList.add('winctl');  // older caches had one value for both
  if (/^[a-z]+$/.test(look.accent || '') && look.accent !== 'blue') r.dataset.accent = look.accent;
})();
