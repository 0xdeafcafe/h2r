# host-data

The dedicated host's game data: build the owner's bundle from their disc, and fetch, verify and cache it on a host. The bundle is private to its owner and never enters the repository.

## Where it sits

`live`. Uses `bots`, `content`, `map`, `vfs` and `xiso`. The `cmd-host` command builds and provisions bundles through this crate.

## Layout

- `src/bundle.rs`: building the bundle.
- `src/bundle/stores.rs`: verifying private shared resource stores against the disc.
- `src/bundle/kits.rs` packages staged Firefight kits, records refused maps and keeps the matching unstripped maps.
- `src/bundle/nav.rs`, `src/bundle/image.rs`: the bots' nav data and the game module.
- `src/tar.rs`: the archive writer.
- `src/lib.rs`: `Manifest`, `provision` and `provision_with` (fetch, verify by SHA-256, cache), and placing a bundle's bot data and Firefight kits in a host's data root (`install_bot_data`, `install_firefight_kit`).
- `src/cli.rs`: `bundle_cmd`, the bundle command.

## Firefight

Desktop [`cmd-host`](../../apps/cmd-host/src/host_cmd/kits.rs) supplies a `KitBuilder` for `h2 host bundle`. It reads the tag tree once and writes each kit into the bundle's staging directory. The headless host installs packages from the verified bundle without linking the offline builder.

## Tests

`cargo xtask test -p host-data` tests a synthetic DVD directory with a `default.xbe` and a few maps with real headers. `cargo xtask test -p cmd-host` checks the desktop kit builder and the provisioned package against the player's package.

## Docs

- [dedicated-host.md](../../../docs/live/live-server/dedicated-host/dedicated-host.md)
- [dedicated-host-build.md](../../../docs/live/live-server/dedicated-host/dedicated-host-build.md)
