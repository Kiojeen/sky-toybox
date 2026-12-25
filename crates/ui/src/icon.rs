//! Vector icons and icon buttons.
//!
//! Icons are drawn on a 16-unit grid in a small path language, so they share one stroke weight
//! and stay crisp at any scale:
//!
//! * `M x y`, `L x y`, `H x`, `V y`, `Z`: as in SVG, absolute.
//! * `C x1 y1 x2 y2 x y`: cubic curve. `O cx cy r`: circle. `R x y w h r`: rounded rectangle.
//! * `A cx cy r a0 a1`: arc, degrees, clockwise from the right.
//! * `f` before a shape fills it instead of stroking it.

use super::theme::palette;
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

macro_rules! icons {
    ($($name:ident = $path:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$name),*];

            fn path(self) -> &'static str {
                match self { $(Icon::$name => $path),* }
            }
        }
    };
}

icons! {
    // Sections.
    Home = "M2 7.5 L8 2.5 L14 7.5 M3.5 6.5 V13.5 H12.5 V6.5 M6.5 13.5 V9.5 H9.5 V13.5",
    Kid = "O 8 4.2 2.2 M8 6.4 L3.6 12.2 C5 12.9 11 12.9 12.4 12.2 Z M6.6 12.7 V14.6 M9.4 12.7 V14.6",
    World = "M1.5 13 L6 5.5 L8.6 9.8 L10.4 7.2 L14.5 13 Z O 11.6 3.8 1.4",
    Film = "R 1.8 3 12.4 10 1.4 M5 3 V13 M11 3 V13 M1.8 6.3 H5 M1.8 9.7 H5 M11 6.3 H14.2 M11 9.7 H14.2",
    Animate = "O 5 3.6 1.6 M5 5.4 V9.4 L3 13.6 M5 9.4 L7 13.6 M5 6.4 L2.2 8.6 M5 6.4 L8 5 M10 3.4 C11.8 5 11.8 7 10.6 8.8 M12.4 2 C15 5 15 8.4 12.8 11.4",
    Image = "R 2 2.5 12 11 1.4 O 5.6 6 1.2 M2.4 12 L6.6 8.6 L9 10.6 L11.2 8.4 L13.8 10.8",
    Sound = "M2 6.6 V9.4 M4.4 4.6 V11.4 M6.8 2.6 V13.4 M9.2 5.2 V10.8 M11.6 3.8 V12.2 M14 6.8 V9.2",
    Live = "f O 8 8 1.7 A 8 8 4 -52 52 A 8 8 4 128 232 A 8 8 6.8 -46 46 A 8 8 6.8 134 226",
    Music = "f O 4.6 12 2.1 f O 11.6 10.4 2.1 M6.4 12 V3.8 L13.4 2.2 V10.4 M6.4 6.4 L13.4 4.8",
    Print = "M8 1.8 L13 4.4 V9 L8 11.6 L3 9 V4.4 Z M3 4.4 L8 7 L13 4.4 M8 7 V11.6 M2 14.2 H14",
    // Navigation and tools.
    Select = "M3.6 2.4 L12.6 8 L8.6 9 L6.6 12.8 Z",
    Move = "M8 1.8 V14.2 M1.8 8 H14.2 M6.4 3.4 L8 1.8 L9.6 3.4 M6.4 12.6 L8 14.2 L9.6 12.6 M3.4 6.4 L1.8 8 L3.4 9.6 M12.6 6.4 L14.2 8 L12.6 9.6",
    Rotate = "A 8 8.4 5.2 -50 220 M11.4 1.8 L11.4 4.5 L8.6 4.5",
    Scale = "M9 7 L13.6 2.4 M10.2 2.4 H13.6 V5.8 M7 9 L2.4 13.6 M2.4 10.2 V13.6 H5.8",
    Orbit = "O 8 8 2 M2.2 8 C2.2 5.6 13.8 5.6 13.8 8 C13.8 10.4 2.2 10.4 2.2 8 Z",
    Fly = "M1.8 8.2 L14.2 2.6 L9.6 13.6 L7.4 9.4 Z M7.4 9.4 L14.2 2.6",
    Walk = "O 8.8 2.8 1.4 M8.4 5.4 L7.6 9.2 L10 11 L10.6 14.2 M7.6 9.2 L6.2 11.6 L4 13.8 M8.4 5.4 L5.4 6.8 L4.8 9 M8.4 5.4 L10.4 7.6 L12.4 7.8",
    Focus = "M2.4 5.4 V2.4 H5.4 M10.6 2.4 H13.6 V5.4 M13.6 10.6 V13.6 H10.6 M5.4 13.6 H2.4 V10.6 O 8 8 2",
    Camera = "M1.8 4.8 H4.8 L6 3 H10 L11.2 4.8 H14.2 V12.8 H1.8 Z O 8 8.6 2.4",
    Video = "R 1.6 4 8.8 8 1.2 M10.4 7 L14.4 4.6 V11.4 L10.4 9 Z",
    Search = "O 7 7 4.4 M10.3 10.3 L14 14",
    Settings = "O 8 8 2 M6.6 3.6 L6.8 1.7 L9.2 1.7 L9.4 3.6 L10.1 3.9 L11.6 2.7 L13.3 4.4 L12.1 5.9 L12.4 6.6 L14.3 6.8 L14.3 9.2 L12.4 9.4 L12.1 10.1 L13.3 11.6 L11.6 13.3 L10.1 12.1 L9.4 12.4 L9.2 14.3 L6.8 14.3 L6.6 12.4 L5.9 12.1 L4.4 13.3 L2.7 11.6 L3.9 10.1 L3.6 9.4 L1.7 9.2 L1.7 6.8 L3.6 6.6 L3.9 5.9 L2.7 4.4 L4.4 2.7 L5.9 3.9 Z",
    ChevronLeft = "M9.8 4 L5.8 8 L9.8 12",
    ChevronRight = "M6.2 4 L10.2 8 L6.2 12",
    ChevronUp = "M4 9.8 L8 5.8 L12 9.8",
    Jump = "M8 13 V3.5 M4 7.5 L8 3.5 L12 7.5",
    Fast = "M3.5 4 L7.5 8 L3.5 12 M8.5 4 L12.5 8 L8.5 12",
    ChevronDown = "M4 6.2 L8 10.2 L12 6.2",
    Plus = "M8 3 V13 M3 8 H13",
    Minus = "M3 8 H13",
    Close = "M4 4 L12 12 M12 4 L4 12",
    Check = "M3 8.4 L6.6 12 L13 4.6",
    More = "f O 3.6 8 1.1 f O 8 8 1.1 f O 12.4 8 1.1",
    Menu = "M2.4 4.4 H13.6 M2.4 8 H13.6 M2.4 11.6 H13.6",
    Grid = "R 2.4 2.4 4.6 4.6 0.8 R 9 2.4 4.6 4.6 0.8 R 2.4 9 4.6 4.6 0.8 R 9 9 4.6 4.6 0.8",
    List = "M6 4 H13.6 M6 8 H13.6 M6 12 H13.6 f O 3 4 0.9 f O 3 8 0.9 f O 3 12 0.9",
    Filter = "M2 3.4 H14 L9.6 8.6 V12.6 L6.4 13.8 V8.6 Z",
    Sort = "M4.6 2.8 V13.2 M2.2 10.8 L4.6 13.2 L7 10.8 M9 4 H14 M9 8 H12.6 M9 12 H11.2",
    // Files and editing.
    New = "M3.4 1.8 H9.6 L12.6 4.8 V14.2 H3.4 Z M9.6 1.8 V4.8 H12.6",
    Open = "M1.8 12.8 V3.4 H6 L7.4 5 H13 V7 M1.8 12.8 L4 7 H14.8 L12.8 12.8 Z",
    Folder = "M1.8 12.8 V3.4 H6 L7.4 5 H14.2 V12.8 Z",
    FolderFilled = "f M1.8 12.8 V3.4 H6 L7.4 5 H14.2 V12.8 Z",
    Save = "M2.4 2.4 H11 L13.6 5 V13.6 H2.4 Z M5 2.4 V6 H10.4 V2.4 M4.8 13.6 V9 H11.2 V13.6",
    Export = "M8 10 V2 M4.8 5 L8 1.8 L11.2 5 M2.6 9 V13.8 H13.4 V9",
    Import = "M8 2 V10 M4.8 7 L8 10.2 L11.2 7 M2.6 9 V13.8 H13.4 V9",
    Copy = "R 5.4 5.4 8.4 8.4 1.2 M3.4 10.6 H2.2 V2.2 H10.6 V3.4",
    Paste = "R 3 3.4 10 10.8 1.2 M6 3.4 V2.2 H10 V3.4 M5.8 7.4 H10.2 M5.8 10.2 H9",
    Trash = "M2.6 4.2 H13.4 M6 4.2 V2.4 H10 V4.2 M4 4.2 L4.6 13.8 H11.4 L12 4.2 M6.6 6.8 V11.2 M9.4 6.8 V11.2",
    Undo = "M5.6 2.8 L2.4 6 L5.6 9.2 M2.6 6 H9.6 C12 6 13.4 7.6 13.4 9.6 C13.4 11.8 12 13.2 9.6 13.2 H6",
    Redo = "M10.4 2.8 L13.6 6 L10.4 9.2 M13.4 6 H6.4 C4 6 2.6 7.6 2.6 9.6 C2.6 11.8 4 13.2 6.4 13.2 H10",
    Pencil = "M3 13 L3.6 10.2 L11 2.8 L13.2 5 L5.8 12.4 Z M9.4 4.4 L11.6 6.6",
    Crop = "M4.4 1.6 V11.6 H14.4 M1.6 4.4 H11.6 V14.4",
    Pipette = "M2.6 13.4 L3.2 11 L8.4 5.8 L10.2 7.6 L5 12.8 Z M7.6 5 L11 8.4 M9.6 5.6 L11.8 3.4 C13 2.2 14.2 3.6 12.8 4.6 L10.4 6.6",
    Eye = "M1.4 8 C3.6 3.8 12.4 3.8 14.6 8 C12.4 12.2 3.6 12.2 1.4 8 Z O 8 8 2",
    EyeClosed = "M1.8 6.4 C4 10.6 12 10.6 14.2 6.4 M4 9 L2.8 10.8 M8 9.8 V12 M12 9 L13.2 10.8",
    Lock = "R 3.2 7 9.6 6.8 1.2 M5.2 7 V4.8 C5.2 1.6 10.8 1.6 10.8 4.8 V7",
    Unlock = "R 3.2 7 9.6 6.8 1.2 M5.2 7 V4.8 C5.2 1.6 10.8 1.6 10.8 4.2",
    Link = "M6.6 9.4 L9.4 6.6 M7.4 4.6 L9 3 C11.2 1 15 4.8 13 7 L11.4 8.6 M8.6 11.4 L7 13 C4.8 15 1 11.2 3 9 L4.6 7.4",
    Dock = "R 1.8 2.6 12.4 10.8 1.2 M6 2.6 V13.4",
    // Marks.
    Star = "M8 1.9 L9.8 5.8 L14.1 6.3 L10.9 9.2 L11.8 13.5 L8 11.3 L4.2 13.5 L5.1 9.2 L1.9 6.3 L6.2 5.8 Z",
    StarFilled = "f O 8 8 3.2 f M8 1.9 L9.8 5.8 L6.2 5.8 Z f M14.1 6.3 L10.9 9.2 L9.8 5.8 Z f M11.8 13.5 L8 11.3 L10.9 9.2 Z f M4.2 13.5 L5.1 9.2 L8 11.3 Z f M1.9 6.3 L6.2 5.8 L5.1 9.2 Z",
    Bookmark = "M4 2.2 H12 V13.8 L8 10.8 L4 13.8 Z",
    Realm = "O 8 8 6 M2 8 H14 M8 2 C4.6 5 4.6 11 8 14 M8 2 C11.4 5 11.4 11 8 14",
    Help = "O 8 8 6 M6 6.6 C6 3.8 10 3.8 10 6.4 C10 8 8 8 8 9.4 f O 8 11.4 0.8",
    Info = "O 8 8 6 M8 7.4 V11.2 f O 8 5 0.9",
    Warning = "M8 2.2 L14.4 13.4 H1.6 Z M8 6.4 V9.8 f O 8 11.6 0.8",
    Clock = "O 8 8 6 M8 4.4 V8 L10.6 9.6",
    // Playback.
    Play = "f M4.6 2.8 L13 8 L4.6 13.2 Z",
    Pause = "f R 4 3 2.8 10 0.6 f R 9.2 3 2.8 10 0.6",
    Stop = "f R 3.6 3.6 8.8 8.8 1",
    ToStart = "M3.4 3 V13 f M12.6 3 L5.2 8 L12.6 13 Z",
    ToEnd = "M12.6 3 V13 f M3.4 3 L10.8 8 L3.4 13 Z",
    StepBack = "M10.6 3.4 L5.4 8 L10.6 12.6",
    StepForward = "M5.4 3.4 L10.6 8 L5.4 12.6",
    Loop = "M3 9.4 C2.2 5.6 5 4 8 4 H12.8 M10.8 1.8 L13 4 L10.8 6.2 M13 6.6 C13.8 10.4 11 12 8 12 H3.2 M5.2 9.8 L3 12 L5.2 14.2",
    Speaker = "M2 6 H4.6 L8 3 V13 L4.6 10 H2 Z M10.4 5.8 C11.6 7 11.6 9 10.4 10.2 M12.2 4 C14.4 6.2 14.4 9.8 12.2 12",
    Mute = "M2 6 H4.6 L8 3 V13 L4.6 10 H2 Z M10.6 6 L14.4 10 M14.4 6 L10.6 10",
    // Film.
    Cut = "O 4 11.8 1.8 O 12 11.8 1.8 M5.2 10.4 L11.4 2.4 M10.8 10.4 L4.6 2.4",
    Key = "M8 3.2 L12.8 8 L8 12.8 L3.2 8 Z",
    KeyFilled = "f M8 3.2 L12.8 8 L8 12.8 L3.2 8 Z",
    Text = "M3 4.6 V2.8 H13 V4.6 M8 2.8 V13.2 M6 13.2 H10",
    Magnet = "M3 2.6 H6 V8 C6 10.8 10 10.8 10 8 V2.6 H13 V8.2 C13 15.2 3 15.2 3 8.2 Z M3 5.2 H6 M10 5.2 H13",
    Marker = "M4 2.4 H12 V9.4 L8 13.6 L4 9.4 Z",
    Aperture = "O 8 8 6 M8 2 L10.8 8.2 M13.6 6 L8.4 10.4 M12.4 12 L5.8 9.6 M5 13.2 L5.4 6.4 M2 8.6 L7.4 4.8",
    Transition = "M2 3 V13 L8 8 Z M14 3 V13 L8 8 Z",
    // World and light.
    Sun = "O 8 8 2.8 M8 1.6 V3.2 M8 12.8 V14.4 M1.6 8 H3.2 M12.8 8 H14.4 M3.4 3.4 L4.6 4.6 M11.4 11.4 L12.6 12.6 M12.6 3.4 L11.4 4.6 M4.6 11.4 L3.4 12.6",
    Moon = "M12.8 10 C9 11.6 4.8 8.2 6.6 3 C1.4 4.6 1.8 12.4 7 13.4 C9.6 13.8 11.8 12.4 12.8 10 Z",
    Wind = "M1.8 6 H9 C11.4 6 11.4 2.6 9.2 2.6 C8 2.6 7.6 3.4 7.6 4 M1.8 8.6 H12 C14.8 8.6 14.8 12.2 12.4 12.2 C11.2 12.2 10.8 11.4 10.8 10.8 M1.8 11.2 H7.4",
    Cloud = "M4.4 12.4 C1 12.4 1 8 4 7.8 C4 3.8 9.8 3.2 10.6 6.8 C14.6 6.4 15 12.4 11.4 12.4 Z",
    Water = "M1.6 6 C3.4 4.4 4.8 4.4 6.4 6 C8 7.6 9.6 7.6 11.2 6 C12.4 4.8 13.4 4.6 14.4 5.2 M1.6 10.4 C3.4 8.8 4.8 8.8 6.4 10.4 C8 12 9.6 12 11.2 10.4 C12.4 9.2 13.4 9 14.4 9.6",
    Droplet = "M8 1.8 C5 5.8 3.6 7.8 3.6 9.8 C3.6 15.2 12.4 15.2 12.4 9.8 C12.4 7.8 11 5.8 8 1.8 Z",
    Dice = "R 2.4 2.4 11.2 11.2 2 f O 5.4 5.4 1 f O 10.6 5.4 1 f O 8 8 1 f O 5.4 10.6 1 f O 10.6 10.6 1",
    Layers = "M8 2 L14 5.4 L8 8.8 L2 5.4 Z M2 8.4 L8 11.8 L14 8.4 M2 11 L8 14.4 L14 11",
    Hanger = "M8 5.4 V4.8 C10 4.2 9.8 2 8 2 C7 2 6.3 2.6 6.3 3.5 M8 5.4 L14 11 C14.6 11.8 14 12.6 13.2 12.6 H2.8 C2 12.6 1.4 11.8 2 11 Z",
    Smile = "O 8 8 5.8 f O 6 6.8 0.8 f O 10 6.8 0.8 M5.2 9.6 C6.4 11.6 9.6 11.6 10.8 9.6",
    Sliders = "M2 5 H8.3 M11.7 5 H14 M2 11 H4.3 M7.7 11 H14 O 10 5 1.7 O 6 11 1.7",
    Brush = "M13.6 2.2 L7.4 8.4 L8.8 9.8 L13.8 3.4 Z M7 9 C4.8 8.6 4.2 10.4 4 11.6 C3.8 12.6 3 13 2.2 13.2 C4.8 14.6 8.6 13.8 8.2 10.4",
    Ruler = "M1.8 10.8 L10.8 1.8 L14.2 5.2 L5.2 14.2 Z M4.6 8 L6 9.4 M6.8 5.8 L8.8 7.8 M9 3.6 L10.4 5",
    // An armchair: furniture and other items one places. The cube is for pieces and props, and
    // is too like the solid model of Print to stand for a section next to it.
    Nest = "M3.6 7.2 V5.2 C3.6 3.8 4.6 3 5.8 3 H10.2 C11.4 3 12.4 3.8 12.4 5.2 V7.2 R 1.8 7.2 12.4 4.4 1.6 M4 11.6 V13.8 M12 11.6 V13.8",
    Cube = "M8 1.8 L13.6 5 V11 L8 14.2 L2.4 11 V5 Z M2.4 5 L8 8.2 L13.6 5 M8 8.2 V14.2",
    Sparkle = "M8 2 C8.4 6 10 7.6 14 8 C10 8.4 8.4 10 8 14 C7.6 10 6 8.4 2 8 C6 7.6 7.6 6 8 2 Z",
    // Textures and atlases.
    OneToOne = "M3 5.2 L5 4 V12 M11 5.2 L13 4 V12 f O 8.6 6.4 0.9 f O 8.6 10 0.9",
    Tile = "R 2.2 2.2 11.6 11.6 0.8 M6.1 2.2 V13.8 M9.9 2.2 V13.8 M2.2 6.1 H13.8 M2.2 9.9 H13.8",
    PixelGrid = "f R 2.4 2.4 3.6 3.6 0 f R 10 2.4 3.6 3.6 0 f R 6.2 6.2 3.6 3.6 0 f R 2.4 10 3.6 3.6 0 f R 10 10 3.6 3.6 0",
    Compare = "R 2 3 12 10 1.2 M8 1.6 V14.4 f R 9.4 4.6 3.2 6.8 0.4",
    Atlas = "R 2 2 12 12 1.2 M7 2 V14 M7 6.4 H14 M2 9.6 H7 M10.6 6.4 V14",
    AddRegion = "M2.2 5.2 V2.2 H5.2 M8 2.2 H10 M2.2 8 V10 M2.2 12.2 V13.8 H5 M13.8 2.2 V5 M11.6 7.8 V13.8 M8.6 10.8 H14.6",
    Unused = "R 2 2 12 12 1.2 M2 7 L7 2 M2 12 L12 2 M4.4 14 L14 4.4 M9.4 14 L14 9.4",
    Contrast = "O 8 8 5.8 f M8 2.2 C15.6 2.2 15.6 13.8 8 13.8 Z",
    Piano = "R 1.8 3 12.4 10 1.2 M5.9 8.8 V13 M10.1 8.8 V13 f R 4.7 3.4 2.4 5.4 0.3 f R 8.9 3.4 2.4 5.4 0.3",
    Record = "f O 8 8 4.8",
    Metronome = "M5.8 2.2 H10.2 L12.8 13.6 H3.2 Z M4.1 10.4 H11.9 M8 10.4 L13.6 3.6",
    Eraser = "M5.8 13.2 L2.4 9.8 L9.4 2.8 L13.6 7 L7.4 13.2 Z M5.8 6.4 L10 10.6 M5.8 13.2 H13.6",
    Quantise = "M12.8 2.2 V13.8 M2.6 5 H10 M7.6 2.6 L10 5 L7.6 7.4 M2.6 11 H10 M7.6 8.6 L10 11 L7.6 13.4",
    Wand = "M2.4 13.6 L9.6 6.4 M8.2 5 L11 7.8 M11.6 1.8 V4.2 M14.2 4.4 H11.8 M13.6 8.4 V10 M6.2 2.2 V3.8 M5.4 3 H7",
}

