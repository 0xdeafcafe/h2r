# The guide

Status: Planned. Getting started, a page for each editor, and the keys, read
inside ick beside the thing they are about.
Code: none.
Switch: none.

```text
+-- Guide -------+-----------------------------------------+-- 304 ---------+
| search   Cmd ; |  Guide / The editors / Sound            | What it opens  |
| Getting started|  Title                          [Try it]| or             |
| Make        10 |  what it is for, in two sentences       | On this page   |
| The editors 15 |  a picture with numbered parts          |                |
| Keeping      4 |  Five things first   |   Every key      |                |
| Every key      |  What the game can't |   Read next      |                |
+----------------+-----------------------------------------+----------------+
```

The guide is a document in a tab. F1 opens the page of whatever has the focus.

## Getting started

| Step | Ticks when |
|---|---|
| Add your disc | A Halo 2 disc has been read |
| Open a level | A level has opened |
| Change something | A change was saved to a package |
| Play it | The game ran with that package |

Under the steps are ten cards, one for each thing people want to make. **Read**
opens its page. **Try it** opens the real editor on a copy in a package called
Practice, so nothing of the reader's is touched. The right pane says what they
will do, what opens and what it needs.

## A page

| Part | Rule |
|---|---|
| What it is for | Two sentences at most |
| Opens from | Every way in |
| The picture | A real one of the editor, with up to nine numbers on it and a line for each under it |
| Five things people do first | Each with **Show me**, which does it on an example |
| Every key | The whole list, from the same place the Option hints read |
| What the game can't do | Apart from **What ick can't do yet** |
| Read next | Three links at most |

| Size | Points |
|---|---|
| Text column | 688, centred |
| A number on the picture | 20, white ring 2 |
| Title, heading, text | 24, 16, 12 on 18 |

## Outline

| Page | For | Its own sections | From |
|---|---|---|---|
| Getting started | The first ten minutes | The four steps, the ten cards | [start.md](start.md) |
| **Make** | | | |
| A level | Ground, a base, weapons, starts, played | Start from one, or from nothing; the ground; a base; starts and weapons; play | [world.md](world.md), [blockout.md](../blockout.md) |
| A building | Rooms that fit | Pieces, doors, stairs, light, put it in a level | [building-tool.md](../building-tool.md) |
| Sky and fog | Turn day to night | The hour, sun and moon, clouds, mist, look at it from the ground | [water-and-sky.md](../water-and-sky.md), [clouds-editor.md](../clouds-editor.md) |
| A model or a vehicle | Change a Warthog and drive it | A new look, a part, how it breaks, how it drives | [model.md](model.md) |
| Colours and textures | Recolour a level, paint a weapon | Many at once, paint on the model, the wrap, this level only | [colour.md](colour.md), [wrap.md](wrap.md) |
| A sound | Trim a door and hear it there | Trim, fade, even out, put it in | [sound.md](sound.md) |
| A voice line | A new line, and their mouth | Whose voice, the words, takes, the mouth, where it plays | [voice.md](voice.md) |
| A cinematic | Three shots with a line in them | Shots, people, words, music, play it | [cinematic.md](cinematic.md) |
| A HUD | Move the shield bar | A piece, split screen, a state, a menu's words | [hud-ui.md](hud-ui.md) |
| A game type | Rules from a sentence to a game | A rule, a test, options, play it with friends | [game-types.md](game-types.md) |
| **The editors** | | | |
| Level | Everything in a level | Moving about, picking, adding, layers, Show, checks | [world.md](world.md) |
| Geometry | Walls and floors | Points, edges and faces; cut, push, join; making it solid; what the game needs | [bsp-editing.md](../bsp-editing.md) |
| Building | Rooms from pieces | Pieces, sets, doors, light | [building-tool.md](../building-tool.md) |
| Sky, fog and light | The air over a level | Pieces of a sky, sun and moon, clouds, mist, baking light, Retail and Evolve | [water-and-sky.md](../water-and-sky.md), [lighting-editor.md](../lighting-editor.md) |
| Model | One thing and its parts | Looks, Damage, Shape, Wrap, Bumps, bringing one in | [model.md](model.md), [wrap.md](wrap.md) |
| Rig and animation | Bones and clips | Pose, bones, match, a clip, its events | [rig.md](rig.md), [animation.md](animation.md) |
| Material | What a surface does | Its pictures, shine, glow, see-through, moving ones | [material.md](material.md) |
| Effect | Sparks, smoke, explosions | Parts, time, where it starts, its sound and light | [effect.md](effect.md) |
| Picture | Painting | Layers, brushes, decals and stripes, glow and bumps, on the model, sizes the game takes | [picture.md](picture.md) |
| Sound | One sound on tracks | Tracks, changes, goes into, in the game | [sound.md](sound.md) |
| Voice and lips | Lines and mouths | Voices, takes, the mouth by hand, what was measured | [voice.md](voice.md), [lips.md](../lips.md) |
| Cinematic | One timeline | Shots, people, face, camera, sound, subtitles | [cinematic.md](cinematic.md) |
| HUD and menus | What is flat over the game | Pieces, states, shapes, menus, packages | [hud-ui.md](hud-ui.md) |
| Game types | Scripts | Words of the language, options, tests, publishing | [game-types.md](game-types.md) |
| Tags | Every field | Units, names, lists, links, changing it in 3D, Preview, a command pane | [tags.md](tags.md) |
| **Keeping and sharing** | | | |
| Packages | Where work is kept | What is in one, this level only, changes, history, sharing | [package.md](package.md) |
| Games | Your discs | Adding, converting, what was left out, fixing one that failed | [games.md](games.md) |
| Playing and trying | From ick to the game | Play, bots, changes while it runs, on another machine | [editor-play.md](../editor-play.md) |
| Consoles, phones and headsets | Putting it on one | An Xbox, a phone, a headset, how long each takes | [vr-editor.md](../vr-editor.md) |
| **At the end** | | | |
| Every key | One list to print | By editor, with a search | The key table ick reads |
| When something is wrong | From what you see to what to do | By symptom: won't open, looks wrong, no sound, won't play, looks different in the game | [troubleshooting](../guide/editor-guide-troubleshooting.md) |

A page is written when its editor is finished and has been looked at in the real
window. Until then its place in the list is grey and says so.

## States

| State | Shows |
|---|---|
| No disc | Every page can be read. **Try it** and **Show me** say what they wait for |
| Nothing found | The words searched for, and **Search every command** |
| Browser | The same pages. What the browser can't do is marked where it comes up |
| Narrow, under 900 | The list folds to a button; the right pane goes under the page |
