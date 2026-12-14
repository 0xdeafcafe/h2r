# Announcer lines

One WAV per medal of our own (docs/game/superbounce.md, "Medals";
docs/game/teabag.md), named by medal id: `superbounce`, `double-bounce`,
`triple-bounce`, `quad-bounce`, `chain-bounce`, `bouncetacular`,
`monster-bounce` and `incel`.
`super-ounce` is an alternate Superbounce take. Halo 2's own announcer lines
are not here; the game plays those from the disc.

**Placeholders.** These lines are AI-generated, not recordings of any
person or from any Halo game, and they will be replaced. This is a personal,
non-commercial fan project. Each is 44.1 kHz mono 16-bit PCM, its
silence trimmed, then matched to the retail announcer's mix by
`content-gen announcer-mix`: the median loudness (-14.5 LUFS integrated, peaks
under -0.5 dBTP) and the median balance of five bands around 2 kHz of the
English multi-kill and spree lines, measured from the owner's disc at run time
(`h2 sound shared 'sound\dialog\multiplayer\flavor\<line>' --out DIR`). Nothing
from the disc is stored here.

Run it as `cargo run -p content-kit --bin content-gen -- announcer-mix RETAIL_DIR SOURCE_DIR OUT_DIR`,
with RETAIL_DIR the exported retail lines and SOURCE_DIR the trimmed,
loudness-levelled sources.

Stored in Git LFS (`.gitattributes`).

## Firefight and Siege lines

The owner's own recordings, split at silences (ffmpeg `silencedetect`,
-30 dB, 0.35 s), trimmed, mono 44.1 kHz 16-bit, -14.5 LUFS and peaks under
-0.5 dBTP: `new-wave`, `wave-complete`, `round-complete`, `set-complete`,
`bonus-round`, `bonus-round-complete`, `lives-added`, `last-life`,
`game-over`, `skulls-off`, `all-skulls-on`, `<skull>-on` for each skull,
`attack`, `defend`, `final-round`, `site-captured`, `reinforcements` and
`round-over`. `firefight.wav` and `siege.wav` are the start lines below.
docs/game/firefight.md, "The announcer", and docs/game/rules-engine.md,
"Siege announcer lines", say when each plays.

## Game types

Firefight and Siege each have a spoken round-start cue. The build renders
the original phoneme scores in `start_lines.rs` as mono PCM WAVs. A
Studio recording named `firefight.wav` or `siege.wav` in this directory
takes precedence when its LFS content is available. Both clip IDs are
available in Studio's Sound tool and play through the game's announcer
queue.
