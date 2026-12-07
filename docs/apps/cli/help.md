# Command help

Every `h2` and `h2-tools` command prints help in one format, built by the
`cli-help` crate (`crates/apps/cli-help`). Status: built.

## What prints

```text
h2 --help            the commands, grouped by task, the common ones first
h2 help --all        the same list plus the developer groups
h2 help <cmd> ...    the same as h2 <cmd> ... --help
h2 <cmd> --help      one command: USAGE, summary, COMMANDS, OPTIONS, EXAMPLES, SEE
h2 <cmd> -h          the same
h2-tools help ...    the same three forms for the offline tools
```

`-h` and `--help` print to standard output and exit 0. An unknown flag, an
unknown command and missing arguments exit non-zero with the problem, the
closest known flag or command (`did you mean ...?`), the first usage line and
`Run <cmd> --help`.

## The format

| Section | Holds |
|---|---|
| `USAGE` | one line per form, `h2 <cmd> [OPTIONS]` |
| (summary) | one sentence |
| `COMMANDS` | sub-commands, only when there are some |
| `OPTIONS` | `--flag <VALUE>` and what it does, `(default x)` last; `-h, --help` is added |
| other tables | `ENVIRONMENT`, `EXIT STATUS`, a sub-command's own flags |
| `EXAMPLES` | two to four runnable lines |
| `SEE` | docs paths |

Tables align in columns and wrap at 80 columns; a name wider than 30 columns
sits on its own line with the description under it. The text is plain ASCII.

## Writing one

A command declares `static HELP: Help = Help { ... }` (fields in
`crates/apps/cli-help/src/lib.rs`) beside its parser; the opening line reads
`static HELP: Help = Help {` and the closing `};` stands alone at column 0.
The parser calls `HELP.exit()` for `-h`/`--help`, `HELP.unknown(&arg)` for a
flag it does not know and `HELP.error("what is wrong")` for bad arguments.

`h2`'s own list is `crates/apps/cli/src/help_index.rs` (`INDEX`); the tools'
is `crates/apps/h2-tools/src/help_index.rs`. Adding a command adds a row
there; the test `every_dispatched_command_is_listed` names the words `main`
dispatches.

## Checks

| Test | Fails when |
|---|---|
| `help_documents_every_flag` (one per parser file) | the file reads a flag its help omits, or the help lists a flag the file never reads (`assert_help_documented!`; its second argument lists exceptions, with a comment each) |
| `index_snapshot` | `h2 --help`, `h2 help --all`, `h2-tools --help` or `h2-tools help --all` changed; `H2_UPDATE_SNAPSHOTS=1` rewrites `crates/apps/*/tests/help/*.txt` |
| the width tests | a line is wider than 80 columns |

The flag test reads the flags as the `"--name"` string literals of the file
outside its `HELP` static and its `tests` module; a flag built with
`format!` needs an entry in the exceptions.
