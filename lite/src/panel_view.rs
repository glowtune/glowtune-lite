//! What the quick panel shows: a plain list of controls worked out from the
//! settings, and the drawing list made from it. No window here, so every tab
//! can be checked as a picture.

use native_ui::panel::{Align, Area, Colour, Draw, Face};

use crate::settings::{ART_CARDS, BACKGROUNDS, CLOCKS, GLOW_SHAPES, Settings, WALL_STYLES};
use crate::shuffle::Section;

pub(crate) const WIDTH: f32 = 388.0;
pub(crate) const HEIGHT: f32 = 700.0;
/// Where the scrolling part starts, and how tall the foot of the panel is.
pub(crate) const TOP: f32 = 228.0;
pub(crate) const FOOT: f32 = 90.0;
const PAD: f32 = 16.0;
const INNER: f32 = WIDTH - 2.0 * PAD;

const GROUND: Colour = [0x16, 0x13, 0x1a, 255];
const BACK: Colour = [0x1a, 0x17, 0x20, 255];
const RAISED: Colour = [0x22, 0x1e, 0x29, 255];
const LIFT: Colour = [0x2f, 0x29, 0x38, 255];
const LINE: Colour = [0x35, 0x2f, 0x3f, 255];
const INK: Colour = [0xf4, 0xf0, 0xf7, 255];
const SOFT: Colour = [0xaa, 0xa1, 0xb5, 255];
const FAINT: Colour = [0x78, 0x6f, 0x84, 255];
const ON_ACCENT: Colour = [0x1d, 0x12, 0x20, 255];
const DARK: Colour = [0x0b, 0x09, 0x16, 255];
pub(crate) const DEFAULT_ACCENT: [u8; 3] = [0xe9, 0xb6, 0xdd];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Lyrics,
    Wallpaper,
    Clock,
    Glow,
    Art,
    Colours,
    More,
}

const TABS: [(Tab, &str); 7] = [
    (Tab::Lyrics, "Lyrics"),
    (Tab::Wallpaper, "Wallpaper"),
    (Tab::Clock, "Clock"),
    (Tab::Glow, "Glow"),
    (Tab::Art, "Art"),
    (Tab::Colours, "Colours"),
    (Tab::More, "More"),
];

/// The things Shuffle can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Lyrics,
    Wallpaper,
    Clock,
    Light,
    Art,
}

