# h1-tags

Halo 1's tag layouts and script slots, out of the shared format crates: `attachment`, `glow`, `lightning` (effect words), `conversation` and `ai_slots` (the wire contract between converted scripts and the runtime; `ai_slots` registers its marked calls with `hs` through `h1_tags::register()`), and `weapons` (the pickup glyph set, a `font::patch::Patcher`). See docs/dev/multi-game.md.
