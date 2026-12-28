# Live dashboard

The dashboard's main menu is the replica of the original Xbox dashboard's
([xdash.md](xdash.md)), and so is the Games screen behind it: the
replica's Memory files screen ([games.md](xdash/games.md), "The Games screen").
The replica's canvas stays up between the two (`XdashMenu`, its `screen`)
and fills the window at any shape.

GAMES flies the camera from the orb to the Games screen and B flies it
back; neither is a page transition. The Games screen's model is
`web/src/dash/gamesModel.ts`:

- One row, Halo 2, under the header GAMES (with the hours played signed
  in, NOT SIGNED IN signed out), its pod the box art's top middle.
- Its first line: the OPEN ISO badge opens an ISO with the browser's own
  file picker, remembers it and goes into the game through the room's TV;
  where the browser can't remember a file, or a pad pressed it, it goes to
  the couch, whose setup opens one. With a disc remembered it is PLAY, and
  an EDITOR badge opens Studio. H2 LIVE opens the stats site.
- Its next lines, read only: the signed-in player's cloud saves, each kind
  with its own icon, or one slot for each kind the cloud keeps (profiles,
  game variants, campaign saves, skulls and choices).

The other screens use a glass orb and recessed panels with brushed edges.

The cloud saves' data and its rules (below) are the service's; the Games
screen lists them but does not yet delete them.

A machine that has the save deletes it at its next sign-in and keeps a
copy under `deleted-elsewhere` ([live-cloud-saves.md](../cloud-saves/live-cloud-saves.md#conflicts)); one where it
changed since keeps it. The list and
the deletes use the existing cloud-save endpoints; deleting needs the
page on the server's own origin, like the other writes.
