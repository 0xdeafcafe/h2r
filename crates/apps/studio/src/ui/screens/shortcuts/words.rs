//! Keep the binding catalogue's labels intact for search and copy. The list
//! needs a command and a sentence, and a key needs a much shorter legend.
use super::Context;

pub(super) struct Words {
    pub name: String,
    pub what: String,
    pub cap: String,
}

fn capitalised(s: &str) -> String {
    let mut chars = s.chars();
    let Some(initial) = chars.next() else { return String::new() };
    initial.to_uppercase().chain(chars).collect()
}

impl Words {
    pub fn new(place: Context, label: &str) -> Self {
        let (name, cap, detail) = command(place, label);
        let detail = detail.trim_end_matches(['.', ' ', '…']);
        let mut what = if let Some(item) = detail.strip_prefix("The ") {
            format!("Select the {item}")
        } else if let Some(item) = detail.strip_prefix("A page of ") {
            format!("Move a page of {item}")
        } else if let Some(item) = detail.strip_prefix("A ") {
            format!("Add a {item}")
        } else {
            capitalised(detail)
        };
        what.push('.');
        // A long catalogue action belongs in the explanation. Keep its
        // short title visible when the command column gets narrow.
        let name = if name == detail {
            name.split_once(", ").map_or(name, |(action, _)| action)
        } else { name };
        Self { name: name.into(), cap: capitalised(cap), what }
    }
}

