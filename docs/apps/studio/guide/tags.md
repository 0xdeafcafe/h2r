# Tags

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/tags.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Every thing in the game is made of settings, and each group of them is called a tag: a weapon, a sound, a sky. Here you change any of them by name. Your disc is never written to.

**To open it:** **Tag > Library**, then a tag; `Cmd+K` and type its name; **Open** in **Properties**, with a thing of a level picked.

## Find an object's parts

1. **Open the Library**: Press `Cmd+L` and choose **Objects**. The filter switches between **In this level** and **All levels**.
2. **Find the rifle**: Open **Weapons**, then **Sniper rifle**. Hover over the row to see its model and the levels that use it.
3. **Open a part**: Choose **Weapon** for its own settings, or open **Pictures and materials** to find a texture. **Shared with others** holds parts that more than one object uses.

Search opens the matching branches. Clear it to put them back. **Recent** keeps the last five objects you opened.

## What is where

- **Form**: Every setting by name, with its value
- **Bytes**: The same thing as raw numbers
- **Find a field**: Search for a setting
- **Edits apply to**: Only here, everywhere on this map, or in every map. Press it to see what uses the tag
- **Preview**: The thing itself, where it has a picture
- **History**: Kept points you can compare and put back

## Things people do first

1. **Find a setting**: Press `Cmd+F` and type. `Cmd+J` jumps to a section.
2. **Change a number**: Drag it, or press `Enter` and type. A running game shows it at once.
3. **Put it back**: Click the old value, or press `Cmd+Backspace` for the saved one.
4. **Copy a setting**: `Cmd+C`, then `Cmd+V` on another. `Cmd` and a click pick several.
5. **Try it**: Press **Try it** to use a weapon or drive a vehicle. `Esc` takes your keys back.

## Change one thing, not all of them

Things that look the same share one tag. Change it and they all change. **Edits apply to**, at the top of every tag, says who your change is for. `Alt+Cmd+E` opens it.

- **Only here**: One thing gets a copy of its own, such as one sword or one wall. The others stay as they are
- **Everywhere on this map**: Everything on this level that uses the tag. Other levels stay as they are
- **In every map**: Every level that has the tag
- **Back to shared**: Gives the thing the shared tag again and drops the copy

1. **Pick the thing**: Press it in the level. **Properties** shows it.
2. **Give it its own**: Press **Only here**. The copy opens, ready to change.
3. **Pick several**: Open **Edits apply to** and tick each one in the list.
4. **Change your mind**: Press **Back to shared**, or `Cmd+Z`.

## What a weapon fires

What a weapon fires is the **Projectile** of each of its **Barrels**: a bullet, a grenade or a rocket.

1. **Open the weapon**: Search the **Library** for its name, such as sniper rifle, and open the weapon itself.
2. **Pick another projectile**: Type `projectile` in **Find a field**. Press **Projectile** under **Barrels** and pick what it fires from now on, such as a rocket.
3. **Keep the original**: Copy the weapon first. **New from this**, in the menu of the whole tag, gives you one of your own to change.

## Finding anything with Cmd+K

Press `Cmd+K` or `Cmd+P` to see recent work. Type part of a name, several words or the first letters of words in a row. Try `hll` for `hinge_light_long`. A long word can have one letter missing, wrong or swapped with its neighbour.

- Move with the arrows, `Page Up`, `Page Down`, `Home` or `End`. Click or press `Return` to open the result. Press `Esc` or click outside to close.
- Press `Cmd+Return` to open a tag beside this one. Right-click for more actions.
- Press `Tab` on a tag to find its fields or `Cmd+U` to see what uses it. Press `Backspace` with an empty search to go back.
- Pick **Ask the assistant** at the end of the list to send what you typed. If nothing matches, it is the only choice.

Begin with one of these to narrow the list.

- `#` a tag, and `@` a thing in the level
- `:` a setting of this tag, and `=` a value it has
- `>` commands and API actions, `/` a switch of ick and `?` a keyboard shortcut

