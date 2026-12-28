# When something is wrong

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/wrong.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Find what you see below and do what it says. Your disc is never written to, so you cannot break the game you own. A change of yours can be undone or turned off.

**To open it:** **Tools > Check**; **Details** beside the game's message on a level.

## Saving and packages

- **A window says Unsaved changes**: Choose **Save**, **Discard** or **Cancel**.
- **The open map has unsaved edits**: Save or undo them before opening a package.
- **Refusing to overwrite the source map**: Save under a new file name.
- **Your package is not used in the game**: Check that it is turned on. A package loaded later may set the same thing.
- **It says to open a disc that has that map**: Open your Halo 2 disc first.
- **A playlist file is too big to download**: Remove some entries.

## The level and the game

- **Duplicate or Place a new one is grey**: Hold the pointer over it to read why. When that kind is full, see that **Tools > Write rules > Allow growing full blocks** is on, or remove one.
- **A shape will not save**: Turn on **Tools > Write rules > Allow unverified geometry writes**.
- **Parts of a level are plain, or a thing is only a marker**: ick cannot draw them. You can still edit them.
- **A level looks flat**: Some levels have no baked lighting. The main menu's is one.
- **Lines over the level while you play**: The game says what is wrong with the level. Press one, and it goes to the thing or the script. **View > Game text** turns them off.
- **The game stopped**: Press **Restart game**, or **Details** to see why.
- **My Mac is slow with a level open**: Look in **Game > Running game > Session** at what the game takes. **Game > Start the game > Start the game when needed** ends it when you do not use it.
- **A change does not show in the game**: Press **Reload map** in the toolbar, or start the game again.
- **The game has no sound**: Press **Turn on** beside **Game audio is off** in the toolbar.
- **The panels are in a mess**: Use **View > Layout > Reset layout**.
- **Variants can be edited but not created**: Open the full disc image, not only a folder of maps.
- **The save's signature does not match**: Save it again and it is signed for this program.

## Read next

- [Checks, bots and speed](checks.md): look before you play
- [History](history.md): undo one thing
- [Packages](packages.md): undo a save
- [Playing and trying](playing.md): start the game again
- [Every key](keys.md): every key
