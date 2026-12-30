# ick

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/`. Do not edit it here. -->

ick is the editor for Halo 2: it opens the levels and everything in them from your own disc, changes them, and plays what you made. Your disc is never written to, and what you change is kept in packages of your own.

| | On a computer | In the browser |
|---|---|---|
| Start it | `h2 studio`, or `cargo h2 studio` in a clone ([Running it](editor.md#running-it)) | the Studio page of the site, in a browser with WebGPU ([web-editor.md](../studio-web/web-editor.md)) |
| It needs | your Halo 2 disc image, or a folder of its maps | the same. Nothing is uploaded |
| Good for | everything below | making and changing. It plays nothing and starts no program |

[Getting started](guide/start.md) has the first four steps. In ick, `F1` opens the same guide, `Cmd+K` finds anything by name, and `Shift+F1` asks Guilty Spark where something is.

## Every feature

588 features, in this order: Home · Games and discs · The window · Settings, help and keys · Level: looking · Level: things in it · Ground and paint · Geometry · Block-out and plans · Buildings · Water · Sky, weather and fog · Skybox · Light and lightmaps · Squads, creatures and events · Firefight, Siege and Forge · Library and tags · Values for the whole game · Extract · Models · New asset · Rig and pose · Animation clips · Motion capture · Lips and face · Materials · Pictures · Make · Effects · Sound · Voice · Cinematics · Short film · Captures · Menus and HUD · Words, fonts, cursors and buttons · Scripts of a level · Game types · Sandbox, skulls, campaigns and playlists · Playing · The running game · Level checks · Bots and training · Profiler · Headset · Consoles, phones and headsets · Packages · Sharing and exporting · History · Assistant and agents.

- **Where in ick** has menu items as **Menu > Item**. Anything else is on the page the row names.
- **Keys** are the ones ick starts with. `Cmd` is `Ctrl` outside a Mac. **Help > Keyboard shortcuts** changes them.
- **Browser** says what of it the page has. The page's own list is under **Help > What is not in the browser**.
- **Agents** has the methods of [the API](agent-api/agent-api.md) that do it. Empty: there is none.

What is started and not finished is in [unfinished.md](../../unfinished.md#studio), and not here.

| Feature | What it is | Where in ick | Keys | Desktop | Browser | Agents |
|---|---|---|---|---|---|---|
| **Home** ([guide](guide/start.md)) | | | | | | |
| Home | Where you were, the ways in and what needs you. The first page at every start | **View > Home** | `Cmd+1` | Yes | Yes | `get_started.read` |
| Choose your disc | The first run asks where your Halo 2 disc is, and offers one it has found on this computer | Home, with no disc yet |  | Yes | Yes, by picking its file | `source.open` |
| Continue | Opens the last level as you left it, with its tabs, or the level alone | Home > Continue | `Enter` | Yes | Yes | `get_started.continue` |
| Recent work | The levels, tags and packages you had open, with a search over them. A row comes off the list and can be put back | Home > Recent | `1`, `2`, `3`, `4`, `5`, `Delete` | Yes | Yes | `get_started.read`, `get_started.open`, `get_started.forget` |
| What needs you | Work left unsaved, a level that would not read, a proposal that waits for your yes | Home > Waiting |  | Yes | In part: what is unsaved | `review.list` |
| Safe start | After a crash, starts with nothing open and the work it had kept | Home, after ick has stopped by itself |  | Yes | No | `session.safe_start` |
| New | One dialog for everything that can be made: a level, a picture, a sound, a voice line, a building, a cinematic, a short film, a HUD, a game type, an asset | **File > New > New...** | `Cmd+N` | Yes | In part: what can be made in a page | `shell.dialog` |
| Open | One list of levels, tags, packages, sounds and scripts to open, with the recent levels first | **File > Open > Open...** | `Cmd+O` | Yes | Yes | `source.open`, `doc.open` |
| Drag a level onto the tabs | A level's card let go on the strip opens there | Home, Games |  | Yes | Yes |  |
| Levels you made | Your own levels, to open, to build again or to delete with a way back | Home > Your levels |  | Yes | Yes | `maps.custom` |
| Getting started | Four first steps that tick themselves off, and ten things to make with a button to try each | **Help > The guide** | `F1` | Yes | In part: the steps, and what can be tried in a page | `guide.read`, `guide.try` |
| Practice | What you try from the guide goes into a package of its own, which starts again or goes at a press | Guide > Getting started |  | Yes | No | `guide.practice` |
| Getting ready | The disc read the first time, level by level, with what is ready so far. Work on a level while the rest is read | Its tab opens by itself |  | Yes | No | `ready.status`, `ready.pause`, `ready.first` |
| **Games and discs** ([guide](guide/games.md)) | | | | | | |
| Games | Every disc and folder ick reads levels from, how many levels each has, and what it needs next | **File > Games** |  | Yes | In part: the one disc that is open | `games.list` |
| Add a game | A disc image, a folder of maps or a .map, picked or dropped on the page | Games > Add a game... | `Cmd+O` | Yes | Yes | `games.add` |
| Look in a folder | Lists every game found in a folder, so you can add them together | Games > Look in a folder... |  | Yes | No | `games.add` |
| Open a maps folder | Opens a folder of .map files with no disc | **File > Open > Open maps folder...** |  | Yes | Yes | `source.open` |
| Levels of a game | The levels by their pictures. A double click opens one | **File > Open > Open a level...** | `Shift+Cmd+O` | Yes | Yes | `source.maps`, `doc.open` |
| Find and sort | Finds a game, a level or a folder by name | Games > Search |  | Yes | Yes |  |
| Convert Halo or Halo 3 | Makes the levels of those games into Halo 2's own form, one level or all. They open and edit as the others do | Games > Convert | `U` | Yes | No | `games.convert`, `imports.convert` |
| Convert Halo Campaign Evolved | Brings in its levels as shapes and its player weapons | Games > Convert |  | Yes | No | `games.convert`, `content.install` |
| The Multiplayer Map Pack | Halo 2's later maps from the map pack disc, beside your own | Games > Add a game... |  | Yes | No | `content.install`, `content.sources` |
| What a conversion said | Its log with the lines that went wrong in red, what was left out and why | Games > Log, Left out | `L`, `E`, `N` | Yes | No | `imports.log`, `imports.view` |
| Try again | Does again the levels that failed, or leaves one out for good | Games > Try again | `R` | Yes | No | `games.convert`, `games.leave_alone` |
| Copy in missing files | Brings in files a level needs from Halo for Windows, checked first | Games > Details > Copy it in... |  | Yes | No | `games.copy_in` |
| Make room | Says how much room deleting frees, deletes converted levels and has them back | Games > Details | `D`, `Z` | Yes | No | `games.room`, `games.delete`, `games.undo_delete`, `games.free_room` |
| Keep them elsewhere | Keeps converted levels in a folder on another disk | Games > Details |  | Yes | No | `games.keep` |
| Take a game off the list | The disc stays where it is, and so does what was converted from it | Games | `Delete` | Yes | No | `games.take_off` |
| Start a level from one | Makes a level of your own out of one that is there. The first stays as it is | Games, with a level picked | `S` | Yes | Yes | `games.start_level`, `map.fork` |
| **The window** | | | | | | |
| Tabs | A tab for each page and thing you open. Drag to order them, and a preview tab gives way to the next one unless you keep it | The strip over the page | `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Shift+Cmd+]`, `Shift+Cmd+[` | Yes | Yes | `shell.tabs`, `shell.focus`, `shell.open` |
| Next and previous tab | Goes along the strip | **Window > Next tab**, **Window > Previous tab** | `Ctrl+Tab`, `Ctrl+Shift+Tab` | Yes | Yes | `shell.focus` |
| Close and reopen | Closes the page in front and asks about its edits, closes the other saved ones, or brings the last back | **Window > Close page**, **Window > Close others**, **Window > Reopen closed tab** | `Cmd+W`, `Alt+Cmd+W`, `Shift+Cmd+T` | Yes | Yes. A browser may keep these keys for its own tabs | `shell.close` |
| Two pages side by side | Puts another page beside the one in front, with a line to drag between them | A tab's menu > Open beside |  | Yes | Yes | `shell.split` |
| Back and forward | What the editor showed before, page by page, with a trail of how you came | **View > Back**, **View > Forward** | `Cmd+[`, `Cmd+]` | Yes | Yes | `chain.back`, `chain.forward`, `chain.get` |
| The World | Goes to the open level from anywhere | **View > World** |  | Yes | Yes | `shell.focus` |
| Panes | Move a pane to another side, size it, fold it to its tab. Each page keeps its own | A pane's title | `Alt+1`, `Alt+2`, `Alt+3`, `Alt+4`, `Alt+0`, `Alt+F6`, `Alt+Shift+F6` | Yes | Yes, until the page is closed | `layout.get`, `layout.set`, `shell.panel` |
| Fold the panes away | Leaves the page alone in the window | **View > Layout > Fold the panes away** | `F11` | Yes | Yes | `layout.set` |
| Lock and reset the layout | Keeps every pane where it is, or puts them all back where they start | **View > Layout > Lock layout**, **View > Layout > Reset layout** |  | Yes | In part: Reset | `layout.set`, `shell.menu` |
| Command pane | Finds levels, tags, things of the level, fields, values and commands as you type, with a mistyped letter forgiven | **Edit > Command pane...** | `Cmd+K`, `Cmd+P` | Yes | No | `command.list`, `command.run`, `shell.command` |
| Search the page | Finds in the pane that has the keyboard, or in the pane at the left | The search box of a page or a pane | `Cmd+F`, `Cmd+;` | Yes | Yes |  |
| Undo and redo | Every change is one step with a name. Each level, tag and picture has its own steps, and a save does not end them | **Edit > Undo**, **Edit > Redo** | `Cmd+Z`, `Shift+Cmd+Z`, `Cmd+Y` | Yes | Yes | `doc.undo`, `doc.redo` |
| Cut, copy and paste | Things of a level, fields, keys, pixels and text, between pages and between levels | **Edit > Cut**, **Edit > Copy**, **Edit > Paste** | `Cmd+X`, `Cmd+C`, `Cmd+V`, `Cmd+A` | Yes | Yes | `clipboard.copy`, `clipboard.cut`, `clipboard.paste`, `clipboard.get` |
| Save | Keeps the page in front in the package saves go to, or keeps every page | **File > Save**, **File > Save all** | `Cmd+S`, `Shift+Cmd+S` | Yes | Yes, one page at a time | `doc.save`, `doc.save_as` |
| Problems | What is wrong in all that is open, by sort and place. A press goes to it, and some have a button that mends them | Problems, at the foot |  | Yes | No | `problems.list` |
| Check | Looks over the open levels and tags for faults now | **Tools > Check** |  | Yes | No | `check.run` |
| Changes | What is not saved yet, value by value, with a button to take each back | Changes, at the foot |  | Yes | Yes | `change.rows`, `change.revert`, `doc.diff` |
| Output | Builds, bakes and other jobs: how far each is, its log, and Stop. Run a job starts one of the tools | Output, at the foot | `Cmd+R` | Yes | No | `job.list`, `job.start`, `job.log`, `job.stop` |
| Console | Commands for the running game with their names filled in, a terminal, and ick's and the game's logs | Console, at the foot |  | Yes | In part: the log | `shell.panel` |
| Status bar | What is picked, what a drag does, what is running, and the last thing said | The foot of the window |  | Yes | Yes | `shell.state` |
| Tooltips | Every control says what it does, its key, and why it is off when it is | Hold the pointer over anything |  | Yes | Yes |  |
| Keys while a modifier is held | Hold the key and each button shows its shortcut | Hold Option, or Alt |  | Yes | Yes |  |
| Pick up a colour | Takes a colour from anything the window shows | Any colour's picker | `Shift+I` | Yes | Yes |  |
| Colour picker | A colour by wheel, bars or number, with saved sets. It pins to the side of the window | Any colour |  | Yes | Yes | `colour.sets` |
| Peek | A small card of the tag under the pointer: its picture, its kind and who uses it | Any name of a tag | `Space` | Yes | Yes | `card.render` |
| Fields | A number takes sums and units, drags, and steps with the arrows. Escape has the old value back | Every form | `Tab`, `Shift+Tab`, `Enter`, `Escape` | Yes | Yes |  |
| Live account | Signs in to h2 Live, to put packages, game types and playlists there | **Tools > Live account** |  | Yes | No | `live.sign_in`, `live.sign_out`, `live.status` |
| Update and restart | Starts a newer ick where you left off, and asks about what is unsaved first | **ick > Restart ick** |  | Yes | No | `studio.restart`, `studio.update` |
| About, hide and quit | The version and the credits, and the system's own items of a Mac's menu | **ick > About ick**, **ick > Hide ick**, **ick > Hide Others**, **ick > Show All**, **ick > Quit ick** | `Cmd+Q` | Yes | No |  |
| The window itself | Into the Dock, as large as the screen, and every window of ick's in front | **Window > Minimize**, **Window > Zoom**, **Window > Bring All to Front** |  | Yes | No |  |
| Component kit | Every part the window is built of, in every state, for whoever works on ick | **Tools > Component kit** |  | Yes | No | `shell.open` |
| **Settings, help and keys** ([guide](guide/settings.md)) | | | | | | |
| Settings | Everything that is yours to choose, in sections with a search | **Tools > Settings** | `Cmd+,` | Yes | In part: what the page has | `shell.open` |
| Theme | Dark, light, or as the system is | Settings > Appearance |  | Yes | Yes | `shell.theme` |
| Less movement | Nothing slides or fades while your computer's own Reduce Motion is on. The setting shows which it is | Settings > Appearance |  | Yes | Yes |  |
| Notifications | Tells you when a long job ends while you look at something else. A switch for each kind of job | Settings > Notifications |  | Yes | In part: while the tab is in view |  |
| Work in the background | When ick may read levels, bake light and prepare things: always, while idle, or never | Settings > General |  | Yes | No | `ready.when` |
| Assistant settings | Who answers, what it may touch, its skills and the servers its tools come from | Settings > Assistant |  | Yes | No | `copy.setting` |
| Picture settings | Which program makes larger pictures, how they are sharpened, and what is left out | Settings > Pictures |  | Yes | No | `upscale.enable`, `upscale.exclude`, `upscale.estimate` |
| The guide | A page for each editor: what is where, what people do first, what the game can't do. It copies as text | **Help > The guide** | `F1`, `C` | Yes | Yes | `guide.read` |
| Keyboard shortcuts | Every key by place, with a search. Give a command another key, and hear when two share one | **Help > Keyboard shortcuts** | `Cmd+/` | Yes | Yes | `shortcut.list`, `shortcut.show` |
| Guilty Spark | Ask how to do anything, and he searches the guide and shows you how, or has an AI of yours answer. He gives a hint when its moment comes, and a press of his picture in the bottom right corner puts him away | **Help > Guilty Spark** | `Shift+F1` | Yes | No | `spark.state`, `spark.find`, `spark.show`, `spark.say`, `spark.stop` |
| What is not in the browser | The parts the page leaves out, why, and what to use there | The page's Help menu |  | No | Yes |  |
| **Level: looking** ([guide](guide/level.md)) | | | | | | |
| The level's picture | The level drawn as the game draws it, with no game running | World |  | Yes | In part: in its baked light, without the live light | `view.snapshot` |
| Fly | Right button and W, A, S and D, or a controller. Alt and a drag goes round a thing | World |  | Yes | Yes | `view.camera` |
| Go to a thing | Fits the level or what is picked in the picture | **View > Frame level**, **View > Frame selection** | `Home`, `F` | Yes | Yes | `view.camera`, `scenario.select` |
| Perspective and views | In perspective, or straight from above, the front and the side | World > View | `Alt+C` | Yes | Yes | `view.camera` |
| Retail and Evolve | The light Halo 2 shipped with, or live light with shadows, beside each other | World > the light button | `Z` | Yes | In part: Retail | `world.lighting`, `view.lighting`, `view.compare_renderers` |
| Show | What is marked in the picture: names, starts, volumes, squads, collision, where bots can walk | World > Show | `Alt+V` | Yes | In part: all but where bots walk | `view.layers` |
| The level as a list | Every kind of thing in the level with its count, to find, pick, fold and hide | World > Level | `Up`, `Down`, `Home`, `End` | Yes | Yes | `scenario.list`, `scenario.get` |
| Parts of a level | Which part of a large level is drawn, a plan of them, and following the camera from one to the next | World > the part's name | `Shift+L` | Yes | Yes | `area.list`, `area.map`, `area.render` |
| Pick what stands behind | A list of everything under the pointer, near to far | World, a long press |  | Yes | Yes | `world.pick` |
| Halo 1 overlay | The Halo level laid over the Halo 2 one it became, to compare them | **View > Halo 1 overlay** |  | Yes | No | `view.layers` |
| Measure | A ruler between two places, in the game's units and in steps | **Level > Measure** | `Shift+R` | Yes | Yes | `world.tool` |
| Limits | How full the level is against what the game can hold, what fills each limit, and what the running game takes | World > Limits |  | Yes | No | `limits.list`, `limits.pick`, `limits.measure` |
| Close the level | Asks about its edits first | **File > Close level** |  | Yes | Yes | `doc.close` |
| **Level: things in it** ([guide](guide/level.md)) | | | | | | |
| Select | Press a thing, drag a box over several, or pick in the list. Shift adds | **Level > Select** | `Q` | Yes | Yes | `scenario.select` |
| Move | By its arrows, by the pointer along X, Y or Z with a number typed, or by nudges | **Level > Move** | `G`, `X`, `Y`, `Z`, `Left`, `Right`, `Up`, `Down`, `PageUp`, `PageDown` | Yes | Yes | `scenario.move` |
| Turn | Round a ring, or by exact degrees | **Level > Rotate** | `R`, `Shift+Left`, `Shift+Right`, `Shift+Up`, `Shift+Down` | Yes | Yes | `scenario.move` |
| Size | Larger or smaller, for what the game can scale | **Level > Size** | `S` | Yes | Yes | `scenario.set` |
| Slice | Cuts a structure, a building or a whole level in two with a flat cut you move, turn and tilt | **Level > Slice** | `Shift+S` | Yes | Yes | `world.tool`, `structure.slice` |
| Join | Makes what goes between two areas you drag over: straight across, or four ways an assistant makes from your words | **Level > Join** | `Shift+J` | Yes | In part: straight across, between things that stand in the level | `world.tool`, `join.look`, `join.straight`, `join.make`, `join.keep` |
| Its own axes | The arrows follow the thing and not the level | **Level > Along its own axes** | `Alt+X` | Yes | Yes | `tool.options` |
| Snapping | To a grid, to steps of an angle, and along the ground | **View > Snapping > Snap to grid**, **View > Snapping > Snap angles**, **View > Snapping > Slide along the ground** | `Shift+N` | Yes | Yes | `tool.options` |
| Place | Puts the piece picked in the Library where you click: weapons, vehicles, scenery, crates, machines, starts, flags and goals | **Level > Place** | `A`, `Shift+P` | Yes | In part: what the open level has | `tool.place`, `palettes.list` |
| Add menu | Everything that can go in, by kind, at the pointer | World, over the picture | `Shift+A` | Yes | Yes | `tool.place` |
| Things of another level | Places something of any level of your discs. ick brings in all it needs | World > Place |  | Yes | In part: from the Library, for tags of the disc that is open | `tag.take`, `other_games.list`, `other_games.take` |
| Things of Halo and Halo 3 | Vehicles, weapons, water and scenery of the other games, found and placed | World > Place, Library |  | Yes | No | `other_games.list`, `other_games.take` |
| Scatter | Lays many of one thing over an area, each turned another way | World > Place |  | Yes | Yes | `place.scatter` |
| Favourites and like it | Keeps what you place often, and shows what looks like it | World > Place |  | Yes | No | `palettes.favourite`, `palettes.similar` |
| Duplicate and delete | Copies in place, or copies and takes hold of it at once | **Edit > Duplicate**, **Edit > Delete** | `Cmd+D`, `Shift+D`, `Delete`, `Backspace` | Yes | Yes | `scenario.duplicate`, `scenario.delete` |
| Snap to ground | Rests what is picked on the surface under it | **Edit > Snap to ground** | `End` | Yes | Yes | `tool.drop`, `tool.face` |
| Properties of a thing | What it is, what it gives, its team, its version and when it comes back | World > Properties |  | Yes | Yes | `scenario.set`, `scenario.get` |
| Change several together | One value for all that is picked | World > Properties |  | Yes | Yes | `scenario.set` |
| Groups | Things that are picked and moved together | World > Properties |  | Yes | Yes | `scenario.group` |
| Names | Gives a thing a name that scripts use | World > Properties |  | Yes | Yes | `names.set`, `names.list` |
| Which games it is in | The kinds of game a thing is there for: Slayer, Capture the Flag and the rest | World > Properties > Appears in |  | Yes | Yes | `scenario.set` |
| Change just this one | Gives a thing a copy of its own tag, so the others like it stay as they are | **Tag > Only here**, **Tag > Back to shared** |  | Yes | Yes | `tag.own.make`, `tag.own.share`, `tag.own.list` |
| Launchers and lifts | Aims a gravity lift or a launcher by where one should land | World > Properties |  | Yes | Yes | `place.launcher` |
| Flags the game leaves out | Finds goals and starts the game would not use, and puts them right | World > Playtest |  | Yes | No | `scenario.fix_flags` |
| Path | Repeats pieces along a line you draw: a fence, a road, lamps. Bend it, close it, leave gaps, or turn it into plain pieces | **Level > Path** | `P`, `Alt+L` | Yes | Yes | `path.add`, `path.set`, `path.bake`, `path.preview` |
| Volume | A box that knows when something is inside it. Drag its faces | **Level > Volume** | `V`, `Shift+V` | Yes | Yes | `volume.add`, `volume.set`, `volume.select` |
| What a volume does | Kills who enters, or loads another part of the level | World > Properties |  | Yes | Yes | `volume.link_kill`, `volume.link_bsp` |
| Sound in a place | A stream, a fire or the wind, heard from where you put it, with how far it carries | **Level > Sound** | `U` | Yes | Yes | `tool.place`, `scenario.set` |
| Decal | A mark on a wall or the ground, with its size, turn and colour | **Level > Decal** | `D` | Yes | In part: decals of the open level | `tool.place`, `scenario.set` |
| Camera | Looks through the level's own cameras, moves them, and puts one where you look. Guides for a picture's thirds | **Level > Camera** | `C` | Yes | Yes | `world.tool`, `cinematic.point.add` |
| Text in the level | Words that stand in the level | World > More | `Shift+M` | Yes | No |  |
| Ready structures | Bases, bridges, towers and rooms cut from the game's levels, laid in yours. Two that fit join end to end | Library > Structures |  | Yes | No | `structure.pack`, `structure.place`, `structure.placed` |
| Whole levels | All of a level of your discs as one thing in yours, or one part of a campaign level. Properties says how much of what a map can hold it takes | Library > Levels |  | Yes | No | `structure.levels`, `structure.place`, `structure.limits` |
| Bridge and Fill an open edge | Faces from the edge a slice left to the nearest other one, or over the opening. You see them before you keep them | World > Properties > Open edges |  | Yes | Yes | `structure.edges`, `structure.join` |
| Level picture | Frames the picture the menu lists the level by, and writes its name and words | **Level > Level picture** | `Alt+Cmd+I` | Yes | Yes | `level.picture.set`, `level.picture.words`, `level.picture.frame`, `level.picture.render` |
| **Ground and paint** ([guide](guide/ground.md)) | | | | | | |
| Ground | A sheet of land you shape under a level, with rock, grass and sand that follow its slope | **Level > Land > Ground** | `T` | Yes | In part: built into maps made in ick. For other levels it downloads as a file | `terrain.tool`, `terrain.state`, `terrain.new` |
| Raise, dig, smooth and flatten | The brushes for hills and hollows, with a size, a strength and a soft edge | Ground > the tools | `[`, `]` | Yes | Yes | `terrain.do` |
| Roughen, ramp, slice and pull | Bumps, a way up from foot to top, a flat cut and a peak drawn out of the land | Ground > the tools |  | Yes | Yes | `terrain.do` |
| Cliff and cut out | A steep face along a line you draw, and a trench taken out of the land | Ground > Cliff, Cut out |  | Yes | Yes | `terrain.do` |
| Cave and tunnel | Digs a way into a hill with a room at its end, or right through it | Ground > Cave |  | Yes | Yes | `terrain.cave` |
| New land | A whole piece of ground in one press, and another one in its place at the next | Ground > New land |  | Yes | Yes | `terrain.do`, `terrain.again` |
| Wear it down | Rain and slides over all the ground, for as long as you let them run | Ground > Whole ground |  | Yes | Yes | `terrain.do`, `terrain.stop` |
| Copy a piece of ground | Lays the shape of one place in another | Ground > the tools |  | Yes | Yes | `terrain.do` |
| Mirror the level | Makes the other half, with its weapons, goals, water and buildings, and red and blue changed over | Ground > Mirror |  | Yes | Yes | `terrain.do` |
| Lock ground | Keeps a place as it is while you work round it | Ground > the tools |  | Yes | Yes | `terrain.do` |
| Handles | Dots and arrows on what you just made. Drag them and it is still one step | World, after a drag of the ground |  | Yes | Yes | `terrain.adjust` |
| Larger or smaller ground | Drags a side or a corner out for more land, or in for less | Ground > Edge |  | Yes | Yes | `terrain.resize` |
| Who can climb it | The slope and height under the pointer, and where a player or a Warthog can't go | Ground |  | Yes | Yes | `terrain.at` |
| Build it in | Puts the ground in the level: drawn, solid and lit | Ground > Build it in |  | Yes | In part: into maps made in ick | `terrain.build` |
| Take the floor plate away | The plate a new level stands on goes once there is ground, and what stood on it comes down to the land | Ground |  | Yes | Yes | `terrain.take_plate` |
| Paint the ground | Lays one of four layers by hand, or by slope and height | **Level > Land > Paint** | `B`, `1`, `2`, `3`, `4` | Yes | Yes | `terrain.do` |
| Looks | A kind of land over the whole sheet: an island, a desert, snow | Paint > Look |  | Yes | Yes | `terrain.look` |
| Layers | Each layer's texture, its size and turn, and what a step on it sounds like | Paint > Layers |  | Yes | Yes | `terrain.do` |
| Blend and stamp | Softens the edge between two layers, or copies paint from one place to another | Paint > Blend, Stamp |  | Yes | Yes | `terrain.do` |
| Rocks | Paints rocks and boulders of the game's levels over the land, by slope and height | Paint > Things | `5` | Yes | No | `place.rocks`, `place.brush` |
| Plants | Paints trees, bushes and grass, and rubs them out again | Paint > Things | `6` | Yes | No | `place.plants`, `place.unplant` |
| Animals and what people left | Paints birds, people and wreckage as it paints trees | Paint > Things |  | Yes | No | `place.brush` |
| Textures of another level | Paints the ground with the grass, rock or snow of any level | Paint > Layers |  | Yes | In part: from the open disc's levels | `terrain.look`, `terrain.do` |
| Paint a texture on the level | Paints straight on a wall or the floor. What is painted is its picture | Paint, on a wall |  | Yes | No | `bitmap.paint` |
| **Geometry** ([guide](guide/geometry.md)) | | | | | | |
| Geometry | Changes the level's own walls, floors and openings in the same picture | **Level > Land > Geometry** | `Tab` | Yes | Yes. A large level is worked on a part at a time | `bsp.whole.open`, `bsp.whole.state`, `bsp.whole.close` |
| Pick points, edges, faces and pieces | One at a time, with a box, or by painting over them | Geometry | `4`, `B`, `C` | Yes | Yes | `bsp.whole.pick`, `bsp.whole.select`, `bsp.mesh.select_connected` |
| Move, turn and size | Drags what is picked, along an axis or by a number | World, with Geometry in hand |  | Yes | Yes | `bsp.whole.drag`, `bsp.whole.key`, `bsp.mesh.transform` |
| Soft edit | A move draws along what is near | Geometry | `O` | Yes | Yes | `bsp.whole.op` |
| Pull out and push in | A face drawn out of the wall or into it, with its sides made for you | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Inset, bevel and loops | A frame inside a face, a rounded edge, a cut round a wall | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Slice, mirror and copy half | Cuts through what is picked, turns it over, or makes one side like the other | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Doorway | Cuts a way through a wall, with its sides, and joins the two spaces | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Fill and bridge | Closes an opening, or joins two of them | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Weld and delete | Makes near points one, and takes faces away | Geometry > Build |  | Yes | Yes | `bsp.whole.build` |
| Shape faces like land | Raises, softens and rounds the faces under a brush | Geometry > Shape |  | Yes | Yes | `bsp.whole.shape` |
| Material of a face | Gives a face another of the level's materials | Geometry > Material | `P` | Yes | Yes | `bsp.whole.materials`, `bsp.whole.op` |
| Shade by hand | Paints light and dark on the faces | Geometry > Paint |  | Yes | Yes | `bsp.whole.paint` |
| Move a face's picture | Moves, turns, sizes and wraps the texture on a face | Geometry > Material |  | Yes | Yes | `mesh.uv.transform`, `mesh.uv.project` |
| Will the game take it | Counts and faults against what the game can hold, before you save | Geometry > Checks |  | Yes | Yes | `bsp.whole.check`, `bsp.mesh.sealed` |
| Cut a piece free | Makes a tree or a pillar a piece of its own that moves and copies | Geometry |  | Yes | Yes | `bsp.mesh.snip`, `bsp.mesh.settle` |
| Join two pieces | Brings one piece's end to the other's | Geometry |  | Yes | Yes | `bsp.mesh.join` |
| A wall nobody sees | A solid box players and shots stop at | Geometry |  | Yes | Yes | `geometry.collision.add_box`, `geometry.collision.clear` |
| Solid as drawn | Works out again what one stands on and shoots at, after an edit | Geometry |  | Yes | Yes | `bsp.mesh.rebuild_collision` |
| Allow unverified geometry | Lets a shape be saved that no game has checked yet. Off at every start | **Tools > Write rules > Allow unverified geometry writes**, and Settings > General in a browser |  | Yes | Yes | `bsp.mesh.save` |
| Replace the whole structure | Puts a GLB, glTF or OBJ mesh in the place of the level's shape | **File > Import > Replace structure from mesh...** |  | Yes | Yes | `structure.import` |
| **Block-out and plans** ([guide](guide/geometry.md)) | | | | | | |
| Block-out | A level's rough shape out of boxes, ramps, stairs and cover, to walk before it is dressed | **Level > Block-out** |  | Yes | In part: the shapes and Build | `blockout.mode`, `blockout.place`, `blockout.set`, `blockout.move` |
| Groups of blocks | Blocks that are picked, copied and mirrored together | Block-out |  | Yes | Yes | `blockout.group` |
| Sizes to go by | A person, a jump and a Warthog beside what you draw | Block-out |  | Yes | Yes | `blockout.gauges`, `blockout.measure` |
| Build | Makes the blocks part of the level, solid and lit | Block-out > Build |  | Yes | Yes | `blockout.build`, `blockout.describe` |
| Sketch under the level | Lays a drawing on the ground to build over | Block-out > Plan |  | Yes | No | `plan.underlay`, `plan.sketch` |
| Plan | Marks bases, paths and places on the sketch, and has a level proposed from it | Block-out > Plan |  | Yes | No | `plan.set`, `plan.place`, `plan.generate`, `plan.result` |
| Accept or drop a proposal | What was proposed is in your level only when you say so | Block-out > Plan |  | Yes | No | `plan.accept`, `plan.discard` |
| Concept paintings | Paintings of how the block-out could look, side by side on a board | Block-out > Concepts |  | Yes | No | `concept.estimate`, `concept.generate`, `concept.result`, `concept.cancel` |
| Look from a concept | Takes colours, light and materials from the painting you picked | **Tools > Materials > Material look from a concept** |  | Yes | No | `look.measure`, `look.suggest`, `look.set`, `look.accept` |
| Block-out materials | A plain material for each part a face plays: floor, wall, cover, way up | **Tools > Materials > Block-out materials** |  | Yes | No | `plan.set` |
| **Buildings** ([guide](guide/building.md)) | | | | | | |
| Building | Whole buildings made of the game's own pieces, to change and to stand in a level | **Level > Land > Building** | `H` | Yes | Yes, in a map made in ick | `building.begin`, `building.get` |
| Styles | Human, Covenant, Forerunner and the rest, each from the levels that have it | Building > Style |  | Yes | Yes | `building.styles` |
| Make buildings | Offers several of the length and height you ask for, and more like one you like | Building > Make buildings |  | Yes | Yes | `building.offer` |
| What fits | The pieces that go on an open edge, by their pictures | Building > What fits |  | Yes | Yes | `building.pieces`, `building.fits`, `building.pick` |
| Close every open edge | Fills each gap at once with a piece that fits | Building |  | Yes | Yes | `building.fill` |
| Rooms | Adds rooms, names them, and makes them longer, wider and higher | Building > Rooms |  | Yes | Yes | `building.change` |
| Storeys and roof | How high each floor is, and which roof is on it | Building > Storeys and roof |  | Yes | Yes | `building.change`, `building.step` |
| Doorways, windows, stairs and ramps | Goes where you press on a wall | Building > Openings and stairs |  | Yes | Yes | `building.change` |
| Handles of a building | Pull an end or the top, and pieces are added or taken away | World, with a building in hand |  | Yes | No | `building.handles`, `building.step` |
| Outside, inside, cutaway | Leaves the roof and the floors over you off, so you see into the storey you pick | Building, over the picture |  | Yes | Yes | `world.tool` |
| Checks of a building | What is right and wrong with it, in sentences | Building > Checks |  | Yes | Yes | `building.checks` |
| Stand it in the level | Places it solid and lit, puts your changes in later, or takes it out | Building > Place, Update |  | Yes | In part: in a map made in ick | `building.place`, `building.remove` |
| Keep a building | Saves it in your package as a list of pieces, to open on another day | Building |  | Yes | Yes | `building.save`, `building.open`, `building.keep` |
| **Water** ([guide](guide/ground.md)) | | | | | | |
| Water | Lays a sheet of water, fills a hollow, or draws a stream that runs downhill | **Level > Land > Water** | `1`, `2`, `3` | Yes | Yes | `level_water.do`, `level_water.state`, `water.tool` |
| Pick a look | Ready waters of all three games by their pictures, or the look of any water you press | Water > Look |  | Yes | In part: Halo 2's | `level_water.look`, `level_water.of`, `water.looks` |
| Waves, foam and shore | How high it moves, where it breaks, how far one sees into it, and its colour | Water > the pane |  | Yes | Yes | `level_water.do` |
| Raise, move and size it | By its handles or by a number, from a pond to the edge of the level | World, with water picked |  | Yes | Yes | `level_water.do` |
| Under the water | The colour and the haze once the camera is below it | Water > Under it |  | Yes | Yes | `level_water.do` |
| The level's own water | Changes the water a level came with | Water > All water in this level |  | Yes | Yes | `water.list`, `water.set` |
| Water in the game | Sends it to the running game, where one swims in it and things float | Water |  | Yes | No | `water.apply` |
| **Sky, weather and fog** ([guide](guide/sky.md)) | | | | | | |
| Sky | The level's day: the hour, the sun, the clouds, the air and what falls | **Level > Land > Sky**, **View > Sky and weather** | `K` | Yes | Yes | `level_sky.state`, `level_sky.do` |
| Time of day | Drag the sun over the day, by the hour or along its whole path | Sky > The day | `,`, `.` | Yes | Yes | `env.sun`, `level_sky.do` |
| Pick a sky | Every sky of the game and your own, by its picture | Sky > the sky's picture |  | Yes | Yes | `sky.list`, `level_sky.start`, `env.sky` |
| Pick a mood | One pick for the whole look: light, clouds, fog, weather, water and sound. The level keeps its own sky | Sky > Mood |  | Yes | Yes | `level_mood.set`, `level_mood.state` |
| Mood in words | Type moody at dusk with a rough sea, and the level has it | Sky > Mood |  | Yes | Yes | `level_mood.words` |
| Your own moods | Keeps how a level looks as a mood for every level, or gives its mood to the level you open next | Sky > Mood |  | Yes | Yes | `level_mood.keep`, `level_mood.rename`, `level_mood.remove`, `level_mood.give` |
| Pick the weather | Rain, storm, snow, ash, haze and clear days, by their pictures | Sky > Weather |  | Yes | Yes | `level_sky.weather` |
| Weather in words | Type a stormy evening, and the level has it | Sky > Weather |  | Yes | Yes | `level_sky.weather` |
| Hold a part still | Keeps the wind or the clouds as they are when another weather is picked | Sky > Weather |  | Yes | Yes | `level_sky.weather` |
| Clouds | How much of the sky they cover, how thick, how high, and which way they drift | Sky > Clouds |  | Yes | Yes, but a level the game gives clouds keeps those | `clouds.params`, `clouds.set`, `clouds.style`, `clouds.save` |
| Rain, snow and ash | How much falls and how fast, dry under roofs, with its sound | Sky > What falls |  | Yes | Yes | `level_sky.do` |
| Lightning | How often it strikes, how bright, and how long before the thunder | Sky > Lightning |  | Yes | Yes | `level_sky.do` |
| Wind | Which way and how hard, for clouds, rain and leaves | Sky > Wind |  | Yes | Yes | `level_sky.do` |
| Sun and moon | Where each stands, its size, its colour and its light | Sky > the sun, the moon |  | Yes | Yes | `level_sky.do`, `sky_light.save` |
| Night | Stars and how dark it gets | Sky > Night |  | Yes | No | `level_sky.do` |
| Colours of the sky | The sky's colours by hand, from the ground to overhead, by the hour | Sky > Colours |  | Yes | Yes | `level_sky.do` |
| Your picture in the sky | Puts a picture behind it all | Sky > Add to the sky |  | Yes | Yes | `level_sky.picture` |
| Keys through the day | Holds a value at one hour and another at the next, and runs the day to see it | Sky > Day keyframes |  | Yes | Yes | `level_sky.do` |
| Skies of your own | Keeps a sky by name, to wear on another level | Sky |  | Yes | Yes | `sky.new`, `sky.save`, `sky.get`, `sky.set`, `sky.revert` |
| Fog | How far one sees, set by a ring in the picture, and the colour of the air | **Level > Land > Fog** | `M`, `1` | Yes | Yes | `fog.air`, `fog.state` |
| Mist in one place | Mist in a box, in a round, inside an outline, or over the whole level | Fog > Lay mist | `2`, `3`, `4`, `Enter` | Yes | Yes | `fog.place` |
| Fill a hollow | Mist lies in low ground up to the height you drag | Fog > Fill | `5`, `Up`, `Down`, `Shift+Up`, `Shift+Down` | Yes | Yes | `fog.fill` |
| Paint mist | Thicker or thinner with a brush | Fog | `B`, `Shift+B`, `[`, `]` | Yes | Yes | `fog.brush` |
| Ready mists | Marsh, blizzard, spores, sand and others, to start from | Fog > Ready-made |  | Yes | Yes | `fog.preset` |
| Mists in order | Which lies over which, with names, a copy, and one shown alone | Fog > the list | `H`, `K` | Yes | Yes | `fog.order`, `fog.mist` |
| As the game has it | Leaves out what the game can't draw, or takes the fog away to see | Fog > Show | `G`, `Shift+G` | Yes | Yes | `fog.view` |
| Change colours together | Moves the hue, richness and light of the sky, water, lights and textures in one go, with before and after | **Level > Change colours together** |  | Yes | Yes | `colour.together`, `colour.shift`, `colour.found` |
| **Skybox** ([guide](guide/sky.md)) | | | | | | |
| Skybox | What stands far off: hills, moons, ships and clouds, as pieces you can move | **Level > Land > Skybox** |  | Yes | Yes | `skybox.view`, `skybox.pieces` |
| Open a sky of the game | Takes one apart into its pieces, or takes some of them into yours | Skybox > Library | `Cmd+O`, `A` | Yes | Yes | `skybox.open`, `skybox.take`, `skybox.library` |
| Move, turn and size a piece | By its handles, by half a degree or by five, nearer or further | Skybox | `W`, `E`, `R`, `Left`, `Right`, `Up`, `Down`, `[`, `]` | Yes | Yes | `skybox.put`, `skybox.turn`, `skybox.size` |
| Layers of a sky | Their order and names, hidden, or shown alone | Skybox > the list | `H`, `Shift+H`, `Cmd+D`, `Delete` | Yes | Yes | `skybox.arrange`, `skybox.layer` |
| A model in the sky | Brings a mesh file in as a piece | Skybox > Add |  | Yes | No | `skybox.mesh` |
| From the level or from outside | Looks from where a player stands, or at the whole sky from without | Skybox | `Tab`, `F` | Yes | Yes | `skybox.view` |
| Keys at an hour | A piece moves, fades or changes colour through the day | Skybox | `K`, `,`, `.` | Yes | Yes | `skybox.put` |
| Other side of the sky | Mirrors a piece, or splits it in two | Skybox | `Cmd+M` | Yes | Yes | `skybox.arrange`, `skybox.split` |
| What a game can't show | Says beside each layer what will be missing | Skybox > Checks |  | Yes | Yes | `skybox.check` |
| Your skies | Keeps a sky and gives it to another level | Skybox > Yours |  | Yes | Yes | `skybox.mine`, `skybox.list` |
| **Light and lightmaps** ([guide](guide/sky.md)) | | | | | | |
| Light | Every lamp of the level, to move, change, add and delete | **Level > Land > Light** | `L` | Yes | Yes | `light.list`, `light.place` |
| New light | Press where one shall be. It starts from a ready one: a street lamp, a torch, a strip | Light |  | Yes | Yes | `light.new`, `light.presets` |
| Colour, reach and strength | Also its cone, its shadow, and which rooms it reaches | Light > Properties |  | Yes | Yes | `light.edit` |
| Flicker and patterns | A light that swings or stutters, or throws a picture | Light > Properties |  | Yes | Yes | `light.edit`, `light.new` |
| What lights this spot | Press a surface and see each light on it, most first | Light |  | Yes | No | `lighting.at` |
| One light alone | Leaves out all the others while you look | Light |  | Yes | Yes | `light.edit` |
| The running game's lights | The lights that shine in the game now, and its dials, to try and to keep | Light > In the game |  | Yes | No | `light.inspect`, `light.params`, `light.set`, `light.sets`, `light.view` |
| Evolve's sun | The live sun's hour and way, beside the light the level came with | World > the light button |  | Yes | No | `world.sun`, `world.lighting` |
| Lightmaps | The baked light of each room, how fine it is, and its picture | **Level > Lightmaps** | `Left`, `Right`, `Space` | Yes | No | `lighting.view`, `lighting.lightmaps` |
| Bake | Works out the light of a level made in ick: a draft, the usual, or the final one | Lightmaps > Bake |  | Yes | No. A level built in the page has the light of its sun and sky | `lighting.bake`, `lighting.bake.status`, `lighting.bake.cancel`, `lighting.recipe`, `lighting.recipe.set` |
| Bake in the background | Bakes again only the rooms you changed, while you go on | Lightmaps |  | Yes | No | `lighting.bake.auto`, `lighting.bake.result` |
| Generate lightmaps | A queue of levels to bake one after another, with how far each is | Its tab opens from Lightmaps |  | Yes | No | `lighting.bake.queue` |
| **Squads, creatures and events** ([guide](guide/people.md)) | | | | | | |
| Squad | Who the enemies and allies are, how many, what they carry and how good they are | **Level > People and events > Squad** | `N` | Yes | Yes | `encounters.list`, `encounters.edit`, `encounters.select` |
| Starts of a squad | Where each one appears and which way he looks | Squad > Place |  | Yes | Yes | `encounters.edit` |
| Areas and firing points | Where they fight from. An area fills itself with places to stand | Squad > Areas |  | Yes | Yes | `encounters.edit` |
| Orders | Hold here, fall back there, follow: what a squad does and what comes next | Squad > Orders |  | Yes | Yes | `encounters.edit` |
| Checks of the squads | A squad with no start, an order with no place, a point in a wall | Squad |  | Yes | Yes | `encounters.check` |
| Squads in the running game | Where each one is now and what he is about | Squad, with the game running |  | Yes | No | `encounters.live` |
| Walk on new ground | Works out where characters can walk on land and floors you made | Squad |  | Yes | No | `ground.build`, `ground.save`, `ground.status`, `nav.build` |
| Creature | Flocks of birds, shoals and herds: how many, how they fly, where they come from and go | **Level > People and events > Creature** | `F` | Yes | Yes | `creature.list`, `creature.edit`, `creature.tool`, `creature.kinds`, `creature.select` |
| Event | Something that happens when a player enters an area, a squad is dead or time is up: a door, a squad, a message, a sound | **Level > People and events > Event** | `E` | Yes | Yes | `events.list`, `events.edit`, `events.select` |
| Conditions | Only if there are fewer than four players, or one time in three | Event > Only if |  | Yes | Yes | `events.edit` |
| Try an event | Starts the match again with that one event, which goes off a second in | Event > Try |  | Yes | No | `events.try` |
| **Firefight, Siege and Forge** ([guide](guide/game-types.md)) | | | | | | |
| Firefight | Waves of enemies on a multiplayer level: drops, crates, lives and rounds | **Game > Game types > Firefight** |  | Yes | Yes | `firefight.status`, `firefight.place`, `firefight.set`, `firefight.save` |
| Waves | Who comes in each wave, how many for each player, from where, and with which skulls | Firefight > Waves |  | Yes | Yes | `firefight.waves`, `firefight.round`, `firefight.squad` |
| Crates | What weapons and ammunition come back between rounds | Firefight > Crates |  | Yes | Yes | `firefight.supply` |
| Siege | Attack in phases: sites, gates that open, and a final stand | **Game > Game types > Siege** |  | Yes | Yes | `siege.status`, `siege.set`, `siege.save` |
| Lay a Siege out | Plans sites and starts from the level, and walks the attack to see if it works | Siege > Lay it out |  | Yes | Yes | `siege.plan`, `siege.layout` |
| Forge | Edits a level as a Forge map: things from a palette with a budget, saved apart from the level | **Level > Forge** |  | Yes | No | `forge.mode`, `forge.palette`, `forge.variant.place`, `forge.variant.move`, `forge.variant.rotate`, `forge.variant.delete` |
| Goals and starts in Forge | Team, when it comes back, and the shape of an area | Forge > Properties |  | Yes | No | `forge.variant.set` |
| Budget | What is left to spend, and what each thing costs | Forge |  | Yes | No | `forge.budget` |
| Prefabs | Keeps a group of things and places it again | Forge |  | Yes | No | `forge.prefab.save`, `forge.prefab.place` |
| Forge maps | Your saved ones and Halo 3's, to open, write to a file or put on Live | Forge > Open |  | Yes | No | `forge.variant.list`, `forge.variant.save`, `forge.export`, `forge.upload` |
| **Library and tags** ([guide](guide/tags.md)) | | | | | | |
| Library | Everything in the game beside your work: objects, pieces, structures and every tag, for this level or for all | **Tag > Library** | `Cmd+L`, `Up`, `Down`, `Left`, `Right`, `Enter` | Yes | Yes | `library.list`, `library.object`, `assets.tree` |
| Search the Library | By name or folder, and by kind | Library > Search, **Tag > Clear tag filters** | `Escape` | Yes | Yes | `tag.search`, `tag.browse`, `disc.search` |
| The parts of an object | Its model, pictures, sounds, effects and clips under one name, with what it shares | Library > Objects |  | Yes | Yes | `library.object`, `tag.tree`, `model.parts` |
| New tag | A tag of any kind with its usual values, or one like another | **File > New > New tag...** |  | Yes | Yes | `tag.new_from`, `tag.kinds` |
| Tag form | Every setting of a tag by name, with its unit and its choices | Any tag > Form | `Tab`, `Enter`, `Space`, `Cmd+J` | Yes | Yes | `tag.open`, `tag.read`, `tag.form`, `tag.outline`, `tag.set` |
| Find a field | By its name or by its value | A tag > Find a field | `Cmd+G`, `Shift+Cmd+G` | Yes | Yes | `tag.find` |
| Bytes | The same tag as raw numbers, with the field each belongs to | A tag > Bytes | `Shift+Cmd+B` | Yes | Yes | `tag.bytes` |
| Links to other tags | Picks what a field points to from pictures, follows it, and comes back | Any link field |  | Yes | Yes | `tag.reference`, `tag.choices`, `tag.follow`, `tag.refs` |
| Lists in a tag | Adds, copies, moves and deletes entries | Any list of a tag | `Shift+=`, `Backspace`, `Alt+Up`, `Alt+Shift+Down`, `Cmd+D` | Yes | Yes | `tag.block.insert`, `tag.block.move`, `tag.block.clear` |
| Lists as a table | A long list with its settings as columns, to sort and copy whole | Any list of a tag | `Alt+Shift+T`, `Alt+Shift+S`, `Alt+Shift+C` | Yes | Yes | `tag.table` |
| Settings drawn as pictures | Ranges, cones, seats and curves drawn, and pulled in the picture | A tag > Preview |  | Yes | Yes, without a search of every level for values | `tag.picture`, `tag.steer.read`, `tag.steer.set` |
| Curves | How one number follows another, by its points | Any curve of a tag |  | Yes | Yes | `function.read`, `function.sample`, `function.set`, `function.colours` |
| Edits apply to | This thing alone, everything on this level, or every level | The head of any tag | `Alt+Cmd+E` | Yes | Yes | `tag.level.read`, `tag.level.choose`, `tag.level.move`, `tag.level.list`, `tag.level.reach` |
| What uses it | Every tag, thing and level that has this one | A tag > Used by |  | Yes | Yes | `tag.uses`, `tag.owners`, `disc.references` |
| Reset | Back to the saved value or to the disc's | A field's menu | `Cmd+Backspace`, `Alt+Cmd+Backspace` | Yes | Yes | `tag.reset`, `tag.changes` |
| Kept points | Names a state of a tag, compares with it and goes back | A tag > History |  | Yes | Yes | `tag.checkpoint.add`, `tag.checkpoint.list`, `tag.checkpoint.restore` |
| Copy a tag's changes | Into another package, or onto another tag of the kind | A tag > Changes |  | Yes | Yes | `tag.copy_changes` |
| A tag as a file | Writes one tag to a file and reads it back | A tag's menu |  | Yes | No | `tag.export`, `tag.import` |
| Try it | Gives you the weapon or the vehicle in the running game, with your values | A tag > Try it |  | Yes | Yes, in the range | `preview.try`, `preview.do`, `preview.stop` |
| Every key of a form | Lists the keys that work in the tag you have open | A tag | `Shift+/` | Yes | Yes |  |
| **Values for the whole game** ([guide](guide/values.md)) | | | | | | |
| Values of the game | How fast people run, how high they jump, how shields come back, what a fall does. Each says where it counts | Library > Values |  | Yes | No | `globals.areas`, `globals.read`, `globals.set`, `globals.back` |
| Try values first | Changes them in the running game, then keeps or drops what you tried | Values |  | Yes | No | `tune.apply`, `tune.plan`, `tune.keep`, `tune.drop` |
| Shared lists | The game's own lists of weapons, vehicles, sounds and pictures that every level uses | Library > Game content | `F`, `Left`, `Right`, `Up`, `Down`, `L` | Yes | Yes | `game_content.list`, `game_content.open` |
| Allow growing full blocks | Lets a full list take one more than the disc's level had | **Tools > Write rules > Allow growing full blocks** |  | Yes | Yes |  |
| **Extract** ([guide](guide/tags.md)) | | | | | | |
| Extract | Writes models, sounds, pictures, clips and text out as files of the usual kinds: glb, wav, png and json | **Tag > Extract** | `1`, `2`, `F`, `Space`, `E` | Yes | No | `extract.plan`, `extract.run`, `workspace.extract` |
| Where it goes | Picks a folder and shows what was written | Extract | `O`, `R` | Yes | No | `workspace.status` |
| The level's shape as a file | Writes the open level's structure as a GLB | **File > Export > Export structure as GLB...** |  | Yes | Yes | `structure.export` |
| **Models** ([guide](guide/model.md)) | | | | | | |
| Model | One thing of the game: its looks, damage, shape, picture, bones and what it bumps into | Library > a model, a vehicle, a weapon or a character |  | Yes | Yes | `model.view`, `model.read`, `model.list` |
| Looks | Which version of each part it wears. Make a look, name it, and give it things to hold | Model > Looks |  | Yes | Yes | `model.setup.read`, `model.setup.set`, `model.attachments`, `model.look.users` |
| Light and backdrop | Turns it in another light, in front of another ground | Any picture of an object |  | Yes | Yes | `view.object_light`, `view.object_time`, `model.render` |
| Damage | How much each part holds, when it changes and what breaks off. Hit it in the picture to see | Model > Damage |  | Yes | Yes | `model.damage.read`, `model.damage.set`, `model.damage.hit` |
| Its own health for a look | One look of a thing holds more than another | Model > Damage |  | Yes | Yes | `model.look.own_health` |
| Shape | Its points, edges and faces: pull out, inset, bevel, cut, slice, mirror, weld | Model > Shape |  | Yes | Yes | `mesh.open`, `mesh.select`, `mesh.apply`, `mesh.op`, `mesh.ops` |
| Push and pull with a brush | Raises, smooths and pinches the surface under the pointer | Model > Shape |  | Yes | Yes | `mesh.sculpt` |
| Fewer or squarer faces | Joins triangles to squares and thins a heavy mesh | Model > Shape |  | Yes | Yes | `mesh.retopo` |
| Copies for far away | Uses your shape in the plainer copies the game draws at a distance | Model > Shape |  | Yes | Yes | `geometry.lower_lods` |
| Draw parts again on the model | Lays a picture on a face from where you look | Model > Shape |  | Yes | Yes | `mesh.uv.project` |
| Picture and wrap | The model and its flat picture side by side. Move, turn, straighten and pack the pieces, cut and join seams | Model > Wrap |  | Yes | Yes | `model.wrap.read`, `model.wrap.set`, `mesh.uv.get`, `mesh.uv.unwrap` |
| Bumps | What shots and people hit, made again from what is drawn | Model > Bumps |  | Yes | Yes | `model.bumps.read`, `model.bumps.make`, `model.collision_from_render` |
| Weight and fall | How heavy it is and how it tips and rolls | Model > Bumps |  | Yes | Yes | `model.physics.set`, `model.physics.shapes` |
| Points to hold on to | Where a hand, a seat, a light or a flag goes | Model > Points |  | Yes | Yes | `rig.markers` |
| Bring in a model | Reads a GLB, glTF or OBJ and makes it the model of a thing, with what shots hit | **File > New > New model from a file...**, Model > Bring in a model |  | Yes | In part: from the Model page | `model.file.read`, `model.file.take`, `import.model` |
| Build one from pieces | Puts a model together of parts of others | Model > Build from pieces |  | Yes | No | `model.build`, `model.build.parts` |
| Start from another thing | Your own vehicle or weapon that begins as a copy of one of the game's | Model |  | Yes | Yes | `model.start` |
| Check a model | Points, bones, links and counts the game needs | Model > Checks |  | Yes | Yes | `model.check`, `model.needs` |
| **New asset** ([guide](guide/asset.md)) | | | | | | |
| New asset | A vehicle, weapon or skybox of your own, one step at a time, from a picture to driving it | **File > New > New asset...** |  | Yes | No | `asset.new`, `asset.kinds`, `asset.state`, `asset.step` |
| Picture | Draw one, bring your own, or have some made to pick from | New asset > Picture |  | Yes | No | `asset.picture.own`, `asset.concept.draw`, `asset.pictures`, `asset.pick` |
| Size | How long it is in metres, beside a person | New asset > Size |  | Yes | No | `asset.scale` |
| Model sheet | The picture from the front, the side and above, for whoever builds it | New asset > Model |  | Yes | No | `asset.sheet` |
| Model | Brings a mesh file in or makes a plain one by recipe. Cut it into parts, turn it, make it lighter | New asset > Model |  | Yes | No | `asset.model.file`, `asset.model.build`, `asset.model.shape`, `asset.model.state` |
| Points | Wheels, seats, muzzle and exhaust, guessed for you and then dragged | New asset > Points |  | Yes | No | `asset.marks.guess`, `asset.marks.copy` |
| Damage | A look for each step of wear | New asset > Damage |  | Yes | No | `asset.damage.file`, `asset.damage.preview` |
| Sounds and effects | The engine, the shot, the dust, from the game or from a file | New asset > Sounds and effects |  | Yes | No | `asset.attachment.file` |
| What is missing | Lists it and mends what can be mended | New asset |  | Yes | No | `asset.mend`, `asset.compile` |
| Try it in the level | Stands it in the open level, to drive or to fire | New asset > Try it |  | Yes | No | `asset.try`, `asset.drop` |
| Your things | What you made, half made too, and where each is used | Library > Yours |  | Yes | No | `asset.documents`, `asset.where_used`, `asset.open`, `asset.save` |
| **Rig and pose** ([guide](guide/rig.md)) | | | | | | |
| Pose | Puts a character in a pose, drawn as the game draws him | **Animate > Pose** |  | Yes | In part: characters of the open level | `pose.open`, `pose.set`, `pose.render`, `pose.characters` |
| Hands and feet where you want them | Drag a hand and the arm follows | Pose |  | Yes | Yes | `pose.ik` |
| Fingers, eyes and brows | Closes a hand, looks at a point, blinks, raises a brow, opens the mouth | Pose |  | Yes | Yes | `pose.curl`, `pose.look`, `pose.blink`, `pose.brow`, `pose.mouth` |
| Copy one side to the other | Mirrors a pose | Pose |  | Yes | Yes | `pose.mirror` |
| Ready poses | Starts from one, or from any frame of a clip, and keeps yours | Pose > Poses |  | Yes | Yes | `pose.presets`, `pose.preset.apply`, `pose.preset.save`, `pose.clip.apply` |
| Light and background | Lights him, stands him in a level, or takes his picture with nothing behind | Pose |  | Yes | Yes, with no level behind him | `pose.light`, `pose.background`, `pose.camera`, `pose.thumbnail` |
| Pose as a clip | Writes the pose into the game as a movement | Pose > Save as a clip |  | Yes | Yes | `pose.animation.save` |
| Bones | Adds a bone, moves where it rests, and says what it hangs from | Rig > Bones |  | Yes | Yes | `rig.bones`, `rig.read` |
| Weights | Which bones each part of the skin follows, by brush or by number | Rig > Weights |  | Yes | Yes | `rig.paint`, `rig.weights` |
| Bind a model to bones | Works out the weights of a new model by itself | Rig |  | Yes | Yes | `rig.bind` |
| Match another skeleton | Gives him a movement made for somebody else | Rig > Match |  | Yes | Yes | `pose.match`, `anim.retarget` |
| **Animation clips** ([guide](guide/rig.md)) | | | | | | |
| Clip | One movement of a character or a thing, on a timeline of its frames and keys | Library > a set of animations | `Space`, `,`, `.`, `Home`, `End` | Yes | Yes | `clip.view`, `anim.list`, `anim.play` |
| Key a bone | Moves, turns and sizes a bone at a frame. Key as you go, or press for each | Clip | `G`, `R`, `S`, `K`, `A` | Yes | Yes | `clip.do`, `anim.key`, `anim.key_pose` |
| Keys | Move, copy, paste to the other side, thin out and delete | Clip > the timeline | `J`, `L`, `Cmd+C`, `Cmd+V`, `Shift+Cmd+V`, `Cmd+D`, `Delete` | Yes | Yes | `clip.do` |
| Between keys | Straight, eased, held, or a curve you draw | Clip > Curves |  | Yes | Yes | `clip.do` |
| Mirror | Left becomes right for what is picked or for all of it | Clip | `M` | Yes | Yes | `clip.do` |
| New clip | Empty, from the one shown, or from another character's | Clip > New |  | Yes | Yes | `anim.new`, `anim.duplicate`, `anim.retarget` |
| Longer, shorter or round | Its length, where it repeats, and how its end meets its start | Clip > Properties | `I`, `O` | Yes | Yes | `anim.clip.edit` |
| Join and lay over | Puts one clip after another, or a wave over a walk | Clip |  | Yes | Yes | `anim.clip.layers` |
| Bring in a clip | From a JMA, GLB or glTF file | Clip > Bring one in |  | Yes | Yes | `anim.import` |
| Sounds, effects and moments | A step, a flash or the moment a grenade leaves the hand, on its frame | Clip > Feet and moments | `Shift+K` | Yes | Yes | `clip.do` |
| When the game plays it | The graph of what a character does, and which clip goes with each | Clip > Graph |  | Yes | Yes | `anim.graph`, `anim.graph.edit`, `anim.graph.find`, `anim.graph.clip` |
| Check a clip | Jumps, sliding feet and what the game can't play | Clip > Check |  | Yes | Yes | `anim.check` |
| **Motion capture** ([guide](guide/mocap.md)) | | | | | | |
| Motion capture | Act it out in front of a camera, and a character does it. Nothing leaves the Mac | **Animate > New motion capture** | `1`, `2`, `3`, `4`, `Space` | In part: on a Mac | No. It needs a Mac | `mocap.view`, `mocap.do` |
| From a video | Reads the movement from an MP4 or MOV | Motion capture > Set up |  | In part: on a Mac | No | `mocap.do` |
| Takes | Several tries, with the best one marked | Motion capture > Takes |  | In part: on a Mac | No | `mocap.do` |
| Clean up | Feet that don't slide, less shake, limits for elbows and knees, and hands | Motion capture > Clean up |  | In part: on a Mac | No | `mocap.do` |
| Fix a joint | Drags a joint the camera guessed wrong to where it was | Motion capture | `G`, `L`, `F`, `N` | In part: on a Mac | No | `mocap.do` |
| Trim and join | Cuts to the action and blends it into a clip he has | Motion capture | `T`, `O` | In part: on a Mac | No | `mocap.do` |
| Put it in the game | Saves it as a clip, for when he runs, sits or waves | Motion capture > Use it |  | In part: on a Mac | No | `mocap.do` |
| **Lips and face** ([guide](guide/voice.md)) | | | | | | |
| Lips | The mouth of a line, drawn from its words or from how loud it is | A line > Lips | `1`, `2`, `Space` | Yes | Yes | `lips.view`, `lips.do`, `lips.lines` |
| Mouth by hand | Keys the mouth, the brows and the lids along the line | Lips | `K`, `J`, `L`, `Delete` | Yes | Yes | `lips.do`, `anim.mouth.keys`, `anim.mouth.shapes` |
| Many lines at once | Draws the mouths of a whole list | Lips > Lines |  | Yes | Yes | `lips.do`, `anim.mouth.auto` |
| My face | Say the line to the camera, or give it a video, and the character's face does as yours did | Lips > My face | `Space`, `M`, `P`, `T` | In part: on a Mac | No | `face.view`, `face.do` |
| What each part comes from | Lips from the words, brows from you, the jaw from the sound, or a mix | My face > Clean up | `G`, `K`, `Enter` | In part: on a Mac | No | `face.do` |
| His head turns with yours | And his eyes look where you looked | My face |  | In part: on a Mac | No | `face.do` |
| **Materials** ([guide](guide/material.md)) | | | | | | |
| Material | What a surface is made of: its pictures, how they repeat, its colour, shine and glow | Library > a material, or a press on a model's part |  | Yes | Yes | `shader.view`, `shader.edit`, `shader.set` |
| See it | On a ball, a square, or the thing that wears it | Material > the picture |  | Yes | Yes | `shader.preview` |
| New material | One of your own out of parts joined by lines | **File > New > New material** |  | Yes | Yes | `shader.graph.new`, `shader.graph.edit`, `shader.graph.open`, `shader.graph.save` |
| Start from | Metal, glass, a shield, water and others, ready to change | New material |  | Yes | Yes | `shader.graph.kinds`, `shader.graph.new` |
| Faults in the parts | Marks the part that is wrong and has a button that mends it | Material > the parts |  | Yes | Yes | `shader.graph.select`, `shader.graph.compile` |
| Tidy, copy and undo parts | Lays the parts out in order, and copies them between materials | Material > the parts |  | Yes | Yes | `shader.graph.tidy`, `shader.graph.copy`, `shader.graph.undo` |
| The material's program | Reads the program that draws it, and puts one of yours in its place | Material > Program |  | Yes | No | `shader.code`, `shader.override` |
| Textures of the level | Every texture the open level wears, by how much of it each covers. Recolour one, or change it for another | World > Textures |  | Yes | Yes | `world.tool`, `bitmap.recolour`, `colour.pictures` |
| **Pictures** ([guide](guide/picture.md)) | | | | | | |
| Picture | Paints any picture of the game in layers, flat or on the thing that wears it | Library > a picture |  | Yes | Yes, shown plainly on what wears it | `pixels.view`, `pixels.save`, `bitmap.read` |
| Brush, eraser and fill | With a size, a hard or a soft edge, and two colours to swap | Picture | `B`, `E`, `G`, `X`, `[`, `]` | Yes | Yes | `pixels.stroke`, `bitmap.paint`, `bitmap.fill` |
| Copy brush and smooth | Paints with another part of the picture, or softens it | Picture | `S`, `R` | Yes | Yes | `pixels.stroke` |
| Lines, marks and writing | A straight line, a mark from the game or your own, and words | Picture | `P`, `D`, `T` | Yes | Yes | `pixels.stroke` |
| A stripe round a thing | Paints a band round a vehicle over all its seams | Picture, on the model |  | Yes | Yes | `pixels.stripe` |
| Select | A box or a line drawn round it, to cut, copy, move and clear | Picture | `M`, `L`, `V`, `Cmd+A`, `Cmd+C`, `Cmd+X`, `Cmd+V` | Yes | Yes | `pixels.layer`, `bitmap.move` |
| Layers and masks | Order, hide, mix and mask them. The save has the layers too | Picture > Layers |  | Yes | Yes | `pixels.layer` |
| Glow, bumps and shine | Paints what glows and how it swings, what stands out, and what shines | Picture > Paint on |  | Yes | Yes | `pixels.material` |
| Light, contrast and colour | Changes the whole picture, with before and after | Picture > Adjust |  | Yes | Yes | `bitmap.adjust`, `bitmap.adjust.preview` |
| Size, kind and smaller copies | How it is stored, and the plainer copies drawn far away | Picture > Properties |  | Yes | Yes | `bitmap.reshape`, `pixels.mips` |
| Animated pictures | The frames of a picture that moves, and the pieces of a sheet | Picture > Frames |  | Yes | Yes | `bitmap.sequence.add`, `bitmap.sequence.set`, `bitmap.sprites`, `bitmap.sprite.set` |
| Pictures in and out | Puts a file in the place of the picture in front, or writes it as a PNG | **File > Import > Bring in a picture...**, **File > Export > Write out the picture...** |  | Yes | Yes | `bitmap.import`, `bitmap.export`, `import.bitmap`, `pixels.import` |
| Who wears it | Every thing and level that has the picture | Picture > Worn by |  | Yes | Yes | `pixels.levels` |
| New picture | An empty texture, icon, decal or sprite of the right size and kind | **File > New > New picture...** |  | Yes | Yes | `asset.new.open`, `bitmap.image.add` |
| Change a picture by asking | Mark a part and say what shall be there instead. Pick from what comes back | Picture > Ask |  | Yes | No | `image.edit`, `image.variations`, `image.accept`, `image.discard` |
| Larger pictures | Makes the game's textures two or four times the size on your own computer. Says what it costs in time and room first | Library > Larger pictures | `Tab`, `Left`, `Right`, `=`, `-`, `0` | Yes | No | `upscale.estimate`, `upscale.start`, `upscale.stop`, `upscale.compare`, `upscale.enable`, `upscale.status` |
| **Make** ([guide](guide/picture.md)) | | | | | | |
| New picture like another | Three to pick from, in the style of one of the game's | **File > New > New picture like another...** | `1`, `Cmd+Enter` | Yes | No | `make.like`, `make.like.result`, `make.like.keep` |
| New picture from references | Say it in words, with pictures to follow for style, shape or colour | **File > New > New picture from references...** | `Cmd+V` | Yes | No | `make.picture.start`, `make.picture.reference.add`, `make.picture.result` |
| The price first | What it costs and how long it takes, before you ask | Make |  | Yes | No | `make.picture.quote`, `ai.estimate` |
| Pick and keep | Compares what came on the model it is for, and keeps one | Make | `Left`, `Right`, `F`, `M`, `K`, `O`, `X` | Yes | No | `make.picture.pick`, `make.picture.keep`, `make.picture.more` |
| Based on a picture | Uses the picture in front as the reference for a new one, or changes it in place | **Edit > Make a new one based on this...**, **Edit > Update this one...** |  | Yes | No | `make.picture.open` |
| New picture or sound from code | A small script makes it, with a slider for each of its values | **File > New > New picture or sound from code...** | `2`, `R` | Yes | No | `make.code.run`, `make.code.params`, `make.code.result`, `make.code.keep` |
| How it was made | Who made it, from what, and with which words | Make, Picture > Properties |  | Yes | No | `ai.provenance` |
| Codex for pictures | Signs in to the program that makes them, tests it and signs out | **File > Codex**, **File > Codex status**, **File > Codex: Sign in**, **File > Codex: Sign out**, **File > Codex: Test** |  | Yes | No | `codex.status`, `codex.sign_in`, `codex.sign_out`, `codex.test`, `codex.model` |
| **Effects** ([guide](guide/effect.md)) | | | | | | |
| Effect | Sparks, smoke, light and sound of one moment, on a timeline | Library > an effect |  | Yes | Yes | `effect.timeline`, `effect.kinds` |
| Change a part | When it starts, how long, how many, how big, how fast and which way | Effect > Properties |  | Yes | Yes | `effect.edit`, `effect.item`, `effect.fit` |
| Curves over time | Draws how a number grows and fades | Effect > Curves |  | Yes | Yes | `effect.edit` |
| Add and copy parts | Sparks, smoke, a light, a sound or a decal, from this effect or another | Effect > Add |  | Yes | Yes | `effect.copy`, `effect.paste` |
| New effect | From nothing, or from a ready one | **File > New > New effect...** |  | Yes | Yes | `effect.start` |
| Watch it | Alone, on a wall, in a level, or on the thing that makes it | Effect > the picture |  | Yes | Yes | `fx.render`, `fx.read` |
| **Sound** ([guide](guide/sound.md)) | | | | | | |
| Sound | Cuts and mixes a sound on tracks. Your files are never written over | **File > New > New sound...**, Edit on tracks on any sound | `Space`, `L`, `Home`, `End` | Yes | Yes | `mix.open`, `mix.read`, `mix.play` |
| Bring sounds in | WAV and FLAC files, or any sound of the game | Sound > Import, **File > New > New sound from a file...** | `Cmd+I` | Yes | Yes | `import.sound`, `mix.source` |
| Cut, trim and join | Closes the gap or leaves silence, keeps only a stretch, splits at the playhead | Sound | `Cmd+B`, `Delete`, `Shift+Delete`, `K`, `Cmd+X`, `Cmd+C`, `Cmd+V` | Yes | Yes | `mix.range`, `mix.clip`, `mix.pick` |
| Fades | In, out, and one clip into the next | Sound | `[`, `]`, `X` | Yes | Yes | `mix.change` |
| Louder, higher, slower, backwards | Changes what is picked, and you hear it as the number moves | Sound > Change | `Up`, `Down`, `N`, `R` | Yes | Yes | `mix.change` |
| Sound effects | A radio, a room, an echo, filters and others, each with its values | Sound > Add an effect |  | Yes | Yes | `mix.effect` |
| Tracks | Volume, off, alone, and a volume line you draw | Sound > the timeline | `T`, `M`, `S`, `V`, `P`, `Alt+Up`, `Alt+Down` | Yes | Yes | `mix.track`, `mix.line` |
| Record | Your voice onto a track, in several takes to choose from, with the hum taken out | Sound > Record | `Shift+R` | Yes | No | `mix.record` |
| Seen by its pitches | The spectrogram of a track, to paint a noise away | Sound | `G` | Yes | Yes | `mix.look` |
| Loops | A part that repeats with no click where it joins, and the start and end of a looping sound | Sound | `I`, `O`, `J` | Yes | Yes | `mix.mark`, `lsnd.read`, `lsnd.set`, `lsnd.play`, `lsnd.save` |
| Marks | Names parts and writes each to a file of its own | Sound > Marks |  | Yes | Yes | `mix.labels`, `mix.mark` |
| Before and after | Plays the sound as it was beside yours | Sound |  | Yes | Yes | `mix.compare` |
| Goes into | Which sound of the game, which take, what kind of sound it is and how far it carries | Sound > Goes into |  | Yes | Yes | `mix.target`, `mix.game`, `mix.save`, `sound.edit` |
| A file in the place of the game's | Swaps a take for a WAV of yours, without opening tracks | Library > a sound |  | Yes | Yes | `sound.replace`, `sound.read`, `sound.play` |
| Hear it in the game | From a distance you choose, in the running game | Sound > In the game |  | Yes | No | `game.preview` |
| **Voice** ([guide](guide/voice.md)) | | | | | | |
| Voice | Makes a spoken line from words, with a synthetic voice, and puts it in the game | **File > New > New...** and choose Voice line | `Cmd+Enter`, `Space` | Yes | No | `voice.view`, `voice.newline.start`, `voice.newline.generate` |
| Takes | Say it again, compare the takes and keep one | Voice | `A`, `C`, `Left`, `Right`, `Enter` | Yes | No | `voice.newline.keep`, `voice.compare`, `voice.newline.pick` |
| Many lines from a list | Says all of them, one after another | Voice > Lines | `1`, `N`, `Up`, `Down`, `Delete` | Yes | No | `voice.newline.batch`, `voice.newline.say_all`, `voice.batch.run` |
| Lines of the game | Every spoken line, by who says it, with its words written down | Voice > Lines |  | Yes | No | `voice.lines`, `voice.listen`, `voice.inventory` |
| Teach a voice | From recordings you give it, on this computer. Hear a sample as it learns, and stop when you like | Voice > Teach | `3` | Yes | No | `voice.teach.start`, `voice.teach.state`, `voice.teach.stop`, `voice.cast.add` |
| Setting up | What it needs on this computer, fetched step by step | Voice > Set up | `2` | Yes | No | `voice.newline.setup`, `voice.teach.fetch` |
| Put the line in the level | Saves it as a sound of the game with its words, and its mouth | Voice > Keep |  | Yes | No | `voice.commit`, `lipsync.auto` |
| **Cinematics** ([guide](guide/cinematic.md)) | | | | | | |
| Cinematics | The cutscenes of the open level and your own, on a timeline | **Level > Cinematics** | `Space`, `1`, `2`, `3` | Yes | Yes | `cinematic.list`, `cinematic.view`, `cinematic.scrub`, `cine.timeline` |
| New cinematic | Asks how it starts, from a ready shape or from nothing | **Animate > New cinematic**, **Animate > Cinematic drafts** |  | Yes | Yes | `cine.new`, `cine.read`, `cine.save` |
| Make it mine | Copies a cutscene of the disc so you can change it | Cinematics |  | Yes | Yes | `cine.mine` |
| Shot from here | Takes a shot from where you look | Cinematics | `C` | Yes | Yes | `cine.shot.here` |
| Camera and lens | Moves over time, a wider or a longer lens, and what is in focus | Cinematics > Properties | `K`, `J`, `L` | Yes | Yes | `cine.edit`, `cinematic.point.set` |
| People, vehicles and lines | Drop somebody on the timeline, then a clip or a line on him | Cinematics |  | Yes | Yes | `cine.people`, `cine.edit`, `cine.mouth` |
| Titles, fades, light and sound | Each has its row in the timeline | Cinematics | `T`, `M`, `Shift+M`, `Cmd+B`, `Cmd+D` | Yes | Yes | `cine.edit`, `cinematic.title.set` |
| What starts it | When it plays, and whether a player may skip it | Cinematics > About |  | Yes | Yes | `cine.about`, `cine.set` |
| Camera from a file | Brings in a camera's path made in another program | Cinematics |  | Yes | Yes | `cine.shot.import` |
| Thirds and safe areas | Lines over the picture to frame by | Cinematics | `G` | Yes | Yes | `cinematic.stage` |
| Play it in the game | From the shot you are at, and back again | Cinematics | `Cmd+Enter`, `Escape` | Yes | No | `cinematic.play`, `cinematic.stop`, `stage.run` |
| Camera of a vehicle | The path the game's camera takes round a vehicle or a person as you look up and down | Library > a camera track |  | Yes | Yes, without following it in the game | `camera_track.read`, `camera_track.set`, `camera_track.check`, `camera_track.scrub` |
| **Short film** ([guide](guide/short-film.md)) | | | | | | |
| Short film | A few seconds of video with the game's people, places and sounds | **Animate > New short film** | `Space`, `Home`, `End` | Yes | No | `film.do`, `film.state` |
| Stage | Who is there, the props and the light. Drag them on the floor of a level or a backdrop | Short film > Stage |  | Yes | No | `film.do` |
| What each one does | Act it out, give him an animation, pose him by hand, or have him walk to a mark | Short film > Stage | `1`, `2`, `3`, `4` | Yes | No | `film.do` |
| Talk | Record a line, type one, or pick a line of the game. Faces, sounds and music go with it | Short film > Talk |  | Yes | No | `film.do` |
| Shots | Wide, of both, over a shoulder, close up, pushing in, from below, or following | Short film > Cameras | `5`, `6`, `7`, `8` | Yes | No | `film.do` |
| Cut it for me | Makes the shots by itself, on whoever talks | Short film > Cameras |  | Yes | No | `film.do` |
| Titles, subtitles and fades | Words over the picture, the lines as they are said, and black at the ends | Short film > Cameras |  | Yes | No | `film.do` |
| Make the video | Upright for a phone, square or wide, in several sizes. You go on working meanwhile | Short film > Make the video |  | Yes | No | `film.render` |
| **Captures** ([guide](guide/captures.md)) | | | | | | |
| Captures | Your films, clips and screenshots, with the level each is of | **Animate > Captures** | `Up`, `Down`, `Left`, `Right`, `Enter`, `Cmd+A`, `Delete` | Yes | No | `films.list`, `films.page`, `screenshots.list` |
| Take a picture | Keeps what the game shows | **Game > Take a picture** |  | Yes | No | `game.snapshot` |
| Play a film | Slower, faster, back and forth, by itself, with one player, or through his eyes | Captures > a film | `Space`, `,`, `.`, `Left`, `Right`, `-`, `=`, `1`, `2`, `3` | Yes | No | `film.open`, `film.control`, `film.state` |
| Clips of a film | Marks a start and an end, and saves what is between | Captures > a film | `I`, `O`, `C`, `X` | Yes | No | `films.clips.add`, `films.clips.trim`, `films.clips.rename`, `films.clips.delete` |
| Picture of a film | Keeps a frame with its level and camera, to open the level there | Captures > a film | `P` | Yes | No |  |
| **Menus and HUD** ([guide](guide/hud.md)) | | | | | | |
| Menus and HUD | Every menu, dialog and HUD of the game by its picture, to open and change | **Tag > Menus and HUD** | `Enter`, `F`, `0`, `PageUp`, `PageDown` | Yes | Yes, without a sheet of all of them | `menus.list`, `menus.read`, `ui.screens` |
| Move, hide and copy pieces | Drag a piece, snap it into line, measure the gaps, see the outlines | Menus and HUD > a screen | `S`, `O`, `M`, `Up`, `Down`, `Left`, `Right` | Yes | Yes | `menu.set`, `ui.move`, `ui.hide`, `ui.duplicate`, `menus.measure` |
| Words on the picture | Type them where they stand, in any language | Menus and HUD > a screen | `I` | Yes | Yes | `menus.type`, `menus.texts`, `ui.set_text` |
| Icons and pictures | Changes one for another of the game's or yours | Menus and HUD > a screen |  | Yes | Yes | `menus.icons`, `ui.set_image`, `ui.set_skin` |
| Movement as a screen opens | Keys over time for each piece | Menus and HUD > Animation | `Space` | Yes | Yes | `menus.track`, `menus.motion`, `ui.animate` |
| Play the menu | Goes through it as a player does, with a controller or the keys | Menus and HUD > a screen | `P`, `Backspace`, `Escape` | Yes | Yes | `menus.press`, `ui.press` |
| Where a button leads | A map of all the screens. Send a button to another, or find the way from one to the next | Menus and HUD > Flow | `Left`, `Right` | Yes | Yes | `flow.graph`, `flow.link`, `flow.open`, `flow.path`, `flow.check` |
| New screen and parts | A screen of your own out of ready parts, or parts you made. The game opens only the menus it has | Menus and HUD > New |  | Yes | Yes | `ui.screen.new`, `menus.use`, `menus.part`, `menus.parts` |
| All sizes | A screen for one, two or four players, wide and square, side by side | Menus and HUD > a screen | `A`, `1`, `2`, `3`, `4`, `G` | Yes | Yes | `menus.set`, `ui.sheet` |
| Checks of a screen | Words that don't fit, pieces off the edge, buttons to nowhere, with a button to mend each | Menus and HUD > Checks |  | Yes | Yes | `menus.checks`, `menus.mend`, `ui.check`, `ui.rule.fix` |
| The main menu's scene | The place and the camera behind the main menu | Menus and HUD > a screen > Scene |  | Yes | No | `menu.scene` |
| HUD | The shield, the ammunition, the sights and the rest, drawn as in play | **Tag > HUD** |  | Yes | Yes | `hud.design`, `hud.list`, `hud.render` |
| HUD pieces | Their place, size, colour and fade, and the corner each holds to | HUD > Properties |  | Yes | Yes | `hud.design.set`, `hud.set`, `hud.move`, `hud.anchor` |
| The HUD in every state | Hurt, empty, overheated, zoomed, with each weapon in hand | HUD > the picture |  | Yes | Yes | `hud.state`, `hud.weapons` |
| Three HUDs beside each other | Halo's, Halo 2's and Halo 3's, and a piece copied from one to another | HUD |  | Yes | In part: Halo 2's alone | `hud.design`, `hud.design.copy` |
| HUD piece of your own | A bar, a number or a mark that follows a value of the game | HUD > New piece |  | Yes | Yes | `hud.kit.new`, `hud.kit.set`, `hud.kit.list` |
| Map with HUD edits | Writes a .map file with the HUD's edits in it | **File > Export > Export map with HUD edits...** |  | Yes | Yes | `hud.design.save` |
| **Words, fonts, cursors and buttons** ([guide](guide/words.md)) | | | | | | |
| Strings | Every word the game shows, by language, with a search over all of them | **Tag > Strings** |  | Yes | Yes | `strings.list`, `strings.set`, `strings.draft.save` |
| Where a text is used | The screens and levels that show it | Strings |  | Yes | Yes | `menus.texts` |
| Put words back | As the disc has them, one or all | Strings |  | Yes | Yes | `strings.reset`, `strings.draft.discard` |
| Names inside the files | Finds and renames a name the game's files use between themselves | Strings > Names |  | Yes | Yes | `string_id.list`, `string_id.uses`, `string_id.rename`, `string_id.new` |
| Fonts | Every letter of a font on a sheet, and a line of yours on the game's screen | **Tag > Fonts** | `1`, `2`, `3`, `Left`, `Right`, `PageUp`, `PageDown` | Yes | Yes, with Download the font | `font.list`, `font.read` |
| Draw a letter | Pixel by pixel, with its width and where it sits | Fonts | `Enter`, `B`, `E`, `[`, `]` | Yes | Yes | `font.glyph.set`, `font.save` |
| Font from a file | Makes a font of the game from a TTF or OTF | Fonts > Import |  | Yes | Yes | `font.import` |
| Cursors and buttons | The menu's cursor, the pointer in a headset, and the pictures of a controller's buttons | **Tag > Cursors and buttons** | `1`, `2`, `3`, `N`, `F2` | Yes | Yes | `controls.open`, `controls.set`, `controls.save`, `controls.list` |
| Try a cursor | On a menu here, or before both eyes | Cursors and buttons | `Space`, `B`, `Left`, `Right`, `Up`, `Down` | Yes | Yes | `controls.preview` |
| Button sets side by side | Every set of button pictures beside the others | Cursors and buttons | `C`, `P` | Yes | Yes | `controls.read` |
| **Scripts of a level** ([guide](guide/scripts.md)) | | | | | | |
| Scripts | The level's own instructions, read and written as text, with help as you type | **Level > Scripts** | `Ctrl+Space`, `Alt+Shift+F` | Yes | Yes | `script.list`, `script.source`, `script.replace`, `script.text` |
| Check a script | Marks what the game would not take, and offers a fix | Scripts | `Cmd+Enter`, `Cmd+.` | Yes | Yes | `script.compile`, `script.at` |
| What a word does | Every instruction of the game with what it takes and gives | Scripts > Words |  | Yes | Yes | `script.builtins`, `script.doc` |
| Find and rename | Goes to where a name is made, lists its uses, renames it everywhere, and replaces in every script | Scripts | `F12`, `F2` | Yes | Yes | `script.uses`, `script.follow`, `script.rename`, `script.replace_all` |
| Calls | Which script calls which, to fold and follow | Scripts > Calls | `Left`, `Right`, `Up`, `Down`, `Enter` | Yes | Yes | `script.uses` |
| Run a script | Starts it in the running level, or puts your text in without loading the level again | Scripts > Run |  | Yes | No | `script.run`, `script.swap`, `script.live` |
| Stops and steps | Holds a script at a line, and goes on call by call | Scripts | `F9`, `F5`, `F10`, `F11`, `Shift+F11` | Yes | No | `script.stops`, `script.step` |
| Values as they change | The level's values and any expression, sampled as it runs | Scripts > Values | `H` | Yes | No | `script.eval` |
| Recordings | The recorded walks a script plays: reads, plays, records and checks them | Scripts > Recordings |  | Yes | In part: reading them | `recording.list`, `recording.read`, `recording.play`, `recording.check`, `recording.write` |
| Another editor | Keeps the scripts in a file that VS Code or Zed has open, and takes what you save there | Scripts > Source |  | Yes | No | `script.external`, `script.working` |
| **Game types** ([guide](guide/game-types.md)) | | | | | | |
| Game types | Every game type with its presets and its script | **Game > Game types > Game types** |  | Yes | In part: the script | `game_type.status`, `game_type.lens`, `game_content.list` |
| Rules script | Writes how a game is won, with help as you type | **Game > Game types > Rules script** | `Ctrl+Space`, `Cmd+.`, `F2`, `F12`, `F8`, `Alt+Shift+F`, `Shift+Cmd+O` | Yes | Yes | `rules.open`, `rules.set`, `rules.get`, `rules.fix`, `rules.rename` |
| Presets | A game type with some of its values changed, under a name. In and out as a file | Game types > Presets |  | Yes | No | `game_type.preset.new`, `game_type.preset.set`, `game_type.preset.import`, `game_type.preset.export` |
| What a level needs | The goals and starts this game type looks for, and which the level lacks | Game types > Map setup |  | Yes | No | `game_type.lens` |
| Made up matches | Plays the script with nobody there, and says who scored and why | Rules script > Scenarios | `F9`, `Alt+Enter` | Yes | Yes | `rules.scenarios`, `rules.scenarios.run`, `rules.scenarios.keep` |
| Change a running match | Puts your script into the match as it is, or tells you what stops it | Rules script | `Cmd+Enter` | Yes | No | `rules.live`, `rules.reload` |
| Play a preset | Starts a match with it on the open level | Game types | `F7` | Yes | No | `game_type.preset.playtest` |
| The script in another editor | Opens the .rules file in VS Code or Zed. What you save there comes back | Rules script > Open in editor |  | Yes | No | `rules.external` |
| **Sandbox, skulls, campaigns and playlists** ([guide](guide/game-types.md)) | | | | | | |
| Sandbox | Mixes the weapons, vehicles, characters, HUD and movement of the three games on one level | **Game > Play set-up…** |  | Yes | No | `sandbox.mixer`, `sandbox.preview` |
| What each player starts with | The first and second weapon, and the grenades | **Game > Play set-up…** |  | Yes | No |  |
| Saved mixes | Keeps a mix by name and ties it to a level or a game type | Sandbox |  | Yes | No | `sandbox.library.save`, `sandbox.library.delete`, `sandbox.library.bind`, `sandbox.library.selected`, `sandbox.library.list` |
| Skulls | Sets of skulls: which are on, what each does, and the dials of ours | **Game > Game types > Skulls** | `Space`, `N`, `Cmd+D` | Yes | Yes | `skulls.list`, `skulls.set`, `skulls.save` |
| Campaigns | Missions of all three games in an order of yours, with names and pictures | **Game > Game types > Campaigns** | `N`, `Alt+Up`, `Alt+Down`, `Delete` | Yes | Yes, with the levels of the open disc | `campaign.edit`, `campaign.levels`, `campaign.save`, `campaign.status` |
| Play a campaign | Starts at any of its missions | Campaigns |  | Yes | No | `campaign.play` |
| Playlists | Levels with game types and how often each comes up, who may play and how many | **Game > Game types > Playlists** | `N`, `L`, `G`, `Left`, `Right`, `F2`, `Cmd+D` | Yes | Yes, and downloads the file | `playlist.get`, `playlist.entry`, `playlist.set`, `playlist.entry_variant` |
| Playlist files | Keeps the playlists in the package, or writes them to a file | **Game > Game types > Save playlist file**, **Game > Game types > Export playlist file...** |  | Yes | Yes | `doc.save_as` |
| Put playlists on Live | Shows what differs from what Live has, puts yours there, and goes back | Playlists > Live |  | Yes | No | `playlist.live.open`, `playlist.live.changes`, `playlist.live.publish`, `playlist.live.restore` |
| **Playing** ([guide](guide/playing.md)) | | | | | | |
| Play | Starts the open level in the game, inside the same window | **Game > Play** | `F5` | Yes | Yes | `game.start`, `play.state` |
| Play from here | Puts you where the camera is | **Game > Play from here** |  | Yes | Yes | `game.start`, `mirror.player` |
| Pause, step and stop | Holds the game, lets a few ticks pass, or ends it and gives the editor back | **Game > Pause**, **Game > Resume**, **Game > Step**, **Game > Stop** |  | Yes | Yes, without a step | `game.control`, `game.stop` |
| Edits as you make them | A thing moved or a value changed is so in the running game at once | **Game > Live editing > Send edits to the game**, **Game > Live editing > Preview in game** |  | Yes | Yes | `mirror.apply`, `game.preview`, `preview.do` |
| Pending edits | What the running game has not taken yet, and why | **Game > Pending edits** |  | Yes | In part: in Changes | `mirror.pending`, `patches.receipt` |
| Pause while you edit | Holds the game as long as an edit is in hand | **Game > Switches > Pause the game while I edit** |  | Yes | No |  |
| Game audio | Hears the running game in ick | **Game > Switches > Game audio** |  | Yes | No | `game.audio` |
| Aim select | Picks what the player looks at | **Game > Switches > Aim select** |  | Yes | No | `mirror.aim_select` |
| Get in or take over | Drives a vehicle or becomes a character, and gives him back | **Game > Control > Get in or take over**, **Game > Control > Get out or give back** | `Escape`, `F7`, `F8`, `F9` | Yes | No | `game.possession` |
| Hand over the controller | To the game, or back to the camera | **Game > Control > Hand over the controller** |  | Yes | No | `game.camera` |
| A mission with no picture | Runs a campaign level out of sight, to put squads into and watch | **Game > Control > Run a mission with no picture** |  | Yes | No | `bench.live` |
| When the game starts | When it is needed, with the level, on Play, or never, and whether it gets ready early | **Game > Start the game > Start the game when needed**, **Game > Start the game > Get the game ready early**, **Game > Start the game > Start the game with the level**, **Game > Start the game > Start the game on Play**, **Game > Start the game > Never start the game** |  | Yes | No | `game.mode` |
| Bots and friends | Starts with bots, or lets others join over the network | Play > the arrow beside it |  | Yes | In part: bots, in a round | `game.start` |
| Game errors | What the running game says is wrong with the level, over it and in the list, with a button that goes there | **View > Game text**, Problems |  | Yes | No | `problems.list` |
| Physics of the match | Halo 1, Halo 2, Halo 3 or the level's own, for players, AI, vehicles, grenades and loose things together | Play bar > Play setup, Sandbox |  | Yes | No | `game.settings` |
| Physics | What moves in the running game, what it touches and how fast | **Game > Inspect > Physics** |  | Yes | No | `physics.inspect` |
| Inspect | Press a face or a thing in the running level and read what it is and what draws it | **Level > Inspect** |  | Yes | No | `inspect.pick`, `inspect.face`, `inspect.mode` |
| Playtest | Whether the open level can be played: starts, goals, ways through, with a button for each fault | World > Playtest |  | Yes | No | `playtest.run`, `playtest.watch` |
| Rebuild the game | Builds the game from its source and carries on where you were, for whoever works on it | **Game > Rebuild the game** |  | Yes | No | `game.rebuild`, `game.rebuild.status`, `game.rebuild.cancel` |
| **The running game** ([guide](guide/playing.md)) | | | | | | |
| Session | The game's level, players and speed, and the memory it takes | **Game > Running game > Session** | `3`, `H` | Yes | No | `game.status`, `game.cost`, `mirror.status` |
| Rendering | Each pass of its picture: leave one out, see it alone, and time it | **Game > Running game > Rendering** | `2`, `O`, `S`, `R` | Yes | No | `profiler.drawing` |
| Objects | Everything alive in the game, by kind, and its memory. Find one in the level or open its tag | **Game > Running game > Objects** | `1`, `F`, `J`, `T`, `,`, `.` | Yes | No | `mirror.objects` |
| Connect to a game | To one that runs already, here or on another computer. It opens to look at, and takes edits once you say so | Session |  | Yes | No | `game.connect`, `game.disconnect`, `game.list`, `game.edit` |
| Commands of the game | Typed in the console, with names filled in and earlier ones brought back | Console | `Tab`, `Up`, `Down`, `Enter` | Yes | Yes | `shell.panel` |
| **Level checks** ([guide](guide/checks.md)) | | | | | | |
| Level checks | Plays levels by itself, with no picture, and says which have faults and where | Its tab, from a level's card or Playtest |  | Yes | No | `play_check.start`, `play_check.stop`, `play_check.state`, `play_check.show` |
| Clanker plays a campaign | Our bot goes through a campaign level, and the page shows how far it came and what stopped it | Level checks > Campaign |  | Yes | No | `play_check.start`, `play_check.route`, `play_check.picture` |
| Movement beside the original | Runs, jumps and driving over the level's own ground, with where Halo's or Halo 3's differ | Level checks > Physics |  | Yes | No | `play_check.scrub` |
| Go to the fault | Opens the level there, or plays from there | Level checks |  | Yes | No | `play_check.open`, `play_check.visit` |
| Known faults | Marks one as known, so new ones stand out | Level checks |  | Yes | No | `play_check.known` |
| Many of a kind at once | Draws a character holding each weapon in turn, names what is wrong and puts the pictures on one sheet | For agents only |  | Yes | No | `check.sweep`, `check.sweep.result`, `check.sweep.kinds` |
| **Bots and training** ([guide](guide/checks.md)) | | | | | | |
| Bots and training | Teaches a bot by playing rounds out of sight, and shows how good each step is | **Tools > Bots and training** | `P`, `X`, `N`, `Left`, `Right` | Yes | No | `train.setup`, `train.start`, `train.pause`, `train.resume`, `train.stop`, `train.status` |
| What it learns | Which level, which game, against whom, and what counts as good | Bots and training > Setup | `Y` | Yes | No | `train.setup`, `train.undo` |
| Look at a step | Its rounds in the level, its numbers, and why a round failed | Bots and training | `W`, `K`, `Home`, `End`, `Escape` | Yes | No | `train.step`, `train.watch` |
| Keep a bot | Saves the bot a step left, under a name, and plays against it | Bots and training > Keep | `Enter`, `G` | Yes | No | `train.save`, `train.models`, `train.play` |
| Two bots against each other | A match between two of them, with the score | Bots and training | `C`, `B` | Yes | No | `train.compare` |
| Test matches | Bots play the open level many times, and a map shows where they fight and die | Bots and training > Playtest | `P`, `X`, `W` | Yes | No | `playtest.run`, `playtest.watch` |
| Superbounces | Finds places that throw a player high, tries them, and keeps the ones that work | Bots and training > Superbounces | `P`, `X`, `K`, `Space` | Yes | No | `nav.bots` |
| **Profiler** ([guide](guide/checks.md)) | | | | | | |
| Profiler | How long each frame of the game takes, and what took it | **Game > Profiler** | `1`, `2`, `3`, `H`, `Left`, `Right`, `,`, `.` | Yes | No | `profiler.show`, `profiler.frames`, `profiler.frame`, `profiler.costs` |
| Record | Keeps a stretch of play, or the last 30 seconds | Profiler | `R`, `K`, `S` | Yes | No | `profiler.record`, `profiler.keep`, `profiler.recordings` |
| Compare | Against the recording you marked as good | Profiler | `G`, `A` | Yes | No | `profiler.good`, `profiler.compare` |
| Hitches | Goes to each frame that came late | Profiler | `,`, `.`, `L` | Yes | No | `profiler.hitches` |
| Memory | What the game holds, by what it is for | Profiler | `3`, `C` | Yes | No | `profiler.memory` |
| **Headset** ([guide](guide/headset.md)) | | | | | | |
| VR | Play in a headset, and set how weapons, hands and buttons feel. A stand-in works with none | **Game > Inspect > VR** | `1`, `2`, `3`, `4`, `S`, `D` | Yes | No | `vr.show`, `vr.status`, `vr.look` |
| Play in the headset | Sends the game's two eyes to a headset on USB | **Game > Play in the headset** | `V` | Yes | No | `game.vr` |
| Stand-in | Moves a head and two hands with the keys, for one eye or both | VR > Look | `Up`, `Down`, `Left`, `Right`, `O`, `J`, `C`, `R` | Yes | No | `vr.look`, `vr.setting` |
| How a weapon is held | Fits the hand to each weapon, by number, by keys or with the headset on | VR > Weapons | `W`, `P`, `T`, `O`, `Y`, `X`, `H`, `F` | Yes | No | `vr.hold`, `vr.save`, `game.grip` |
| Same hold for similar weapons | Copies one hold to the others like it, and tries two against each other | VR > Weapons | `C`, `B`, `G` | Yes | No | `vr.bench.weapons`, `vr.bench.ab`, `vr.bench.verdict` |
| Buttons of the controllers | What each does on foot, in a vehicle and with two weapons | VR > Controls | `X`, `Enter`, `Delete` | Yes | No | `vr.controls` |
| Speed and comfort | Late pictures, how even the game runs, and what makes it easier on the stomach | VR > Speed | `H`, `K`, `A`, `T`, `,`, `.` | Yes | No | `vr.pacing`, `vr.comfort`, `vr.measure`, `vr.frames`, `vr.compare` |
| **Consoles, phones and headsets** ([guide](guide/devices.md)) | | | | | | |
| Devices | Every iPhone, iPad, Apple TV, Quest and Xbox of yours on one page, by its own name | **Tools > Devices** | `1`, `2`, `R` | Yes | No | `devices.list` |
| Add a device | The steps it needs, which tick themselves off | Devices | `A` | Yes | No | `device.setup`, `device.pair`, `device.signing` |
| Play on it | Builds, sends, starts and connects in one press. Later it sends only what changed | Devices | `P`, `S` | Yes | No | `device.play`, `device.build`, `device.stop`, `device.open` |
| Where Play goes | This computer or one of your devices | The box beside Play |  | Yes | No | `device.target` |
| What is on it | Its levels, packages and saves, the room left, and a save brought back | Devices > What is on it | `D` | Yes | No | `device.files` |
| The game on it | Its picture, its log, its frame times and its memory | Devices | `V`, `Left`, `Right`, `Escape` | Yes | No | `device.log`, `device.picture` |
| Hold the game on it | Pauses it, and goes on tick by tick | Devices | `K`, `.` | Yes | No | `device.pause`, `device.step` |
| Crashes | When the game ended by itself there, and where in it that was | Devices > Crashes |  | Yes | No | `device.crashes`, `device.debugger` |
| **Packages** ([guide](guide/packages.md)) | | | | | | |
| Package | Everything you changed, in a folder of its own beside the disc: read it, sort it, switch parts off | **File > Open > Open package...**, Library > Packages | `1`, `2`, `3`, `4`, `5` | Yes | Yes | `package.read`, `package.list`, `change.rows` |
| New package | Makes one, and says which one saves go to | The package's name in the window's bar |  | Yes | Yes | `package.new`, `package.target` |
| On, off and in what order | Which packages the game loads. A later one wins | Library > Packages | `Alt+Up`, `Alt+Down` | Yes | Yes | `package.enable`, `package.order`, `package.stack` |
| What it changes | Value by value and picture by picture, before and after | Package > Changes | `G`, `T`, `B`, `L`, `=`, `-`, `0` | Yes | Yes | `package.diff`, `change.rows`, `change.disc` |
| Turn one change off | Keeps it, and leaves it out of the game | Package > Changes | `O`, `Delete` | Yes | Yes | `patches.toggle` |
| Move changes to another package | Those you picked, or a whole tag's | Package > Changes | `M`, `Shift+Up`, `Shift+Down`, `Cmd+A` | Yes | Yes | `change.move` |
| Words and picture of a package | Its name, its title, what it is, and its picture | Package > Sharing |  | Yes | Yes | `package.set`, `package.picture` |
| Notes | Plain notes on a package, which the assistant reads as well | Package > Notes | `U` | Yes | No | `notes.read`, `notes.write` |
| Items | Adds a file to a package, or takes one out | Package > What it is made of | `4`, `Enter`, `Delete` | Yes | Yes | `package.item.add`, `package.item.set`, `package.item.remove` |
| Check a package | Whether every level it reaches still builds | Package |  | Yes | Yes | `package.check`, `patches.receipt` |
| Play a package | Sends it to the running game, or starts a level with it | Package | `Cmd+Enter` | Yes | No | `package.play` |
| **Sharing and exporting** ([guide](guide/packages.md)) | | | | | | |
| New level | From a starter with ground and a sky, or on one of the game's | **File > New > New...** and choose Level |  | Yes | Yes | `map.new`, `map.templates`, `map.compose` |
| New level from a mesh | Builds a level round a GLB, glTF or OBJ | **File > New > New level from mesh...** |  | Yes | Yes | `structure.import` |
| Save patched copy | The level with your edits in it, as a file. A page can't write over the one you opened | The page's File menu |  | No. Save keeps the edits in a package | Yes | `doc.save_as` |
| Bring back a replaced map | The open level took another's place. This swaps the two | **File > Bring back the replaced map** |  | Yes | No | `map.bring_back`, `map.replaced` |
| Export for this game | Writes the open level as a .map file | **File > Export > Export map for this game...** | `Tab`, `Space`, `Enter`, `Escape` | Yes | Yes | `map.export` |
| Export for the original Xbox | A .map for the game of 2004. Says first what it leaves out and whether it fits | **File > Export > Export map for the original Xbox (2004)...** | `Left`, `Right` | Yes | Yes | `map.check`, `map.export` |
| Share a level | A copy with none of the game in it. Others build it from their own disc | **File > Export > Share map** |  | Yes | No | `map.share` |
| Share a package on Live | Checks that nothing of the disc is in it, shows what others will see, and puts it there | Package > Sharing | `5` | Yes | No | `package.share.check`, `package.share`, `package.shared`, `package.share.words` |
| A package as a file | Writes it to send, and reads one somebody sent you, after looking at what is in it | Package > Export file, Library > Packages |  | Yes | In part: writing it | `package.export`, `package.import`, `package.import.check` |
| **History** ([guide](guide/history.md)) | | | | | | |
| History | Everything you did, day by day, by you or by an assistant, with before and after | **Tools > History** | `Up`, `Down`, `/` | Yes | Yes | `change.timeline`, `change.read`, `change.list` |
| Before and after | With a line to drag between, side by side, or one after the other | History | `1`, `2`, `3`, `Left`, `Right`, `=`, `-`, `0` | Yes | Yes | `change.timeline` |
| Keep or put back | Undoes one step and keeps the later ones, or keeps what waits | History | `K`, `Delete` | Yes | Yes | `change.revert` |
| Look at it as it was | The whole package at that moment, and back to now | History | `T`, `Escape` | Yes | Yes | `change.timeline` |
| Save points | Names a moment to come back to | History | `S`, `F2` | Yes | Yes | `change.rename` |
| What waits for you | Proposals to look at, to accept or to discard | **View > Review** |  | Yes | No | `review.list`, `review.get`, `review.wait` |
| Commits | Keeps a package in Git: pick files, write a message, commit | Package > Files | `S`, `A`, `C`, `Cmd+Enter`, `R` | Yes | No | `history.status`, `history.stage`, `history.commit`, `history.log`, `history.diff` |
| Branches | Tries something apart, and keeps it or drops it | Package > Files | `B` | Yes | No | `history.branch`, `history.branches`, `history.switch` |
| **Assistant and agents** ([guide](guide/assistant.md)) | | | | | | |
| Assistant | Ask your own Claude or Codex about what is open, or have it do a piece of work | **View > Assistant** | `Enter`, `Shift+Enter`, `Cmd+.` | Yes | No | `assistant.send`, `assistant.read`, `assistant.ask`, `assistant.stop` |
| What goes with your words | The level, what is picked, a tag, a picture or a file. Take any of it off | Assistant > the labels over the box | `Tab` | Yes | No |  |
| Accept or undo | A card for each change it made, with what it was and what it is | Assistant |  | Yes | No | `change.revert`, `copy.take` |
| Work in a copy | It changes a copy of your level, and you take over what you like | **Tools > Settings** > Assistant |  | Yes | No | `copy.start`, `copy.read`, `copy.open`, `copy.take` |
| Questions before it acts | It asks before it spends money, saves over a file, deletes or sends | Assistant |  | Yes | No | `assistant.answer` |
| Skills and tools | Pages it reads before a kind of work, and servers that give it tools | **Tools > Settings** > Assistant |  | Yes | No | `copy.setting` |
| Agents over a socket | Nearly everything here can be done by a program: h2studio call METHOD | h2studio's socket, and h2studio mcp |  | Yes | No | `session.methods`, `session.bind`, `tools.list`, `tools.call` |
| Pictures of the window | An agent looks at any page, at any size, without touching your window | h2studio's socket |  | Yes | No | `shell.capture`, `view.snapshot` |

## The guide

The same pages as inside ick.

| Page | What it is about |
|---|---|
| [Getting started](guide/start.md) | The first four steps, and ten things to make |
| [Every key](guide/keys.md) | The keyboard, place by place |
| [Level](guide/level.md) | Make a level of your own, or change one from your disc |
| [Geometry](guide/geometry.md) | Change the shape of the level itself: its walls, floors and openings |
| [Ground and paint](guide/ground.md) | Shape the land, and paint it with grass, rock, trees and animals |
| [Water](guide/water.md) | Lay a lake, fill a hollow or draw a stream, and choose how it looks |
| [Building](guide/building.md) | Make whole buildings out of pieces from the game, change one and stand it in a level |
| [Sky, weather, fog and light](guide/sky.md) | Choose the hour, the weather, what is in the sky, the mist on the ground and the lamps |
| [People and events](guide/people.md) | Put enemies and allies in a campaign level, birds and herds in any, and say what happens when |
| [New asset](guide/asset.md) | Make a vehicle, a weapon or a skybox of your own, one step at a time, from a picture to driving it |
| [Model](guide/model.md) | Change one thing of the game: its parts, its looks, what damage does to it, its shape and what it bumps into |
| [Rig and animation](guide/rig.md) | Pose a character, change their bones, and make or change the clips that move them |
| [Motion capture and your face](guide/mocap.md) | Act something out in front of your Mac's camera, and a character does it |
| [Material](guide/material.md) | Say how a surface looks: its pictures, colours, shine and what moves on it |
| [Effect](guide/effect.md) | Change what bursts, sparks, smokes and flashes: particles, decals, flares and lights over time |
| [Picture](guide/picture.md) | Paint the flat pictures the game wraps round things, and see them on the model as you paint |
| [Sound](guide/sound.md) | Cut and mix one sound on tracks, put it into a sound of the game or make a new one, and hear it there |
| [Voice and lips](guide/voice.md) | Write a new line for somebody, have it said, keep the best take and move their mouth to match |
| [Cinematic](guide/cinematic.md) | Make a short scene: shots from a camera, people who act and talk, music and titles on one timeline |
| [Short film](guide/short-film.md) | Make a funny ten seconds and save it as a video |
| [Captures](guide/captures.md) | Your films, clips and screenshots in one place |
| [Menus and HUD](guide/hud.md) | See every menu and HUD at any size and in any language, find where each button leads, and move, reword and animate what is on them |
| [Words, fonts and buttons](guide/words.md) | Change what the game says, the letters it says it in, its cursor, and the pictures of a controller's buttons |
| [The game in a headset](guide/headset.md) | Look at a level as a headset would, hold each weapon the way it should be held, and set comfort and the buttons |
| [Game types](guide/game-types.md) | Write the rules of a way to play, such as how points are won, then try it and play it |
| [Scripts of a level](guide/scripts.md) | Every level has its own instructions: when a door opens, who comes, what is said |
| [Tags](guide/tags.md) | Every thing in the game is made of settings, and each group of them is called a tag: a weapon, a sound, a sky |
| [Values of the game](guide/values.md) | How fast people run, how high they jump, how long a shield takes to come back |
| [Packages](guide/packages.md) | A package is a folder of your changes that go out together |
| [History](guide/history.md) | Everything you did, day by day, with a picture of it before and after |
| [Games](guide/games.md) | Every disc and folder ick reads levels from, what is in each, and whether it opens |
| [Playing and trying](guide/playing.md) | Try what you made in the real game, inside ick |
| [Checks, bots and speed](guide/checks.md) | Find out whether a level can be played before somebody else does |
| [Consoles, phones and headsets](guide/devices.md) | Play what you make on your own iPhone, iPad, Apple TV, Quest or Xbox, and see how it runs there |
| [For the original Xbox](guide/original-xbox.md) | Make the map file of your level that Halo 2 from 2004 reads |
| [Assistant and review](guide/assistant.md) | Ask your own Claude or Codex to do a piece of work in ick, then look at what it made and decide |
| [Guilty Spark](guide/spark.md) | He lives in the bottom right corner and helps |
| [Settings and notifications](guide/settings.md) | Choose what ick tells you of while you look at something else |
| [When something is wrong](guide/wrong.md) | Find what you see below and do what it says |

## How it is built

| Subject | Pages |
|---|---|
| The window | [Editor](editor.md) · [Frame](frame.md) · [Shell](design/shell.md) · [Screens](screens.md) · [Component kit](component-kit.md) · [Command pane](command-pane.md) · [Menus](native-menu.md) · [Notices](notices.md) · [Guilty Spark](spark.md) · [The guide](design/guide.md) |
| Home and games | [Home](home.md) · [Start](design/start.md) · [Games](design/games.md) · [Imports](imports.md) · [Other games](other-games.md) · [Loading](loading.md) · [Extract](extract.md) |
| Levels | [Scenario](editor-scenario.md) · [World](design/world.md) · [Level view](level-view.md) · [Palettes](level-palettes.md) · [Encounters](encounters.md) · [Events](events.md) · [Creatures](creatures.md) · [Level checks](level-checks.md) · [Weather](weather.md) |
| Land and buildings | [Ground](ground.md) · [Water](water.md) · [Water and sky](water-and-sky.md) · [Block-out](blockout.md) · [Geometry](bsp-editing.md) · [Surgery](bsp-surgery.md) · [Buildings](building-tool.md) · [Structure pack](structure-pack.md) · [Structure import](structure-import.md) |
| Sky and light | [Skybox](design/skybox.md) · [Sky library](sky-library.md) · [Sky and weather](sky-weather.md) · [Clouds](clouds-editor.md) · [Time of day](time-of-day.md) · [Fog](design/fog.md) · [Lights](level-lights.md) · [Lighting](lighting-editor.md) · [Background bake](light-bake-background.md) |
| Tags | [Tag browser](editor-tags.md) · [Editing](tag-editing.md) · [Fields](tag-fields.md) · [Link fields](link-fields.md) · [Field pictures](field-pictures.md) · [Bytes](bytes-lens.md) · [Globals and Limits](globals-editor.md) · [String IDs](string-ids.md) · [Click to edit](click-to-edit.md) |
| Models and motion | [Model](design/model.md) · [Model tab](model-tab.md) · [Mesh](model-editor.md) · [Wrap](design/wrap.md) · [Rig](design/rig.md) · [Animation](design/animation.md) · [Pose](pose-studio.md) · [Motion capture](mocap.md) · [Lips](lips.md) · [My face](face-page.md) |
| Looks | [Picture](design/picture.md) · [Pixels](pixels.md) · [Textures](texture-editor.md) · [Material](design/material.md) · [Effect](design/effect.md) · [Colour](design/colour.md) · [Upscale](design/upscale.md) · [New asset](new-asset-flow.md) · [Asset makers](asset-makers.md) |
| Sound and film | [Sound](design/sound.md) · [Voice](design/voice.md) · [Announcer](announcer.md) · [Cinematic](design/cinematic.md) · [Cinematics](cinematics.md) · [Camera tracks](camera-tracks.md) · [Short film](short-film.md) · [Captures](design/captures.md) |
| Menus and HUD | [Menus and HUD](design/hud-ui.md) · [Menu flow](design/menu-flow.md) · [Strings](design/strings.md) · [Fonts](fonts.md) · [Cursors and buttons](design/controls.md) |
| Rules of the game | [Game types](design/game-types.md) · [Rules editor](rules-editor.md) · [Level scripts](design/scripts.md) · [Scripts in VS Code and Zed](external-editors.md) · [Game setup](game-setup.md) · [Campaigns](game-campaigns.md) · [Playlists](design/playlists.md) |
| Playing | [Play](editor-play.md) · [Game view](game-view.md) · [Running game](design/running-game.md) · [Game errors](game-text.md) · [Playtest](playtest.md) · [Profiler](design/profiler.md) · [VR](design/vr.md) · [Devices](design/devices.md) · [Training](design/training.md) |
| Keeping and sharing | [Package](design/package.md) · [History](design/history.md) · [Project history](project-history.md) · [Shared recipes](shared-recipes.md) · [Original Xbox](xbox-export.md) · [Update](update.md) |
| Agents | [API](agent-api/agent-api.md) · [Methods](agent-api/agent-api-methods.md) · [Assistant](assistant.md) · [Studio agent](studio-agent.md) · [Proof walks](proof-walks.md) |
| The browser | [The editor in the browser](../studio-web/web-editor.md) · [Its crates](../studio-web/studio-crates.md) · [Its viewport](../studio-web/viewport-desk.md) |

[docs/README.md](../../README.md#studio) lists every page.
