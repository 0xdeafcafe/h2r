# app-icon

The app icons where no bundle carries one. Bare executables have no `.icns` for macOS to show, so `h2 play` gives its Dock tile the game's plated icon from the art in `content/app-icon`, and `h2studio` gives its tile ick's icon: the owner's `logo.png` in `crates/apps/studio/assets/about/` when the checkout has one, else ick's mascot, which this crate draws from shapes. `ick.app` builds its `.icns` from the same icon.

## Where it sits

`apps`. No workspace dependencies. Used by `app`, `studio` and `cli`.

## Layout

- `src/lib.rs`: the embedded PNG (`DOCK_PNG`), `decode`, `encode`, `set_dock_icon` (the plated game icon) and `set_dock_icon_png` (any PNG).
- `src/ick.rs`: ick's icon: `icon` and `png` (the logo slot, else the mark), `render` (the drawn mascot at any size), `LOGO_PATH`.

## Tests

`cargo nextest run -p app-icon`.

## Docs

- [app.md](../../../docs/apps/app/app.md)
- [native-menu.md](../../../docs/apps/studio/native-menu.md#icks-mark), ick's mark and the logo slot
