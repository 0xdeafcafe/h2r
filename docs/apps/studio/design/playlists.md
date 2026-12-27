# Playlists

Status: Built. The 16 playlists Xbox Live finds matches for: what each one
plays, how many play it, and serving them on Live.
Code: `crates/apps/studio/src/ui/screens/playlists/` (`Playlists`), `crates/apps/studio/src/app/playlist_live.rs` (`PlaylistLive`), `crates/apps/studio/src/app/playlist_edit.rs` (`PlaylistEdit`), `crates/apps/studio/src/app/playlist_save.rs`, `crates/apps/studio/src/app/browser/playlists.rs`, `crates/apps/studio/src/app/live_account/send.rs` (`playlists`, `replace_playlists`), `crates/apps/studio/src/api/playlists.rs`, `crates/tools/hopper-edit/src/` (`HopperSession`, `players`).
Tests: `crates/apps/studio/src/ui/screens/playlists/tests.rs`, `crates/apps/studio/src/app/playlist_live_tests.rs`, `crates/apps/studio/src/api/tests/playlists_tests.rs`, `crates/tools/hopper-edit/src/players.rs`.
Switch: none.

```text
+-Playlists----------+ [Save][Open v][Export] | [Add a map v][Duplicate][Take out]
|  1  Rumble Pit  12 | +--------------------------------------------+ +-Playlist--Live: 1 change-+
| [2  Team Slayer  8]| | The game draws one of these for every      | | v The map picked    1 of 8 |
|  3  Team Skirm.  9 | | match, the ones with more weight more often| |   Level      [Lockout    v]|
|  4  Unused         | | +--------+ Team Slayer on Lockout          | |   Game type  [Team Slayerv]|
|  5  Big Team     7 | | |(picture| Slayer, teams     [100  ] 12.5% | |   Forge map  [As on discv] |
|  ...               | | +--------+                                 | |   Weight     [100        ] |
| 16  Unused         | | +--------+ Team Slayer on Midship          | | v Words                    |
|                    | | |(picture| Slayer, teams     [200  ] 25.0% | |   Title      Team Sl. 11/15|
|                    | | +--------+                                 | | v Players                  |
|                    | |                                            | |   Teams [2] Fewest [4] ... |
+--------------------+ +--------------------------------------------+ | > Fill it from an old one  |
 L picks another level, G another game type                           +-- Not as Live has them ----+
```

Playlists are a Live admin's. **Playlists** is in the Live menu for an admin
alone, and every other way in is refused for anyone else
([Live account](../agent-api/agent-api.md#live-account)).

## Where they come from

| Choice | Opens |
|---|---|
| On Live now | The playlists Live serves, with their Forge maps |
| The built-in ones | What Live serves until any are published |
| A file | A `multiplayer_hopper.dat`, as a console keeps it or as Live serves it |
| Blank | Sixteen unused |

**Save** writes them as a `playlist` item of the package being worked on, and
changes nothing on Live. The status line says where. **Export** writes a file
of its own.

## What a playlist plays

A row a map: the level's picture, the game type, the Forge map it is played
as, its weight, and how much of the time it is drawn. A playlist has 1 to 100.

Halo 2 has no voting. The game draws an entry at random for every match, by
weight, so the weight is the one control there is over what is played.

| Part | Takes |
|---|---|
| Level | Every multiplayer level, in a list with pictures and a search: the disc's, then the Map Pack's |
| Game type | The matchmaking ones, Firefight, those saved in the game, those of a `.h2variant`. One the game would not take is off, and says why |
| Forge map | The Forge maps of that level, in the packages that are on or saved in the game. Another level drops it |
| Weight | 1 to 1,000 |

A playlist plays only game types made from a script, so the disc's own are
not in the list ([the picker](../editor-play.md#playlists)).

## Its words and sizes

| Part | Holds |
|---|---|
| Title | 15 bytes. An accented letter takes two. F2 on the playlist row or title field edits it, Return keeps it and Escape puts it back |
| Description | 127 bytes |
| Kind | Free for all or teams, ranked or not, or clan matches. Its maps and words stay |
| Players | The fewest and the most in a match, or teams and the players in each. A match holds 16 |
| Old playlists | The ones Halo 2 had, with what can't be used here and why |

A blank or long title stays in the field with the reason beside it. **Shorten
it** keeps as much of a long title as fits. A long description stays as typed
with **Shorten it** under it, and Save waits for it.
A number that would not fit the others takes them with it. The sizes carry the
start waits and the party sizes, which the game needs to start a match of that
size (`hopper_edit::players::set`).

An unused slot shows the kinds a playlist can be made of. One taken off stays in
the list as `taken off` until the file is saved, and **Bring it back** returns it
whole.

## Live

The Live pane says what the open playlists would change for everyone, a
sentence each: a playlist taken off, a level more, a weight, a size. A press on
one shows it.

| Button | Does | Off when |
|---|---|---|
| Compare | Reads what Live serves. It changes nothing | Live is busy |
| Publish | Serves these. The ones before are kept on this Mac | They were not compared, the game would not take one, or Live serves these already |
| Put the last ones back | Serves the ones the last Publish here replaced. The ones it replaces are kept in their place | Nothing was published from here |

Publish reads what Live serves again first. When that is not what the page
compared with, someone else published since: nothing is sent and the pane says
so. Opening Live's playlists over unsaved ones asks first.

## In the browser

The page is the same one, open to anyone, with no Live
([Playlists in the browser](../../studio-web/web-editor.md#playlists)).

| Part | The browser's |
|---|---|
| On Live now, and the Live pane | Say "Not in the browser" |
| Export | **Download**: the file, and beside it one of the Forge maps it plays |
| A file | Its Forge maps are opened after it, from their own file |
| Level | Its picture is read from the disc that is open |
| Opening over changes that are not saved | Refused once, and done when it is asked again |

What differs is in `crates/apps/studio/src/ui/screens/playlists/web.rs`, and
h2studio's side of it in `native.rs` beside it.

## States

| State | The page |
|---|---|
| Nothing open | The four places playlists come from |
| Not an admin | Says so, with the way to the Live menu |
| Something the game would not take | A mark in the list, and the reason over the maps and in the Live pane |
| Reading or sending | A notice over the window |

## Keyboard

| Key | Does |
|---|---|
| Tab, arrows, Return | Every row, tool and field. A map is picked as the ring comes to it |
| N | Adds a map. The list stays open for more |
| L, G | Another level or game type for the map picked |
| Alt+Up, Alt+Down | Moves it. The order is only for whoever edits it |
| Cmd+D | Copies it after itself |
| Delete | Takes it out |

## Calls

`playlist.*` do all of this ([the calls](../agent-api/agent-api-methods-scripts.md#playlists)).
`playlist.live.publish` and `playlist.live.restore` are the owner's alone.

## Not here

| What | Where |
|---|---|
| The raw numbers of an entry | They lie inside its game type: pick another |
| How many are playing | [The web admin](../../../live/live-server/admin/live-admin.md) |
| Making a Forge map or a game type | [Forge](../../../extensions/forge/forge-map-variants-files.md), [Game types](game-types.md) |
