# Studio design standards

## References

| Reference image | Detail to carry into Studio |
|---|---|
| Assembly, `assembly-sheet.webp`, panels 2, 5 and 6 | Flat near-black frame, active document tab, status strip, dense label/value/type columns and thin outlines around nested blocks |
| Baboon, `baboon-sheet.webp`, panels 2, 4 and 6 | A coloured shape beside each type name and path. Viewport title left, Camera and View menus right, layers in a checkbox list |
| Foundation, `foundation-hr-foundation.jpg`, scenario inspector | Field help beside labels, units beside values, Open and Clear beside references, element commands on the block header, writable tags distinguished in the tree |
| Reach Sapien, `hr-sapien.jpg`, hierarchy, properties and game window | Group instances by kind, put selection fields directly below the list and keep pointer and camera coordinates along the viewport edge |

## Toolbar controls

| Element | Treatment |
|---|---|
| Frame | Square edges and solid fills. Canvas `#191919`, wells `#1D1D1D`, panels `#232323`, popups `#2C2C2C`, raised buttons `#323232`, internal rules `#343434` |
| Text | Values `#ECECEC`, ordinary labels `#B8B8B8`, units and counts `#909090`. Give the primary verb Medium weight |
| Interaction | Bare commands at rest. Hover `#2D2D2D`, press `#3B3B3B`. A persistent tool or view uses `#373737`, then `#414141` on hover and `#484848` while pressed |
| Accent | `#96BCF2` on the active document, the selected tree row’s 2 pt leading rule, keyboard focus and the 2 pt strip beneath the drawer/status row |
| Documents | The strip below the global bar names open levels, tags and tools, one tab per document. Use dark text on the active blue tab. A tag's tab leads with its type glyph and ends in its scope chip (**This map**, **All maps**: caption text in a 1 pt outline). A preview tab's name is faint with a dotted rule under it until it is kept. Keep **Documents** overflow and **Open level** at the end of the strip, using the same chevron as other menus |
| Level editor tabs | Keep one row beside the preview. Use a coloured type glyph, a short label and the full name on hover. Put tabs that do not fit in the trailing **»** menu, in reading order. Give the active job Medium text and a 2 pt blue underline. If the active job is in overflow, underline **»** |
| Navigation | Selected lens, drawer tab and breadcrumb use Medium text and a neutral underline. A menu ends in a stroked ▾, a picker in … |
| Settings | A checkbox shows a tick. A switch moves its thumb. Disabled controls retain their place and expose the reason when available |
| Viewport | Title on the left. Camera groups framing, fly speed and mode. View groups display choices and layer checkboxes. Overflow commands remain available from More |

## Type glyphs

Use the same glyph in the tag tree, path, inspector header and level tabs. Paint the glyph alone. Each common type has a distinct silhouette, and the type name or FourCC remains available when hues are hard to distinguish.

Placement glyphs use their marker family’s colour from `crates/formats/game-markers/src/look.rs`.

| Kind | Glyph shape | sRGB |
|---|---|---|
| Biped, character | People | `#D55E00` |
| Scenario, structure BSP | Folded map | `#009E73` |
| Model, render model | Package | `#56B4E9` |
| Weapon | Crossed swords | `#E69F00` |
| Vehicle | Car | `#0072B2` |
| Scenery | Mountain | `#DBDBDB` |
| Sky, fog, weather | Stars | `#56B4E9` |
| Shader | Stacked layers | `#009E73` |
| Bitmap | Picture | `#F0E442` |
| Sound, sound scenery, dialogue | Speaker | `#CC79A7` |
| Crate | Box | `#DBDBDB` |
| Equipment / item collection / projectile | Shield / tray / crosshair | `#E69F00` |
| Device, machine, control | Cog | `#009E73` |
| Collision, physics | Focus brackets | `#CC79A7` |
| Animation | Four arrows | `#E69F00` |
| Cinematics | Play | `#56B4E9` |
| Game types | Flag | `#E69F00` |
| Light, lightmap | Eye | `#F0E442` |
| Effect / decal | Bolt / palette | `#D55E00` / `#CC79A7` |
| HUD, UI, globals | Sliders | `#56B4E9` |
| Strings / unclassified tag | Scroll / file | `#DBDBDB` / `#B8B8B8` |
| Player start / objective flag | People / flag | `#56B4E9` |
| Netgame equipment / starting equipment | Bolt / knife | `#E69F00` |

## Inspector

| Row | Layout |
|---|---|
| Level | The document tab names the level and the job tab names the editor. Put the additional scenario and placement views in the Scenario editor's view picker. Put level facts in two caption lines. Follow with the **Hierarchy \| Tags** segmented control, its list, selection Properties and the collapsible Placement tool |
| Hierarchy | Give each kind a coloured glyph and count. Align Name, Type and Team in the expanded list. For an unnamed placement, dim the type or palette name in the Name column and append its index in caption text. Bound the list height so selected properties stay close |
| Tags | Same table as Hierarchy: each tag group has its glyph, plural name and count, and Name, Type and Size columns. Filter chips sit beneath the path filter, each with the type's glyph and a caption on the input well; an active chip uses the selected fill. Put **Edited** after the name in caption text. Mark the tags of selected placements as selected rows |
| Scalar | Align label, unit and value across rows. The label carries the schema help as its tooltip; the unit (**wu**, **deg**) shows once, faint, at the label column's end. A dim label is the map's value; an edited one is bright with an accent square that puts the map's value back. A selection that differs reads **Mixed**. See [Properties](editor-scenario.md#properties) |
| Transform | Position and rotation each have three inline fields. Axis letters identify each component alongside its colour. Keep units outside editable numbers. A facing has a dial beside its number |
| Reference | Show the type glyph and path. The path opens the picker. **Open** follows the target and **Clear** removes the reference. Keep read-only navigation available |
| Block | Thin square outline around the disclosure header and expanded body. Keep element navigation and **Add**, **Insert**, **Duplicate**, **Delete** with the block they affect |
| Tree state | Neutral label tints distinguish writable and read-only tags. Mark changed tags in text as well. The selected row retains its blue rule |
| Colour | Type colours belong to glyphs. Axes and meters can use data colours. Labels, field wells and block outlines stay neutral |

## Geometry

| Element | Logical points |
|---|---|
| Type | Inter 13, captions 12. Bundled Lucide outlines for type glyphs and commands |
| Controls | 26 high, 8 horizontal padding. Compact data controls 22 high, 6 horizontal padding |
| Rows | Global bar 32 high, 10 at each end. Viewport rail 34 high, 8 at each end |
| Spacing | 6 between ordinary controls, 2 between segments. Group divider 1 × 16 with 6 on each side |
| Focus | 1 pt inset outline. The blue document uses dark focus ink against its fill |

Shared drawing lives in `crates/apps/studio/src/theme.rs`, `theme/type_glyph.rs` and `ui/controls.rs`. [Frame controls](frame.md#controls)
