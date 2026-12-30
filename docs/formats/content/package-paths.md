# The paths of new tags

Status: Built.
Code: `crates/formats/content/src/package/space.rs` (`space_of`, `place`, `split_made`, `short_path`), `crates/formats/content/src/package/manifest.rs` (`Manifest::own_path`, `may_make`, `hold_made`, `level_key`), `crates/tools/workspace/src/load.rs` (the check).
Switch: none.

```text
 halo2 \ user \ better-sniper-9f3ac21e \ effects\bang
 game           space: slug and id       short name
```

Everything new that a mod or a level made in Studio adds (tags, models,
sounds, effects, bitmaps) is in a folder of its own. The space is made once,
with the package or the level, so two of them never make a tag of the same
path. An edit to one of the game's tags keeps the game's path.

## The path

| Part | What it is |
|---|---|
| game | `halo2`, or `halo1` or `halo3` for a tag made from one under that folder |
| slug | the name when it is made, in lowercase letters, digits and `-`, at most 40 |
| id | 8 random hex digits. No account or player name is in it |
| short name | what the person or the agent called it |

Nobody types the first three. A maker takes a short name and puts the rest in
front (`App::own_path`, `package_doc::own_path` in Studio), and a path that has
them already stays. Lists, fields and titles show the short name, and the tip
the whole path (`content::package::short_path`).

## Where the space is kept

| Made | Kept in | Made by |
|---|---|---|
| A package, Unsorted too | `[package] space` of `package.toml` | `package_doc::new`, `package_doc::ensure_unsorted` |
| A level | `[package] space` of its `manifest.toml`, and its recipe ([maps.md](maps.md)) | `map.new`, and a copy of a level |

| Then | The space |
|---|---|
| It gets another name | stays |
| It is shared, exported or received | stays, so its tags are the same on every machine |
| A level is built again | stays |
| A new mod is made from changes, or a level is copied | a new one |
| A tag is moved to another package | the tag keeps its path, and the package that gets it notes the space in `[package] holds` |

Unsorted has no space until something is first saved in it. A dry run before
that answers the short name.

## What keeps a shared path

| Content | Path | Why |
|---|---|---|
| An edit, a patch, a `replaces` | the game's | it is the game's tag |
| A tag brought from another level (`take`) | that level's | it is the same for everyone with the disc |
| A Halo 1 or Halo 3 tag imported from the person's disc | `halo1\...`, `halo3\...` | the same |
| A level's clouds and far world (`clds`, `wrld`) | the one the game looks for | one a level, by that name |
| What a build derives from a tag | beside that tag | it is made again with each build |
| Our packages under `content/` | as written | they ship with the game and have no space |

## The check

`workspace::load::check_package`, which `package.check` and each build run, refuses an
item that adds a tag outside the folder of its package or of one in `holds`:

> effects\bang is a new tag outside the package's own folder: it is to be called halo2\user\better-sniper-9f3ac21e\effects\bang

A package with no space may add a tag anywhere but in another's folder. Studio
gives it a space with the first tag it makes there. When the package already
adds tags of its own elsewhere it makes none in it, and says to make a new mod.

## Levels

A level is known by its key (`content::package::level_key`), which carries the
game when it is not Halo 2:

| Written | Key |
|---|---|
| `zanzibar`, `maps\Zanzibar.map`, `halo2/zanzibar` | `zanzibar` |
| `halo3/zanzibar`, `halo3_zanzibar.map` | `halo3_zanzibar` |
| `halo1/beavercreek` | `halo1_beavercreek` |

The `maps` of an item, a level's authored light and its water go by the key, so
Halo 3's Last Resort (`halo3/zanzibar`) never reads what is saved for Halo 2's
Zanzibar. A class word such as `campaign` goes by the level's name in its own
game. A `sky-preset` names the game apart (`h3:zanzibar`, `SkyRoute`).

## Rules and limits

- A space is a slug, `-` and 8 lowercase hex digits (`valid_space`). A
  manifest with any other is refused.
- The sky light of a package (`crates/engine/level-light/src/sky_light_package.rs`)
  goes by the file name alone, so `halo3/zanzibar` and `zanzibar` are one there.
