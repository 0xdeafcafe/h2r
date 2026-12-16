# Game type presets: a game type and its variants in one `.rules` file

Status: Built in the language, the record builder, the import, Studio, the built-in list and the default hopper, which name presets by reference.
Code: `crates/formats/rules/src/preset.rs` (`Preset`, `render`, `splice`), `lang/parse.rs` (`Parser::preset`), `lang/check.rs` (`Cx::presets`), `crates/formats/variants/src/game_type.rs` (`record_for_preset`, `from_preset`, `preset_of`, `import`). Tests: `rules::preset::tests`, `variants::game_type::tests`.
Switch: none.

A game type is one `.rules` file: its rules, its `settings`, and its
presets. A preset is a named variant of the game type: the settings,
record settings and option values a `.h2variant` holds, written as a
block of the file. The rule that must hold: the record of a preset is
the script's own record with the preset laid over it, and nothing else,
so the same file gives the same variant everywhere.

```text
rules "Slayer+" 1                   preset "Pro"          preset "Quick"
type slayer                         +-------------------+ +-------------------+
option kill_points: int 1..5 = 1    | score_limit = 50  | | time_limit = 300s |
settings { score_limit = 25 }  -->  | motion_sensor =   | |                   |
on kill(victim, killer) { ... }     |   false           | |                   |
                                    | kill_points = 2   | |                   |
                                    +-------------------+ +-------------------+
        one IR, one hash                 record_for_preset: the script's
                                         record, the preset over it
```

## How it works

### The block

```text
preset "Pro" {
    about "Fifty kills, no radar."
    score_limit = 50
    motion_sensor = false
    kill_points = 2
    pace = fast
    grace = 10s
    setting_15 = 1
}
```

A line is one of three, one a line or `;` between them:

| Line | Names | Checked as |
|---|---|---|
| a row of `rules::settings::TABLE` | `score_limit`, `gravity` | the `settings` block's lines: `setting.unknown`, `setting.twice`, `setting.type`, `setting.value` |
| one of the script's options | `kill_points` | the option's type and range; an enum takes a value's bare name or `Pace.fast`, a time whole seconds |
| `setting_<n>` | a record setting no row names | a whole number; a number a row names is `setting.raw` ("setting_91 has a name: write team_play"); the record's clean-up holds its range when the variant is made |

`about "..."` is the variant's description, at most 150 characters. A
preset's name is a variant's name (1 to 31 characters, no `|`), unique in
the file regardless of case (`preset.twice`, `preset.name`); a file holds
at most 32 (`preset.many`). `preset` is a header word only before a
string: a handler may still name a variable `preset`.

### Not in the IR

The compiler checks the presets and hands them back beside the blob
(`lang::Compiled::presets`). They are not encoded: the blob, and so the
script's hash, is the same whatever presets the file holds
(`presets_leave_the_scripts_hash_alone`). Editing or adding a preset
orphans nothing, and every preset's variant names the one script.

### The record of a preset

`variants::game_type::record_for_preset(ir, preset)`:

1. The script's settings with the preset's rows laid over them
   (`Preset::settings_over`), through `portable::settings_record`, which
   picks the stock record as a script's own variant does.
2. Each `setting_<n>` through `GameVariant::set`, then `record::refused`.
3. The preset's name, and the mode-2 reference: the script's hash
   prefix and the option bits of the preset's options over the defaults.

`from_preset` makes the `.h2variant` of it: that record, the preset's
`about` (else the script's), and the script with its source. A preset's
extras (gravity, speed and the rest) are the script's and the preset's
(`Bundle::of_preset`), where a script's own variant keeps only the
script's.

### Import

`.h2variant` survives as the import from Halo 2 and as the export a
playlist entry or Live needs. `preset_of(ir, script, record, name,
about)` is the preset that makes a record: every row whose value differs
from the script's own record, every other record setting that differs by
number (settings that share a field, the score settings 1 to 9, count
once), and every option the record sets off `ir`'s default. The options
are read with `script`, the script the record names, and carried onto
`ir`'s by name (`options_onto`), since the file's script may have moved
on. It returns what the preset still cannot carry, each by name and why,
so an import warns of it:

| Not carried | Warning |
|---|---|
| a setting the preset's record cannot hold | `<our name> (setting <n>)` |
| an option `ir` lacks, of another kind, out of range or not one of its names | `option kill_points = 4: past Count's range 1..3`, `option bonus = true: Count has no such option` |
| option bits no option of the named script holds | `option bits 0x... that no option of <script> holds` |
| the options of a script whose source is not at hand | `the options of the script it names (hash prefix ...)` |

Retail Slayer's suicide and death point loss (settings 29 and 30, type
area bits 1 and 2, read by `SLAYER_KILL`) are the built-in Slayer
script's options `suicide_costs` and `death_costs` (`TYPE_OPTIONS`): a
retail record imported into a file whose script declares them sets them.
A `uses slayer` file's record (with no team play) keeps no type area, so there they are
warned of as `Slayer's suicide point loss (setting 29)`.