struct Tokens<'a>(std::iter::Peekable<std::str::SplitAsciiWhitespace<'a>>);

impl Tokens<'_> {
    fn num(&mut self) -> f32 {
        self.0.next().and_then(|t| t.parse().ok()).unwrap_or(0.0)
    }
    fn point(&mut self) -> Pos2 {
        let x = self.num();
        pos2(x, self.num())
    }
}

/// Splits `M3.4` style tokens so commands stand alone.
fn spaced(path: &str) -> String {
    let mut out = String::with_capacity(path.len() * 2);
    for c in path.chars() {
        if c.is_ascii_alphabetic() {
            out.push(' ');
            out.push(c);
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

fn cubic(from: Pos2, a: Pos2, b: Pos2, to: Pos2, out: &mut Vec<Pos2>) {
    const STEPS: usize = 12;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        out.push(pos2(
            u * u * u * from.x + 3.0 * u * u * t * a.x + 3.0 * u * t * t * b.x + t * t * t * to.x,
            u * u * u * from.y + 3.0 * u * u * t * a.y + 3.0 * u * t * t * b.y + t * t * t * to.y,
        ));
    }
}

/// Paints `icon` in the middle of `rect`, as large as fits.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let origin = rect.center() - Vec2::splat(side * 0.5);
    let scale = side / 16.0;
    let map = |p: Pos2| origin + p.to_vec2() * scale;
    // 1.3 units on the 16 grid, never thinner than a crisp 1.1 points.
    let stroke = Stroke::new((1.3 * scale).max(1.1), color);

    let path = spaced(icon.path());
    let mut t = Tokens(path.split_ascii_whitespace().peekable());
    let mut points: Vec<Pos2> = Vec::new();
    let mut fill = false;
    let flush = |points: &mut Vec<Pos2>, closed: bool, fill: bool| {
        if points.len() > 1 {
            let mapped: Vec<Pos2> = points.iter().map(|p| map(*p)).collect();
            painter.add(match (fill, closed) {
                (true, _) => Shape::convex_polygon(mapped, color, Stroke::NONE),
                (false, true) => Shape::closed_line(mapped, stroke),
                (false, false) => Shape::line(mapped, stroke),
            });
        }
        points.clear();
    };
    let mut filled_path = false;
    while let Some(cmd) = t.0.next() {
        match cmd {
            "f" => fill = true,
            "M" => {
                flush(&mut points, false, filled_path);
                filled_path = std::mem::take(&mut fill);
                points.push(t.point());
            }
            "L" => points.push(t.point()),
            "H" => {
                let y = points.last().map_or(0.0, |p| p.y);
                points.push(pos2(t.num(), y));
            }
            "V" => {
                let x = points.last().map_or(0.0, |p| p.x);
                points.push(pos2(x, t.num()));
            }
            "C" => {
                let (a, b, to) = (t.point(), t.point(), t.point());
                let from = points.last().copied().unwrap_or(a);
                cubic(from, a, b, to, &mut points);
            }
            "Z" => flush(&mut points, true, filled_path),
            "O" => {
                flush(&mut points, false, filled_path);
                let (c, r) = (map(t.point()), t.num() * scale);
                if std::mem::take(&mut fill) {
                    painter.circle_filled(c, r, color);
                } else {
                    painter.circle_stroke(c, r, stroke);
                }
            }
            "R" => {
                flush(&mut points, false, filled_path);
                let (min, size) = (map(t.point()), t.point().to_vec2() * scale);
                let r = Rect::from_min_size(min, size);
                let radius = CornerRadius::same((t.num() * scale).round() as u8);
                if std::mem::take(&mut fill) {
                    painter.rect_filled(r, radius, color);
                } else {
                    painter.rect_stroke(r, radius, stroke, StrokeKind::Middle);
                }
            }
            "A" => {
                flush(&mut points, false, filled_path);
                let (c, r) = (t.point(), t.num());
                let (a0, a1) = (t.num().to_radians(), t.num().to_radians());
                for i in 0..=24 {
                    let a = a0 + (a1 - a0) * i as f32 / 24.0;
                    points.push(c + vec2(a.cos(), a.sin()) * r);
                }
                filled_path = false;
            }
            _ => {}
        }
    }
    flush(&mut points, false, filled_path);
}

/// A chevron pointing along `dir`, scaled with `rect`.
pub fn paint_chevron(painter: &egui::Painter, rect: Rect, dir: Vec2, color: Color32) {
    let icon = match (dir.x > 0.0, dir.x < 0.0, dir.y < 0.0) {
        (true, ..) => Icon::ChevronRight,
        (_, true, _) => Icon::ChevronLeft,
        (.., true) => Icon::ChevronUp,
        _ => Icon::ChevronDown,
    };
    let side = rect.width().min(rect.height()).min(16.0);
    paint_icon(painter, Rect::from_center_size(rect.center(), Vec2::splat(side)), icon, color);
}

/// How an icon button sits in its surroundings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    /// No fill until hovered (toolbars, list rows).
    Quiet,
    /// The normal button fill.
    Raised,
}

