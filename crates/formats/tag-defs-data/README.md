# tag-defs-data

The checked-in tag definition files (`defs/*.txt`), one per group or shared
struct, and `FILES`, the table that lists them in parse order. `tags`
parses them; it does not hold them.

## Where it sits

Domain `formats`; no dependencies. The files change most weeks. Held in
`tags`, each edit rebuilt the hundred-odd crates that depend on it; held
here, an edit rebuilds this crate and the binaries that install it.

| Who | How |
|---|---|
| `h2`, `h2-editor` | `boot::install_tag_definitions()` at the top of `main` |
| a game run (`h2host`, `h2uwp`, `menu_cpu`) | `boot`'s run path calls the same |
| `h2-tools`, `h2-lab`, `studio-web`, `tags_gen` | `tags::defs::install(tag_defs_data::FILES)` at startup |
| `h2-web`, `web-runtime` | the same, in `h2_web::registry()` and `h2rt_init` |
| a test binary | `tag_defs_data::install_for_tests!();` in the crate root (`#[cfg(test)]`) or `tests/it.rs`, with this crate as a dev-dependency |

A read with nothing installed panics and names the fix.

## Layout

- `defs/*.txt`: the definitions, format in the doc below.
- `src/lib.rs`: `FILES` and `install_for_tests!`.

## Tests

The definitions' tests are `tags`': `cargo xtask test -p tags defs registry`.

## Docs

- [docs/formats/tags/tag-definitions.md](../../../docs/formats/tags/tag-definitions.md)
