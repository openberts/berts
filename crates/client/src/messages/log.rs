//! The log itself: the lines told, how they're filled in and marked, and
//! how long each stays up.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::prelude::*;
use data::{GameEvent, Id, InterfaceVars};
use sim::World;

use crate::Loaded;
use crate::sound::Sounds;

use super::{CYCLE_TIMEOUT, FADE_SECONDS, KEPT, SHOWN, UP_MS};

/// A kind of message, as its lines look.
pub(crate) struct Kind {
    pub(crate) icon: Option<Handle<Image>>,
    /// The path of the icon this project's own interface draws instead,
    /// if it has one.
    pub(crate) modern: Option<String>,
    pub(crate) colour: Color,
    pub(crate) filter: Option<String>,
    pub(crate) sound: Option<String>,
    /// Whether its lines show in the log on screen, not only on the
    /// Message Log page.
    pub(crate) on_screen: bool,
}

/// What lines are made from, read as the match starts.
pub(crate) struct Look {
    pub(crate) kinds: HashMap<Id, Kind>,
    pub(crate) events: HashMap<Id, GameEvent>,
    pub(crate) vars: InterfaceVars,
    pub(crate) strings: Arc<data::Strings>,
    pub(crate) names: HashMap<Id, String>,
    /// The map's own text, for the names it gives things and sides.
    pub(crate) map: Arc<data::Strings>,
    /// What an icon that looks somewhere says.
    pub(crate) to_location: String,
    /// What marks a side named in a line.
    pub(crate) gem: crate::ui::Gem,
    pub(crate) economy: EconomyLook,
}

/// What a side's economy is told with.
#[derive(Default)]
pub(crate) struct EconomyLook {
    /// The resources with figures, in the order the data defines them, with
    /// their glyphs.
    pub(crate) resources: Vec<(Id, Option<Handle<Image>>)>,
    /// The resource there's a stockpile of.
    pub(crate) stockpile: Option<Id>,
    /// The glyph before a side's experience.
    pub(crate) experience: Option<Handle<Image>>,
    /// The colour of a figure that's short.
    pub(crate) short: Option<[f32; 3]>,
}

impl EconomyLook {
    fn of(
        game: &data::GameData,
        images: &mut Assets<Image>,
        formats: CompressedImageFormats,
    ) -> EconomyLook {
        let mut glyph = |name: &str| {
            let path = format!("{}/{name}.png", crate::ui::GLYPH_DIR);
            Some(images.add(crate::ui::read_image(game, &path, formats)?))
        };
        let resources = game.resources();
        let provides = |id: &Id| resources.iter().any(|r| r.limited_by.as_ref() == Some(id));
        EconomyLook {
            resources: (resources.iter())
                .filter(|r| !provides(&r.id))
                .map(|r| (r.id.clone(), r.glyph.as_deref().and_then(&mut glyph)))
                .collect(),
            stockpile: crate::resource_bar::stockpile(game),
            experience: game.experience_glyph().as_deref().and_then(&mut glyph),
            short: game.invalid_colour(),
        }
    }

    /// The glyph of the resource there's a stockpile of, for after an
    /// amount of it.
    pub(crate) fn money(&self) -> Fill {
        let of = self.stockpile.as_ref();
        let glyph = (self.resources.iter()).find(|(id, _)| Some(id) == of);
        let mut words = Words::default();
        words.glyph(glyph.and_then(|(_, g)| g.as_ref()));
        words.into()
    }

    /// A side's resource bar as its owner sees it, two spaces between
    /// entries, then its experience ([special-ops#espionage]).
    ///
    /// [special-ops#espionage]: ../../../../docs/spec/special-ops.toml
    pub(crate) fn words(&self, shown: &sim::EconomyShown) -> Words {
        let mut out = Words::default();
        for (id, glyph) in &self.resources {
            if !out.text.is_empty() {
                out.text.push_str("  ");
            }
            out.glyph(glyph.as_ref());
            let stockpiled = self.stockpile.as_ref() == Some(id);
            let figures =
                crate::resource_bar::figures(id, stockpiled, shown.stockpile, &shown.balance);
            for (figure, short) in figures {
                match self.short.filter(|_| short) {
                    Some(rgb) => out.inked(&figure, rgb),
                    None => out.text.push_str(&figure),
                }
            }
        }
        if let Some((experience, max)) = shown.experience {
            if !out.text.is_empty() {
                out.text.push_str("  ");
            }
            out.glyph(self.experience.as_ref());
            let experience = crate::special_ops::experience(experience.round() as i64, max);
            out.text.push_str(&experience);
        }
        out
    }
}

