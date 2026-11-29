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

## The recreated console media, the owner's recordings

| What | Where |
|---|---|
| The console's boot animation, played on the room's TV as the page loads | `web/halo2/public/room/xbox-boot.mp4` |
| The console's sounds: three dashboard ambience beds played mixed, and the drive's buzz | `web/halo2/public/room/sound/` |

## Designs, type and marks, by permission and licence

| What | Whose | Terms |
|---|---|---|
| The Xbox dashboard's design, shown on the room's TV | Seton Kim, https://setonkim.com/xboxdashboard | His written permission to the project's owner: the use is non-commercial, he may review it, and he may ask for its removal at any time ([how](docs/runtime/web-room.md#credits)). His permission asks that he is credited with a link; this file keeps that record, the page's footer does not show it |
| Michroma, the dashboard's type | Vernon Adams | SIL Open Font License 1.1 |
| Share Tech Mono, the type of the lists on his screens | Carrois Type Design | SIL Open Font License 1.1; `web/halo2/public/room/seton/ShareTechMono-OFL.txt` |
| Great Vibes, the plaque's script | the Great Vibes Pro Project Authors | SIL Open Font License 1.1; `web/halo2/scripts/fonts/GreatVibes-OFL.txt` |
| The editor's fonts | each font's own authors | their own licences, alongside them in `crates/apps/studio/assets/fonts` |
| The GitHub mark, on the room's framed print | GitHub | GitHub's logo guidelines (https://github.com/logos): the mark may link to GitHub |

`web/halo2/src/roomCredits.json` mirrors the room's rows for the build
scripts to write into.
