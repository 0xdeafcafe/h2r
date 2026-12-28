# History

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/history.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Everything you did, day by day, with a picture of it before and after. Undo one thing from last week and keep all that came later.

**To open it:** **Tools > History**; **View > Review**; **Changes**, at the foot of the window.

## What is where

- **The list**: **Waiting for you**, then **Now, not saved**, then day by day
- **The picture**: The thing before and after
- **What changed**: Each value, with a button that puts it back
- **The line at the foot**: All of it over time, with your save points
- **Changes**: The pane at the foot of the window has only what is not saved yet

## Things people do first

1. **Look at a change**: Press it. `1` has a line to drag between before and after, `2` shows them side by side, `3` one after the other.
2. **Undo just that**: Press **Undo it**. What you did later stays.
3. **Put one value back**: Press it in **What changed**, or in **Changes** before you save.
4. **Go back and look**: `T` shows everything as it was then. `Escape` comes back to now.
5. **Name a moment**: `S` makes a save point.
6. **Answer what waits**: `K` keeps a proposal, `Delete` puts it away.

## Try something apart

**Try something** starts a branch: what you do goes there until you keep it or drop it. It needs **Keep in Git** on the package, where you can also write commits.

## Good to know

- Going back is an entry of its own, so nothing here is ever lost.
- `Cmd+Z` still takes back what you did last on the page you are on.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**History**

| Keys | What they do |
|---|---|
| `Up` | The entry above |
| `Down` | The entry below |
| `Left` | See more of how it is |
| `Right` | See more of how it was |
| `=` | Zoom in on the picture |
| `-` | Zoom out of the picture |
| `0` | Fit the picture |
| `1` | Before and after, with a line to drag |
| `2` | Before and after, side by side |
| `3` | Before and after, one after the other |
| `K` | Keep what waits, or save what is not saved |
| `Delete` | Undo the entry, or discard what waits or a save point |
| `T` | Look at everything as it was then, or as it is |
| `Escape` | Back to now |
| `S` | Make a save point |
| `F2` | Give the entry other words |
| `/` | Find in History |
| `O` | Open what the entry changed |

**Keep in Git**

| Keys | What they do |
|---|---|
| `Up` | The file above |
| `Down` | The file below |
| `S` | Put the file in the next commit, or take it out |
| `A` | Put every file in the next commit |
| `C` | Write the message |
| `Cmd+Enter` | Commit |
| `Delete` | Put the file back as it was |
| `B` | Make a branch |
| `R` | Read the project's folder again |

## Read next

- [Packages](packages.md): what a package holds
- [Assistant and review](assistant.md): work it did for you
- [When something is wrong](wrong.md): when something is lost
