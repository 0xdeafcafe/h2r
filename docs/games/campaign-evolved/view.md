# Campaign Evolved levels in Studio

`campaign-evolved-view` reads one Campaign Evolved level's IoStore container and
returns plain data for Studio. It does not write to the install or execute
the game's Unreal packages.

The view reports the container stem and mount point. Each source row names a
tag and its class, records the `.uasset` and `.ubulk` sizes when those files
are present, and reports the bulk payload's tag framing: group, definition
version and string count. The framing is the boundary between the current
container reader and the tag-definition parser. A payload that cannot be
framed keeps its source row and records the error.

The directory index is grouped by each package's parent folder. The UE
inventory counts `.umap`, `.uasset` and `.ubulk` files below `Levels/`.

When a caller supplies tag definitions, the view decodes the scenario's
ordered BSP and lighting references, player start positions and trigger
volume count, then reads each referenced BSP for its cluster, material and
instanced geometry counts. Studio uses `CAMPAIGN_EVOLVED_DEFINITIONS` when it names
the owner's local definitions directory. Without it, the container index and
framing inventory remain available.

The picker finder recognizes Campaign Evolved's Windows `.utoc` containers
by their IoStore header. `crates/games/campaign-evolved-view` also reads legacy `.pak`
directory indexes for a directly opened archive; a `.pak` has no scenario
facts unless it is an IoStore level container.

## Studio browser

The synchronous `campaign-evolved-view` reader remains available to tools.
Studio opens both single containers and folders with the worker in
`crates/apps/studio/src/app/campaign_evolved_scan.rs`. It indexes packages
before decoding tag payloads and publishes rows through a cursor-based API.
The [container browser API](../../apps/studio/agent-api/campaign-evolved.md)
describes its counters, selection and inspection results.

The Games page's **Files** pane filters by container, search words, file kind and state.
Selecting a row opens cached metadata in a read-only source document. **Inspect**
decodes the selected Halo tag on demand and shows bounded root fields.
The source browser stays visible, and package files expose metadata while
Unreal visual decoders are unavailable.