## Link one thing to another

A setting that points to another tag shows its name. Press it to search what can go there, with the likely ones first and a picture of each. Or drag its ring onto a row of the **Library**, a tab, or a thing in the level. An empty one says what kind it takes.

## More of the level's data

- **Strings**: Every word the game shows, in **Tag > Strings**
- **Globals**: How fast people run and how high they jump, on a page of its own
- **Extract**: Models, sounds and pictures as files of your own, in **Tag > Extract**

## What Cmd+S keeps

The settings you changed, in your package. A blue bar marks a change for every level and a gold bar one for this level alone.

A copy is kept too. It is made on your computer from your own disc, so your package holds none of the game.

## What the game can't do

- A level has only so much room for tags, and each copy takes some. **Edits apply to** says how much is left, on an original Xbox too. A copy that does not fit is refused.
- Lists have a most they can hold. **Add** turns grey and says how many. With **Tools > Write rules > Allow growing full blocks** off, a list stays as big as the disc made it.
- Some settings are read only when a thing is made, so ick makes it again while you try it.

## What ick can't do yet

- Give a copy to what the level itself names, such as its sky or the people in a squad. Change those everywhere on the map.
- Say what every setting is for. Some have no name.
- Type over an address or a count in **Bytes**.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Tag data**

| Keys | What they do |
|---|---|
| `Cmd+C` | Copy the selected field's value (a list: its elements), or the fields picked with Cmd-click and Shift-click |
| `Cmd+X` | Cut the shown element of the selected list |
| `Cmd+V` | Paste onto the selected field, or review pasting copied fields onto its element |
| `Cmd+D` | Duplicate the shown element of the selected list |
| `Escape` | Cancel an edit or clear the row cursor |
| `Up` | Previous row or step up |
| `Down` | Next row or step down |
| `Left` | Fold, or go back along the row |
| `Right` | Unfold, or go along the row |
| `Enter` | Edit, commit or toggle a head |
| `Space` | Toggle a switch or play a sound |
| `Tab` | Edit the next row |
| `Shift+Tab` | Edit the previous row |
| `Alt+Enter` | Open the row menu |
| `Cmd+Backspace` | Reset to saved |
| `Alt+Cmd+Backspace` | Reset to disc |
| `Alt+Cmd+Up` | Previous section |
| `Alt+Cmd+Down` | Next section |
| `Shift+Cmd+B` | Show the form or the bytes |
| `Cmd+J` | Jump to a section or field |
| `Alt+Cmd+E` | What edits apply to: only here, this map or every map |
| `Cmd+G` | Next hit |
| `Shift+Cmd+G` | Previous hit |
| `Shift+=` | Add an element |
| `Backspace` | Delete the element, or clear the reference |
| `Alt+Up` | Move the element up |
| `Alt+Down` | Open the list of entries |
| `Alt+Shift+Down` | Move the picked entries down |
| `Alt+Shift+T` | Show or hide the entry table |
| `Alt+Shift+S` | Sort the table by name |
| `Alt+Shift+C` | Copy every entry |
| `Alt+Shift+V` | Paste at the end |
| `Alt+Shift+P` | Paste over the current entry |
| `Alt+Shift+O` | Open the entry alone |
| `Alt+Shift+B` | Show the entry in Bytes |
| `Alt+Shift+Delete` | Delete all entries |
| `Shift+/` | Every key |

**Browser**

| Keys | What they do |
|---|---|
| `Cmd+C` | Copy the selected tag's path |
| `Up` | Previous Library row |
| `Down` | Next Library row |
| `Right` | Expand the row or go to its first part |
| `Left` | Fold the row or go to its parent |
| `Enter` | Open the selected object or tag |
| `Escape` | Clear the Library search |
| `Shift+F10` | Open the Objects menu for this row |

## Read next

- [Values of the game](values.md): the whole game's numbers
- [Model](model.md): change how a thing looks
- [Packages](packages.md): see all your changes
- [When something is wrong](wrong.md): when a value is red