impl Look {
    pub(crate) fn name(&self, template: &str) -> String {
        (self.names.get(&Id::from(template)).cloned()).unwrap_or_else(|| template.to_string())
    }

    pub(crate) fn organization(&self, sim: &World, r: usize) -> String {
        crate::object_display::organization_name(sim, &self.names, &self.strings, &self.map, r)
    }

    pub(crate) fn building(&self, sim: &World, b: usize) -> String {
        let template = &sim.buildings[b].template;
        let (names, strings) = (&self.names, &self.strings);
        crate::object_display::building_name(sim, names, strings, &self.map, b, template)
    }

    /// An HQ's name: its building's, numbered as its organization is,
    /// packed or not.
    pub(crate) fn hq(&self, sim: &World, hq: &sim::Hq) -> String {
        let standing = (sim.buildings.iter())
            .position(|b| !b.gone() && b.organization.as_ref().is_some_and(|o| o.id == hq.id));
        if let Some(b) = standing {
            return self.building(sim, b);
        }
        let number = sim
            .organizations
            .iter()
            .find(|r| r.id == hq.id)
            .and_then(|r| r.number);
        crate::object_display::numbered(&self.strings, number, self.name(hq.building.as_str()))
    }

    /// The text under `key`, or `or` where the strings lack it.
    pub(crate) fn said(&self, key: &str, or: &str) -> String {
        self.strings.or(key, or)
    }

    /// Whether lines of `kind` are posted, as its filter has it.
    fn shows(&self, kind: &Id) -> bool {
        let filter = self.kinds.get(kind).and_then(|k| k.filter.as_deref());
        filter.is_none_or(|f| self.vars.flag(f, true))
    }
}

/// What a line is about, for looking at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About {
    Organization(usize),
    Building(usize),
}

impl From<sim::Piece> for About {
    fn from(piece: sim::Piece) -> About {
        match piece {
            sim::Piece::Organization(r) => About::Organization(r),
            sim::Piece::Building(b) => About::Building(b),
        }
    }
}

/// Where a line happened: at what it's about, while that's there, else
/// where it was when the line was posted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub about: Option<About>,
    pub at: [f32; 2],
}

impl Place {
    pub(crate) fn of(sim: &World, about: About) -> Place {
        let at = match about {
            About::Organization(r) => sim.leader_position(r),
            About::Building(b) => sim.buildings[b].position,
        };
        Place {
            about: Some(about),
            at,
        }
    }

    /// Where it is now, as `player` sees it.
    pub(crate) fn now(&self, sim: &World, player: Option<u32>) -> [f32; 2] {
        let now = match self.about {
            Some(About::Organization(r)) if r < sim.organizations.len() && !sim.destroyed(r) => {
                let sees = |p| sim.survivors(r).any(|u| sim.sees_unit(p, u));
                player.is_none_or(sees).then(|| sim.leader_position(r))
            }
            Some(About::Building(b)) if b < sim.buildings.len() && !sim.buildings[b].gone() => {
                let sees = |p| sim.sees_building(p, b);
                player.is_none_or(sees).then_some(sim.buildings[b].position)
            }
            _ => None,
        };
        now.unwrap_or(self.at)
    }
}

/// The kind of a line a subtitle posts.
pub(crate) const TUTORIAL: &str = "TUTORIAL";

/// A line the player was told.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Counts up from the match's first line.
    pub serial: u64,
    pub kind: Id,
    pub text: String,
    /// Where it names sides.
    pub marks: Vec<Mark>,
    /// Where its words take a colour of their own.
    pub inks: Vec<Ink>,
    /// Where pictures are drawn among its words.
    pub glyphs: Vec<Glyph>,
    pub place: Option<Place>,
    /// When it was posted, in seconds of the app's time.
    pub posted: f32,
}