fn command(place: Context, label: &str) -> (&str, &str, &str) {
    use Context::*;
    match (place, label) {
        (Global, "Command pane" | "Command pane: go to anything, run any command") =>
            ("Command pane", "Find", "Go to anything or run a command"),
        (Global, "Keyboard shortcuts") => ("Keyboard shortcuts", "Keys", "Look up or change a shortcut"),
        (Global, "The guide") => ("Guide", "Guide", "Open the guide"),
        (Global, "Settings") => ("Settings", "Setup", "Open the settings of ick"),
        (Global, "Open a level, tag, package or recent level") => ("Open", "Open", "Open a level, tag, package or recent level"),
        (Global, "Choose what to create") => ("New", "New", label),
        (Global, "Save the document in front") => ("Save", "Save", label),
        (Global, "Save every document with unsaved work") => ("Save all", "Save all", label),
        (Global, "The assistant, with the keyboard in its box") => ("Assistant", "Ask", "Open the assistant and focus the message box"),
        (Global, "Quit") => ("Quit", "Quit", "Close ick"),
        (_, "Undo") => ("Undo", "Undo", "Undo the last change"),
        (_, "Redo") => ("Redo", "Redo", "Repeat the change you undid"),
        (Global, "Search the focused panel, else the page") => ("Find", "Find", "Search the focused pane or page"),
        (Global, "Search the pane at the left") => ("Find in left pane", "Find", label),
        (Global, "Open the Library or return to the document") => ("Library", "Library", label),
        (Global, "Home") => ("Home", "Home", "Go to Home"),
        (Global, "Preview in game") => ("Preview in game", "Preview", "Preview the changes in the running game"),
        (Global, "Peek the chip under the mouse") => ("Peek", "Peek", "See what is under the pointer"),
        (Global, "Back to what the editor showed before") | (Scene, "Back") => ("Back", "Back", "Return to the previous view"),
        (Global, "Forward again") | (Scene, "Forward") => ("Forward", "Forward", "Go forward to the next view"),
        (Global, "The next page of the strip") => ("Next tab", "Next", "Move to the next document tab"),
        (Global, "The page before") => ("Previous tab", "Prev", "Move to the previous document tab"),
        (Global, "The document, from a pane") => ("Focus document", "Page", "Return to the document from a pane"),
        (Global, "The first pane docked: the left, the right, below it, the bottom") => ("First pane", "Pane 1", "Focus the first docked pane"),
        (Global, "The second pane docked") => ("Second pane", "Pane 2", "Focus the second docked pane"),
        (Global, "The third pane docked") => ("Third pane", "Pane 3", "Focus the third docked pane"),
        (Global, "The fourth pane docked") => ("Fourth pane", "Pane 4", "Focus the fourth docked pane"),
        (Global, "The next pane, then the document") => ("Next pane", "Next", "Focus the next pane or return to the document"),
        (Global, "The pane before") => ("Previous pane", "Prev", "Focus the previous pane"),
        (Global, "Fold every pane away, or bring them back") => ("Fold panes", "Panes", "Hide or show all the panes"),
        (Global, "Open a level") => ("Open level", "Level", "Choose a level to open"),
        (Global, "The level's scripts") => ("Scripts", "Scripts", "Open the level’s scripts"),
        (Global, "The level's cinematics") => ("Cinematics", "Film", "Open the level’s cinematics"),
        (Global, "The level's lightmaps") => ("Lightmaps", "Light", "Open the level’s lightmaps"),
        (Global, "Change the level's colours together") => ("Recolour", "Colour", label),
        (Global, "The picture the game lists the level by") => ("Level picture", "Picture", "Set the picture in the game’s level list"),
        (Global, "What is in the level's sky") => ("Sky", "Sky", "Edit the level’s sky"),
        (Global, "The running game's frame times") => ("Profiler", "Profile", "Inspect frame times in the running game"),
        (Global, "Build the game from your source") => ("Build game", "Build", label),
        (Global, "Close the page in front") => ("Close tab", "Close", label),
        (Global, "Close the other saved documents") => ("Close others", "Others", label),
        (Global, "Reopen the tag tab closed last") => ("Reopen tab", "Reopen", label),
        (Global, "Fold the tag page's side panel to its rail, or show it") => ("Tag pane", "Pane", "Show or hide the tag page’s side pane"),
        (Global, "The tag page's first tab (its kind tab, else Tag data)") => ("First tag tab", "Tab 1", "Show the kind tab or Tag data"),
        (Global, "The tag page's second tab") => ("Second tag tab", "Tab 2", "Show the tag page’s second tab"),
        (Global, "The tag page's third tab") => ("Third tag tab", "Tab 3", "Show the tag page’s third tab"),
        (Global, "The tag page's fourth tab") => ("Fourth tag tab", "Tab 4", "Show the tag page’s fourth tab"),
        (Global, "The tag page's fifth tab") => ("Fifth tag tab", "Tab 5", "Show the tag page’s fifth tab"),
        (Global, "Play") => ("Play", "Play", "Play the open level"),
        (Global, "Stop the game") => ("Stop", "Stop", "Stop the running game"),
        (Global, "Pause or resume the game") => ("Pause or resume", "Pause", "Pause the game or carry on"),
        (Global, "Resume the game with your character at the camera") => ("Resume here", "Here", label),
        (Global, "Open Run a job in Output") => ("Run a job", "Job", label),
        (Scene, "Step out: the tool, edit mode, then the selection") => ("Cancel", "Cancel", "Leave the active tool or edit mode, then clear the selection"),
        (Scene, "Delete the selection") => ("Delete", "Remove", "Remove the selected objects"),
        (Scene, "Select") => ("Select", "Select", "Pick objects in the level"),
        (Scene, "Place") => ("Place", "Place", "Place a piece from the Library"),
        (Scene, "Move with the pointer: X, Y or Z, a number, Return keeps") => ("Move", "Move", "Move the selection along an axis or with the pointer"),
        (Scene, "Rotate with the pointer: X, Y or Z, degrees, Return keeps") => ("Rotate", "Rotate", "Turn the selection about an axis"),
        (Scene, "Scale with the pointer: X, Y or Z, a factor, Return keeps") => ("Scale", "Scale", "Change the size of the selection"),
        (Scene, "Slice: a flat cut through what is selected, Return slices") => ("Slice", "Slice", "Cut the selection in two with a flat plane"),
        (Scene, "Join: what goes between two areas you drag over") => ("Join", "Join", "Make what goes between two areas you drag over"),
        (_, "Frame the selection") => ("Frame selection", "Frame", "Bring the selected objects into view"),
        (Scene, "Frame the level") => ("Frame level", "Frame", "Fit the whole level in the view"),
        (Scene, "Snap the selection to the ground") => ("Snap to ground", "Snap", "Rest the selection on the ground"),
        (Scene, "Path") => ("Path", "Path", "Lay out pieces along a path"),
        (Scene, "Volume") => ("Volume", "Volume", "Draw or edit a volume"),
        (Scene, "Water") => ("Water", "Water", "Edit water in the level"),
        (Scene, "Sky" | "The Sky tool") => ("Sky", "Sky", "Edit the sky above the level"),
        (Scene, "Fog and mist") => ("Fog and mist", "Fog", "Edit the air and place mist"),
        (Scene, "Light") => ("Light", "Light", "Place or adjust a light"),
        (Scene, "Squad") => ("Squad", "Squad", "Edit a squad and its orders"),
        (Scene, "Event") => ("Event", "Event", "Edit an event in the level"),
        (Scene, "Select objects mode") => ("Objects", "Objects", "Switch to object selection"),
        (Scene, "Inspect a face or object in the game") => ("Inspect", "Inspect", label),
        (Scene, "After G, R or S: along X") => ("X axis", "X axis", "Move, rotate or scale along the X axis"),
        (Scene, "After G, R or S: along Y") => ("Y axis", "Y axis", "Move, rotate or scale along the Y axis"),
        (Scene, "The game's lighting off and on. After G, R or S: along Z") => ("Lighting or Z axis", "Lighting", "Toggle game lighting or constrain an edit to the Z axis"),
        (Scene, "Geometry: the level's own surface") => ("Geometry", "Geometry", "Edit the level’s surface"),
        (Scene, "Building: whole buildings, made and pulled into shape") => ("Building", "Building", "Create and reshape buildings"),
        (Scene, "Creature: flocks and herds, and how they go about") => ("Creature", "Creature", "Edit flocks, herds and how they move"),
        (Scene, "Paint: rocks, plants, animals and what the ground is made of") => ("Paint", "Paint", "Paint ground materials, rocks, plants and animals"),
        (Scene, "Sound: one with a place of its own") => ("Sound", "Sound", "Place a sound in the level"),
        (Scene, "Decal: a mark on a wall or the ground") => ("Decal", "Decal", "Put a mark on a wall or the ground"),
        (Scene, "Camera: the cameras the level has of its own") => ("Camera", "Camera", "Edit the level’s cameras"),
        (Scene, "Measure: a ruler between two places") => ("Measure", "Measure", "Measure the distance between two places"),
        (Scene, "Ground: another one of what you just made, from the next seed") => ("Next seed", "Seed", "Make another version with the next seed"),
        (_, "A smaller brush") => ("Smaller brush", "Smaller", "Reduce the brush size"),
        (_, "A larger brush") => ("Larger brush", "Larger", "Increase the brush size"),
        (_, "A weaker brush") => ("Weaker brush", "Weaker", "Reduce the brush strength"),
        (_, "A stronger brush") => ("Stronger brush", "Stronger", "Increase the brush strength"),
        (_, "Paste") => ("Paste", "Paste", "Insert the contents of the clipboard"),
        (_, "Commit") => ("Commit", "Commit", "Commit the selected changes"),
        (_, "To the start") => ("Go to start", "Start", "Move the playhead to the start"),
        (_, "To the end") => ("Go to end", "End", "Move the playhead to the end"),
        (_, "The part that repeats starts here") => ("Loop start", "Start", "Set the start of the loop here"),
        (_, "The part that repeats ends here") => ("Loop end", "End", "Set the end of the loop here"),
        (_, "Nearer") => ("Zoom in", "Nearer", "Move the view closer"),
        (_, "Farther" | "Further") => ("Zoom out", "Away", "Move the view further away"),
        (Script, "Completions") => ("Completions", "Names", "Suggest names at the cursor"),
        (Script, "Quick fixes") => ("Quick fixes", "Fix", "Show fixes for the current problem"),
        (Script, "Rename") => ("Rename", "Rename", "Rename the symbol at the cursor"),
        (Script, "Format") => ("Format", "Format", "Format the script"),
        (Game, "What who you took over can do: the first thing") => ("First action", "Act 1", "Use the character’s first action"),
        (Game, "What who you took over can do: the second") => ("Second action", "Act 2", "Use the character’s second action"),
        (Game, "What who you took over can do: the third") => ("Third action", "Act 3", "Use the character’s third action"),
        (MeshEdit, _) => mesh(label).unwrap_or_else(|| catalogue(label)),
        _ => catalogue(label),
    }
}

