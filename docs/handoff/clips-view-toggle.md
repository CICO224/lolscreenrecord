# Handoff: Clips page "View" setting (Timeline vs Grid)

Branch: `ui/cico-style` (cico-style UI, released as `v1.22.0-beta.2`). Base new work on it.

## Goal
Let people choose how the Clips page is laid out, from the Clips toolbar:

- **Timeline** (today's default): clips grouped under Year > Month > Day, and each game's videos
  collected in one game folder card (champion art, result, KDA, "Full game + 1 clip").
- **Grid**: one flat grid of clip cards, no date headers and no game folders, like the
  cico dashboard library grid.

The two looks already exist. Right now the code picks one from the sort order:

- `lolrec/ui/clips.js:274-276`: `byDay = sort === 'new' || sort === 'old'`. Newest/Oldest show
  Timeline; any other sort (score, length, size) shows Grid.
- `lolrec/ui/clips.js:289`: `timeTree(entries, 'video', 'cgrid')` builds Timeline;
  `entries.map(e => e.html)` builds Grid.

## What to build
1. **View switch in the Clips toolbar.**
   - Add a small segmented control "Timeline | Grid" in `#library .title-row` (`lolrec/ui/index.html`,
     the `<section id="library">` block). Put it next to the search field.
   - Use the existing `.seg` markup. A `.seg` in a title row is already styled as header tabs
     (`shell.css`).
2. **Save the choice in localStorage.** Use the key `clipco.clipsView` (`'tree'` | `'grid'`),
   default `'tree'`. Follow the `cicora.edView` pattern in `lolrec/ui/editor.js:95-101`.
3. **renderGrid** (`clips.js:253`): `byDay = view === 'tree' && (sort === 'new' || sort === 'old')`.
   In Grid view, sorting by newest/oldest still sorts, but shows a flat grid.
   Keep `#grid.tree` toggling as it is.
4. **Grid view card size.**
   - Grid cards should follow the shared `.card-grid` / `--grid-gap` tokens.
   - Check `html[data-density="compact"]` and both styles (`data-style="mac|windows"`).
5. **Command bar (optional).** Add "Clips: Timeline view" / "Clips: Grid view" to `lolrec/ui/command.js`.
6. **Don't break:**
   - multi-select (`clips-select.js`) and drag-to-folder
   - hover preview and the right-click menu
   - `updateFilterCounts()`
   - the empty-folder message
   - `treeOpen()` state

## Rules
- Use `el()`/textContent for new DOM. No `innerHTML` with clip data.
- Keep files under ~750 lines. If you add more than ~30 lines to `clips.js`, put them in `clips-ux.js`.
- Checks:
  - `python tools/check_ui.py`
  - `python -m unittest discover -s tests`
  - `cargo check` in `app/`
- Don't build installers or push tags. The owner publishes releases.

## How to check it visually without the app
Serve `lolrec/ui` with fake `/api/*` data and screenshot it with headless Edge
(`msedge --headless=new --screenshot`). The UI expects these shapes:

- `/api/clips` is a list of clips with **string** `id`s.
- `/api/settings` is `{settings, options}`.
- `/api/state` needs a `vision` object.
- `?theme=light|dark&chrome=mac|windows` pins the theme and the window buttons.