`import` files a variant under its game type: the script its record
names (the file's own source, else one the caller knows by hash prefix),
or, for a retail record with no script, a file that uses the built-in
(`builtin_source`: `rules "Slayer" 1`, `type slayer`, `uses slayer`). The
preset joins the file the caller already has for that game type; a name
the file holds already gets a free one (`Pro 2`). A variant that names a
script whose source is not at hand does not import (`NoSource`).

### Preset references

A list or a playlist names a preset as `<game type>/<preset name>`: the
stem of the game type's file and the preset's name, as written
(`slayer/Team Slayer`). `rules::builtin::PresetRef` parses and writes it.

| Where | Written | Resolved by |
|---|---|---|
| a package's `variant` item | `preset = "slayer/SWAT"`, no `source` (`content::package::Item::preset`) | `Registry::from_sources`: the preset of the set's game type with that key, else a line in `problems` |
| `rules::builtin::MATCHMAKING` | the key, with the game type's `source` and `preset` | `variants::game_type::entry` |
| a playlist entry | `variant = "slayer/Team Slayer"` (`content::playlist::Entry`) | the set's matchmaking keys (`workspace::hopper_fragments`, `live_proto::hopper::defaults::builtin_variant`) |
| Live's admin API and the web hopper builder | the variant key | `builtin_variant` |

A reference is resolved against a game type the set has: a retail
type's script or a scripted game type, not a settings script or another
preset. The entry it makes (`rules::builtin::Script` with `preset`) is
named by the preset, on the game type's engine, with the game type's
source; its record is `record_for_preset`'s, so it names the game type's
script. `variants::game_type::entry(source, preset)` makes the variant
of either kind of entry: the preset's, or the script's own.

### Editing one block

`rules::preset::render` writes a preset as source (rows by index, then
options, then record settings) and `splice(src, name, text)` replaces the
named block, adds one after the last preset (or at the end), or removes
one with the blank line before it. It returns `None` for text that does
not parse, so an editor never rewrites a file it cannot read. A rendered
preset compiles back to the same preset
(`render_writes_what_compiles_back_to_the_same_preset`).

## Interfaces

- `rules::lang::diagnose` gives `Compiled::presets`; `rules::preset`
  holds `Preset`, `render`, `splice`, `spans`, `check_name`.
- `variants::game_type` makes records and `.h2variant` files of presets
  and imports variants as presets.
- Studio's game type page edits presets through `splice`
  ([game-setup.md](../../apps/studio/game-setup.md#game-type-page)).
- The web workbench writes and removes preset blocks with the same
  rules in TypeScript (`web/src/lib/gameTypes.ts`: `presetBlocks`,
  `renderPreset`, `splicePreset`; tested against this module's cases in
  `web/test/game-types.test.ts`), and its Presets panel downloads each
  preset's `.h2variant`
  ([web-app-pages.md](../../live/web/web-app-pages.md#game-type-scripts)).
- `h2 rules check` prints each preset's line (`preset "Pro": 3 settings,
  1 option, record engine 2 (Slayer)`) and refuses a preset whose record
  `record_for_preset` refuses (`crates/apps/h2-tools/src/rules_cmd.rs`,
  `check_text`).
- `h2 variants port` and `h2 variants migrate DIR` import variants as
  presets of `<script name snake_case>.rules` files; `h2 variants
  from-script FILE --preset NAME` writes a preset's `.h2variant`
  (`crates/apps/h2-tools/src/variants_cmd.rs`,
  [variants.md](../variants/variants.md#portable-files)).
- Live publishes a game type whole at `/v1/game-types` and derives each
  preset's `.h2variant` at `/v1/game-types/{hash}/presets/{name}/h2variant`
  ([live-api-rules.md](../../live/live-server/api/live-api-rules.md#game-types)).

## Rules and limits

- A preset sets what a `.h2variant`'s record holds through rows,
  options and record settings; bytes of the record that are no setting
  (the unknown tail) are not carried.
- A `uses` script has no options, so its presets name settings only.
- Presets are root-file only: a module named with `use` may hold none
  that the root file's editor rewrites.

## Not verified

- A preset's variant played through Custom Games or a playlist on a
  running game. The tests stop at the record and the `.h2variant`.

## Related

- [rules-editors.md](rules-editors.md#what-the-editors-do): what the
  language server and the grammars do in a preset block.
- [rules-variants.md](../variants/rules-variants.md): the `settings`
  block, the record of a script.
- [variants.md](../variants/variants.md): the record and `.h2variant`.