fn mesh(label: &str) -> Option<(&str, &str, &str)> {
    let (cap, what) = match label {
        "Vert" => ("Vertex", "Select individual vertices"),
        "Edge" => ("Edge", "Select edges"),
        "Face" => ("Face", "Select faces"),
        "Move" => ("Move", "Move the selected geometry"),
        "Rotate" => ("Rotate", "Turn the selected geometry"),
        "Scale" => ("Scale", "Resize the selected geometry"),
        "Extrude" => ("Extrude", "Pull new geometry out of the selection"),
        "Inset" => ("Inset", "Make a smaller face inside each selected face"),
        "Bevel" => ("Bevel", "Cut a sloping edge along the selection"),
        "Loop cut" => ("Cut", "Cut a loop through the mesh"),
        "Delete" => ("Delete", "Remove the selected geometry"),
        "Dissolve" => ("Dissolve", "Remove selected geometry while keeping the surface"),
        "Merge" => ("Merge", "Join selected vertices"),
        "Fill" => ("Fill", "Fill the selected boundary with a face"),
        "Duplicate" => ("Copy", "Make a copy of the selected geometry"),
        "Triangulate" => ("Tris", "Divide selected faces into triangles"),
        "Tris to quads" => ("Quads", "Join neighbouring triangles into four-sided faces"),
        "All" => ("All", "Select all the geometry"),
        "Deselect" => ("None", "Clear the selection"),
        "Invert" => ("Invert", "Select everything outside the current selection"),
        "Linked" => ("Linked", "Select connected geometry"),
        "More" => ("More", "Grow the selection"),
        "Less" => ("Less", "Shrink the selection"),
        "Recalc normals" => ("Normals", "Recalculate the surface normals"),
        "Flip" => ("Flip", "Reverse the selected normals"),
        _ => return None,
    };
    Some((label, cap, what))
}