impl Line {
    /// Its words, as they were posted.
    pub(crate) fn words(&self) -> Words {
        Words {
            text: self.text.clone(),
            marks: self.marks.clone(),
            inks: self.inks.clone(),
            glyphs: self.glyphs.clone(),
        }
    }
}

/// Where a line names a side: the byte of its text the name starts at,
/// and the side's colour, which the side's gem before the name is drawn
/// in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: usize,
    pub rgb: [f32; 3],
}

/// Where a line's words change colour: from the byte of its text at
/// `at`, to `rgb`, or back to the colour of its kind if none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub at: usize,
    pub rgb: Option<[f32; 3]>,
}

/// A picture drawn before the byte of a line's text at `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub at: usize,
    pub image: Handle<Image>,
}

/// A line's text, where it names sides, where its words take a colour of
/// their own, and the pictures among them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub text: String,
    pub marks: Vec<Mark>,
    pub inks: Vec<Ink>,
    pub glyphs: Vec<Glyph>,
}

impl Words {
    /// Adds `words` written in the colour `rgb`.
    fn inked(&mut self, words: &str, rgb: [f32; 3]) {
        let at = self.text.len();
        self.inks.push(Ink { at, rgb: Some(rgb) });
        self.text.push_str(words);
        let at = self.text.len();
        self.inks.push(Ink { at, rgb: None });
    }

    /// Adds the picture `image`, if there is one.
    fn glyph(&mut self, image: Option<&Handle<Image>>) {
        let at = self.text.len();
        (self.glyphs).extend(image.cloned().map(|image| Glyph { at, image }));
    }

    /// Adds `more` after what's there.
    fn append(&mut self, more: Words) {
        let from = self.text.len();
        self.text.push_str(&more.text);
        let marks = more.marks.into_iter();
        (self.marks).extend(marks.map(|m| Mark {
            at: from + m.at,
            ..m
        }));
        let inks = more.inks.into_iter();
        (self.inks).extend(inks.map(|i| Ink {
            at: from + i.at,
            ..i
        }));
        let glyphs = more.glyphs.into_iter();
        (self.glyphs).extend(glyphs.map(|g| Glyph {
            at: from + g.at,
            ..g
        }));
    }
}

impl From<String> for Words {
    fn from(text: String) -> Words {
        Words {
            text,
            ..Default::default()
        }
    }
}

/// What fills one of a line's placeholders: words, or a side's name.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    words: Words,
    /// The colour of the side the words name.
    pub(crate) side: Option<[f32; 3]>,
    /// The colour the words are written in, if not the line's.
    ink: Option<[f32; 3]>,
}

impl Fill {
    /// Words written in the colour `rgb`.
    pub(crate) fn inked(words: String, rgb: [f32; 3]) -> Fill {
        Fill {
            ink: Some(rgb),
            ..Fill::from(words)
        }
    }

    /// The name of a side of colour `rgb`.
    pub(crate) fn side(name: String, rgb: [f32; 3]) -> Fill {
        Fill {
            side: Some(rgb),
            ..Fill::from(name)
        }
    }

    /// The name of `player`'s side, marked unless it's independent, as
    /// the selection panel marks an owner.
    pub(crate) fn side_of(name: String, player: &map::Player) -> Fill {
        match player.independent {
            true => Fill::from(name),
            false => Fill::side(name, player.rgb),
        }
    }
}

impl From<String> for Fill {
    fn from(words: String) -> Fill {
        Fill::from(Words::from(words))
    }
}

impl From<Words> for Fill {
    fn from(words: Words) -> Fill {
        Fill {
            words,
            side: None,
            ink: None,
        }
    }
}

impl From<&str> for Fill {
    fn from(words: &str) -> Fill {
        Fill::from(words.to_string())
    }
}

impl From<&String> for Fill {
    fn from(words: &String) -> Fill {
        Fill::from(words.clone())
    }
}

