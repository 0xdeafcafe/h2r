# studio (`h2studio`)

![h2studio with Ascension open: Tools and the outliner on the left, the level in the 3D viewport, the selected weapon spawn's fields in the inspector](../../../docs/images/editor/window.jpg)

The editor suite on Dear ImGui (docking) + wgpu + winit: the shell, the
scenario tool with a 3D viewport and gizmo, the game variant tool and the
playlist (hopper) tool. The package is `studio`; the binary is
`h2studio`. Players start at
[docs/apps/studio/guide/editor-guide.md](../../../docs/apps/studio/guide/editor-guide.md);
developers at [docs/apps/studio/editor.md](../../../docs/apps/studio/editor.md).

```
cargo run --release -p studio -- [--disc <iso> | --map <file.map> | --folder <dir>] [--data <dir>]
cargo run --release -p studio -- --disc <iso> --pick <map> [--select <block>:<index>] --screenshot out.png
cargo run --release -p studio -- --disc <iso> --tool variants --variant 3 --screenshot out.png
cargo run --release -p studio -- --disc <iso> --hopper default --playlist 2 --screenshot out.png
scripts/editor-screenshots.sh     # the pictures of Studio in the docs, from your disc
```

`--screenshot` also takes scripted input (`--do`), crops and callouts; see
"Headless screenshots" in editor.md.

Fonts in `assets/fonts`: Selawik (SIL OFL 1.1, `Selawik-LICENSE.txt`), Inter
behind it (SIL OFL 1.1, `Inter-LICENSE.txt`), a
subset of Lucide icons (ISC, `Lucide-LICENSE.txt`), JetBrains Mono Regular
for code and the terminal (SIL OFL 1.1, `JetBrainsMono-LICENSE.txt`) and a
private-use cut of Symbols Nerd Font for the terminal's icons (MIT,
`SymbolsNerdFont-LICENSE.txt`; `README-symbols.txt`).
