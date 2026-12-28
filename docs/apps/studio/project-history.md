# Keep a package in Git

Status: G1 built (create or open, status, diff, stage, commit, restore, per-asset log) and G2 local branches (list, recent commits, fork, safe switch, stale-view refusal, Studio drafts shown apart). Merge, remotes and LFS hosting are not built.
Code: `crates/tools/workspace/src/history.rs` (the `git` calls, the rules, the switch checks), `crates/apps/studio/src/api/history.rs` (`history.*`), `app/history.rs` (state, `App::history_drafts`), `ui/screens/package/repository/` (the package's controls: `past.rs` branches and commits, `files.rs` the files and the diff, `commit.rs` the next commit, `asks.rs` its two questions).
Tests: `workspace/src/history_tests.rs`, `studio/src/api/tests/history_tests.rs`, `ui/screens/package/repository/past.rs` (switch controls), `ui/screens/package/tests.rs` (file selection).
Switch: none.

A project's authoring folder can be a Git repository. Studio runs the user's `git`, so the
history is theirs and works with their terminal, hooks and credential helper. Studio reads and writes the repository you open or start in the package's
About pane. Its controls operate on that folder and its local branches.

| Piece | Rule |
|---|---|
| Authoring root | The selected local package's own folder, or an authoring folder outside the game data. An eligible local package has a manifest and files that can leave the computer. |
| Refusals | `history::refuse_data_root`: game-data roots and their contents, except the selected eligible package folder. `history::init`: a folder already a repository, or inside one (no silent nesting) |
| Start | `git init`, then `.gitignore` and `.gitattributes` are written before any file is added. No commit is made; the first status lists everything for review. Rules the user already has are kept and only missing lines are added |
| Ignored | `/maps/`, `/cache/`, `/out/`, `/workspace/generated/`, `*.map`, `*.h2package`, editor scratch (`history::IGNORE`): derived outputs are rebuilt from sources, never committed |
| LFS | The attributes file sends PNG, JPG, TGA, DDS, WAV, OGG, FLAC, MP3, GLB and FBX through Git LFS (`history::ATTRIBUTES`). The user installs and configures LFS with the standard client; without it Git stores the bytes. Studio has no LFS host, remote or fetch |
| Credentials, identity | Studio asks for neither. A commit without an author identity is refused with the `git config` lines to run |
| Stale view | `Status::state` fingerprints the branch, `HEAD`, every changed path and each changed file's size and time. Every edit passes the state it was made from (`expect`); `Repo::expect` refuses it once anything moved, so a restore never discards an edit made after the diff was read |
| Studio drafts | Unsaved edits held in Studio (`App::history_drafts`: dirty tabs, else dirty tools, and every HaloScript text draft with changes the map does not hold, shown or not) are not files, so no status, stage or commit sees them. The window names them apart; a commit answers with them; a switch that moves files is refused while any is held |

## Operations

| Studio | Git |
|---|---|
| status | `status --porcelain=v1 -z -uall`, the branch from `symbolic-ref`, `HEAD` from `rev-parse` |
| diff | `diff --no-textconv` of the working copy, `--cached` when staged, `--no-index` for a new file; a binary file or an LFS pointer is `binary` with no text |
| stage, unstage | `add -A --`, `reset -q --` (`rm --cached` before the first commit) |
| commit | `commit -m`, after the staged, message and identity checks |
| restore | `restore --source=HEAD --staged --worktree --`; a staged new file is only unstaged; an unstaged new file is refused |
| history of an asset | `log --follow -- <path>`; ask for the bitmap and its sidecar each |
| recent commits | `log HEAD --decorate-refs=refs/heads/`, each commit with the local branches at it |
| branches | `for-each-ref refs/heads`, the current one first, then newest first |
| fork | `branch --no-track <name> <commit>`; the name passes `check-ref-format --branch` and never starts with `-` or holds `@{` |
| switch | `switch --no-guess <name>`, never `--force` or `--discard-changes`, after the checks below |

### Switch safety

```mermaid
flowchart TD
  A[switch to a local branch] --> B{merge, rebase, cherry-pick<br/>or revert under way?}
  B -- yes --> R[refused]
  B -- no --> C{conflicted path?}
  C -- yes --> R
  C -- no --> D{branch at HEAD's commit?}
  D -- yes --> S[switch: no file moves,<br/>pending work stays]
  D -- no --> E{tracked file changed or staged?}
  E -- yes --> R
  E -- no --> F{detached HEAD on commits<br/>no branch holds?}
  F -- yes --> R
  F -- no --> G{unsaved Studio drafts?}
  G -- yes --> R
  G -- no --> H[git switch]
  H -- Git refuses: untracked file<br/>would be overwritten --> R
```

A fork that switches runs the same checks before the branch is made, so a refusal leaves no
branch behind. Forking at `HEAD` and switching always goes: that is how pending work moves to
a new branch. Studio switches only between local branches; a remote-looking or unknown name is
refused.

## Keep a package in Git

Open a local package, then **About > Keep in Git**. Its folder is filled in.
**Start here** sets up that folder and **Open it** uses the history already
there. **Another folder** chooses a different authoring folder. The same
controls work on folders kept outside Studio. Versions of the package are
also shown by author in [History](design/history.md#versions-saved-outside-studio).

| Part | Shows | Controls |
|---|---|---|
| With nothing open | where to keep a project | the folder's path, **Choose...**, **Start here**, **Open it** |
| The files | changed files in two groups, in the next commit and in the working copy. A file edited after staging can appear in both. Edits ick has yet to save appear above them | click a row to see its diff. Drag a box to pick several changes, with Shift to add and Cmd/Ctrl to toggle. Stage or unstage a group of picks on the same side. The row menu opens **The file's commits** or **Put it back...** for that file |
| Branches and commits | local branches (the folder's says `here`), the last 30 commits | a press picks where **New branch...** starts; **Switch to it**, or a double press, goes to the branch picked, off with the reason when unsafe |
| Next commit | the folder, the branch, the commit it comes after, how many files | the message and **Commit** |
| What changed | additions green, removals red, hunks in the accent | arrow and page keys, Home and End move through the lines. Shift extends the selection. Copy takes the picked lines, or all the lines |
| The file's commits | every commit that changed the file asked for | none |

| Key | Does |
|---|---|
| Up, Down | the file above or below in Files, or the branch or commit in Branches and commits |
| S | puts the picked files in the next commit, or takes them out |
| A | puts every file in |
| C | writes the message |
| Cmd+Enter | commits |
| Delete | puts the file back, after the question |
| B | makes a branch |
| R | reads the folder again (it is also read when the dialog opens) |
| Escape | cancels a field edit or an active drag, clears a box or line selection, or dismisses a question before it closes Keep in Git |

**Put it back** asks first: it discards work ick cannot undo. Every control is
a `history.*` call that carries the state shown, so one made from a view gone
stale is refused and says so over the files. A refused commit keeps its
message.

## Agent API

| Method | Does | Refused when |
|---|---|---|
| `history.new` | a package folder, and with `git` its history | the folder exists, sits in a checkout, or holds the data root |
| `history.start`, `history.open` | start or open the authoring repository | already a repository (start), none (open), data root |
| `history.status` | root, branch, `head`, entries, `state`, `drafts` | none (`open: false` with none open) |
| `history.diff` | a path's working or `staged` diff | the path leaves the repository |
| `history.stage`, `history.unstage` | stage or unstage paths, all with none | stale `expect` |
| `history.commit` | commit what is staged; answers `drafts` not in it | empty message, nothing staged, conflict, no identity, stale `expect` |
| `history.restore` | put paths back as the last commit has them | an unstaged new file, stale `expect` or unsaved Studio drafts |
| `history.log` | an asset's commits; with no `path`, the project's recent commits and their branches | none |
| `history.branches` | the local branches | none |
| `history.branch` | fork `name` at `from` (or `HEAD`), `switch` to it | no commit yet, bad or taken name, unknown `from`, stale `expect`, an unsafe switch |
| `history.switch` | switch to a local branch; answers `moved` | see Switch safety, stale `expect` |

`h2 studio methods` has each method's params, result and example.

## Not built

| Item | Note |
|---|---|
| Merge, rebase, branch delete or rename | not started; Studio refuses a switch while one of the user's is under way |
| Package saves in another authoring folder | Studio saves to the local package under `<data>/packages` |
| Remotes, fetch, push, LFS object checks | not started |
