# Live dashboard

The dashboard's main menu is the replica of the original Xbox dashboard's
([xdash.md](xdash.md)), and so is the Games screen behind it: the
replica's Memory files screen ([xdash.md](xdash.md), "The Games screen").
The replica's canvas stays up between the two (`XdashMenu`, its `screen`)
and fills the window at any shape.

GAMES flies the camera from the orb to the Games screen and B flies it
back; neither is a page transition. The Games screen's model is
`web/src/dash/gamesModel.ts`:

- Signed out, two rows. Halo 2 disc: its badge opens an ISO with the
  browser's own file picker, remembers it and goes into the game through
  the room's TV; where the browser can't remember a file, or a pad pressed
  it, it goes to the couch, whose setup opens one. With a disc remembered,
  the badge plays it. Halo 2 stats: its badge opens h2 Uplink.
- Signed in, the disc and one Halo 2 section: the hours played in the
  header, then the Uplink badge, the player's cloud saves and their recent
  matches (A opens the match on h2 Uplink), each kind with its own icon.

The other screens use a glass orb and recessed panels with brushed edges.

The cloud saves' data and its rules (below) are the service's; the Games
screen lists them but does not yet delete them.

A machine that has the save deletes it at its next sign-in and keeps a
copy under `deleted-elsewhere` ([live-cloud-saves.md](../cloud-saves/live-cloud-saves.md#conflicts)); one where it
changed since keeps it. The list and
the deletes use the existing cloud-save endpoints; deleting needs the
page on the server's own origin, like the other writes.