/// Every line the player has been told, oldest first, as many as the
/// settings keep.
#[derive(Resource)]
pub struct MessageLog {
    pub(crate) look: Look,
    pub(crate) lines: VecDeque<Line>,
    next: u64,
    /// The line the key last looked at, and when.
    cycled: Option<(u64, f32)>,
    /// How many lines show at once, how long each stays up, how many are
    /// kept, and how soon the key has to be pressed again to step on.
    shown: usize,
    up: f32,
    pub(super) kept: usize,
    cycle_timeout: f32,
}

impl MessageLog {
    pub(crate) fn new(look: Look) -> MessageLog {
        let mut log = MessageLog {
            shown: SHOWN,
            up: UP_MS / 1000.0,
            kept: KEPT,
            cycle_timeout: CYCLE_TIMEOUT,
            look,
            lines: VecDeque::new(),
            next: 0,
            cycled: None,
        };
        log.keep_to_vars();
        log
    }

    /// Takes its settings from its look's, as they are now.
    pub(super) fn keep_to_vars(&mut self) {
        let vars = &self.look.vars;
        self.shown = vars.get("UIMessageLogMaximumLines").unwrap_or(SHOWN);
        self.up = vars.get::<f32>("UIMessageLogFadeTime").unwrap_or(UP_MS) / 1000.0;
        self.kept = vars.get("MessageLogMaximumLines").unwrap_or(KEPT);
        self.cycle_timeout = (vars.get("UIMessageLogCycleTimeout")).unwrap_or(CYCLE_TIMEOUT);
    }

    /// Posts a line of `kind`, unless its filter hides that kind; whether
    /// it did.
    pub fn post(
        &mut self,
        kind: &str,
        words: impl Into<Words>,
        place: Option<Place>,
        now: f32,
    ) -> bool {
        let kind = Id::from(kind);
        if !self.look.shows(&kind) {
            return false;
        }
        let Words {
            text,
            marks,
            inks,
            glyphs,
        } = words.into();
        info!("{text}");
        self.lines.push_back(Line {
            serial: self.next,
            kind,
            text,
            marks,
            inks,
            glyphs,
            place,
            posted: now,
        });
        self.next += 1;
        while self.lines.len() > self.kept.max(1) {
            self.lines.pop_front();
        }
        true
    }

    /// The map's own text, for the names it gives sides.
    pub(crate) fn map_strings(&self) -> std::sync::Arc<data::Strings> {
        self.look.map.clone()
    }

    /// Posts the warning line the string `key` says, or `stock` where the
    /// strings don't, its placeholders filled with `with` in turn.
    pub(crate) fn warn(&mut self, key: &str, stock: &str, with: &[String], now: f32) {
        let said = self.look.said(key, stock);
        self.post("GENERIC_WARNING", fill_all(&said, with), None, now);
    }

    /// Posts what the player here whispers to the person `to`, as they
    /// send it.
    pub(crate) fn whispering(&mut self, to: String, words: String, now: f32) {
        let said = self
            .look
            .said("ui_lobby_whispering_to|ss", "Whispering to %s: %s");
        let name = self.look.vars.rgb("UIChatPlayerColorNormal");
        let with = [Fill::inked(to, name.unwrap_or([1.0; 3])), words.into()];
        self.post("CHAT_PRIVATE", fill_all(&said, &with), None, now);
    }

    /// Posts a line of `kind`, heard as its kind sounds.
    pub(crate) fn say(
        &mut self,
        kind: &str,
        words: impl Into<Words>,
        place: Option<Place>,
        time: &Time,
        to: &mut Sounds,
    ) {
        if self.post(kind, words, place, time.elapsed_secs()) {
            self.sound(time, to);
        }
    }

    /// Plays the sound of the kind of line just posted.
    pub(crate) fn sound(&self, time: &Time, to: &mut Sounds) {
        let kind = self.lines.back().and_then(|l| self.look.kinds.get(&l.kind));
        if let Some(sound) = kind.and_then(|k| k.sound.as_deref()) {
            to.interface(time, sound);
        }
    }