/// Panel bindings usually supply the action as a sentence. Some also
/// name a tool before it. Only split an introductory label, never a
/// clarification inside a sentence such as “(a list: its elements)”.
fn catalogue(label: &str) -> (&str, &str, &str) {
    let (name, detail) = label.split_once(" · ").or_else(|| label.split_once(": "))
        .filter(|(head, _)| !head.contains('(')).unwrap_or((label, label));
    let caption = match name {
        "Eyedropper" => return (name, "Pick", "Sample a colour from anywhere in the window"),
        "After G or R" => return (name, if detail.ends_with('X') { "X axis" } else { "Y axis" }, detail),
        "The light on, or his plain colours. After G or R" => return ("Lighting or Z axis", "Lighting", "Toggle lighting or constrain an edit to the Z axis"),
        "A harder edge" => return ("Harder edge", "Harder", "Make the brush edge harder"),
        "A softer edge" => return ("Softer edge", "Softer", "Make the brush edge softer"),
        "A straight line" => return ("Straight line", "Line", "Draw a straight line"),
        "The playhead or the picked clips earlier" => return ("Move earlier", "Earlier", "Move the playhead or the selected clips earlier"),
        "The playhead or the picked clips later" => return ("Move later", "Later", "Move the playhead or the selected clips later"),
        "The end of the stretch earlier" => return ("Shorten", "Shorter", "Move the end of the stretch earlier"),
        "The end of the stretch later" => return ("Lengthen", "Longer", "Move the end of the stretch later"),
        "The picked clips to the track above" => return ("Track above", "Up", "Move the selected clips up one track"),
        "The picked clips to the track below" => return ("Track below", "Down", "Move the selected clips down one track"),
        "The card over it" => "Up",
        "The card under it" => "Down",
        "The level before, or back to the games" => "Back",
        "The package's history" => "History",
        "The levels the package reaches" => "Levels",
        "The card before, or the line between before and after" => "Prev",
        "The card after, or the line between before and after" => "Next",
        "The bone it hangs from, or the picked keys higher" => "Up",
        "A bone that hangs from it, or the picked keys lower" => return ("Child bone", "Down", "Select a child bone or lower the selected keys"),
        "The next light" => "Light",
        "Another level for the map picked" => "Level",
        "Another game type for the map picked" => "Type",
        "The light on, or his plain colours" => "Light",
        "Go to its levels, or the next one" => "Next",
        "Go to the first object listed in this frame’s calls" => "First",
        "Upscale" => action_word(detail),
        "Brush" => return (name, name, "Paint with the brush"),
        "Eraser" => return (name, name, "Erase pixels under the brush"),
        "Fill" => return (name, name, "Fill an area with colour"),
        "Smooth" => return (name, name, "Smooth the picture under the brush"),
        "Write" => return (name, name, "Add text to the picture"),
        "Move" => return (name, name, "Move the selection in the sky"),
        "Turn" => return (name, name, "Rotate the selection in the sky"),
        "Size" => return (name, name, "Resize the selection in the sky"),
        "Pick" => return (name, name, "Select an object in the sky"),
        "Reverse" => return (name, name, "Reverse the selected sound"),
        "Even out" => return (name, "Level", "Even out the sound level"),
        "The level's air and mist" | "The level without fog, or with it" => "Fog",
        "The mist as the game has it, or all of it" => "Mist",
        "The picked track's spectrogram, or its waveform" => "View",
        "The microphone, then a take, then its end" => "Record",
        "One dB louder" => "Louder",
        "One dB quieter" => "Quieter",
        "The whole picture in sight" | "All of it in sight" => "Fit",
        "The picture at its own size" | "The screen at its own size" => "100%",
        "Your line on the game's screen" => "Screen",
        "The conversion's log" => "Log",
        "Only what went wrong, in the log" => "Errors",
        "The one thing the game needs next, or open the level" => "Open",
        "The character picked, large" => "Glyph",
        "What the package is made of" => "Files",
        "What the package changes" => "Changes",
        "What edits apply to" => "Scope",
        "What the game does at this frame" => "Event",
        "What moves in his materials runs, or stops" => "Play",
        "An eighth further through what moves in his materials" => "Step",
        "Before and after, with a line to drag" => "Wipe",
        "Before and after, side by side" => "Both",
        "Before and after, one after the other" => "Swap",
        "A new line in the box" => "Line",
        "A new track" => "Track",
        "Every key" => "Keys",
        "To the start of the film" => "Start",
        "To the end of the film" => "End",
        "To the other side of the sky" => "Flip",
        "From the level, or from outside" => "View",
        "In Grip, cycle through side, top and orbit" => "View",
        "In Grip, switch between moving and rotating" => "Mode",
        "Like another or From references" => "Source",
        "A picture or a sound from code" => "Code",
        "Go to the definition" => "Define",
        "Go back while playing" => "Back",
        "Go where you like in the film" => "Jump",
        "On a quarter of an hour" => "+15 min",
        "A quarter of an hour back" => return ("Earlier", "−15 min", "Go back a quarter of an hour"),
        "A quarter of an hour on" => return ("Later", "+15 min", "Go forward a quarter of an hour"),
        "On 10 seconds" => "+10 s",
        "A tick back" | "A frame back" => return (name, "Back", "Step back one frame"),
        "A tick on" | "A frame on" => return (name, "Step", "Step forward one frame"),
        "A clip starts here" => return ("Clip start", "Start", "Start a clip here"),
        "The clip ends here" => return ("Clip end", "End", "End the clip here"),
        "His bones" => "Bones",
        "His clips" => "Clips",
        _ if name.starts_with("Let go") => "Cancel",
        _ if name.ends_with(" before") || name.ends_with(" earlier") => "Prev",
        _ if name.ends_with(" after") || name.ends_with(" later") => "Next",
        _ if name.ends_with(" above") || name.ends_with(" up") => "Up",
        _ if name.ends_with(" below") || name.ends_with(" down") => "Down",
        _ if name.ends_with(" left") => "Left",
        _ if name.ends_with(" right") => "Right",
        _ => action_word(name),
    };
    (name, caption, detail)
}

fn action_word(name: &str) -> &str {
    let action = name.split_whitespace().find(|word| !matches!(*word,
        "A" | "An" | "The" | "Every" | "Another" | "On" | "In" | "His" | "Go" | "to" | "the" | "your" | "its"
    )).unwrap_or(name).trim_end_matches([',', '.']);
    match action {
        "Block-out" => "Block",
        "Complete" => "Suggest",
        "Duplicate" => "Copy",
        "Increase" => "More",
        "Precision" => "Snap",
        "Previous" | "previous" => "Prev",
        "Textures" => "Texture",
        "character" | "characters" => "Glyph",
        "package's" => "Package",
        "picked" => "Pick",
        "placement" => "Object",
        "playhead" => "Seek",
        "Give" => "Release",
        "Rub" => "Erase",
        "level's" => "Level",
        _ => action,
    }
}