/// The side of an icon button: a finger needs more than a mouse does.
pub fn icon_side(ctx: &egui::Context) -> f32 {
    if super::theme::soft() { 36.0 } else if crate::form::touch(ctx) { 30.0 } else { 24.0 }
}

/// The side of a [`round_button`], which a thumb hits without looking.
pub const ROUND: f32 = 42.0;

/// A button that lies on the picture by itself.
pub fn round_button(ui: &mut egui::Ui, icon: Icon, on: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(ROUND), egui::Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, tip));
    let p = palette();
    let fill = if on { p.accent } else if r.is_pointer_button_down_on() { p.widget_active } else { p.region };
    let ink = if on { p.on_accent() } else { p.text };
    let faint = if enabled { 1.0 } else { 0.4 };
    ui.painter().circle(rect.center(), ROUND * 0.5 - 1.0, fill, Stroke::new(1.0, if r.has_focus() { p.focus } else { p.hairline }));
    paint_icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(19.0)), icon, ink.gamma_multiply(faint));
    r.on_hover_text(tip)
}

fn icon_face(ui: &mut egui::Ui, icon: Icon, size: Vec2, selected: bool, face: Face, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, tip));
    if ui.is_rect_visible(rect) {
        let p = palette();
        let enabled = ui.is_enabled();
        let fill = if selected {
            p.select_bg
        } else if r.is_pointer_button_down_on() {
            p.widget_active
        } else if r.hovered() && enabled {
            p.widget_hover
        } else if face == Face::Raised {
            p.widget
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, super::theme::radius(), fill);
        if r.has_focus() {
            ui.painter().rect_stroke(rect, super::theme::radius(), Stroke::new(1.5, p.focus), StrokeKind::Inside);
        }
        let [cr, cg, cb] = if selected { p.chrome_icon_selected_rgb() } else { p.chrome_icon_rgb() };
        let mut color = Color32::from_rgb(cr, cg, cb);
        if !enabled {
            color = color.gamma_multiply(0.35);
        } else if !selected && !r.hovered() {
            color = color.gamma_multiply(0.82);
        }
        paint_icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, color);
    }
    if tip.is_empty() { r } else { r.on_hover_text(tip).on_disabled_hover_text(tip) }
}