impl Kind {
    /// This section's Shuffle on one screen (`other`: its id; None is the
    /// main one). The glow is one for every screen.
    pub fn section<'a>(self, settings: &'a Settings, other: Option<&str>) -> &'a Section {
        let s = match other {
            Some(id) if self != Self::Light => settings.shuffle_of(id, false),
            _ => &settings.shuffle,
        };
        match self {
            Self::Lyrics => &s.lyrics,
            Self::Wallpaper => &s.wallpaper,
            Self::Clock => &s.clock,
            Self::Light => &s.light,
            Self::Art => &s.art,
        }
    }

    pub fn section_mut<'a>(
        self,
        settings: &'a mut Settings,
        other: Option<&str>,
    ) -> &'a mut Section {
        let s = match other {
            Some(id) if self != Self::Light => settings.shuffle_of_mut(id, false),
            _ => &mut settings.shuffle,
        };
        match self {
            Self::Lyrics => &mut s.lyrics,
            Self::Wallpaper => &mut s.wallpaper,
            Self::Clock => &mut s.clock,
            Self::Light => &mut s.light,
            Self::Art => &mut s.art,
        }
    }

    /// Everything "All" ticks.
    pub fn all(self) -> Vec<String> {
        let owned = |list: &[&str]| list.iter().map(|v| v.to_string()).collect();
        match self {
            Self::Lyrics => LYRICS.iter().map(|(id, _)| id.to_string()).collect(),
            Self::Wallpaper => owned(&BACKGROUNDS[1..]),
            Self::Clock => owned(&CLOCKS[1..]),
            Self::Light => owned(&GLOW_SHAPES),
            Self::Art => owned(&ART_CARDS[1..]),
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Lyrics => "style",
            Self::Wallpaper => "wallpaper",
            Self::Clock => "clock",
            Self::Light => "glow shape",
            Self::Art => "card",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Action {
    /// Which screen to edit: 0 is the main one.
    Screen(usize),
    /// The wallpaper on or off on that screen (the switch under its picture).
    ScreenSwitch(usize),
    Place(&'static str),
    Tab(Tab),
    /// A lyric look; "rise", "still" and "karaoke" are the plain one's motions.
    Style(&'static str),
    Size(f32),
    Clock(&'static str),
    Background(&'static str),
    Card(&'static str),
    CardOn,
    CardPlace(&'static str),
    /// A dragged clock goes back to its usual place.
    ClockBack,
    CardBack,
    /// The clock or the card bigger or smaller, in per cent.
    ClockSize(i16),
    CardSize(i16),
    Shape(&'static str),
    Particles(&'static str),
    ParticleSize(f32),
    ParticleAmount(f32),
    Shuffle(Kind),
    All(Kind),
    Nothing(Kind),
    ColourMode(&'static str),
    Swatch(usize),
    Wheel,
    Lyrics,
    Wallpaper,
    Glow,
    /// Where lyrics sit on the screen: top, middle or bottom.
    Where(&'static str),
    /// Moves this song's words, in ms; 0 puts them back.
    Timing(i64),
    Explicit,
    GlowSize(f32),
    GlowBrightness(f32),
    GlowBeat(f32),
    GlowHide,
    /// A saved preset, by its place in the list.
    Preset(usize),
    SavePreset,
    Hotkeys,
    StartWithWindows,
    Pause,
    OpenSettings,
    Reset,
    Done,
}

impl Action {
    /// What Shuffle would tick when this is pressed.
    pub fn pick(self) -> Option<(Kind, &'static str)> {
        match self {
            Self::Style(id) => Some((Kind::Lyrics, id)),
            Self::Background(id) if id != "none" => Some((Kind::Wallpaper, id)),
            Self::Clock(id) if id != "none" => Some((Kind::Clock, id)),
            Self::Card(id) if id != "none" => Some((Kind::Art, id)),
            Self::Shape(id) => Some((Kind::Light, id)),
            _ => None,
        }
    }
}

pub(crate) const LYRICS: [(&str, &str); 22] = [
    ("rise", "Rise"),
    ("still", "Still"),
    ("karaoke", "Karaoke"),
    ("stars", "Stars"),
    ("rain", "Rain"),
    ("shards", "Shards"),
    ("code", "Code"),
    ("melt", "Melt"),
    // The rest only draw on the wallpaper.
    ("bold", "Bold"),
    ("outline", "Outline"),
    ("sticker", "Sticker"),
    ("flow", "Flow"),
    ("depth", "Depth"),
    ("orbit", "Orbit"),
    ("tags", "Tags"),
    ("garden", "Garden"),
    ("stack", "Stack"),
    ("lens", "Lens"),
    ("focus", "Focus"),
    ("poster", "Poster"),
    ("messages", "Messages"),
    ("spark", "Spark"),
];
const FLOATING_LYRICS: usize = 8;

pub(crate) const WALLS: [(&str, &str); 13] = [
    // As the full app lists them: none of ours first, then every look.
    ("none", "None"),
    ("art", "Album art"),
    ("cover", "Cover"),
    ("silk", "Silk"),
    ("water", "Water"),
    ("frost", "Frost"),
    ("mosaic", "Mosaic"),
    ("halftone", "Halftone"),
    ("dots", "Dots"),
    ("living", "Living cover"),
    ("aurora", "Aurora"),
    ("ascii", "ASCII cover"),
    ("caustics", "Caustics"),
];
pub(crate) const CARDS: [(&str, &str); 8] = [
    ("tilt", "Tilt"),
    ("print", "Print"),
    ("vinyl", "Vinyl"),
    ("glow", "Glow"),
    ("cassette", "Cassette"),
    ("cd", "CD"),
    ("polaroid", "Polaroid"),
    ("stack", "Stack"),
];
const CARD_PLACES: [(&str, &str); 4] = [
    ("left", "Left"),
    ("right", "Right"),
    ("bottom-left", "Bottom left"),
    ("bottom-right", "Bottom right"),
];
const CLOCK_NAMES: [(&str, &str); 7] = [
    ("none", "Off"),
    ("outline", "Outline"),
    ("solid", "Solid"),
    ("minimal", "Minimal"),
    ("flip", "Flip"),
    ("dial", "Dial"),
    ("ring", "Ring"),
];
const SHAPES: [(&str, &str); 13] = [
    ("ambient", "Ambient"),
    ("still", "Still"),
    ("pulse", "Pulse"),
    ("orbit", "Orbit"),
    ("distortion", "Distortion"),
    ("lava", "Lava lamp"),
    ("comet", "Comet"),
    ("aurora", "Aurora"),
    ("bars", "Bars"),
    ("neon", "Neon"),
    ("tide", "Tide"),
    ("infinity", "Infinity"),
    ("flames", "Flames"),
];
const PARTICLES: [(&str, &str); 10] = [
    ("none", "None"),
    ("dots", "Dots"),
    ("stars", "Stars"),
    ("dust", "Dust"),
    ("embers", "Embers"),
    ("snow", "Snow"),
    ("fireflies", "Fireflies"),
    ("bubbles", "Bubbles"),
    ("rain", "Rain"),
    ("petals", "Petals"),
];
const PLACES: [(&str, &str); 3] = [("top", "Top"), ("middle", "Middle"), ("bottom", "Bottom")];
/// Screens are numbered as Windows lists them, the main one first.
fn screen_name(i: usize) -> String {
    match i {
        0 => "Main".into(),
        _ => format!("Screen {}", i + 1),
    }
}

/// One press on a size's − or +, in per cent.
const SIZE_STEP: i16 = 10;

/// Screens side by side in the picker; more go on further rows.
const PER_ROW: usize = 5;
/// From one row of screens to the next.
const ROW: f32 = 67.0;

/// How much taller the head is for this many screens: none up to five.
pub(crate) fn extra(screens: usize) -> f32 {
    let rows = screens.max(1).div_ceil(PER_ROW);
    ((rows - 1) as f32 * ROW - 40.0).max(0.0)
}

/// One screen as the picker draws it.
pub(crate) struct ScreenView {
    /// Where its left edge is on the desktop, to draw them in order.
    pub left: i32,
    pub wallpaper: String,
    pub wall_on: bool,
    pub lyrics: String,
    pub lyrics_on: bool,
}

pub(crate) struct View<'a> {
    pub tab: Tab,
    pub screens: &'a [ScreenView],
    pub picked: usize,
    /// The picked screen's display id, when it isn't the main one.
    pub screen: Option<&'a str>,
    /// The picked screen's wallpaper looks.
    pub looks: &'a Settings,
    /// Whichever layout the lyrics are being edited in.
    pub lyrics: &'a Settings,
    /// Everything shared by both screens.
    pub all: &'a Settings,
    pub swatch: usize,
    /// The colours in use (the cover's or ours), up to three.
    pub colours: [[u8; 3]; 3],
    /// A colour being dragged on the wheel, not saved yet.
    pub dragging: Option<[u8; 3]>,
    pub accent: [u8; 3],
    /// Saved presets' names.
    pub presets: &'a [String],
    /// This song's lyric timing (positive = earlier).
    pub offset_ms: i64,
}

impl View<'_> {
    /// Floating lyrics exist on the main screen only.
    pub fn floating(&self) -> bool {
        self.picked == 0 && self.all.lyrics_place != "wall"
    }

    /// Why Shuffle can't work here, if it can't.
    fn no_shuffle(&self, kind: Kind) -> Option<&'static str> {
        if kind == Kind::Lyrics && self.floating() {
            Some("Shuffle works with lyrics on the wallpaper.")
        } else {
            None
        }
    }

    /// Whether taps on this section's looks tick them for Shuffle.
    pub fn shuffling(&self, kind: Kind) -> bool {
        self.no_shuffle(kind).is_none() && kind.section(self.all, self.screen).on
    }

    fn chosen(&self, action: Action) -> bool {
        match action {
            Action::Style(id) => {
                if matches!(id, "rise" | "still" | "karaoke") {
                    self.lyrics.lyrics_style == "simple" && self.lyrics.lyrics_motion == id
                } else {
                    self.lyrics.lyrics_style == id
                }
            }
            Action::Clock(id) => self.looks.wall_clock == id,
            Action::Background(id) => self.looks.wall_background == id,
            Action::Card(id) => self.looks.art_card == id,
            // None of the four while it has been dragged somewhere else.
            Action::CardPlace(id) => self.all.card_place == id && self.looks.card_at.is_none(),
            Action::Where(id) => self.lyrics.lyrics_box.is_none() && self.lyrics.lyrics_where == id,
            Action::Shape(id) => self.all.glow_shape == id,
            Action::Particles(id) => self.all.glow_particles == id,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Look {
    Title,
    Screen {
        name: String,
        wall: Option<String>,
        words: Option<String>,
        on: bool,
    },
    /// The small On / Off switch under a screen's picture.
    ScreenSwitch(bool),
    /// The raised box behind a group.
    Box,
    Segment {
        text: &'static str,
        on: bool,
    },
    Tab {
        text: &'static str,
        on: bool,
    },
    Words {
        text: String,
        colour: Colour,
        size: f32,
        weight: u16,
        align: Align,
    },
    Switch(bool),
    Tile {
        name: &'static str,
        picture: String,
        /// A dark sheet of lyric words rather than a full picture.
        words: bool,
        on: bool,
        tick: Option<bool>,
    },
    Chip {
        text: String,
        on: bool,
        tick: Option<bool>,
    },
    Link(&'static str),
    Step(&'static str),
    Toggle {
        text: &'static str,
        on: bool,
    },
    Button {
        text: &'static str,
        main: bool,
    },
    Swatch {
        colour: [u8; 3],
        on: bool,
    },
    Wheel {
        colour: [u8; 3],
    },
    Rule,
}

/// Which part of the panel something sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Zone {
    Head,
    /// Scrolls; its areas count from the top of the scrolling part.
    Body,
    Foot,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    pub zone: Zone,
    pub area: Area,
    pub action: Option<Action>,
    pub look: Look,
}

pub(crate) struct Layout {
    pub items: Vec<Item>,
    /// How tall the scrolling part's contents are.
    pub body: f32,
    /// Where the scrolling part starts (`TOP`, lower with many screens).
    pub top: f32,
    height: f32,
}

impl Layout {
    pub fn max_scroll(&self) -> f32 {
        (self.body - (self.height - self.top - FOOT)).max(0.0)
    }

    /// Where an item is in the panel, with the body scrolled.
    pub fn place(&self, item: &Item, scroll: f32) -> Area {
        let [x, y, w, h] = item.area;
        match item.zone {
            Zone::Head => item.area,
            Zone::Body => [x, self.top + y - scroll, w, h],
            Zone::Foot => [x, self.height - FOOT + y, w, h],
        }
    }

    /// The control under a point in the panel.
    pub fn hit(&self, x: f32, y: f32, scroll: f32) -> Option<usize> {
        let zone = if y < self.top {
            Zone::Head
        } else if y >= self.height - FOOT {
            Zone::Foot
        } else {
            Zone::Body
        };
        self.items.iter().position(|item| {
            let [left, top, w, h] = self.place(item, scroll);
            item.zone == zone
                && item.action.is_some()
                && x >= left
                && x < left + w
                && y >= top
                && y < top + h
        })
    }

    /// The scroll that shows item `index` whole.
    pub fn reveal(&self, index: usize, scroll: f32) -> f32 {
        let Some(item) = self.items.get(index).filter(|i| i.zone == Zone::Body) else {
            return scroll;
        };
        let [_, y, _, h] = item.area;
        let view = self.height - self.top - FOOT;
        scroll
            .max(y + h + 6.0 - view)
            .min(y - 6.0)
            .clamp(0.0, self.max_scroll())
    }
}

/// Lays a tab out from the top down.
struct Column<'a> {
    view: &'a View<'a>,
    items: Vec<Item>,
    y: f32,
}

impl Column<'_> {
    fn put(&mut self, area: Area, action: Option<Action>, look: Look) {
        self.items.push(Item {
            zone: Zone::Body,
            area,
            action,
            look,
        });
    }

    fn words(
        &mut self,
        area: Area,
        text: impl Into<String>,
        colour: Colour,
        size: f32,
        weight: u16,
    ) {
        let look = Look::Words {
            text: text.into(),
            colour,
            size,
            weight,
            align: Align::Left,
        };
        self.put(area, None, look);
    }

    fn note(&mut self, text: &'static str) {
        self.words([PAD, self.y, INNER, 18.0], text, SOFT, 12.0, 400);
        self.y += 30.0;
    }

    fn heading(&mut self, text: &'static str) {
        self.words([PAD, self.y, INNER, 18.0], text, INK, 13.0, 600);
        self.y += 26.0;
    }

    /// A label with − value + at the right.
    fn stepper(&mut self, label: &'static str, value: String, less: Action, more: Action) {
        let y = self.y;
        self.words([PAD, y, 180.0, 28.0], label, INK, 13.0, 400);
        let right = PAD + INNER;
        self.put([right - 112.0, y, 28.0, 28.0], Some(less), Look::Step("−"));
        let look = Look::Words {
            text: value,
            colour: INK,
            size: 13.0,
            weight: 600,
            align: Align::Center,
        };
        self.put([right - 82.0, y, 52.0, 28.0], None, look);
        self.put([right - 28.0, y, 28.0, 28.0], Some(more), Look::Step("+"));
        self.y += 40.0;
    }

    fn switch_card(&mut self, title: &'static str, under: String, on: bool, action: Action) {
        let y = self.y;
        self.put([PAD, y, INNER, 52.0], None, Look::Box);
        self.words([PAD + 12.0, y + 8.0, 280.0, 18.0], title, INK, 13.0, 600);
        self.words([PAD + 12.0, y + 27.0, 280.0, 17.0], under, SOFT, 12.0, 400);
        self.put(
            [PAD + INNER - 46.0, y + 16.0, 34.0, 20.0],
            Some(action),
            Look::Switch(on),
        );
        self.y += 60.0;
    }

    /// The Shuffle switch over a section, with All and None while it is on.
    fn shuffle(&mut self, kind: Kind) {
        if let Some(why) = self.view.no_shuffle(kind) {
            self.note(why);
            return;
        }
        let section = kind.section(self.view.all, self.view.screen);
        let (on, ticked) = (section.on, section.picks.len());
        let under = if on {
            format!("A new {} each song, from the {ticked} ticked", kind.noun())
        } else {
            format!("Change the {} on every new song", kind.noun())
        };
        self.switch_card("Shuffle", under, on, Action::Shuffle(kind));
        if on {
            let y = self.y - 2.0;
            let help = if ticked < 2 {
                "Tick at least two, or nothing changes"
            } else {
                "Tap a look to tick or untick it"
            };
            self.words([PAD, y, 250.0, 20.0], help, SOFT, 12.0, 400);
            let right = PAD + INNER;
            self.put(
                [right - 72.0, y, 30.0, 20.0],
                Some(Action::All(kind)),
                Look::Link("All"),
            );
            self.put(
                [right - 36.0, y, 36.0, 20.0],
                Some(Action::Nothing(kind)),
                Look::Link("None"),
            );
            self.y += 28.0;
        }
    }

    fn tick(&self, action: Action) -> Option<bool> {
        let (kind, id) = action.pick()?;
        self.view.shuffling(kind).then(|| {
            kind.section(self.view.all, self.view.screen)
                .picks
                .iter()
                .any(|p| p == id)
        })
    }

    /// Four pictures to a row.
    fn tiles(
        &mut self,
        list: &[(&'static str, &'static str)],
        action: fn(&'static str) -> Action,
        picture: &str,
        words: bool,
    ) {
        const GAP: f32 = 8.0;
        let w = (INNER - 3.0 * GAP) / 4.0;
        let h = (w * 0.6).round() + 19.0;
        for (i, &(id, name)) in list.iter().enumerate() {
            let x = PAD + (i % 4) as f32 * (w + GAP);
            let y = self.y + (i / 4) as f32 * (h + 10.0);
            let act = action(id);
            let look = Look::Tile {
                name,
                picture: format!("{picture}{id}"),
                words,
                on: self.view.chosen(act),
                tick: self.tick(act),
            };
            self.put([x, y, w, h], Some(act), look);
        }
        self.y += list.len().div_ceil(4) as f32 * (h + 10.0) + 4.0;
    }

    /// Words in boxes, as many to a row as fit.
    fn chips(&mut self, list: &[(&'static str, &'static str)], action: fn(&'static str) -> Action) {
        let list: Vec<_> = list.iter().map(|&(id, name)| (action(id), name)).collect();
        self.flow(&list);
    }

    fn flow(&mut self, list: &[(Action, &str)]) {
        let (mut x, mut y) = (PAD, self.y);
        for &(act, name) in list {
            let tick = self.tick(act);
            let ticked = if tick == Some(true) { 14.0 } else { 0.0 };
            let w = (name.chars().count() as f32 * 6.8 + 24.0 + ticked)
                .round()
                .min(INNER);
            if x + w > PAD + INNER {
                x = PAD;
                y += 34.0;
            }
            let look = Look::Chip {
                text: name.into(),
                on: tick.is_none() && self.view.chosen(act),
                tick,
            };
            self.put([x, y, w, 28.0], Some(act), look);
            x += w + 6.0;
        }
        self.y = y + 28.0 + 14.0;
    }

    fn segments(&mut self, choices: [(&'static str, Action, bool); 2], y: f32, zone: Zone) {
        let box_area = [PAD, y, INNER, 32.0];
        self.items.push(Item {
            zone,
            area: box_area,
            action: None,
            look: Look::Box,
        });
        let w = (INNER - 8.0) / 2.0;
        for (i, (text, action, on)) in choices.into_iter().enumerate() {
            self.items.push(Item {
                zone,
                area: [PAD + 3.0 + i as f32 * (w + 2.0), y + 3.0, w, 26.0],
                action: Some(action),
                look: Look::Segment { text, on },
            });
        }
    }

    fn lyrics(&mut self) {
        let view = self.view;
        self.stepper(
            "Text size",
            format!("{:.0}%", view.lyrics.lyrics_size),
            Action::Size(-5.0),
            Action::Size(5.0),
        );
        self.shuffle(Kind::Lyrics);
        let list = if view.floating() {
            &LYRICS[..FLOATING_LYRICS]
        } else {
            &LYRICS[..]
        };
        self.tiles(list, Action::Style, "l:", true);
        self.heading("Where");
        self.chips(&PLACES, Action::Where);
        self.y -= 8.0;
        self.note("Or drag the box on your screen.");
        self.heading("Timing of this song");
        let seconds = view.offset_ms as f32 / 1000.0;
        let shown = match view.offset_ms {
            0 => "In time".to_string(),
            ms if ms > 0 => format!("{seconds:.2} s sooner"),
            _ => format!("{:.2} s later", -seconds),
        };
        self.words([PAD, self.y, INNER, 18.0], shown, SOFT, 12.0, 400);
        self.y += 24.0;
        self.flow(&[
            (Action::Timing(500), "0.5 s earlier"),
            (Action::Timing(-500), "0.5 s later"),
            (Action::Timing(0), "Sync"),
        ]);
        self.switch_card(
            "Explicit words",
            "Hide them with ✱".into(),
            view.all.hide_explicit,
            Action::Explicit,
        );
    }

    fn wallpaper(&mut self) {
        self.shuffle(Kind::Wallpaper);
        self.tiles(&WALLS, Action::Background, "w:", false);
        if self.view.looks.wall_background == "none" {
            self.note("Your own Windows wallpaper shows.");
        }
    }

    fn clock(&mut self) {
        self.shuffle(Kind::Clock);
        self.heading("Clock");
        self.chips(&CLOCK_NAMES, Action::Clock);
        let looks = self.view.looks;
        if looks.wall_clock != "none" {
            self.size(
                looks.clock_size,
                Action::ClockSize(-SIZE_STEP),
                Action::ClockSize(SIZE_STEP),
            );
            self.note("Drag it on your screen, or pull a corner.");
            if looks.clock_at.is_some() || looks.clock_size.is_some() {
                self.flow(&[(Action::ClockBack, "Put the clock back")]);
            }
        }
    }

    /// The size of the clock or the card on this screen.
    fn size(&mut self, now: Option<u16>, less: Action, more: Action) {
        let value = format!("{}%", now.unwrap_or(native_ui::USUAL_SIZE));
        self.stepper("Size", value, less, more);
    }

    fn glow(&mut self) {
        let view = self.view;
        if view.screens.len() > 1 {
            self.note("The glow is the same on every screen.");
        }
        self.shuffle(Kind::Light);
        self.heading("Shape");
        self.chips(&SHAPES, Action::Shape);
        self.heading("Particles");
        self.chips(&PARTICLES, Action::Particles);
        self.stepper(
            "Particle size",
            format!("{:.0}%", view.all.particle_size),
            Action::ParticleSize(-25.0),
            Action::ParticleSize(25.0),
        );
        self.stepper(
            "How many",
            format!("{:.0}%", view.all.particle_amount),
            Action::ParticleAmount(-10.0),
            Action::ParticleAmount(10.0),
        );
        self.stepper(
            "Glow width",
            format!("{:.0}", view.all.glow_size),
            Action::GlowSize(-8.0),
            Action::GlowSize(8.0),
        );
        self.stepper(
            "Brightness",
            format!("{:.0}%", view.all.glow_brightness),
            Action::GlowBrightness(-10.0),
            Action::GlowBrightness(10.0),
        );
        self.stepper(
            "Beat",
            format!("{:.0}%", view.all.glow_beat),
            Action::GlowBeat(-10.0),
            Action::GlowBeat(10.0),
        );
        self.switch_card(
            "Full-screen games",
            "Hide the glow over games and videos".into(),
            view.all.glow_hide_fullscreen,
            Action::GlowHide,
        );
    }

    fn more(&mut self) {
        let view = self.view;
        self.heading("Presets");
        let mut saved: Vec<(Action, &str)> = view
            .presets
            .iter()
            .enumerate()
            .map(|(i, name)| (Action::Preset(i), name.as_str()))
            .collect();
        saved.push((Action::SavePreset, "+ Save this look"));
        self.flow(&saved);
        self.y -= 8.0;
        self.note("Update or delete them in Settings.");
        self.switch_card(
            "Global shortcuts",
            "Change the keys in Settings".into(),
            view.all.hotkeys,
            Action::Hotkeys,
        );
        self.switch_card(
            "Start with Windows",
            "Lite waits in the tray".into(),
            view.all.start_with_windows,
            Action::StartWithWindows,
        );
        self.flow(&[
            (Action::Pause, "Pause for 1 hour"),
            (Action::OpenSettings, "Open Settings"),
        ]);
    }

    fn art(&mut self) {
        let view = self.view;
        let on = view.looks.art_card != "none";
        self.switch_card(
            "Album art card",
            "The cover, beside the lyrics".into(),
            on,
            Action::CardOn,
        );
        self.shuffle(Kind::Art);
        self.tiles(&CARDS, Action::Card, "c:", false);
        let looks = view.looks;
        if on {
            self.size(
                looks.card_size,
                Action::CardSize(-SIZE_STEP),
                Action::CardSize(SIZE_STEP),
            );
        }
        self.heading("Where it sits");
        self.chips(&CARD_PLACES, Action::CardPlace);
        self.note("Or drag it on your screen, or pull a corner.");
        if on && (looks.card_at.is_some() || looks.card_size.is_some()) {
            self.flow(&[(Action::CardBack, "Put the album art back")]);
        }
    }

    fn colours(&mut self) {
        let view = self.view;
        let mine = view.all.colour_mode == "mine";
        self.segments(
            [
                ("From the album", Action::ColourMode("album"), !mine),
                ("My colours", Action::ColourMode("mine"), mine),
            ],
            self.y,
            Zone::Body,
        );
        self.y += 46.0;
        let mut colours = view.colours;
        if let Some(dragged) = view.dragging {
            colours[view.swatch.min(2)] = dragged;
        }
        for (i, colour) in colours.into_iter().enumerate() {
            let look = Look::Swatch {
                colour,
                on: mine && i == view.swatch,
            };
            let x = PAD + 70.0 + i as f32 * 76.0;
            self.put([x, self.y, 48.0, 48.0], Some(Action::Swatch(i)), look);
        }
        self.y += 66.0;
        let look = Look::Wheel {
            colour: colours[view.swatch.min(2)],
        };
        self.put(
            [PAD + (INNER - 132.0) / 2.0, self.y, 132.0, 132.0],
            Some(Action::Wheel),
            look,
        );
        self.y += 148.0;
        self.note("Used by the glow, lyrics and wallpaper effects.");
        self.y -= 12.0;
        self.note("Pictures made from the cover keep its own colours.");
    }
}

/// Everything in a panel `height` units tall.
pub(crate) fn layout(view: &View, height: f32) -> Layout {
    let mut items = Vec::new();
    let mut head = |area, action, look| {
        items.push(Item {
            zone: Zone::Head,
            area,
            action,
            look,
        });
    };
    head([PAD, 8.0, 200.0, 26.0], None, Look::Title);

    // The screens, drawn in the order they sit on the desk, as many rows as
    // they need.
    let count = view.screens.len();
    let extra = extra(count);
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&i| view.screens[i].left);
    let gap = 8.0;
    let width = |i: usize| -> f32 {
        match (count, i) {
            (1, _) => 176.0,
            (2, 0) => 136.0,
            (2, _) => 108.0,
            (3, 0) => 124.0,
            (3, _) => 96.0,
            (4, _) => 82.0,
            _ => 67.0,
        }
    };
    for (row, screens) in order.chunks(PER_ROW).enumerate() {
        let total: f32 =
            screens.iter().map(|&i| width(i)).sum::<f32>() + gap * (screens.len() as f32 - 1.0);
        let mut x = (WIDTH - total) / 2.0;
        // With more than one screen each has its own switch under it, so the
        // pictures stand higher and are a little smaller.
        let floor: f32 = match count {
            1 => 141.0,
            n if n <= PER_ROW => 118.0,
            _ => 78.0 + row as f32 * ROW,
        };
        for &i in screens {
            let screen = &view.screens[i];
            let w = width(i);
            let h = (w * 9.0 / 16.0).round();
            let look = Look::Screen {
                name: screen_name(i),
                wall: screen.wall_on.then(|| format!("w:{}", screen.wallpaper)),
                words: screen.lyrics_on.then(|| format!("l:{}", screen.lyrics)),
                on: i == view.picked,
            };
            head([x, floor - h, w, h], Some(Action::Screen(i)), look);
            if count > 1 {
                let area = [x + (w - 46.0) / 2.0, floor + 4.0, 46.0, 19.0];
                let look = Look::ScreenSwitch(screen.wall_on);
                head(area, Some(Action::ScreenSwitch(i)), look);
            }
            x += w + gap;
        }
    }

    let mut column = Column {
        view,
        items,
        y: 14.0,
    };
    if view.picked > 0 {
        let look = Look::Words {
            text: "This screen has wallpaper lyrics only.".into(),
            colour: SOFT,
            size: 12.0,
            weight: 400,
            align: Align::Center,
        };
        column.items.push(Item {
            zone: Zone::Head,
            area: [PAD, 150.0 + extra, INNER, 32.0],
            action: None,
            look,
        });
    } else {
        let floating = view.floating();
        column.segments(
            [
                ("On the wallpaper", Action::Place("wall"), !floating),
                ("Floating over apps", Action::Place("float"), floating),
            ],
            150.0 + extra,
            Zone::Head,
        );
    }
    let letters: usize = TABS.iter().map(|(_, text)| text.len()).sum();
    let spare = ((WIDTH - 24.0 - letters as f32 * 6.6) / TABS.len() as f32).floor();
    let mut left = 12.0;
    for (tab, text) in TABS {
        let w = (text.len() as f32 * 6.6 + spare).floor();
        let x = left;
        left += w;
        column.items.push(Item {
            zone: Zone::Head,
            area: [x, 192.0 + extra, w, TOP - 192.0],
            action: Some(Action::Tab(tab)),
            look: Look::Tab {
                text,
                on: tab == view.tab,
            },
        });
    }

    match view.tab {
        Tab::Lyrics => column.lyrics(),
        Tab::Wallpaper => column.wallpaper(),
        Tab::Clock => column.clock(),
        Tab::Glow => column.glow(),
        Tab::Art => column.art(),
        Tab::Colours => column.colours(),
        Tab::More => column.more(),
    }
    let body = column.y;
    let mut items = column.items;

    let mut foot = |area, action, look| {
        items.push(Item {
            zone: Zone::Foot,
            area,
            action,
            look,
        });
    };
    foot([0.0, 0.0, WIDTH, 1.0], None, Look::Rule);
    let w = (INNER - 12.0) / 3.0;
    for (i, (text, action, on)) in [
        ("Lyrics", Action::Lyrics, view.looks.lyrics_on),
        ("Wallpaper", Action::Wallpaper, view.looks.wall_on),
        ("Glow", Action::Glow, view.all.glow_on),
    ]
    .into_iter()
    .enumerate()
    {
        let area = [PAD + i as f32 * (w + 6.0), 11.0, w, 30.0];
        foot(area, Some(action), Look::Toggle { text, on });
    }
    let right = PAD + INNER;
    foot(
        [right - 152.0, 50.0, 70.0, 28.0],
        Some(Action::Reset),
        Look::Button {
            text: "Reset",
            main: false,
        },
    );
    foot(
        [right - 74.0, 50.0, 74.0, 28.0],
        Some(Action::Done),
        Look::Button {
            text: "Done",
            main: true,
        },
    );
    Layout {
        items,
        body,
        top: TOP + extra,
        height,
    }
}

/// The colour for buttons and rings: the cover's, light enough to read on.
pub(crate) fn accent(colour: Option<[u8; 3]>) -> [u8; 3] {
    let Some(mut c) = colour else {
        return DEFAULT_ACCENT;
    };
    let light =
        |c: [u8; 3]| 0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2]);
    // Towards white until dark text reads on it.
    while light(c) < 165.0 {
        c = c.map(|v| v + ((255 - v) / 6).max(1).min(255 - v));
    }
    c
}

/// The colour at a point of the wheel: hue by angle (clockwise from the top),
/// strength by distance from the middle. `x` and `y` are -1..1 from it.
pub(crate) fn wheel_colour(x: f32, y: f32) -> [u8; 3] {
    let hue = (x.atan2(-y).to_degrees() + 360.0) % 360.0;
    let strength = x.hypot(y).min(1.0);
    let channel = |n: f32| {
        let k = (n + hue / 60.0) % 6.0;
        let v = 1.0 - strength * k.min(4.0 - k).clamp(0.0, 1.0);
        (v * 255.0).round() as u8
    };
    [channel(5.0), channel(3.0), channel(1.0)]
}

/// Where a colour sits on the wheel, -1..1 from the middle.
pub(crate) fn wheel_point([r, g, b]: [u8; 3]) -> (f32, f32) {
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    if chroma <= 0.0 {
        return (0.0, 0.0);
    }
    let sixth = if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    let angle = (sixth * 60.0).to_radians();
    let strength = chroma / max;
    (angle.sin() * strength, -angle.cos() * strength)
}

/// The wheel as a picture, see-through outside the circle.
pub(crate) fn wheel_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let half = size as f32 / 2.0;
    for py in 0..size {
        for px in 0..size {
            let x = (px as f32 + 0.5 - half) / half;
            let y = (py as f32 + 0.5 - half) / half;
            let edge = ((1.0 - x.hypot(y)) * half).clamp(0.0, 1.0);
            let [r, g, b] = wheel_colour(x, y);
            out.extend([r, g, b, (edge * 255.0) as u8]);
        }
    }
    out
}

/// The drawing list for a layout. `focus` shows the keyboard's place.
pub(crate) fn draw(
    view: &View,
    layout: &Layout,
    scroll: f32,
    hover: Option<usize>,
    focus: Option<usize>,
) -> Vec<Draw> {
    let height = layout.height;
    let accent = {
        let [r, g, b] = view.accent;
        [r, g, b, 255]
    };
    let mut out = Vec::new();
    let panel = [0.0, 0.0, WIDTH, height];
    out.push(flat(panel, 0.0, BACK));
    let paint = |index: usize, item: &Item, out: &mut Vec<Draw>| {
        let area = layout.place(item, scroll);
        let over = hover == Some(index) && item.action.is_some();
        draw_item(out, item, area, over, accent);
        if focus == Some(index) && item.action.is_some() {
            let [x, y, w, h] = area;
            out.push(ring([x - 2.0, y - 2.0, w + 4.0, h + 4.0], 8.0, INK, 1.5));
        }
    };
    out.push(Draw::Clip([
        0.0,
        layout.top,
        WIDTH,
        (height - layout.top - FOOT).max(0.0),
    ]));
    for (i, item) in layout.items.iter().enumerate() {
        let [_, y, _, h] = layout.place(item, scroll);
        if item.zone == Zone::Body && y + h > layout.top && y < height - FOOT {
            paint(i, item, &mut out);
        }
    }
    out.push(Draw::Unclip);
    out.push(flat([0.0, layout.top - 1.0, WIDTH, 1.0], 0.0, LINE));
    for (i, item) in layout.items.iter().enumerate() {
        if item.zone != Zone::Body {
            paint(i, item, &mut out);
        }
    }
    // Where the list continues.
    let max = layout.max_scroll();
    if max > 0.0 {
        let view = height - layout.top - FOOT;
        let bar = (view * view / layout.body).max(30.0);
        let y = layout.top + (view - bar) * (scroll / max);
        out.push(flat([WIDTH - 6.0, y, 3.0, bar], 1.5, LINE));
    }
    out.push(ring(panel, 16.0, LINE, 1.0));
    out
}

fn flat(area: Area, radius: f32, fill: Colour) -> Draw {
    Draw::Box {
        area,
        radius,
        fill: Some(fill),
        stroke: None,
    }
}

fn ring(area: Area, radius: f32, colour: Colour, width: f32) -> Draw {
    Draw::Box {
        area,
        radius,
        fill: None,
        stroke: Some((colour, width)),
    }
}

fn text(area: Area, text: &str, colour: Colour, size: f32, weight: u16, align: Align) -> Draw {
    Draw::Text {
        area,
        text: text.into(),
        face: Face::Body,
        size,
        weight,
        colour,
        align,
    }
}

fn draw_item(out: &mut Vec<Draw>, item: &Item, area: Area, over: bool, accent: Colour) {
    let [x, y, w, h] = area;
    let lift = |colour: Colour| if over { LIFT } else { colour };
    match &item.look {
        Look::Title => {
            out.push(Draw::Text {
                area,
                text: "Quick look".into(),
                face: Face::Title,
                size: 18.0,
                weight: 650,
                colour: INK,
                align: Align::Left,
            });
            // The grip.
            for column in 0..3 {
                for row in 0..2 {
                    let dot = [
                        WIDTH - PAD - 13.0 + column as f32 * 5.0,
                        y + 10.0 + row as f32 * 5.0,
                        2.5,
                        2.5,
                    ];
                    out.push(flat(dot, 1.25, FAINT));
                }
            }
        }
        Look::Screen {
            name,
            wall,
            words,
            on,
        } => {
            out.push(flat(area, 8.0, [0, 0, 0, 255]));
            let inside = [x + 2.0, y + 2.0, w - 4.0, h - 4.0];
            if let Some(key) = wall {
                out.push(Draw::Picture {
                    area: inside,
                    radius: 6.0,
                    key: key.clone(),
                });
            }
            if let Some(key) = words {
                out.push(Draw::Picture {
                    area: [x + w * 0.09, y + h * 0.09, w * 0.82, h * 0.82],
                    radius: 0.0,
                    key: key.clone(),
                });
            }
            let label = [x + 7.0, y + h - 20.0, w - 14.0, 16.0];
            let shadow = [label[0] + 0.8, label[1] + 0.8, label[2], label[3]];
            out.push(text(shadow, name, [0, 0, 0, 230], 11.0, 600, Align::Left));
            out.push(text(label, name, INK, 11.0, 600, Align::Left));
            let edge = if *on {
                accent
            } else if over {
                SOFT
            } else {
                LINE
            };
            out.push(ring(area, 8.0, edge, 2.0));
        }
        Look::ScreenSwitch(on) => {
            // Glowtune's pill: the knob on the right when on, the left when off.
            let fill = if *on { accent } else { lift(RAISED) };
            out.push(flat(area, h / 2.0, fill));
            if over {
                out.push(ring(area, h / 2.0, SOFT, 1.0));
            }
            let knob = if *on { x + w - 15.0 } else { x + 4.0 };
            let colour = if *on { ON_ACCENT } else { SOFT };
            out.push(flat([knob, y + 4.0, 11.0, 11.0], 5.5, colour));
            let words = if *on { x + 5.0 } else { x + 17.0 };
            let label = if *on { "On" } else { "Off" };
            out.push(text(
                [words, y, w - 22.0, h],
                label,
                colour,
                11.0,
                600,
                Align::Center,
            ));
        }
        Look::Box => out.push(flat(area, 10.0, RAISED)),
        Look::Segment { text: words, on } => {
            if *on {
                out.push(flat(area, 7.0, LIFT));
            }
            let colour = if *on || over { INK } else { SOFT };
            let weight = if *on { 600 } else { 400 };
            out.push(text(area, words, colour, 13.0, weight, Align::Center));
        }
        Look::Tab { text: words, on } => {
            let colour = if *on || over { INK } else { SOFT };
            let weight = if *on { 600 } else { 400 };
            out.push(text(area, words, colour, 12.5, weight, Align::Center));
            if *on {
                out.push(flat([x + 5.0, y + h - 3.0, w - 10.0, 2.0], 1.0, accent));
            }
        }
        Look::Words {
            text: words,
            colour,
            size,
            weight,
            align,
        } => out.push(text(area, words, *colour, *size, *weight, *align)),
        Look::Switch(on) => {
            let track = if *on { accent } else { [0x5b, 0x52, 0x66, 255] };
            out.push(flat(area, 10.0, track));
            let knob = if *on { x + 17.0 } else { x + 3.0 };
            out.push(flat([knob, y + 3.0, 14.0, 14.0], 7.0, [255; 4]));
        }
        Look::Tile {
            name,
            picture,
            words,
            on,
            tick,
        } => {
            let pic = [x, y, w, h - 19.0];
            out.push(flat(pic, 8.0, if *words { DARK } else { RAISED }));
            out.push(Draw::Picture {
                area: pic,
                radius: 8.0,
                key: picture.clone(),
            });
            let strong = match tick {
                Some(ticked) => *ticked,
                None => *on,
            };
            if strong {
                out.push(ring(
                    [pic[0] - 1.0, pic[1] - 1.0, pic[2] + 2.0, pic[3] + 2.0],
                    9.0,
                    accent,
                    2.0,
                ));
            } else {
                out.push(ring(pic, 8.0, if over { SOFT } else { LINE }, 1.0));
            }
            if *tick == Some(true) {
                let badge = [x + w - 20.0, y + 4.0, 16.0, 16.0];
                out.push(flat(badge, 8.0, accent));
                out.push(Draw::Line {
                    from: (badge[0] + 4.5, badge[1] + 8.5),
                    to: (badge[0] + 7.0, badge[1] + 11.0),
                    width: 1.8,
                    colour: ON_ACCENT,
                });
                out.push(Draw::Line {
                    from: (badge[0] + 7.0, badge[1] + 11.0),
                    to: (badge[0] + 11.5, badge[1] + 5.5),
                    width: 1.8,
                    colour: ON_ACCENT,
                });
            }
            let colour = if *on { INK } else { SOFT };
            let weight = if *on { 600 } else { 400 };
            out.push(text(
                [x, y + h - 17.0, w, 16.0],
                name,
                colour,
                11.5,
                weight,
                Align::Left,
            ));
        }
        Look::Chip {
            text: words,
            on,
            tick,
        } => {
            let filled = *on || *tick == Some(true);
            out.push(flat(area, 8.0, if filled { accent } else { lift(RAISED) }));
            let colour = if filled { ON_ACCENT } else { INK };
            let weight = if filled { 600 } else { 400 };
            let label = if *tick == Some(true) {
                format!("✓ {words}")
            } else {
                words.clone()
            };
            out.push(text(area, &label, colour, 12.5, weight, Align::Center));
        }
        Look::Link(words) => {
            let colour = if over { INK } else { SOFT };
            out.push(text(area, words, colour, 12.0, 600, Align::Right));
        }
        Look::Step(sign) => {
            out.push(flat(area, 8.0, lift(RAISED)));
            out.push(text(area, sign, INK, 15.0, 600, Align::Center));
        }
        Look::Toggle { text: words, on } => {
            out.push(flat(area, 8.0, if *on || over { LIFT } else { RAISED }));
            let colour = if *on { INK } else { FAINT };
            out.push(text(area, words, colour, 13.0, 600, Align::Center));
            if *on {
                out.push(flat([x + 8.0, y + h - 2.0, w - 16.0, 2.0], 1.0, accent));
            }
        }
        Look::Button { text: words, main } => {
            let fill = if *main { accent } else { lift(RAISED) };
            out.push(flat(area, 8.0, fill));
            if *main && over {
                out.push(ring(area, 8.0, INK, 1.0));
            }
            let colour = if *main { ON_ACCENT } else { INK };
            out.push(text(area, words, colour, 13.0, 600, Align::Center));
        }
        Look::Swatch { colour, on } => {
            let [r, g, b] = *colour;
            out.push(flat(area, w / 2.0, [r, g, b, 255]));
            let edge = if *on {
                INK
            } else if over {
                SOFT
            } else {
                LIFT
            };
            out.push(ring(area, w / 2.0, edge, 3.0));
        }
        Look::Wheel { colour } => {
            out.push(Draw::Picture {
                area,
                radius: 0.0,
                key: "wheel".into(),
            });
            let (dx, dy) = wheel_point(*colour);
            let dot = [
                x + w / 2.0 * (1.0 + dx) - 7.0,
                y + h / 2.0 * (1.0 + dy) - 7.0,
                14.0,
                14.0,
            ];
            out.push(ring(dot, 7.0, GROUND, 3.0));
            out.push(ring(dot, 7.0, [255; 4], 1.5));
        }
        Look::Rule => out.push(flat(area, 0.0, LINE)),
    }
}

// Every lyric and wallpaper look has a control.
const _: () = {
    assert!(LYRICS.len() == WALL_STYLES.len() + 2);
    assert!(WALLS.len() == BACKGROUNDS.len());
    assert!(CARDS.len() + 1 == ART_CARDS.len());
    assert!(CLOCK_NAMES.len() == CLOCKS.len());
    assert!(SHAPES.len() == GLOW_SHAPES.len());
};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn screens(count: usize) -> Vec<ScreenView> {
        (0..count)
            .map(|i| ScreenView {
                left: if i == 0 { 0 } else { -1920 * i as i32 },
                wallpaper: "silk".into(),
                wall_on: true,
                lyrics: "spark".into(),
                lyrics_on: true,
            })
            .collect()
    }

    pub(crate) fn view<'a>(
        tab: Tab,
        screens: &'a [ScreenView],
        picked: usize,
        all: &'a Settings,
    ) -> View<'a> {
        View {
            tab,
            screens,
            picked,
            screen: (picked > 0).then_some("side"),
            looks: all,
            lyrics: all,
            all,
            swatch: 0,
            colours: [[0xe9, 0xb6, 0xdd], [0x6f, 0xb8, 0xff], [0xff, 0xb8, 0x6b]],
            dragging: None,
            accent: DEFAULT_ACCENT,
            presets: &[],
            offset_ms: 0,
        }
    }

    fn actions(layout: &Layout) -> Vec<Action> {
        layout.items.iter().filter_map(|i| i.action).collect()
    }

    fn all_on(settings: &mut Settings) {
        for kind in [
            Kind::Lyrics,
            Kind::Wallpaper,
            Kind::Clock,
            Kind::Light,
            Kind::Art,
        ] {
            for screen in [None, Some("side")] {
                let section = kind.section_mut(settings, screen);
                section.on = true;
                section.picks = kind.all();
            }
        }
    }

    /// Nothing sits on anything else, on any tab, however it is set.
    #[test]
    fn controls_never_overlap() {
        let mut settings = Settings {
            lyrics_place: "wall".into(),
            ..Settings::default()
        };
        for (shuffle, dressed) in [(false, false), (true, false), (false, true), (true, true)] {
            if shuffle {
                all_on(&mut settings);
            }
            // With a clock and a card on, and moved, there are more controls.
            if dressed {
                settings.wall_clock = "flip".into();
                settings.art_card = "vinyl".into();
                settings.clock_at = Some([100, 100]);
                settings.card_size = Some(150);
            }
            for place in ["wall", "float"] {
                settings.lyrics_place = place.into();
                for count in 1..=16 {
                    let screens = screens(count);
                    for picked in [0, count / 2, count - 1] {
                        for (tab, _) in TABS {
                            let view = view(tab, &screens, picked, &settings);
                            let layout = layout(&view, HEIGHT + extra(count));
                            check(&layout);
                        }
                    }
                }
            }
        }
    }

    fn check(layout: &Layout) {
        let controls: Vec<_> = layout.items.iter().filter(|i| i.action.is_some()).collect();
        for (n, a) in controls.iter().enumerate() {
            let [x, y, w, h] = a.area;
            assert!(x >= 0.0 && x + w <= WIDTH, "{a:?} leaves the panel");
            if a.zone == Zone::Body {
                assert!(y >= 0.0 && y + h <= layout.body, "{a:?} can't be reached");
            }
            for b in controls[n + 1..].iter().filter(|b| b.zone == a.zone) {
                let [bx, by, bw, bh] = b.area;
                let apart = x + w <= bx || bx + bw <= x || y + h <= by || by + bh <= y;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }

    /// However many screens there are, each can be picked and switched, and
    /// the head stays clear of the title and the tabs.
    #[test]
    fn every_screen_has_its_picture_and_switch() {
        let settings = Settings {
            lyrics_place: "wall".into(),
            ..Settings::default()
        };
        for count in 1..=16 {
            let screens = screens(count);
            let view = view(Tab::Lyrics, &screens, 0, &settings);
            let layout = layout(&view, HEIGHT + extra(count));
            for i in 0..count {
                let found = actions(&layout);
                assert!(found.contains(&Action::Screen(i)), "{count}: screen {i}");
                assert_eq!(found.contains(&Action::ScreenSwitch(i)), count > 1);
            }
            for item in layout.items.iter().filter(|i| i.zone == Zone::Head) {
                let [x, y, w, h] = item.area;
                if matches!(
                    item.action,
                    Some(Action::Screen(_) | Action::ScreenSwitch(_))
                ) {
                    assert!(x >= 0.0 && x + w <= WIDTH, "{count}: {item:?}");
                    assert!(
                        y >= 34.0 && y + h <= 150.0 + extra(count),
                        "{count}: {item:?}"
                    );
                    let hit = layout.hit(x + w / 2.0, y + h / 2.0, 0.0);
                    assert_eq!(hit.map(|n| layout.items[n].action), Some(item.action));
                }
            }
        }
        assert_eq!((extra(1), extra(5)), (0.0, 0.0));
        assert!(extra(10) > 0.0 && extra(11) > extra(10));
    }

    #[test]
    fn every_look_can_be_reached() {
        let settings = Settings {
            lyrics_place: "wall".into(),
            ..Settings::default()
        };
        let screens = screens(2);
        let on = |tab| actions(&layout(&view(tab, &screens, 0, &settings), HEIGHT));
        for style in crate::settings::WALL_STYLES {
            assert!(
                style == "simple" || on(Tab::Lyrics).contains(&Action::Style(style)),
                "{style} is missing"
            );
        }
        for background in BACKGROUNDS {
            assert!(on(Tab::Wallpaper).contains(&Action::Background(background)));
        }
        for card in &ART_CARDS[1..] {
            assert!(on(Tab::Art).contains(&Action::Card(card)));
        }
        for clock in CLOCKS {
            assert!(on(Tab::Clock).contains(&Action::Clock(clock)));
        }
        for shape in GLOW_SHAPES {
            assert!(on(Tab::Glow).contains(&Action::Shape(shape)));
        }
    }

    #[test]
    fn a_clock_and_card_that_are_on_can_be_sized_and_put_back() {
        let mut settings = Settings {
            wall_clock: "dial".into(),
            art_card: "cd".into(),
            ..Settings::default()
        };
        let screens = screens(1);
        let found =
            |settings: &Settings, tab| actions(&layout(&view(tab, &screens, 0, settings), HEIGHT));
        let clock = found(&settings, Tab::Clock);
        assert!(clock.contains(&Action::ClockSize(10)));
        assert!(clock.contains(&Action::ClockSize(-10)));
        assert!(!clock.contains(&Action::ClockBack));
        assert!(found(&settings, Tab::Art).contains(&Action::CardSize(10)));
        assert!(!found(&settings, Tab::Art).contains(&Action::CardBack));
        settings.clock_size = Some(150);
        settings.card_at = Some([1, 1]);
        assert!(found(&settings, Tab::Clock).contains(&Action::ClockBack));
        assert!(found(&settings, Tab::Art).contains(&Action::CardBack));
    }

    /// "None" sits among the wallpapers but is never ticked for Shuffle:
    /// pressing it picks it.
    #[test]
    fn none_is_picked_even_while_shuffle_is_on() {
        let mut settings = Settings::default();
        all_on(&mut settings);
        let screens = screens(1);
        let view = view(Tab::Wallpaper, &screens, 0, &settings);
        assert!(view.shuffling(Kind::Wallpaper));
        assert_eq!(Action::Background("none").pick(), None);
        let layout = layout(&view, HEIGHT);
        let tick = |id| {
            layout.items.iter().find_map(|i| match i.look {
                Look::Tile { tick, .. } if i.action == Some(Action::Background(id)) => Some(tick),
                _ => None,
            })
        };
        assert_eq!(tick("none"), Some(None));
        assert_eq!(tick("silk"), Some(Some(true)));
    }

    #[test]
    fn floating_and_other_screens_offer_only_what_works() {
        let mut settings = Settings::default();
        all_on(&mut settings);
        settings.lyrics_place = "float".into();
        let screens = screens(2);
        let floating = view(Tab::Lyrics, &screens, 0, &settings);
        assert!(!floating.shuffling(Kind::Lyrics));
        assert!(floating.shuffling(Kind::Wallpaper));
        assert!(!actions(&layout(&floating, HEIGHT)).contains(&Action::Style("bold")));
        // Another screen shuffles by its own switches; the glow's are shared.
        let mut own = settings.clone();
        own.screen_shuffle.clear();
        let other = view(Tab::Wallpaper, &screens, 1, &own);
        assert!(!other.shuffling(Kind::Wallpaper));
        assert!(other.shuffling(Kind::Light));
        let found = actions(&layout(&other, HEIGHT));
        assert!(!found.iter().any(|a| matches!(a, Action::Place(_))));
        assert!(found.contains(&Action::Shuffle(Kind::Wallpaper)));
        assert!(view(Tab::Wallpaper, &screens, 1, &settings).shuffling(Kind::Wallpaper));
    }

    #[test]
    fn scrolling_reaches_the_last_control_and_keys_show_it() {
        let settings = Settings {
            lyrics_place: "wall".into(),
            ..Settings::default()
        };
        let screens = screens(2);
        // A short screen.
        let view = view(Tab::Lyrics, &screens, 0, &settings);
        let layout = layout(&view, 540.0);
        let last = layout
            .items
            .iter()
            .rposition(|i| i.zone == Zone::Body && i.action.is_some())
            .expect("tiles");
        let scroll = layout.reveal(last, 0.0);
        let [x, y, w, h] = layout.place(&layout.items[last], scroll);
        assert!(y >= TOP && y + h <= 540.0 - FOOT);
        assert_eq!(layout.hit(x + w / 2.0, y + h / 2.0, scroll), Some(last));
        // Under the foot, the foot's own buttons answer.
        let done = layout.hit(WIDTH - 40.0, 540.0 - FOOT + 60.0, scroll);
        assert_eq!(
            done.and_then(|i| layout.items[i].action),
            Some(Action::Done)
        );
    }

    #[test]
    fn the_wheel_and_the_accent() {
        for point in [(0.0, -1.0), (1.0, 0.0), (-0.3, 0.4)] {
            let (x, y) = wheel_point(wheel_colour(point.0, point.1));
            assert!((x - point.0).abs() < 0.02 && (y - point.1).abs() < 0.02);
        }
        assert_eq!(wheel_colour(0.0, 0.0), [255; 3]);
        assert_eq!(wheel_colour(0.0, -1.0), [255, 0, 0]);
        let dark = accent(Some([20, 0, 60]));
        assert!(u32::from(dark[0]) + u32::from(dark[1]) * 3 > 500);
        assert_eq!(accent(None), DEFAULT_ACCENT);
    }
}
