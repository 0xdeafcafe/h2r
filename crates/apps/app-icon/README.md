# app-icon

`h2 play` uses the game's plated icon from `content/app-icon`. The unbundled
`h2studio` Dock tile, About window and `ick.app` bundle share the Cortana
portrait in `assets/ick.png`. A personal or checkout `logo.png` overrides it.

## Where it sits

`apps`. Uses `host-dirs` for personal artwork. Used by `app`, `studio` and `cli`.

## Layout

- `src/lib.rs`: the embedded PNG (`DOCK_PNG`), `decode`, `encode`, `set_dock_icon` (the plated game icon) and `set_dock_icon_png` (any PNG).
- `src/ick.rs` resolves the logo overrides, scales the embedded portrait and draws a fallback if decoding fails.

## Tests

`cargo nextest run -p app-icon`.

## Docs

- [app.md](../../../docs/apps/app/app.md)
- [native-menu.md](../../../docs/apps/studio/native-menu.md#icks-mark), ick's mark and the logo slot
