# Studio design standards

| Colour role | sRGB | Use |
|---|---|---|
| Canvas / well / pane / popup / raised | `#191919` / `#1D1D1D` / `#232323` / `#2C2C2C` / `#323232` | Global bar and canvas / inputs / viewport strip and panels / menus / form buttons |
| Text / dim / faint | `#ECECEC` / `#B8B8B8` / `#909090` | Values and active labels / ordinary toolbar labels and readouts / units, counts and placeholders |
| Hover / press | `#2D2D2D` / `#3B3B3B` | Opaque fill over the control’s bounds |
| Selected / selected hover / selected press | `#373737` / `#414141` / `#484848` | Persistent choice and its pointer states |
| Accent and focus | `#96BCF2` | On bars, reserve blue for the primary verb, selected tool ink, a selected tab’s underline, the on-switch thumb and the 1 pt keyboard focus outline |
| Danger and status | `ERROR` `#F28478`, `WARN`, `OK`, `INFO` | Red for failure or destructive action. A status dot takes its semantic colour and has a text label |

## Toolbar controls

| Kind | Rest | Hover | Active (held) | Selected or open |
|---|---|---|---|---|
| Action | Bare dim verb. The pane’s primary verb uses blue Medium text | Hover fill, full text | Press fill, full text | Momentary. Primary text stays blue through hover and press |
| Tab, breadcrumb, segmented choice | Bare dim label | Hover fill, full text | Press fill, full text | Selected grey, full Medium text, 2 pt blue underline under the label |
| Tool | Bare dim label or icon | Hover fill, full ink | Press fill, full ink | Selected grey with blue label or glyph |
| Menu | Bare dim label with trailing stroked ▾ | Hover fill, full ink | Press fill, full ink | Press fill while open. The game menu adds a leading status dot |
| Picker | Bare dim label ending in … | Hover fill, full text | Press fill, full text | Momentary. Activation opens the picker |
| Toggle | Switch with well track and dim thumb on the left | Hover track, brighter border | Pressed raised track | Selected track, blue thumb on the right |
| Status | Dim text, optional semantic dot or passive badge | Same | Same | Read-only |

Selected tabs, tools and switches use the selected hover and press fills above. Disabled controls keep their position, take 45% opacity and ignore input. A disabled primary verb uses plain faint text. Unavailable commands with a reason show it on hover.

## Geometry

| Element | Logical points |
|---|---|
| Type and icons | Inter 13, caption 12. Use a single 16 pt Lucide outline in a square control when space is tight. Give icon-only controls their name in a tooltip |
| Controls | 26 high, 4 radius, 8 horizontal padding. Compact data controls are 22 high with 6 horizontal padding |
| Rows | Global bar 32 high with 10 at each end. Viewport strip 34 high with 8 at each end and 4 above and below |
| Spacing and rules | 6 between items, 2 between segments. Separate groups with a centred 1 × 16 rule in `#343434` and 6 on each side |
| Marks | Menu chevron 6 wide, 6 after the label. Switch 28 × 16 with a 10 pt thumb and 8 to its label |

The global bar and viewport strip draw controls through `ui::controls`. Each control has one visible label. Put a group into **More** when it no longer fits. The theme owns colour, shape and state painting. [Frame controls](frame.md#controls)

Code: `crates/apps/studio/src/theme.rs` and `crates/apps/studio/src/ui/controls.rs`. Tests: `palette_contrast`, `chrome_and_interaction_fills_are_grey` and `toolbar_selection_and_primary_use_accent_only_as_ink` in the theme.
