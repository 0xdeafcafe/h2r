# Campaign Evolved levels in Studio

`campaign-evolved-view` reads one Campaign Evolved level's IoStore container and
returns plain data for Studio. It does not write to the install or interpret
the game's tag records.

The view reports the container stem and mount point. Each source row names a
tag and its class, records the `.uasset` and `.ubulk` sizes when those files
are present, and reports the bulk payload's tag framing: group, definition
version and string count. The framing is the boundary between the current
container reader and the tag-definition parser. A payload that cannot be
framed keeps its source row and records the error.

The UE inventory counts `.umap`, `.uasset` and `.ubulk` files below `Levels/`.
It is a file inventory only; it does not load or execute Unreal packages.

The picker finder recognizes Campaign Evolved's Windows `.utoc` containers
by their IoStore header. `crates/games/campaign-evolved-view` provides the read-only
inventory data for Studio.
