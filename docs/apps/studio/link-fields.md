# Link fields

Status: Built. Empty tag fields have a searchable picker and a drag handle.
Code: `fields/reference.rs`, `fields/picker/link.rs`, `app/interact.rs`, `app/graph/field_links.rs`.
Tests: `link_field_drag_validates_the_destination_and_undoes_once`, `links_scan_one_group_and_preserve_distinct_fields`.
Switch: none.

| In the well | What it shows |
|---|---|
| Empty with a declared kind | **No sound**, **No text list**, or the kinds the field accepts |
| Empty with no declared kind | **Any tag** |
| Holds a tag | Its name, Open, Clear, Pick and the link handle. Sound also has Play |
| Missing tag or reserved zero | The missing datum or **Unused (0)** and the reason |

## How it works

| Action | Result |
|---|---|
| Click the empty well or press Return | Search the tags the field can use. **Likely** counts other tags that use each target in this field. **Recent** shows links made in this session |
| Press a kind at the left | List the tags of that kind alone, where the field takes several. The kinds this field is most used with stand first, and **All kinds** lists everything again |
| Point to a choice or use Up and Down | See its preview when available. Return links the selected tag. Right plays a selected sound |
| Type a search | Match the kind, name or path. The words of English text lists also match when the level's locale table is readable |
| Drag the ring | Compatible Library rows, tag tabs and linked fields light up. Hold over the level tab to enter the level. Aim at a placed thing to link its tag |
| Let go on a lit target | Write the link as one undo step. A linked field lends its tag |
| Press Escape | Close the picker or cancel the drag |

**New** opens the creation flow for the field's kinds. A new sound opens
the Sound editor. **Find in the Library** carries over the search.
A tag in another level needs to be brought into this level before the
field can name it. The picker shows that reason on its suggestion.

## Interfaces

| Method | What it gives |
|---|---|
| `tag.reference {tag, path}` | The current value, empty placeholder and availability of its controls |
| `tag.choices {tag, path, query?, kind?, limit?}` | The allowed tags, same-field suggestions and recently linked tags |
| `drop.check {payload, target}` | The same eligibility and reason as a drag |
| `drop.apply {payload, target}` | One undoable link |

Use `payload: {"field":{"tag":"weap:example","path":"parts[0].item"}}`
with `target: {"tag":"tag:itmc:example"}`,
`{"field":{"tag":"weap:other","path":"parts[0].item"}}` or
`{"placement":{"block":"vehicles","index":0}}`. The field and target
have to be in the same level. The target's exact tag kind matters.

## Rules and limits

| Data | Rule |
|---|---|
| Field path | The tag format, nested list offsets and datum offset identify the field. List indices are omitted, so each element can contribute to the same suggestion |
| Usage count | A peer counts once across its repeated elements and level copies |
| Indexing | The first picker or `tag.choices` for a kind starts its scan on a worker. It reads only files of that kind and keeps the result for that Library index |
| Level opening | The usual Library index and its cache format require no field-path work |
