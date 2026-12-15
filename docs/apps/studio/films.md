# Films & Screenshots

Status: Partly built. The browser, viewer and API are built and tested on invented films. The film player has not been run against a real `h2 theater play` session, and Finder can't open a `.h2film` in Studio because Studio has no app bundle.
Code: `crates/apps/studio/src/app/films.rs` (`Films`, `scan`, `read_film`, `read_shot`, `ClipRow`, `resolve_clips`, `add_clip`, `Player`, `ClipPlay`, `FilmOp`, `opens`), `crates/apps/studio/src/app/films/png_meta.rs`, `crates/apps/studio/src/ui/films.rs` (`draw`), `crates/apps/studio/src/play/film.rs`, `crates/apps/studio/src/api/films.rs`. Tests: `crates/apps/studio/src/app/films/tests.rs`, `crates/apps/studio/src/api/films.rs` (`tests`), `crates/apps/studio/src/headless/frame_shots.rs` (`films_and_screenshots_render_the_browser_player_and_viewer`).
Switch: none.

**Content → Films & Screenshots** (also in the command bar) lists the
owner's recorded games and screenshots from every data root, plays a film
in Studio's one game session, and shows a screenshot large. It also lists
Theater's saved clips of each film, plays a clip's range, and makes, renames
and deletes clips. Each page has
one large picture or grid with an inspector at the right.

```text
+-------------------------------------------------+-------------+
| Films & Screenshots    [Search......] Newest v  |  preview    |
| All 34 | Films 24 | Screenshots 10    Refresh   |  Lockout    |
| TODAY                                           |  [Watch]    |
| [thumb] [thumb] [thumb] [thumb]                 |  Map  ...   |
| YESTERDAY                                       |  Players    |
| [thumb] [thumb] ...                             |  Reveal Del |
+-------------------------------------------------+-------------+
```

## How it works

