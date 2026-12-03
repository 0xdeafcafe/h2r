# Project history in Git

Status: G1 built (create or open, status, diff, stage, commit, restore, per-asset log). Branches, merge, remotes and LFS hosting are not built.
Code: `crates/tools/workspace/src/history.rs` (the `git` calls, the rules), `crates/apps/studio/src/api/history.rs` (`history.*`), `app/history.rs` (state), `ui/history.rs` (the History window).
Tests: `workspace/src/history_tests.rs`, `studio/src/api/tests/history_tests.rs`.
Switch: none.

A project's authoring folder can be a Git repository. Studio runs the user's `git`, so the
history is theirs and works with their terminal, hooks and credential helper.

| Piece | Rule |
|---|---|
| Authoring root | A folder of its own, laid out as a package (`package.toml`, then the package model's items and levels). Never the data root or the tag tree, which hold the disc's content (`Roots::refuse_checkout` in `crates/tools/workspace/src/project.rs` refuses builds there) |
| Refusals | `history::refuse_data_root`: a root that is, holds or lies inside the data root or tag tree. `history::init`: a folder already a repository, or inside one (no silent nesting) |
| Start | `git init`, then `.gitignore` and `.gitattributes` are written before any file is added. No commit is made; the first status lists everything for review. Rules the user already has are kept and only missing lines are added |
| Ignored | `/maps/`, `/cache/`, `/out/`, `/workspace/generated/`, `*.map`, `*.h2package`, editor scratch (`history::IGNORE`): derived outputs are rebuilt from sources, never committed |
| LFS | The attributes file sends PNG, JPG, TGA, DDS, WAV, OGG, FLAC, MP3, GLB and FBX through Git LFS (`history::ATTRIBUTES`). The user installs and configures LFS with the standard client; without it Git stores the bytes. Studio has no LFS host, remote or fetch |
| Credentials, identity | Studio asks for neither. A commit without an author identity is refused with the `git config` lines to run |

## Operations

| Studio | Git |
|---|---|
| status | `status --porcelain=v1 -z -uall`, the branch from `symbolic-ref` |
| diff | `diff --no-textconv` of the working copy, `--cached` when staged, `--no-index` for a new file; a binary file or an LFS pointer is `binary` with no text |
| stage, unstage | `add -A --`, `reset -q --` (`rm --cached` before the first commit) |
| commit | `commit -m`, after the staged, message and identity checks |
| restore | `restore --source=HEAD --staged --worktree --`; a staged new file is only unstaged; an unstaged new file is refused |
| history of an asset | `log --follow -- <path>`; ask for the bitmap and its sidecar each |

The window (Browser, Packages: **History...**) lists the changed paths with their staged and
unstaged marks, shows the selected path's diff (additions green, removals red), stages and
unstages, commits staged files with a message, restores, and lists an asset's commits.
Every control is a `history.*` call ([agent API](agent-api/agent-api-workspace.md), "Project history").

## Not built

| Item | Note |
|---|---|
| Branches, merge, worktree snapshots | G2 |
| Package saves and builds routed through the authoring root | the window works on any folder, but the package document still writes under `<data>/packages` |
| Remotes, fetch, push, LFS object checks | not started |
