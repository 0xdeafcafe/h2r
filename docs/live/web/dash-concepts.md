# Live dashboard

The dashboard's main menu is the replica of the original Xbox dashboard's
([xdash.md](xdash.md)), and so is the Games screen behind it: the
replica's Memory files screen, with Halo 2's disc, game variants, map
variants, cloud saves, theater films and recent matches
([xdash.md](xdash.md), "The Games screen"). The replica's canvas stays up
between the two (`XdashMenu`, its `screen`).

GAMES flies the camera from
the orb to the Games screen and B flies it back; neither is a page
transition. On the Games screen A on the disc goes into the game (through
the room's TV), or into the room to set a disc up. The lists' contents are
the sample's (`sampleGames`) until each is wired to its data. The other
screens use a glass orb and recessed panels with brushed edges.

The cloud saves' data and its rules (below) are the service's; the Games
screen does not yet list or delete them.

A machine that has the save deletes it at its next sign-in and keeps a
copy under `deleted-elsewhere` ([live-cloud-saves.md](../cloud-saves/live-cloud-saves.md#conflicts)); one where it
changed since keeps it. The list and
the deletes use the existing cloud-save endpoints; deleting needs the
page on the server's own origin, like the other writes.