| Piece | What it does |
|---|---|
| Roots | `data_roots`: the active data root, then `data` and `data-vr` beside it, each only if it exists |
| Films | `<root>/films/*.h2film`, read with `film::LibraryEntry::read` (header and summary, no ticks inflated). A row has map, game type, variant, start time, length, players with team and score, and size (the film plus its `.h2stats`). An unreadable film still lists, with the reason |
| Screenshots | `<root>/screenshots/*.png` (the game's `h2-<ns>.png`; the time comes from the name) and `<root>/films/screenshots/*.png` (the film player's). Size comes from the PNG header. Map, camera, tick and film come from `h2:` text chunks when the picture has them |
| Scan | runs on a thread (`Films::rescan`) when the browser first draws and after Refresh, a delete or a capture. The agent API's lists read synchronously |
| Thumbnails | decoded off the UI thread (`Pictures`, at most 480 px on the long edge). A film shows a screenshot taken from it, else its map's card, else a tinted poster |
| Browser | search (map, game type, variant, player, file name, date), sort (Newest, Oldest, Largest, Longest, Map): beside the title while they clear the wider of the title and its counts, else on a row under the counts (`ui::films::head_group`); the All / Films / Screenshots / Clips segment (Clips lists the films with saved clips; **Content > Clips** opens the browser on it), cards grouped by day. Click selects, double-click opens. With nothing listed the empty state takes the whole width and no inspector shows. The inspector holds the preview, **Watch film** or **Open screenshot**, facts, players, **Reveal in Finder** and **Delete…**, which asks for confirmation in place |
| Retired films | a film recorded before the simulation hooks the last game on its root ran (`<root>/films/.simulation-hooks`) shows the reason in place of **Watch film**, does not open on a double-click or a drop, and `film.open` refuses it (`films::retired`; [theater.md](../../live/theater-state/theater.md#films-an-update-retired)) |

### The film player

Opening a film (`App::open_film`) queues `pair::Request::Film(FilmOp::Open)`.
`Play::start_film` then launches `h2 theater play <film> --editor
--editor-size <picture size>` as the session's process. The player builds
the game image first when it is out of date for this `h2` or the disc, as
`h2 play` does (`theater_cmd::run`, `boot::tier::prepare`), so the film
stays in Starting for that build.

Before a film replaces a game Studio started, **Stop game and watch**
asks for confirmation. Cancel keeps the current session. If another game
starts before playback, the confirmation expires.

Replaying or changing films needs no extra confirmation. Disconnect from a game started outside
Studio before opening a film.

The player's picture arrives through `render.picture` like any game's. Studio
reads `theater.state` every 200 ms (`play::film::POLL`) into
`app.films.player`.

| Control | Sends |
|---|---|
| Play / pause (Space, double-click the picture) | `theater.play` / `theater.pause` |
| Timeline (drag, kill marks from the state) | `theater.seek {tick}` on release |
| −10 s / +10 s (Left / Right) | `theater.seek` |
| Step (`.`) | `theater.pause` if playing, then `theater.step {ticks: 1}` |
| Speed ¼× ½× 1× 2× 4× 8× | `theater.speed` (the player takes 0.25 to 8) |
| Camera: Free, Follow, First person; a player's row | `theater.camera {mode, player}`. In Free, drag on the picture and W A S D Q E send `look` and `movement`, at most 20 times a second |
| Capture screenshot | `theater.screenshot`. Studio then writes `h2:map`, `h2:camera`, `h2:tick` and `h2:film` into the saved PNG (`png_meta::write`) |
| Stop film | ends the session |

A seek the player serves by restarting the film's game and running forward
shows as progress over the picture, not as an error. The text reads
"Starting the film's game again and running to 2:05" (`Seeking::line`), with
a bar for the part already run (`Player::seeking`).

### The screenshot viewer

The viewer shows one picture on a dark stage. **Fit** and **100%** set the
zoom, the wheel zooms around the pointer, dragging pans, double-click
switches between fit and 100%, and Left / Right or Previous / Next step
through the browser's order. The inspector shows pixel size, file size,
date, map, camera position, facing and field of view, tick and source
film. **Open level here** opens the map and puts the editor camera at the
picture's camera (`editor_camera`). It is off, with the reason, when the
picture has no map or camera.

### Opening from outside

`h2-editor <file.h2film>` opens the player, and `h2-editor <shot.png>` (a
PNG in a `screenshots` folder) opens the viewer (`films::opens`). Dropping
either kind of file on the window does the same.

### Clips

A clip is a saved in and out range on a film, with a title. Studio
keeps no clip store of its own. It reads and writes Theater's list:
one per data root, `<root>/films/theater-clips.json`
(`theater_ui::adapter::{Clip, load_clips, update_clips, clips_path}`).
The list Theater's Clips tab shows is the list Studio shows. A film's id
and its tick range identify a clip. The title is only its name.

```text
<root>/films/theater-clips.json        (Theater's list, locked on write)
   [{film, from_tick, to_tick, title}]
          │ load_clips                         ▲ update_clips
          ▼                                    │
 resolve_clips(root, clips, films) ──► ClipRow { film_path, map, tps, problem }
          │                                    │
          ├── inspector: Clips (browser and player)
          └── films.clips.list / .open / .add / .rename / .delete
```

| Piece | What it does |
|---|---|
| Scan | `scan` reads each root's list after its films and resolves each clip to the film of the same id on the same root (`resolve_clips`). A clip lists with `problem` when its film is gone, unreadable or retired, or when its out is past the film's end (`range_problem`). A list that can't be read is in `clip_problems` |
| Find | the browser's search matches a film by its clips' titles, and a film card counts its clips. `Films::find_clips` matches title, map and film id |
| Open | a click on a clip (`App::open_clip`) opens its film as **Watch film** does, with the same confirmation before a running game stops. The range waits in `Films::pending_clip` through that question and goes into `Player::clip` when the film starts. A clip of the film already playing seeks at once |
| Play | after each `theater.state`, `Player::clip_step` sends `theater.seek` to the in on the film's first state, and `theater.pause` once the film reaches the out. A seek back inside the range arms the stop again. **Replay clip** seeks to the in and plays. **Whole film** drops the range. The timeline shades the clip |
| Make | in the player, **Mark in** takes the current tick, and **Save clip** saves in to the current tick (`Films::add_clip`). A clip with no title takes Theater's "Clip N". A range already saved is refused, as Theater does |
| Rename, delete | in place on the clip's row. Delete asks first and leaves the film. A film's own Delete leaves its clips, which then list with the missing film as their problem |

A clip in the player is tied to the session. After a restart, the clip
is still in the list, and a click plays it again.

## Interfaces

| Method | Params | Result |
|---|---|---|
| `films.list` | `search?`, `sort?`, `root?` | `{roots, films: [row]}` |
| `screenshots.list` | `search?`, `sort?`, `root?` | `{roots, screenshots: [row]}` |
| `film.open` | `path`, `replace?` | the player (`Player::json`) |
| `film.control` | `op`: play, pause, seek `{tick \| seconds}`, speed `{speed}`, step `{ticks?}`, camera `{mode, player?, look?, movement?}`, screenshot, state, close | the player |
| `films.clips.list` | `search?`, `path?` (one film's), `root?` | `{roots, clips: [clip], problems: [{file, why}]}` |
| `films.clips.open` | `path`, `from_tick`, `to_tick`, `replace?` | the player, with `clip {root, film, title, from_tick, to_tick, ended}` |
| `films.clips.add` | `path`, `from_tick` or `from_s`, `to_tick` or `to_s`, `title?` | `{clip}` |
| `films.clips.rename` | `path` (or `root` and `film`), `from_tick`, `to_tick`, `title` | `{clip}` |
| `films.clips.delete` | `path` (or `root` and `film`), `from_tick`, `to_tick` | `{deleted, clips}` (the film's clips left) |

A clip row has `root`, `film` (the id), `film_path`, `title`,
`saved_title`, `from_tick`, `to_tick`, `from_s`, `to_s`, `length_s`,
`map` and `problem`. A clip is found by its film and range, so `root`
and `film` name one whose film file is gone. `films.clips.open` refuses a
clip with a problem and, like `film.open`, needs a window or `--serve`
and `replace: true` to stop a running Studio game. Edits and opens of a
film that is not there are `INVALID_PARAMS`. A refused edit (a range
already saved, out of the film, or no such clip) is `REFUSED`.

The fields are in [agent-api-extensions.md](agent-api/agent-api-extensions.md).
`film.open` requires a window or `--serve`. It refuses a retired film
with the reason in the row’s `retired` field. Replacing a running Studio
game requires `replace: true`. Commands other than `state` and `close`
require a playing film.

## Rules and limits

- Only Studio-captured film screenshots carry map and camera. The game's own `h2-<ns>.png` files have no text, so they can't use **Open level here**.
- Delete removes a film's `.h2stats` and `.h2film.saved` too. It refuses a film while that film is playing. Its clips stay in the list, with the missing film as their problem.
- Studio has no `.app` bundle or Info.plist, so the `.h2film` document type is not registered. Opening from Finder works only through the command line or by dropping the file on the window.

## Not verified

- A real `h2 theater play --editor` session: picture size, the 200 ms state poll, free-fly speed and seek progress on a long film.
- A clip's stop on a real session: the pause lands up to one 200 ms poll after the out, so the film shows a few ticks past it.

## Related

- [theater.md](../../live/theater-state/theater.md): the theater player and its `theater.*` methods
- [film-format.md](../../live/film/film-format.md): the film files
- [frame.md](frame.md): the bar's Content menu