/// A quiet 24-point icon button.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    icon_face(ui, icon, Vec2::splat(icon_side(ui.ctx())), false, Face::Quiet, tooltip)
}

/// An icon button that stays lit while `selected`.
pub fn icon_toggle(ui: &mut egui::Ui, selected: bool, icon: Icon, tooltip: &str) -> egui::Response {
    icon_face(ui, icon, Vec2::splat(icon_side(ui.ctx())), selected, Face::Quiet, tooltip)
}

/// [`icon_button`] that opens a menu.
pub fn menu_icon(ui: &mut egui::Ui, icon: Icon, tooltip: &str, menu: impl FnOnce(&mut egui::Ui)) {
    let r = icon_button(ui, icon, tooltip);
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(menu);
}

/// Buttons drawn inside `f` show only their icon, for bars without room for words.
pub fn tightly<R>(tight: bool, f: impl FnOnce() -> R) -> R {
    let before = TIGHT.replace(tight);
    let r = f();
    TIGHT.set(before);
    r
}

thread_local!(static TIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// A text button with an icon in front. `primary` gives it the accent fill; use at most one per
/// view, for the thing the view is for.
fn text_face(ui: &mut egui::Ui, icon: Icon, text: &str, selected: bool, primary: bool) -> egui::Response {
    let p = palette();
    let tight = TIGHT.get();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let soft = super::theme::soft();
    let size = if tight { if soft { vec2(40.0, 34.0) } else { vec2(32.0, 26.0) } } else { vec2(galley.size().x + 8.0 + 16.0 + 6.0 + 10.0, if soft { 36.0 } else if crate::form::touch(ui.ctx()) { 30.0 } else { 24.0 }) };
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let hot = r.hovered() && enabled;
        let (fill, ink) = if primary && !enabled {
            (p.widget, p.text)
        } else if primary {
            (if hot { p.accent_hover() } else { p.accent }, p.on_accent())
        } else if selected {
            (p.select_bg, p.text)
        } else if r.is_pointer_button_down_on() {
            (p.widget_active, p.text)
        } else if hot {
            (p.widget_hover, p.text)
        } else {
            (p.widget, p.text)
        };
        let ink = if enabled { ink } else { ink.gamma_multiply(0.4) };
        // In the head of a phone's section only the main button has a face.
        let fill = if tight && soft && !primary && !selected { if r.is_pointer_button_down_on() { fill } else { Color32::TRANSPARENT } } else { fill };
        ui.painter().rect_filled(rect, super::theme::radius(), if enabled { fill } else { fill.gamma_multiply(0.6) });
        if r.has_focus() {
            ui.painter().rect_stroke(rect, super::theme::radius(), Stroke::new(1.5, p.focus), StrokeKind::Inside);
        }
        let icon_rect = Rect::from_center_size(pos2(if tight { rect.center().x } else { rect.left() + 16.0 }, rect.center().y), Vec2::splat(15.0));
        paint_icon(ui.painter(), icon_rect, icon, ink);
        if tight {
            return r.on_hover_text(text);
        }
        let pos = pos2(rect.left() + 30.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, ink);
    }
    r
}