    /// Posts the line of the game event `event`, its placeholders filled
    /// with `with` in turn, unless the event's filters or its kind's drop
    /// it.
    pub fn event(
        &mut self,
        event: &str,
        with: &[impl Into<Fill> + Clone],
        place: Option<Place>,
        now: f32,
    ) -> bool {
        let Some(e) = self.look.events.get(&Id::from(event)) else {
            return false;
        };
        if self.off(&e.filter) || self.off(&e.message_filter) {
            return false;
        }
        let (Some(text), Some(kind)) = (e.message.clone(), e.kind.clone()) else {
            return false;
        };
        self.post(kind.as_str(), fill_all(&text, with), place, now)
    }

    /// The sound `event` plays, unless its filter drops it. Its line's
    /// own filter leaves the sound.
    pub fn event_sound(&self, event: &str) -> Option<&str> {
        let e = self.look.events.get(&Id::from(event))?;
        (!self.off(&e.filter)).then_some(e.sound.as_deref()?)
    }

    /// Whether a filter is set off; those the files don't set are.
    fn off(&self, filter: &Option<String>) -> bool {
        filter
            .as_deref()
            .is_some_and(|f| !self.look.vars.flag(f, false))
    }

    /// The lines on screen at `now`, oldest first, with how opaque each is:
    /// the newest still up, as many as show at once, of the kinds that
    /// show there.
    pub(crate) fn on_screen(&self, now: f32) -> Vec<(&Line, f32)> {
        let mut out: Vec<(&Line, f32)> = (self.lines.iter().rev())
            .filter(|l| self.look.kinds.get(&l.kind).is_none_or(|k| k.on_screen))
            .map(|l| (l, self.opacity(l, now)))
            .take_while(|&(_, a)| a > 0.0)
            .take(self.shown.max(1))
            .collect();
        out.reverse();
        out
    }

    fn opacity(&self, line: &Line, now: f32) -> f32 {
        let age = now - line.posted;
        (1.0 - (age - self.up) / FADE_SECONDS).clamp(0.0, 1.0)
    }

    /// The line the key looks at next: the newest with a place, or, pressed
    /// again soon enough, the next older one, round to the newest again.
    pub(crate) fn cycle(&mut self, now: f32) -> Option<&Line> {
        let placed: Vec<&Line> = self
            .lines
            .iter()
            .rev()
            .filter(|l| l.place.is_some())
            .collect();
        let after = (self.cycled)
            .filter(|&(_, at)| now - at <= self.cycle_timeout)
            .and_then(|(serial, _)| placed.iter().position(|l| l.serial == serial));
        let next = match after {
            Some(i) => placed.get(i + 1).or(placed.first()),
            None => placed.first(),
        };
        let serial = next?.serial;
        self.cycled = Some((serial, now));
        self.lines.iter().find(|l| l.serial == serial)
    }
}

/// [`fill_all`]'s words alone, for text shown outside the message log.
pub(crate) fn filled(text: &str, with: &[impl Into<Fill> + Clone]) -> String {
    fill_all(text, with).text
}

/// Fills the `%s`, `%d`, `%i` and `%f` placeholders of a line in turn,
/// the last also as `%.2f` and the like, though what fills it is written
/// as its caller has it; reads `%%` as `%`, and takes `<color=r,g,b>` as
/// the colour of what follows.
pub(crate) fn fill_all(text: &str, with: &[impl Into<Fill> + Clone]) -> Words {
    let mut out = Words::default();
    let mut with = with.iter().cloned().map(Into::into);
    let mut rest = text;
    while let Some(i) = rest.find(['%', '<']) {
        out.text.push_str(&rest[..i]);
        if let Some((rgb, after)) = colour_markup(&rest[i..]) {
            let at = out.text.len();
            out.inks.push(Ink { at, rgb: Some(rgb) });
            rest = after;
            continue;
        }
        if rest[i..].starts_with('<') {
            out.text.push('<');
            rest = &rest[i + 1..];
            continue;
        }
        let after = &rest[i + 1..];
        // A placeholder for a number with its places given, e.g. `%.0f`.
        let places = after
            .strip_prefix('.')
            .map(|p| p.trim_start_matches(|c: char| c.is_ascii_digit()))
            .filter(|p| p.starts_with('f'));
        // A glyph, e.g. a resource's, given as a character of its own.
        let after = places.or(after.strip_prefix('l').filter(|p| p.starts_with('c')));
        let after = after.unwrap_or(&rest[i + 1..]);
        match after.chars().next() {
            Some('%') => {
                out.text.push('%');
                rest = &after[1..];
            }
            Some('s' | 'd' | 'i' | 'f' | 'c') => {
                if let Some(Fill { words, side, ink }) = with.next() {
                    if let Some(rgb) = side {
                        let at = out.text.len();
                        out.marks.push(Mark { at, rgb });
                    }
                    match ink {
                        Some(rgb) => out.inked(&words.text, rgb),
                        None => out.append(words),
                    }
                }
                rest = &after[1..];
            }
            _ => {
                out.text.push('%');
                rest = after;
            }
        }
    }
    out.text.push_str(rest);
    out
}

