# Third-party media

Everything in this repository is either this project's own code and art
(the [WTFPL](LICENSE)) or third-party media, listed here with whose it is
and on what terms it ships. Nothing of the game itself ships: executables
and maps come from each visitor's own disc.

## The game's media, under the Game Content Usage Rules

| What | Where | Whose |
|---|---|---|
| The room's game case cover, the disc's face and the dashboard's orb | `web/halo2/public/room/cover.webp` | The retail Halo 2 box art: the owner's own picture, supplied with `room:cover` |
| The browser menu's score | `web/halo2/src/assets/menu-score.mp3` | The retail `mainmenu.map` cue, extracted from the owner's disc |

## The console, a model under CC BY

| What | Where | Whose |
|---|---|---|
| The room's Xbox console (`xbox.glb`, its tray, eject, power, ring and jewel cut from it) | `web/halo2/public/room/xbox.glb` | "XBOX (first generation)" by Marsoft (https://sketchfab.com/bear59814), CC BY 4.0; imported with `xbox_import.py`, which writes the credit into `roomCredits.json` |

## The recreated console media, the owner's recordings

| What | Where |
|---|---|
| The console's boot animation, played on the room's TV as the page loads | `web/halo2/public/room/xbox-boot.mp4` |
| The console's sounds: three dashboard ambience beds played mixed, and the drive's buzz | `web/halo2/public/room/sound/` |

## Designs, type and marks, by permission and licence

| What | Whose | Terms |
|---|---|---|
| Michroma, the dashboard's type | Vernon Adams | SIL Open Font License 1.1 |
| Great Vibes, the plaque's script | the Great Vibes Pro Project Authors | SIL Open Font License 1.1; `web/halo2/scripts/fonts/GreatVibes-OFL.txt` |
| The editor's fonts | each font's own authors | their own licences, alongside them in `crates/apps/studio/assets/fonts` |
| The GitHub mark, on the room's framed print | GitHub | GitHub's logo guidelines (https://github.com/logos): the mark may link to GitHub |

`web/halo2/src/roomCredits.json` mirrors the room's rows for the build
scripts to write into.

## Code linked into the game, under the GPL

Not in this repository: crates fetched at build time and linked into the
binaries. A binary that links them is distributed under their licence.

| What | Linked into | Terms |
|---|---|---|
| `infinitier_bik_decoder` and its `infinitier_datasource` (Francesco Cina, https://github.com/ufoscout/infinitier): the Bink 1 decoder that plays the disc's movies | `bink-hle` with `playback`: the native game, the apps and the browser's module | GPL-3.0-or-later; those binaries are GPL-3.0-or-later as distributed ([bink-hle.md](docs/audio/bink-hle.md#decoders)) |