pub fn icon_text_button(ui: &mut egui::Ui, icon: Icon, text: &str) -> egui::Response {
    text_face(ui, icon, text, false, false)
}

pub fn icon_text_toggle(ui: &mut egui::Ui, selected: bool, icon: Icon, text: &str) -> egui::Response {
    text_face(ui, icon, text, selected, false)
}

/// The one accented action of a view.
pub fn primary_button(ui: &mut egui::Ui, icon: Icon, text: &str) -> egui::Response {
    text_face(ui, icon, text, false, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every path only uses known commands, with the right number of arguments, on the grid.
    #[test]
    fn icon_paths_are_well_formed() {
        for &icon in Icon::ALL {
            let path = spaced(icon.path());
            let mut t = path.split_ascii_whitespace().peekable();
            while let Some(cmd) = t.next() {
                let args = match cmd {
                    "M" | "L" => 2,
                    "H" | "V" => 1,
                    "C" => 6,
                    "O" => 3,
                    "R" | "A" => 5,
                    "Z" | "f" => 0,
                    other => panic!("{icon:?}: unknown command {other}"),
                };
                for _ in 0..args {
                    let v: f32 = t.next().unwrap_or_else(|| panic!("{icon:?}: {cmd} is short")).parse().unwrap();
                    assert!(cmd == "A" || (0.0..=16.0).contains(&v), "{icon:?}: {v} is off the grid");
                }
            }
        }
    }

    #[test]
    fn every_icon_paints() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for &icon in Icon::ALL {
                icon_button(ui, icon, "icon");
            }
            primary_button(ui, Icon::Export, "Export");
        });
        out.textures_delta.clear();
        assert!(out.shapes.len() > Icon::ALL.len());
    }
}