impl Look {
    /// What `game` has lines look like, short of what the map has things
    /// called, which [`Look::name_things`] gives once the match is set up.
    fn of(
        game: &data::GameData,
        images: &mut Assets<Image>,
        formats: CompressedImageFormats,
        gem: &crate::ui::Gem,
    ) -> Look {
        let economy = EconomyLook::of(game, images, formats);
        let mut modern = game.message_kind_icons();
        modern.retain(|kind, path| {
            let there = game.exists(path);
            if !there {
                warn!("{kind}'s icon: no {path} in the data");
            }
            there
        });
        let mut off_screen = game.off_screen_message_kinds();
        let kinds = game
            .message_kinds()
            .into_iter()
            .map(|k| {
                let icon = k.icon.as_deref().and_then(|path| {
                    let image = crate::ui::read_image(game, path, formats)?;
                    Some(images.add(image))
                });
                let kind = Kind {
                    icon,
                    modern: modern.remove(&k.id),
                    colour: Color::srgb_from_array(k.colour),
                    filter: k.filter,
                    sound: k.sound,
                    on_screen: !off_screen.remove(&k.id),
                };
                (k.id, kind)
            })
            .collect();
        for kind in modern.keys() {
            warn!("{kind} has an icon but isn't a kind of message");
        }
        for kind in &off_screen {
            warn!("{kind} is kept off screen but isn't a kind of message");
        }
        let strings = game.strings();
        Look {
            kinds,
            events: game.game_events(),
            vars: game.interface_vars(),
            to_location: (strings.get("ui_tooltip_message_location").cloned())
                .unwrap_or_else(|| "Move camera to message location".into()),
            gem: gem.clone(),
            economy,
            strings,
            map: Default::default(),
            names: HashMap::new(),
        }
    }

    /// Has it call things by what `loaded`'s data and map call them.
    pub(crate) fn name_things(&mut self, loaded: &Loaded) {
        let game = &loaded.game;
        self.map = loaded.map.strings.clone();
        self.names = (game.listings().iter())
            .map(|(id, l)| (id.clone(), l.name.clone()))
            .chain((game.technologies().iter()).map(|(id, t)| (id.clone(), t.name.clone())))
            .collect();
    }
}

/// Starts the log as a match begins loading, so that who goes and what's
/// said while it loads is told then and kept.
pub fn start(
    mut commands: Commands,
    data: Res<crate::Data>,
    mut images: ResMut<Assets<Image>>,
    formats: Option<Res<CompressedImageFormatSupport>>,
    gem: Res<crate::ui::Gem>,
) {
    let formats = formats.map(|f| f.0).unwrap_or_default();
    let look = Look::of(&data.0, &mut images, formats, &gem);
    commands.insert_resource(MessageLog::new(look));
}

/// The colour `<color=r,g,b>` at the start of `text` sets, and what
/// follows it.
pub(crate) fn colour_markup(text: &str) -> Option<([f32; 3], &str)> {
    let (inside, after) = text.strip_prefix("<color=")?.split_once('>')?;
    let mut parts = inside.split(',').map(|p| p.trim().parse::<f32>().ok());
    let rgb = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((rgb, after))
}
