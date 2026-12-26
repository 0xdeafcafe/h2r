//! The icons' drawings: solid shapes in a 16 point square, light grey with
//! one accent. [`super::icon`] rasterises them into the atlas. A new icon is
//! a row here, in the same style: filled shapes, no thin outlines.

macro_rules! icons {
    ($($name:ident $says:literal $art:literal)*) => {
        /// One icon of the kit.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Icon {
            $(#[doc = $says] $name,)*
        }

        impl Icon {
            pub(crate) const ALL: &'static [Icon] = &[$(Icon::$name,)*];

            /// Its shapes, as the body of an SVG.
            pub(super) const fn art(self) -> &'static str {
                match self {
                    $(Icon::$name => $art,)*
                }
            }

            /// What it stands for.
            pub(crate) const fn says(self) -> &'static str {
                match self {
                    $(Icon::$name => $says,)*
                }
            }
        }
    };
}

icons! {
    Select "A plain click selects."
        r##"<path fill='#f0f0f0' d='M3 1v12l3-2.8L8 15l2-.9-2-4.6h4.200z'/>"##
    SubSelect "Select a part: a point, a face."
        r##"<path fill='#2d2d30' stroke='#f0f0f0' stroke-width='1.2' d='M3.600 2v9.800l2.600-2.400L8.300 14l1.200-.5-2-4.700h3.400z'/>"##
    Move "Move."
        r##"<path fill='#d0d0d0' d='M8 0l3 3H9v4h4V5l3 3-3 3V9H9v4h2l-3 3-3-3h2V9H3v2L0 8l3-3v2h4V3H5z'/>"##
    Rotate "Rotate."
        r##"<path fill='#d0d0d0' d='M8 2a6 6 0 1 0 6 6h-2.200A3.800 3.800 0 1 1 8 4.200V7l4.500-3.700L8 0z'/>"##
    Scale "Scale."
        r##"<path fill='#d0d0d0' d='M1 7h2v6h6v2H1z'/><path fill='#4ea6ea' d='M7 1h8v8h-2.300V4.900L7.600 10 6 8.400l5.100-5.100H7z'/>"##
    Add "Add."
        r##"<path fill='#7cc36e' d='M6 2h4v4h4v4h-4v4H6v-4H2V6h4z'/>"##
    Path "A curve with its points."
        r##"<path fill='none' stroke='#4ea6ea' stroke-width='1.8' d='M2.500 12.500C5 3 10 13 13.500 3.500'/><path fill='#fff' d='M1 11h3v3H1zM12 2h3v3h-3zM6.500 6.500h3v3h-3z'/>"##
    Ground "Ground: sculpting, terrain."
        r##"<path fill='#8a6a45' d='M0 14L5 6l3 4 2-3 6 7z'/><path fill='#7cc36e' d='M5 6L0 14h4l3-5.300zM10 7l-2 3 1.500 2L11 8.500z'/><path fill='#d0d0d0' d='M11.500 0L15 3.500h-2.300V6h-2.400V3.500H8z'/>"##
    Paint "Paint."
        r##"<path fill='#d99a4e' d='M1 13c2 0 1.500-3 3.500-4L7 11.500C6 14 3 15 1 13z'/><path fill='#d0d0d0' d='M5.300 8.200L12.500 1c1-.8 3 1 2.200 2.200L7.800 10.700z'/>"##
    Water "Water."
        r##"<path fill='#4ea6ea' d='M8 1c3 4 5 6.500 5 9a5 5 0 0 1-10 0c0-2.500 2-5 5-9z'/><path fill='#a8d6f7' d='M5.200 9.500c0 2 1 3.200 2.600 3.500-2.800.3-3.800-1.700-2.600-3.500z'/>"##
    Fog "Fog, effects."
        r##"<path fill='#d0d0d0' d='M4 9a3 3 0 0 1 .3-5.900A4 4 0 0 1 12 4.200 2.500 2.500 0 0 1 12.500 9z'/><path fill='#8a8a8f' d='M2 11h9v1.500H2zM5 13.500h9V15H5z'/>"##
    Sky "Sky and air."
        r##"<path fill='#e8c15a' d='M11 1a4 4 0 1 1-4 4 4 4 0 0 1 4-4z'/><path fill='#d0d0d0' d='M3.500 14a2.700 2.700 0 0 1 .3-5.400 3.700 3.700 0 0 1 7-.2A2.800 2.800 0 0 1 11.500 14z'/>"##
    Light "A light, lighting."
        r##"<path fill='#e8c15a' d='M8 1a4.600 4.600 0 0 0-2.500 8.500V11h5V9.500A4.600 4.600 0 0 0 8 1z'/><path fill='#d0d0d0' d='M5.500 12h5v1.200h-5zM6.500 14h3v1h-3z'/>"##
    Encounter "Encounters, the AI."
        r##"<path fill='#b98ae0' d='M8 1c3.500 0 5 2.300 5 5v2l1.500 3-3 .5L10 15H6l-1.500-3.500-3-.5L3 8V6c0-2.700 1.500-5 5-5z'/><path fill='#2d2d30' d='M4.800 6.200l2.700 1.300v1.300L4.800 8zM11.200 6.200L8.500 7.500v1.300L11.200 8z'/>"##
    Flag "Flags and goals."
        r##"<path fill='#d0d0d0' d='M2 1h1.700v14H2z'/><path fill='#e8685c' d='M4.500 2h9l-2.500 3 2.500 3h-9z'/>"##
    Sound "A sound."
        r##"<path fill='#d0d0d0' d='M1 5.500h3L8 2v12L4 10.500H1z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.5' d='M10 5.500c1.300 1.500 1.300 3.500 0 5M12 3.500c2.500 2.700 2.500 6.300 0 9'/>"##
    Scenery "Scenery."
        r##"<path fill='#7cc36e' d='M8 0l4 5h-2l3.500 5H2.500L6 5H4z'/><path fill='#d99a4e' d='M7 10h2v5H7z'/>"##
    Crate "A crate, an object, a model."
        r##"<path fill='#efc27f' d='M8 1l6 3-6 3-6-3z'/><path fill='#c98f45' d='M2 5l5.500 2.800V15L2 12z'/><path fill='#96642a' d='M14 5L8.500 7.800V15L14 12z'/>"##
    Vehicle "A vehicle."
        r##"<path fill='#7cc36e' d='M1 8l2-1 2-3h5l2.500 3L15 8v3h-1.200a2.300 2.300 0 0 0-4.400 0H6.800a2.300 2.300 0 0 0-4.400 0H1z'/><path fill='#d0d0d0' d='M4.600 9.800a1.700 1.700 0 1 1-.1 0zM11.600 9.800a1.700 1.700 0 1 1-.1 0z'/><path fill='#2d2d30' d='M5.800 5h1.900v2H4.500zM8.500 5h1.200l1.600 2H8.500z'/>"##
    Weapon "A weapon, a pickup."
        r##"<path fill='#d0d0d0' d='M0 5h11V4h1v1h4v2h-4v1H8.500L8 10H6l.4-2H4.500L3 12H.5z'/><path fill='#e8c15a' d='M8.800 8.800h2L10.300 13h-2z'/>"##
    Level "A level."
        r##"<path fill='#8fc7a0' d='M1 3l4-1.500v11L1 14z'/><path fill='#d9cf9a' d='M5.700 1.500L10 3v11l-4.300-1.500z'/><path fill='#7fb3dd' d='M10.700 3L15 1.500v11L10.700 14z'/>"##
    Folder "A folder."
        r##"<path fill='#d0d0d0' d='M1 3h5l1.500 1.500H15V14H1z'/><path fill='#3f3f46' d='M2.200 6.200h11.600v6.600H2.200z'/>"##
    FolderOpen "An open folder."
        r##"<path fill='#d0d0d0' d='M1 3h5l1.500 1.500H13V6h3l-2.500 8H1z'/><path fill='#3f3f46' d='M4 7.200h10.300L12.700 12.800H2.400z'/>"##
    Script "A script."
        r##"<path fill='#d0d0d0' d='M2 1h8l4 4v10H2z'/><path fill='#2d2d30' d='M3.300 2.300h6v3.400h3.400v8H3.300z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.3' d='M6.500 7.500L4.700 9.500l1.800 2M9.500 7.500l1.800 2-1.800 2'/>"##
    Film "A film, a cinematic, an animation."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#2d2d30' d='M2 3h1.500v1.500H2zM2 6h1.500v1.500H2zM2 9h1.500v1.500H2zM2 11.700h1.500V13H2zM12.500 3H14v1.500h-1.500zM12.500 6H14v1.500h-1.500zM12.500 9H14v1.500h-1.500zM12.500 11.700H14V13h-1.500z'/><path fill='#5b8fc0' d='M4.700 3h6.600v4.400H4.700zM4.700 8.600h6.600V13H4.700z'/>"##
    Save "Save."
        r##"<path fill='#d0d0d0' d='M1 1h12l2 2v12H1z'/><path fill='#2d2d30' d='M4 2.200h7v4H4zM3.500 9h9v5h-9z'/><path fill='#d0d0d0' d='M8.300 2.800h1.700v2.800H8.300z'/>"##
    SaveAll "Save everything."
        r##"<path fill='#d0d0d0' d='M4 0h10l2 2v9H4z'/><path fill='#2d2d30' d='M6 1h6v3H6z'/><path fill='#d0d0d0' d='M0 5h3v7h8v3H0z'/>"##
    Undo "Undo."
        r##"<path fill='#4ea6ea' d='M7 1v3c5 0 8 2.500 8 8-1.500-3-4-4-8-4v3L1 6z'/>"##
    Redo "Redo."
        r##"<path fill='#6a6a6e' d='M9 1v3C4 4 1 6.500 1 12c1.500-3 4-4 8-4v3l6-5z'/>"##
    Play "Play."
        r##"<path fill='#8ae28a' d='M3 1.500L14 8 3 14.500z'/>"##
    Stop "Stop."
        r##"<path fill='#e8685c' d='M3 3h10v10H3z'/>"##
    Pause "Pause."
        r##"<path fill='#4ea6ea' d='M3 2h3.500v12H3zM9.500 2H13v12H9.500z'/>"##
    New "New."
        r##"<path fill='#d0d0d0' d='M3 3h6l3 3v9H3z'/><path fill='#2d2d30' d='M4.300 4.300h4v2.400h2.400v7H4.300z'/><path fill='#e8c15a' d='M3 0l.8 2L6 3l-2.200.8L3 6l-.8-2.200L0 3l2.200-1z'/>"##
    Open "Open."
        r##"<path fill='#d0d0d0' d='M0 4h5l1.500 1.500H11V7h4l-2.500 7H0z'/><path fill='#2d2d30' d='M3 8.200h10.200l-1.500 4.600H1.500z'/><path fill='#4ea6ea' d='M9 0h5v5h-1.800V3.100L9.800 5.500 8.500 4.200 10.900 1.800H9z'/>"##
    Search "Search."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='2.4' d='M10 10l4.500 4.500'/><circle cx='6.500' cy='6.500' r='4.300' fill='none' stroke='#d0d0d0' stroke-width='1.700'/>"##
    Pin "Keep a tab or a pane."
        r##"<path fill='#d0d0d0' d='M4.500 1h7v1.200h-1V8H12v1.300H8.700V14H7.300V9.300H4V8h1.500V2.200h-1z'/><path fill='#2d2d30' d='M6.700 2.200h1.600V8H6.700z'/>"##
    Close "Close, remove."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.7' d='M3.500 3.500l9 9M12.500 3.500l-9 9'/>"##
    Down "The arrow of a combo and a menu."
        r##"<path fill='#d0d0d0' d='M4 6h8l-4 4.500z'/>"##
    Closed "A row that opens."
        r##"<path fill='none' stroke='#d0d0d0' d='M6 4l4 4-4 4z'/>"##
    Opened "A row that is open."
        r##"<path fill='#f0f0f0' d='M11 5v6H5z'/>"##
    Settings "Settings, physics."
        r##"<path fill='#d0d0d0' d='M7 1h2l.4 2 1.400.6 1.700-1.100 1.400 1.400-1.100 1.700.6 1.400 2 .4v2l-2 .4-.6 1.400 1.100 1.700-1.400 1.400-1.700-1.100-1.400.6-.4 2H7l-.4-2-1.400-.6-1.700 1.100-1.400-1.400 1.100-1.700L2.600 9.800l-2-.4v-2l2-.4.600-1.400-1.100-1.700 1.400-1.400 1.700 1.100L6.600 3z'/><path fill='#2d2d30' d='M8 5.700a2.500 2.500 0 1 0 .1 0z'/>"##
    Players "Players, characters."
        r##"<path fill='#4ea6ea' d='M5 2a2.500 2.500 0 1 1-.1 0zM1 14V11c0-2 1.500-3 4-3s4 1 4 3v3z'/><path fill='#9ccdf2' d='M11.500 4a2 2 0 1 1-.1 0zM10 14v-3.500c0-.8-.3-1.500-.8-2 3.500-.8 5.800.4 5.800 2.500v3z'/>"##
    Camera "A camera."
        r##"<path fill='#d0d0d0' d='M1 4h9v8H1zM11 7l4-2.500v7L11 9z'/><path fill='#e8685c' d='M2.500 5.500H5V8H2.500z'/>"##
    Home "Home."
        r##"<path fill='#d0d0d0' d='M8 1l7 6.500h-2V15H9.500v-5h-3v5H3V7.500H1z'/>"##
    Warning "A warning."
        r##"<path fill='#e8c15a' d='M8 1l7.500 13.500H.5z'/><path fill='#2d2d30' d='M7.200 5.500h1.600v5H7.200zM7.200 11.500h1.600v1.500H7.200z'/>"##
    Refresh "Read again."
        r##"<path fill='#4ea6ea' d='M8 2a6 6 0 0 1 5 2.700L15 3v5h-5l1.500-1.700A3.800 3.800 0 0 0 4.500 7H2.200A6 6 0 0 1 8 2z'/><path fill='#d0d0d0' d='M8 14a6 6 0 0 1-5-2.700L1 13V8h5L4.500 9.700A3.800 3.800 0 0 0 11.500 9h2.300A6 6 0 0 1 8 14z'/>"##
    Show "Shown; what the view shows."
        r##"<path fill='#d0d0d0' d='M0 8c4-6 12-6 16 0-4 6-12 6-16 0z'/><path fill='#2d2d30' d='M8 4.800a3.200 3.200 0 1 0 .1 0z'/><path fill='#d0d0d0' d='M8 6.500a1.500 1.500 0 1 0 .1 0z'/>"##
    Building "A building."
        r##"<path fill='#d8d2c0' d='M1 7l7-5 7 5v8H1z'/><path fill='#8b8470' d='M8 2l7 5v8H8z'/><path fill='#2d2d30' d='M3 9h3v3H3z'/><path fill='#4ea6ea' d='M10 9h3v6h-3z'/>"##
    Volume "A volume, a collision shape."
        r##"<path fill='#e8c15a' fill-opacity='.27' stroke='#e8c15a' stroke-width='1.200' d='M2 5l6-3 6 3v7l-6 3-6-3z M2 5l6 3 6-3M8 8v7'/>"##
    Decal "A decal."
        r##"<path fill='#77777c' d='M1 1h14v14H1z'/><path fill='#e8685c' d='M8 3l1.300 3 3.300-.6-2.200 2.400 2 2.700-3.200-.5L8 13.200 6.800 10l-3.200.5 2-2.700L3.400 5.400l3.300.6z'/>"##
    Picture "A picture, a bitmap."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#5b8fc0' d='M2.200 3.200h11.600v9.600H2.200z'/><path fill='#7cc36e' d='M2.200 12.800L6 7l3 3.500 2-2 2.800 4.300z'/><path fill='#e8c15a' d='M10.500 4.300h2v2h-2z'/>"##
    Filter "Filter, sort."
        r##"<path fill='#d0d0d0' d='M1 4h14v1H1zM3 7h10v1H3zM5 10h6v1H5z'/>"##
    Error "An error."
        r##"<path fill='#e8685c' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='1.8' d='M5.300 5.300l5.400 5.400M10.700 5.300l-5.400 5.400'/>"##
    Info "A note."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M7 3.700h2v2H7zM7 6.800h2v5.500H7z'/>"##
    Done "Done, checked."
        r##"<path fill='#7cc36e' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='2' d='M4.500 8.200l2.500 2.500 4.500-5'/>"##
    Disc "A disc."
        r##"<path fill='#d0d0d0' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#4ea6ea' d='M8 3a5 5 0 0 1 5 5h-2.500A2.500 2.500 0 0 0 8 5.500z'/><path fill='#2d2d30' d='M8 6.300a1.700 1.700 0 1 1-.1 0z'/>"##
    Package "A package."
        r##"<path fill='#efc27f' d='M1 4l7-3 7 3v2H1z'/><path fill='#c98f45' d='M1 6h14v8H1z'/><path fill='#d0d0d0' d='M6.500 2h3v7l-1.500-1.200L6.500 9z'/>"##
    Copy "Copy."
        r##"<path fill='#d0d0d0' d='M1 1h9v2H3v8H1z'/><path fill='#d0d0d0' d='M5 5h10v10H5z'/><path fill='#2d2d30' d='M6.500 7.500h7v1.200h-7zM6.500 10h7v1.200h-7zM6.500 12.500h4v1.200h-4z'/>"##
    Delete "Delete."
        r##"<path fill='#d0d0d0' d='M6 1h4v1h4v2H2V2h4zM3 5h10l-1 10H4z'/><path fill='#2d2d30' d='M5.500 6.500h1.200l.3 6.500H5.900zM9.300 6.500h1.200L10.100 13H9z'/>"##
    Lock "Locked, read-only."
        r##"<path fill='#e8c15a' d='M2.500 7h11v8h-11z'/><path fill='none' stroke='#d0d0d0' stroke-width='2' d='M5 7V4.500a3 3 0 0 1 6 0V7'/><path fill='#2d2d30' d='M7.200 9.500h1.600v3H7.200z'/>"##
    Back "Back."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M7.500 4L3.500 8l4 4V9.200h5V6.800h-5z'/>"##
    Forward "Forward."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M8.500 4l4 4-4 4V9.200h-5V6.800h5z'/>"##
    Console "The console."
        r##"<path fill='#d0d0d0' d='M0 2h16v12H0z'/><path fill='#1b1b1c' d='M1.200 4.500h13.600v8.300H1.200z'/><path fill='none' stroke='#7cc36e' stroke-width='1.4' d='M3 6.500l2.200 2L3 10.500M7 10.700h4'/>"##
    Link "A link, live."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='2' d='M6.500 4.500L8.500 2.500a3.300 3.300 0 0 1 5 5l-2 2M9.500 11.500l-2 2a3.300 3.300 0 0 1-5-5l2-2'/><path fill='none' stroke='#4ea6ea' stroke-width='2' d='M5.500 10.500l5-5'/>"##
    Key "A keyframe, a shortcut."
        r##"<path fill='#e8c15a' d='M8 1l7 7-7 7-7-7z'/><path fill='#fff3c8' d='M8 1l7 7H1z'/>"##
    Curve "A curve."
        r##"<path fill='none' stroke='#5f5f64' stroke-width='1.4' d='M2 1v13h13'/><path fill='none' stroke='#4ea6ea' stroke-width='2' d='M3 12.500C6 12.500 6 3.500 14 3.500'/><path fill='#ffffff' d='M12 2h3v3h-3z'/>"##
    Text "Strings, titles."
        r##"<path fill='#d0d0d0' d='M2 2h12v4h-2V4.500H9.200V12.500H11V14H5v-1.500h1.800V4.500H4V6H2z'/>"##
    Device "A console, a phone, a headset."
        r##"<path fill='#d0d0d0' d='M0 2h12v8H0zM4 11h4v2h2v1H2v-1h2z'/><path fill='#5b8fc0' d='M1.200 3.200h9.600v5.600H1.200z'/><path fill='#d0d0d0' d='M11 6h5v9h-5z'/><path fill='#1b1b1c' d='M12 7.200h3v6h-3z'/>"##
    Help "Help."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='1.8' d='M5.700 6.200A2.300 2.300 0 1 1 8 8.300v1.500'/><path fill='#ffffff' d='M7.100 11h1.800v1.700H7.100z'/>"##
    More "More."
        r##"<path fill='#d0d0d0' d='M2 7h2.500v2.500H2zM6.800 7h2.500v2.500H6.800zM11.500 7H14v2.500h-2.500z'/>"##
    Remove "Take away."
        r##"<path fill='#e8685c' d='M2 6h12v4H2z'/>"##
    Clock "A time, a job."
        r##"<path fill='#d0d0d0' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#2d2d30' d='M8 2.800a5.200 5.200 0 1 1-.1 0z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.7' d='M8 4.500V8.300l2.800 1.600'/>"##
    Colour "Colour."
        r##"<path fill='#d0d0d0' d='M8 1c4 0 7 2.500 7 6 0 3-2.500 3-4 3s-1.500 1.500-1 2.500S9.500 15 8 15a7 7 0 0 1 0-14z'/><path fill='#e8685c' d='M5 4a1.400 1.400 0 1 1-.1 0z'/><path fill='#e8c15a' d='M9.500 3a1.400 1.400 0 1 1-.1 0z'/><path fill='#4ea6ea' d='M4 8a1.400 1.400 0 1 1-.1 0z'/><path fill='#7cc36e' d='M12.300 5.300a1.300 1.300 0 1 1-.1 0z'/>"##
    Insert "Insert after."
        r##"<path fill='#d0d0d0' d='M1 2h14v3H1zM1 11h14v3H1z'/><path fill='#7cc36e' d='M1 7h14v2H1z'/>"##
    Paste "Paste."
        r##"<path fill='#d0d0d0' d='M2 2h2.500V.8h5V2H12v3.500H7V15H2z'/><path fill='#2d2d30' d='M5.500 2h3v1.300h-3z'/><path fill='#4ea6ea' d='M8 6.500h7V15H8z'/><path fill='#2d2d30' d='M9.300 8.500h4.400v1H9.300zM9.300 10.500h4.400v1H9.300zM9.300 12.500h3v1h-3z'/>"##
    Duplicate "Duplicate."
        r##"<path fill='#d0d0d0' d='M1 1h9v4H5v5H1z'/><path fill='#4ea6ea' d='M6 6h9v9H6z'/><path fill='#2d2d30' d='M9.800 7.800h1.400v2h2v1.400h-2v2H9.800v-2h-2V9.800h2z'/>"##
    Label "A name the game matches by."
        r##"<path fill='#b98ae0' d='M1 3h9l5 5-5 5H1z'/><path fill='#2d2d30' d='M3 5.500h5v1.300H3zM3 8.800h6.500v1.300H3z'/>"##
    Steer "Steer in the 3D view."
        r##"<path fill='none' stroke='#e8c15a' stroke-width='1.700' d='M8 3a6.500 2.600 0 1 0 .01 0z' transform='translate(0 2.400)'/><path fill='#d0d0d0' d='M7.200 0h1.600v5H7.200zM7.200 11h1.600v5H7.200z'/><path fill='#e8c15a' d='M8 6.500a1.500 1.500 0 1 0 .01 0z'/>"##
}
