//! The company editor, where a company design is drawn up at a settlement,
//! for either interface to draw ([recruiting#editor-opens]): each position
//! of the design's layout has a [`Panel`] listing what could go in it. It's
//! part of the Recruit menu, and goes with it.
//!
//! [recruiting#editor-opens]: ../../../docs/spec/recruiting.toml

use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, RelativeCursorPosition};
use bevy::ui_widgets::Button;
use tgdata::Id;
use tgrender::MapAssets;
use tgrender::portrait::{Sitter, Stage};
use tgsim::{Design, World as Sim};

use crate::actions::{Menu, Page, Row, Tip};
use crate::components::{Control, ControlOf, Dimmed};
use crate::favourites::{self, Drawings, FavouriteButton, Line};
use crate::intent::{Asks, Intent};
use crate::ui::{Marked, Shade};
use crate::{Drawn, Loaded, Local, Screen, Selection};

/// The original's widget for it, which its keys are bound to.
pub(crate) const WIDGET: &str = "GameOrganizationEditor";
/// What its buttons ask for.
pub(crate) const RECRUIT: &str = "EditorRecruit";
pub(crate) const SAVE: &str = "EditorSave";
/// What closes it, with the Recruit menu.
pub(crate) const CLOSE: &str = "OECancel";
/// What the parts of a panel ask for, before its position's index and what
/// else each needs.
const PLACE: &str = "EditorPlace";
const CLEAR: &str = "EditorClear";
const SCROLL: &str = "EditorScroll";

/// How many pixels a trackpad scrolls for a notch of a wheel.
const NOTCH: f32 = 40.0;

/// How many pixels across the model of what's in the first panel is drawn.
const PORTRAIT: u32 = 256;

/// What the game's data says of the editor, loaded with the match.
#[derive(Resource)]
pub(crate) struct Looks {
    /// The places for candidates in each kind of panel, by its widget.
    places: HashMap<String, Places>,
    /// The units that build, which are listed apart.
    builders: HashSet<Id>,
    /// What's said of Recruit under siege.
    besieged: String,
    /// How long the favourites bar's highlight stays lit or unlit as it
    /// flashes, in seconds.
    toggle: f32,
    /// The words on its buttons.
    pub(crate) recruit: String,
    pub(crate) save: String,
    pub(crate) cancel: String,
}

/// The places a panel has for candidates.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Places {
    pub(crate) others: usize,
    pub(crate) builders: usize,
    pub(crate) lines: usize,
}

impl Default for Places {
    fn default() -> Self {
        Places {
            others: 10,
            builders: 0,
            lines: 2,
        }
    }
}

impl Places {
    /// How many columns the places for builders take, and the rest.
    pub(crate) fn columns(&self) -> [usize; 2] {
        [self.builders, self.others].map(|n| n.div_ceil(self.lines.max(1)))
    }
}

/// Reads what the game's data says of the editor.
pub(crate) fn setup(
    mut commands: Commands,
    loaded: Res<Loaded>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(looks) = read(&loaded.game) else {
        return;
    };
    commands.insert_resource(looks);
    let stage = Stage::third(&mut commands, &mut images, PORTRAIT);
    (commands.entity(stage.camera())).insert(DespawnOnExit(Screen::Match));
    commands.insert_resource(Portrait { stage, asked: None });
}

fn read(game: &tgdata::GameData) -> Option<Looks> {
    let widgets = game.game_widgets();
    let editor = widgets.iter().find(|w| w.name == WIDGET)?;
    let strings = game.strings();
    let said = crate::ui::said(&strings);
    let places = editor.children.iter().filter_map(|panel| {
        let fields = &panel.child("CandidateElementPanel")?.fields;
        let number = |key: &str| fields.number::<usize>(key);
        let places = Places {
            others: number("elements_number")?,
            builders: number("elements_number_builders").unwrap_or(0),
            lines: number("lines").unwrap_or(1).max(1),
        };
        Some((panel.name.to_string(), places))
    });
    Some(Looks {
        places: places.collect(),
        builders: game.builders(),
        toggle: game.button_flash().toggle,
        besieged: said("ui_tooltip_cannot_recruit_while_under_siege", "Under siege"),
        recruit: said(
            "organization_editor_RecruitButton_Client_View_text_2",
            "Recruit",
        ),
        save: said(
            "organization_editor_SaveToFavoritesButton_Client_View_text_2",
            "Save",
        ),
        cancel: said(
            "organization_editor_CancelButton_Client_View_text_2",
            "Cancel",
        ),
    })
}

/// The editor, while it's open.
#[derive(Resource, Default)]
pub(crate) struct Editor(pub(crate) Option<Open>);

/// What the editor's working on.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Open {
    pub(crate) building: usize,
    pub(crate) settlement: usize,
    pub(crate) player: u32,
    pub(crate) design: Design,
    pub(crate) panels: Vec<Panel>,
    /// When its Save button began to wait for a favourite's slot, while
    /// it's waiting.
    pub(crate) saving: Option<f32>,
    /// Whether the design can be recruited now but for its cost or a limit.
    pub(crate) ready: bool,
    /// The candidates listed that are offered now.
    offered: HashSet<Id>,
}

/// A position of the design, and what's listed for it.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Panel {
    /// The position's index in the layout.
    pub(crate) slot: usize,
    /// What it's called, and what scripts call it.
    pub(crate) name: String,
    pub(crate) called: String,
    /// How many of its unit there are.
    pub(crate) number: usize,
    pub(crate) primary: bool,
    pub(crate) required: bool,
    pub(crate) locked: bool,
    pub(crate) places: Places,
    pub(crate) builders: List,
    pub(crate) others: List,
}

/// Candidates, and the first showing.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct List {
    units: Vec<Id>,
    from: usize,
}

impl List {
    /// Turns to the next page of `places`, or the last one, where there's
    /// one to turn to.
    fn turn(&mut self, places: usize, down: bool) {
        match down {
            true if self.more(places) => self.from += places,
            true => {}
            false => self.from = self.from.saturating_sub(places),
        }
    }

    /// Whether more follow the `places` showing.
    fn more(&self, places: usize) -> bool {
        places > 0 && self.from + places < self.units.len()
    }
}

/// A candidate showing, and its column and row in its panel, builders'
/// columns first.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Listed {
    pub(crate) unit: Id,
    pub(crate) column: usize,
    pub(crate) row: usize,
    pub(crate) offered: bool,
}

impl Panel {
    /// The original's widget for it.
    pub(crate) fn widget(&self) -> String {
        widget(self.primary, self.number)
    }

    /// Turns both its lists a page.
    fn turn(&mut self, down: bool) {
        self.builders.turn(self.places.builders, down);
        self.others.turn(self.places.others, down);
    }

    /// Whether there's a page before this one, and one after.
    pub(crate) fn pages(&self) -> [bool; 2] {
        [
            self.builders.from > 0 || self.others.from > 0,
            self.builders.more(self.places.builders) || self.others.more(self.places.others),
        ]
    }

    /// What its control that does `what` is called by scripts.
    fn part(&self, what: &str) -> String {
        format!("editor.{}.{}", self.called, crate::ui::slug(what))
    }

    fn place(&self, unit: &Id) -> String {
        format!("{PLACE} {} {unit}", self.slot)
    }

    fn scroll(&self, down: bool) -> String {
        format!(
            "{SCROLL} {} {}",
            self.slot,
            if down { "down" } else { "up" }
        )
    }
}

fn clear(slot: usize) -> String {
    format!("{CLEAR} {slot}")
}

fn widget(primary: bool, number: usize) -> String {
    match primary {
        true => "SlotDefinitionPanel_Primary".to_string(),
        false => format!("SlotDefinitionPanel_{number}"),
    }
}

/// What drawing up a design reads.
pub(crate) struct Board<'a> {
    pub(crate) sim: &'a Sim,
    pub(crate) looks: &'a Looks,
    /// What units are called.
    pub(crate) names: &'a HashMap<Id, String>,
}

impl Open {
    /// Opens on `design`, or a blank one, at the settlement whose centre is
    /// the building at `building`.
    pub(crate) fn new(
        board: &Board,
        (building, settlement): (usize, usize),
        player: u32,
        design: Option<Design>,
    ) -> Option<Open> {
        let mut open = Open {
            building,
            settlement,
            player,
            design: Design::default(),
            panels: Vec::new(),
            saving: None,
            ready: false,
            offered: HashSet::new(),
        };
        open.load(board, design)?;
        Some(open)
    }

    /// Puts `design` in place of what's there, or starts over.
    pub(crate) fn load(&mut self, board: &Board, design: Option<Design>) -> Option<()> {
        let blank = || board.sim.blank_design(self.settlement);
        self.design = design.or_else(blank)?;
        self.fill(board);
        Some(())
    }

    /// Lists each position's candidates afresh.
    fn fill(&mut self, board: &Board) {
        let Some(layout) = board.sim.design_layout(self.settlement, &self.design) else {
            return;
        };
        let numbers = layout.numbers();
        let primary = |slot: &usize| layout.primary == Some(*slot);
        let slots = (layout.primary.into_iter())
            .chain((0..layout.kinds.len()).filter(|slot| !primary(slot)));
        let mut seen: HashMap<String, usize> = HashMap::new();
        let panels = slots.map(|slot| {
            let name = layout.names.get(slot).filter(|n| !n.is_empty());
            let name = name.map_or(layout.kinds[slot].to_string(), Clone::clone);
            let mut called = crate::ui::slug(&name);
            let nth = seen.entry(called.clone()).or_default();
            *nth += 1;
            if *nth > 1 {
                called += &format!("-{nth}");
            }
            let widget = widget(primary(&slot), numbers[slot]);
            let kind = &layout.kinds[slot];
            let [builders, others] = self.candidates(board, kind);
            Panel {
                slot,
                name,
                called,
                number: numbers[slot],
                primary: primary(&slot),
                required: layout.required[slot],
                locked: layout.locked[slot],
                places: board.looks.places.get(&widget).copied().unwrap_or_default(),
                builders,
                others,
            }
        });
        self.panels = panels.collect();
        self.refresh(board.sim);
    }

    /// What's listed for a position whose property is `kind`, builders
    /// first ([recruiting#editor-candidate-order]).
    ///
    /// [recruiting#editor-candidate-order]: ../../../docs/spec/recruiting.toml
    fn candidates(&self, board: &Board, kind: &Id) -> [List; 2] {
        let mut units = (board.sim).candidates(self.player, self.settlement, kind);
        // Already in the order of their ids, which this keeps.
        units.sort_by_cached_key(|u| board.names.get(u).map(|n| n.to_lowercase()));
        let (builders, others) =
            (units.into_iter()).partition(|u| board.looks.builders.contains(u));
        [builders, others].map(|units| List { units, from: 0 })
    }

    /// Brings what's offered up to date; whether that changed any.
    fn refresh(&mut self, sim: &Sim) -> bool {
        let units =
            (self.panels.iter()).flat_map(|p| p.builders.units.iter().chain(&p.others.units));
        let offered: HashSet<Id> = units
            .filter(|u| sim.unit_offered(self.player, self.building, u).1)
            .cloned()
            .collect();
        let ready = sim.design_ready(self.player, self.settlement, &self.design);
        let changed = offered != self.offered || ready != self.ready;
        (self.offered, self.ready) = (offered, ready);
        changed
    }

    /// Puts `unit` in the position at `slot`, if it's offered.
    fn place(&mut self, board: &Board, slot: usize, unit: &Id) {
        if !self.offered.contains(unit) {
            return;
        }
        let sim = board.sim;
        let placed = sim.place(self.player, self.settlement, &self.design, slot, unit);
        let Some(placed) = placed else {
            return;
        };
        let was = std::mem::replace(&mut self.design, placed);
        if was.template == self.design.template {
            self.refresh(sim);
            return;
        }
        // The first choice of a front line leaves the lists where they were
        // scrolled to where it leaves the positions as they were
        // ([recruiting#editor-captain-not-drawn]).
        //
        // [recruiting#editor-captain-not-drawn]: ../../../docs/spec/recruiting.toml
        let shape = |design| {
            let layout = sim.design_layout(self.settlement, design)?;
            Some((layout.kinds.clone(), layout.numbers(), layout.primary))
        };
        let kept = (was.units.iter().zip(&self.design.units)).all(|(a, b)| a.is_none() || a == b);
        if was.template.is_none() && kept && shape(&was) == shape(&self.design) {
            self.refresh(sim);
        } else {
            self.fill(board);
        }
    }

    /// Empties the position at `slot`, unless it's locked.
    fn empty(&mut self, sim: &Sim, slot: usize) {
        let locked = (self.panels.iter()).any(|p| p.slot == slot && p.locked);
        if let Some(unit) = self.design.units.get_mut(slot).filter(|_| !locked) {
            *unit = None;
            self.refresh(sim);
        }
    }

    /// Does what `intent` asks of the panels, if it asks anything.
    pub(crate) fn asked(&mut self, board: &Board, intent: &Intent) {
        let mut words = intent.0.splitn(3, ' ');
        let (Some(what), Some(slot)) = (words.next(), words.next()) else {
            return;
        };
        let Ok(slot) = slot.parse::<usize>() else {
            return;
        };
        match (what, words.next()) {
            (PLACE, Some(unit)) => self.place(board, slot, &Id::from(unit)),
            (CLEAR, _) => self.empty(board.sim, slot),
            (SCROLL, Some(way)) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.slot == slot) {
                    panel.turn(way == "down");
                }
            }
            _ => {}
        }
    }

    /// The candidates showing in `panel`
    /// ([recruiting#editor-candidate-grid]).
    ///
    /// [recruiting#editor-candidate-grid]: ../../../docs/spec/recruiting.toml
    pub(crate) fn listed(&self, panel: &Panel) -> Vec<Listed> {
        let places = panel.places;
        let columns = places.columns();
        let group = |list: &List, of: usize, places: usize, before: usize| {
            let showing = list.units.iter().skip(list.from).take(places);
            let listed = showing.enumerate().map(|(n, unit)| Listed {
                unit: unit.clone(),
                column: before + n % of.max(1),
                row: n / of.max(1),
                offered: self.offered.contains(unit),
            });
            listed.collect::<Vec<_>>()
        };
        let mut listed = group(&panel.builders, columns[0], places.builders, 0);
        listed.extend(group(&panel.others, columns[1], places.others, columns[0]));
        listed
    }

    /// What's in the position of `panel`.
    pub(crate) fn placed(&self, panel: &Panel) -> Option<&Id> {
        self.design.units.get(panel.slot)?.as_ref()
    }

    /// What's in the primary position.
    fn leader(&self) -> Option<&Id> {
        self.placed(self.panels.iter().find(|p| p.primary)?)
    }

    /// What its panels are, which it's laid out by.
    pub(crate) fn shape(&self) -> Shell {
        let panels = self.panels.iter();
        Shell(
            panels
                .map(|p| (p.slot, p.widget(), p.name.clone(), p.required))
                .collect(),
        )
    }

    /// The company the design makes, as far as it's drawn up.
    pub(crate) fn company(&self, sim: &Sim) -> Option<tgmap::Organization> {
        sim.design(self.settlement, &self.design)
    }
}

/// Closes the editor with the Recruit menu it's part of, and keeps what it
/// offers up to date.
pub(crate) fn keep(
    page: Res<Page>,
    selection: Res<Selection>,
    sim: Res<crate::Sim>,
    mut editor: ResMut<Editor>,
) {
    let Some(open) = &editor.0 else {
        return;
    };
    let up = *page == Page::Menu(Menu::Commission)
        && selection.building() == Some(open.building)
        && favourites::settlement(&sim.0, Some(open.building)) == Some(open.settlement);
    if !up {
        editor.0 = None;
    } else if sim.is_changed() {
        let unnoticed = editor.bypass_change_detection();
        if unnoticed
            .0
            .as_mut()
            .is_some_and(|open| open.refresh(&sim.0))
        {
            editor.set_changed();
        }
    }
}

/// The editor, whose controls are its [`Part`]s.
#[derive(Component)]
pub(crate) struct EditorControls;

/// Which part of the editor a control is. A panel's are by its position's
/// slot.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// This unit, listed for the position.
    Candidate(usize, Id),
    /// The arrow that turns the position's lists a page, down or up.
    Scroll(usize, bool),
    /// What's in the position.
    Placed(usize),
    /// Empties the position.
    Clear(usize),
    Recruit,
    Save,
    Cancel,
}

/// A part as it's to be described.
#[derive(Debug)]
struct Described {
    part: Part,
    id: String,
    words: String,
    /// What using it asks for, if it does anything.
    asks: Option<String>,
    disabled: bool,
    /// Why using it would do nothing.
    why: Option<String>,
}

impl Open {
    /// Each part that's there to be used.
    fn described(&self, looks: &Looks, names: &HashMap<Id, String>) -> Vec<Described> {
        let plain = |part, id: String, words: &str, asks: String| Described {
            part,
            id,
            words: words.to_string(),
            asks: Some(asks),
            disabled: false,
            why: None,
        };
        let named = |unit: &Id| names.get(unit).map_or(unit.to_string(), Clone::clone);
        let mut out = Vec::new();
        for panel in &self.panels {
            let slot = panel.slot;
            for Listed { unit, offered, .. } in self.listed(panel) {
                let (id, asks) = (panel.part(unit.as_str()), panel.place(&unit));
                let why = (!offered).then(|| "Not available".to_string());
                let words = named(&unit);
                let part = plain(Part::Candidate(slot, unit), id, &words, asks);
                out.push(Described { why, ..part });
            }
            let pages = panel
                .pages()
                .into_iter()
                .zip([("up", false), ("down", true)]);
            for (_, (way, down)) in pages.filter(|(there, _)| *there) {
                let part = Part::Scroll(slot, down);
                out.push(plain(part, panel.part(way), "", panel.scroll(down)));
            }
            if let Some(unit) = self.placed(panel) {
                let id = panel.part("placed");
                let part = plain(Part::Placed(slot), id, &named(unit), String::new());
                out.push(Described { asks: None, ..part });
            }
            if !panel.required {
                out.push(plain(
                    Part::Clear(slot),
                    panel.part("clear"),
                    "",
                    clear(slot),
                ));
            }
        }
        // There to be pressed only while there's a design to recruit.
        let id = "editor.recruit".into();
        let recruit = plain(Part::Recruit, id, &looks.recruit, RECRUIT.into());
        out.push(Described {
            disabled: !self.ready,
            ..recruit
        });
        for (part, id, words, asks) in [
            (Part::Save, "editor.save", &looks.save, SAVE),
            (Part::Cancel, "editor.cancel", &looks.cancel, CLOSE),
        ] {
            out.push(plain(part, id.into(), words, asks.into()));
        }
        out
    }
}

/// What the editor's controls are kept with.
type Kept = (
    Entity,
    &'static Part,
    &'static mut Control,
    Option<&'static Dimmed>,
    Has<InteractionDisabled>,
);

/// Keeps a control for each part of the editor while it's open. One that
/// stays keeps its control, since an interface draws afresh only what's
/// changed.
pub(crate) fn describe(
    mut commands: Commands,
    editor: Res<Editor>,
    looks: Option<Res<Looks>>,
    units: Res<crate::actions::Looks>,
    component: Single<Entity, With<EditorControls>>,
    mut had: Query<Kept>,
) {
    if !editor.is_changed() {
        return;
    }
    let open = editor.0.as_ref().zip(looks);
    let now = open.map_or(Vec::new(), |(open, looks)| {
        open.described(&looks, &units.names)
    });
    for (entity, part, ..) in &had {
        if !now.iter().any(|d| d.part == *part) {
            commands.entity(entity).despawn();
        }
    }
    let mut order = Vec::with_capacity(now.len());
    for now in now {
        let mut control = match had.iter_mut().find(|(_, part, ..)| **part == now.part) {
            Some((entity, _, mut control, dimmed, disabled)) => {
                control.set_if_neq(Control::new(now.id, now.words));
                let mut control = commands.entity(entity);
                Dimmed::keep(&mut control, dimmed, now.why);
                if disabled && !now.disabled {
                    control.remove::<InteractionDisabled>();
                }
                control
            }
            None => {
                let mut control = commands.spawn((Control::new(now.id, now.words), now.part));
                if let Some(asks) = now.asks {
                    control.insert(Asks::new(asks));
                }
                Dimmed::keep(&mut control, None, now.why);
                control
            }
        };
        if now.disabled {
            control.insert(InteractionDisabled);
        }
        order.push(control.id());
    }
    if !order.is_empty() {
        (commands.entity(*component)).replace_related::<ControlOf>(&order);
    }
}

/// Has `button`, being spawned, draw the editor's `part`, which is put on
/// it too, and use it when pressed.
pub(crate) fn draws(button: &mut EntityCommands, part: Part) {
    button.insert(part.clone());
    crate::drawn::draws_the(button, part);
}

/// The whole editor as either interface has it up, laid out for these
/// panels: each one's position, widget and name, and whether it has to be
/// filled.
#[derive(Component, Clone, PartialEq, Debug)]
pub(crate) struct Shell(Vec<(usize, String, String, bool)>);

/// The candidates that show, and whether there are pages of them back and
/// on.
pub(crate) type Showing = (Vec<Listed>, [bool; 2]);

/// Where the candidates for the position at a slot go, and those that are
/// there.
#[derive(Component)]
pub(crate) struct Candidates {
    pub(crate) slot: usize,
    pub(crate) shown: Option<Showing>,
}

/// Where the pictures of what's in the position at a slot go, and what
/// they're of, once they've been drawn.
#[derive(Component)]
pub(crate) struct Filling {
    pub(crate) slot: usize,
    pub(crate) shown: Option<Option<Id>>,
}

impl Candidates {
    /// Its panel in `open` and what's to be there, noted as shown, if
    /// that's not what is.
    pub(crate) fn changed<'a>(&'a mut self, open: &'a Open) -> Option<(&'a Panel, &'a Showing)> {
        let panel = open.panels.iter().find(|p| p.slot == self.slot)?;
        let now = Some((open.listed(panel), panel.pages()));
        if self.shown == now {
            return None;
        }
        self.shown = now;
        Some((panel, self.shown.as_ref()?))
    }
}

impl Filling {
    /// As [`Candidates::changed`], for what's in the position.
    pub(crate) fn changed<'a>(&mut self, open: &'a Open) -> Option<(&'a Panel, Option<&'a Id>)> {
        let panel = open.panels.iter().find(|p| p.slot == self.slot)?;
        let now = open.placed(panel);
        if self.shown.as_ref().map(Option::as_ref) == Some(now) {
            return None;
        }
        self.shown = Some(now.cloned());
        Some((panel, now))
    }
}

/// Takes down what either interface has up of an editor that's closed or
/// laid out some other way, giving whether one's to be put up.
pub(crate) fn clear_away(
    commands: &mut Commands,
    open: Option<&Open>,
    shells: &Query<(Entity, &Shell)>,
) -> bool {
    let shape = open.map(Open::shape);
    let mut up = false;
    for (shell, was) in shells {
        match shape.as_ref() == Some(was) {
            true => up = true,
            false => commands.entity(shell).despawn(),
        }
    }
    shape.is_some() && !up
}

/// Scrolls the candidates under the pointer with the mouse wheel, a page a
/// notch, and keeps the wheel from the map while the pointer's on the editor.
pub(crate) fn wheel(
    mut scrolled: ResMut<AccumulatedMouseScroll>,
    mut turned: bevy::prelude::Local<f32>,
    editor: Res<Editor>,
    shells: Query<(), With<Shell>>,
    windows: Query<(&RelativeCursorPosition, &ChildOf), With<crate::ui::Blocks>>,
    lists: Query<(&Candidates, &Hovered)>,
    mut intents: MessageWriter<Intent>,
) {
    let over = (windows.iter()).any(|(at, of)| at.cursor_over && shells.contains(of.parent()));
    let Some(open) = editor.0.as_ref().filter(|_| over) else {
        *turned = 0.0;
        return;
    };
    if scrolled.delta.y == 0.0 {
        return;
    }
    // A trackpad's comes in many small parts.
    *turned += match scrolled.unit {
        MouseScrollUnit::Line => scrolled.delta.y,
        MouseScrollUnit::Pixel => scrolled.delta.y / NOTCH,
    };
    *scrolled = AccumulatedMouseScroll::default();
    if turned.abs() < 1.0 {
        return;
    }
    let down = *turned < 0.0;
    *turned = 0.0;
    let under = lists.iter().find(|(_, hovered)| hovered.get());
    let panel = under.and_then(|(list, _)| open.panels.iter().find(|p| p.slot == list.slot));
    if let Some(panel) = panel {
        intents.write(Intent(panel.scroll(down)));
    }
}

/// Whether the favourites bar is lit, as it flashes while a slot's waited
/// for ([recruiting#save-to-favorites]).
///
/// [recruiting#save-to-favorites]: ../../../docs/spec/recruiting.toml
pub(crate) fn bar_lit(editor: &Editor, looks: Option<&Looks>, now: f32) -> bool {
    let since = editor.0.as_ref().and_then(|open| open.saving);
    since.zip(looks).is_some_and(|(since, looks)| {
        looks.toggle > 0.0 && ((now - since) / looks.toggle) as u32 % 2 == 0
    })
}

/// Ends the wait for a favourite's slot on a click that's off every button,
/// but for a left one that isn't on the map, storing nothing
/// ([recruiting#save-wait-ends]). It runs after what else hears the click,
/// which the wait keeps from it.
///
/// [recruiting#save-wait-ends]: ../../../docs/spec/recruiting.toml
pub(crate) fn stop_saving(
    buttons: Res<ButtonInput<MouseButton>>,
    minimap: Query<&RelativeCursorPosition, With<crate::minimap::MinimapView>>,
    panels: crate::ui::Panels,
    pressable: Query<&Hovered, With<Button>>,
    mut editor: ResMut<Editor>,
) {
    let right = buttons.just_pressed(MouseButton::Right) && !pressable.iter().any(Hovered::get);
    let left = buttons.just_pressed(MouseButton::Left)
        && !panels.under_cursor()
        && crate::minimap::pointer_away(minimap);
    if (left || right)
        && let Some(open) = &mut editor.0
    {
        open.saving = None;
    }
}

/// Ends the wait for a favourite's slot as a dialog opens over the match or
/// something that asks for a target is armed.
pub(crate) fn interrupt(mut editor: ResMut<Editor>) {
    if let Some(open) = &mut editor.0 {
        open.saving = None;
    }
}

/// Whether the editor's Save button is waiting for a favourite's slot.
pub(crate) fn saving(editor: Res<Editor>) -> bool {
    editor.0.as_ref().is_some_and(|open| open.saving.is_some())
}

/// Asks for what a right click on a favourite or on what's placed does.
pub(crate) fn right_click(
    click: On<PointerClick>,
    favourites: Query<&FavouriteButton>,
    parts: Query<&Part>,
    mut intents: MessageWriter<Intent>,
) {
    if click.button != PointerButton::Secondary {
        return;
    }
    if let Ok(button) = favourites.get(click.entity) {
        intents.write(Intent(favourites::edits(button.0)));
    } else if let Ok(&Part::Placed(slot)) = parts.get(click.entity) {
        intents.write(Intent(clear(slot)));
    }
}

/// The picture of a unit's icon, of either interface, in the player's
/// colour. One with a [`Shade`] is dimmed by that where it's greyed.
#[derive(Component)]
#[require(ImageNode, Visibility::Hidden, Pickable::IGNORE)]
pub(crate) struct UnitIcon {
    pub(crate) unit: Id,
    pub(crate) grey: bool,
}

/// Draws each [`UnitIcon`] put up since the last frame.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn picture(
    looks: Option<Res<favourites::Looks>>,
    loaded: Res<Loaded>,
    (sim, local): (Res<crate::Sim>, Res<Local>),
    formats: Res<bevy::image::CompressedImageFormatSupport>,
    mut images: ResMut<Assets<Image>>,
    mut drawings: ResMut<Drawings>,
    mut icons: Query<
        (
            &UnitIcon,
            &mut ImageNode,
            &mut Visibility,
            Option<&mut Shade>,
        ),
        Added<UnitIcon>,
    >,
) {
    let Some(looks) = looks else {
        return;
    };
    let colour = favourites::patches(&sim.0, local.0);
    for (icon, mut image, mut visibility, shade) in &mut icons {
        let from = (&*loaded.game, formats.0);
        let grey = icon.grey && shade.is_none();
        let drawn = (looks.icon(&icon.unit))
            .and_then(|path| drawings.get(from, &mut images, path, colour, grey));
        if let Some(drawn) = drawn {
            image.image = drawn;
            *visibility = Visibility::Inherited;
        }
        if let Some(mut shade) = shade.filter(|_| icon.grey) {
            *shade = Shade::Dimmed;
        }
    }
}

/// Where the model of what's in the primary position is drawn.
#[derive(Resource)]
pub(crate) struct Portrait {
    stage: Stage,
    asked: Option<Sitter>,
}

/// Shows the primary position's model, for either interface
/// ([recruiting#editor-placed-picture]).
///
/// [recruiting#editor-placed-picture]: ../../../docs/spec/recruiting.toml
#[derive(Component)]
#[require(ImageNode, Visibility::Hidden, Pickable::IGNORE)]
pub(crate) struct Model;

/// Draws the model of what's in the primary position, and shows it.
pub(crate) fn portray(
    mut commands: Commands,
    editor: Res<Editor>,
    mut portrait: ResMut<Portrait>,
    mut drawn: ResMut<Drawn>,
    mut assets: MapAssets,
    suns: Query<&Transform, crate::object_display::MatchSun>,
    mut shown: Query<(&mut ImageNode, &mut Visibility), With<Model>>,
) {
    let open = editor.0.as_ref();
    let wanted = open.and_then(|open| {
        let unit = open.leader()?;
        let face = drawn.0.portrait(unit.as_str()).cloned();
        Some(face.map_or_else(
            || Sitter::Model {
                template: unit.to_string(),
                owner: Some(open.player),
            },
            Sitter::Face,
        ))
    });
    if portrait.asked != wanted {
        let stage = &mut portrait.stage;
        match &wanted {
            Some(sitter) => {
                let sun = suns.iter().next().map_or(Dir3::NEG_Y, |sun| sun.forward());
                let models = &mut drawn.0;
                models.sit(
                    &mut commands,
                    &mut assets.models(),
                    stage,
                    sitter,
                    false,
                    sun,
                );
                for spawned in stage.spawned() {
                    (commands.entity(spawned)).insert(DespawnOnExit(Screen::Match));
                }
            }
            None => stage.clear(&mut commands),
        }
        portrait.asked = wanted;
    }
    let picture = portrait.stage.picture();
    for (mut image, mut visibility) in &mut shown {
        visibility.set_if_neq(crate::ui::visible(picture.is_some()));
        if let Some((picture, _)) = &picture
            && image.image != *picture
        {
            image.image = picture.clone();
            image.image_mode = NodeImageMode::Stretch;
        }
    }
}

/// What the editor's panel at the side says of the design
/// ([recruiting#editor-design-panel]).
///
/// [recruiting#editor-design-panel]: ../../../docs/spec/recruiting.toml
#[derive(Resource, Default)]
pub(crate) struct Drafted(pub(crate) Option<Tip>);

/// What the tooltips of the editor's parts are told from.
#[derive(SystemParam)]
#[allow(clippy::type_complexity)]
pub(crate) struct Telling<'w, 's> {
    pub(crate) editor: Res<'w, Editor>,
    pub(crate) designs: Option<Res<'w, favourites::Looks>>,
    looks: Option<Res<'w, Looks>>,
    units: Option<Res<'w, crate::object_display::Looks>>,
    buttons: Query<'w, 's, (&'static Part, &'static Hovered)>,
    pub(crate) drafted: ResMut<'w, Drafted>,
}

impl Telling<'_, '_> {
    /// The tooltip of the editor's part under the cursor
    /// ([recruiting#editor-tooltips]).
    ///
    /// [recruiting#editor-tooltips]: ../../../docs/spec/recruiting.toml
    pub(crate) fn under(&self, sim: &Sim, looks: &crate::actions::Looks) -> Option<Tip> {
        let open = self.editor.0.as_ref()?;
        let mut under = self.buttons.iter().filter(|(_, hovered)| hovered.get());
        let part = under.next().map(|(part, _)| part);
        let unit = match part {
            Some(Part::Candidate(_, unit)) => Some((unit, !open.offered.contains(unit))),
            Some(&Part::Placed(slot)) => {
                let unit = open.design.units.get(slot).and_then(Option::as_ref);
                unit.map(|unit| (unit, false))
            }
            _ => None,
        };
        if let Some((unit, grey)) = unit {
            let from = Units {
                sim,
                looks,
                units: self.units.as_deref()?,
                designs: self.designs.as_deref()?,
            };
            return Some(from.tip(open, unit, grey));
        }
        let besieged = sim.buildings[open.building].besieged.is_some();
        (part == Some(&Part::Recruit) && besieged).then(|| Tip {
            title: Marked::plain(self.looks.as_ref().map_or("", |l| l.besieged.as_str())),
            ..default()
        })
    }
}

/// What the tooltip of a unit in the editor reads.
struct Units<'a> {
    sim: &'a Sim,
    looks: &'a crate::actions::Looks,
    units: &'a crate::object_display::Looks,
    designs: &'a favourites::Looks,
}

impl Units<'_> {
    /// The tooltip of `unit`, a `grey` one saying what it needs
    /// ([recruiting#editor-unit-tooltip]).
    ///
    /// [recruiting#editor-unit-tooltip]: ../../../docs/spec/recruiting.toml
    fn tip(&self, open: &Open, unit: &Id, grey: bool) -> Tip {
        let Units {
            sim, looks, units, ..
        } = *self;
        let row = |key: &str, value: String| {
            let name = units.said(&format!("ui_tooltip_item_title_{key}"));
            Line::new(name, Some(value).filter(|v| !v.is_empty()))
        };
        let alone = sim.unit_alone(unit);
        let table: Vec<Row> = (alone.iter())
            .flat_map(|alone| looks.economy(sim, open.building, alone))
            .collect();
        let member = alone.as_ref().and_then(|alone| alone.members.first());
        let mut stats = Vec::new();
        if let Some(fighter) = member.and_then(|m| m.fighter.as_ref()) {
            stats.push(row("health", format!("{:.0}", fighter.health)));
            stats.push(row("defense", format!("{:.0}", fighter.defense)));
        }
        let pace = member.and_then(|m| units.pace(m.speed));
        stats.extend(pace.map(|pace| row("speed", pace.to_string())));
        let weapons = sim.unit_weapons(open.player, unit);
        let abilities = weapons.iter().filter_map(|w| {
            let damage: f32 = w.main_damage().map(|d| d.amount).sum();
            let does = (damage > 0.0).then(|| {
                let rate = w.shown.rate.as_deref().unwrap_or_default();
                format!("{damage:.0} {rate}").trim_end().to_string()
            });
            Some(Line::new(w.shown.name.clone()?, does))
        });
        let named = |ids: Vec<&Id>| {
            let name = |id: &Id| {
                let role = || self.designs.role_names.get(id).cloned();
                units.named(id).or_else(role)
            };
            let names: Vec<String> = ids.into_iter().filter_map(name).collect();
            names.join(", ")
        };
        let kind = sim.rules().kinds.get(unit);
        let roles = (kind.iter().flat_map(|k| &k.properties))
            .filter(|p| self.designs.role_names.contains_key(*p));
        let gains = sim.unit_gains(open.player, open.building, unit);
        let supports = units.supports.get(unit).into_iter().flatten();
        let granted = sim.rules().granted.get(unit).into_iter().flatten();
        let lists = [
            ("roles", named(roles.collect())),
            ("properties_provided", named(supports.collect())),
            ("properties_technology", named(granted.collect())),
            ("gains", named(gains.iter().collect())),
        ];
        let lists = (lists.into_iter())
            .filter(|(_, names)| !names.is_empty())
            .map(|(key, names)| row(key, names));
        let described = (units.listings.get(unit))
            .and_then(|l| l.description.clone())
            .filter(|d| !d.is_empty());
        let about = lists.chain(described.map(|d| Line::new(d, None)));
        let lacks = grey.then(|| sim.unit_offered(open.player, open.building, unit).0);
        Tip {
            title: Marked::plain(looks.names.get(unit).map_or(unit.as_str(), String::as_str)),
            needs: lacks.and_then(|lacks| crate::actions::required(&lacks, looks)),
            table,
            groups: (vec![stats, abilities.collect(), about.collect()].into_iter())
                .filter(|group: &Vec<Line>| !group.is_empty())
                .collect(),
            ..default()
        }
    }
}

/// An editor open on nothing but a position with `units` to page through,
/// one at a time.
#[cfg(test)]
pub(crate) fn paging(units: &[&str]) -> Editor {
    let places = Places {
        others: 1,
        builders: 0,
        lines: 1,
    };
    let panel = Panel {
        slot: 0,
        name: "Front".to_string(),
        called: "front".to_string(),
        number: 1,
        primary: true,
        required: true,
        locked: true,
        places,
        builders: List::default(),
        others: List {
            units: units.iter().map(|&u| Id::from(u)).collect(),
            from: 0,
        },
    };
    Editor(Some(Open {
        building: 0,
        settlement: 0,
        player: 1,
        design: Design::default(),
        panels: vec![panel],
        saving: None,
        ready: false,
        offered: HashSet::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_turns_a_page_a_notch_and_is_the_editors_alone_over_it() {
        let mut app = App::new();
        app.add_message::<Intent>()
            .init_resource::<AccumulatedMouseScroll>()
            .insert_resource(paging(&["a", "b", "c"]))
            .add_systems(Update, wheel);
        let world = app.world_mut();
        let shell = world.spawn(Shell(Vec::new())).id();
        let at = |cursor_over| RelativeCursorPosition {
            cursor_over,
            normalized: None,
        };
        let window = (world.spawn((crate::ui::Blocks, at(true), ChildOf(shell)))).id();
        let list = Candidates {
            slot: 0,
            shown: None,
        };
        world.spawn((list, Hovered(true)));
        // How many pages it asks for, and what's left for the map.
        let roll = |app: &mut App, y: f32| {
            app.insert_resource(AccumulatedMouseScroll {
                unit: MouseScrollUnit::Pixel,
                delta: Vec2::new(0.0, y),
            });
            app.update();
            let world = app.world_mut();
            let asked = world.resource_mut::<Messages<Intent>>().drain().count();
            (asked, world.resource::<AccumulatedMouseScroll>().delta.y)
        };
        assert_eq!(roll(&mut app, -NOTCH / 2.0), (0, 0.0));
        assert_eq!(roll(&mut app, -NOTCH / 2.0), (1, 0.0));
        app.world_mut().entity_mut(window).insert(at(false));
        assert_eq!(roll(&mut app, -NOTCH), (0, -NOTCH));
    }

    #[test]
    fn a_list_pages_by_its_places_from_its_first_unit_to_its_last() {
        let units = (0..5).map(|n| Id::from(format!("unit_{n}"))).collect();
        let mut list = List { units, from: 0 };
        let mut turned = |down| {
            list.turn(2, down);
            (list.from, list.more(2))
        };
        assert_eq!(turned(false), (0, true));
        assert_eq!(turned(true), (2, true));
        assert_eq!(turned(true), (4, false));
        assert_eq!(turned(true), (4, false));
        assert_eq!(turned(false), (2, true));
    }

    fn looks() -> Looks {
        Looks {
            places: HashMap::new(),
            builders: HashSet::new(),
            besieged: String::new(),
            toggle: 0.0,
            recruit: "Recruit".into(),
            save: "Save".into(),
            cancel: "Cancel".into(),
        }
    }

    #[test]
    fn a_part_that_stays_keeps_its_control_as_others_come_and_go_in_order() {
        use crate::components::{self, Unavailable};
        use bevy::ui_widgets::Activate;
        let mut app = App::new();
        app.add_message::<Intent>()
            .add_observer(crate::intent::send)
            .insert_resource(looks())
            .init_resource::<crate::actions::Looks>()
            .insert_resource(paging(&["a", "b", "c"]))
            .add_systems(Update, describe);
        app.world_mut().spawn((EditorControls, Node::default()));
        app.update();
        let ids = |app: &mut App| {
            let listed = components::list(app.world_mut()).into_iter();
            listed.map(|c| c.id).collect::<Vec<_>>()
        };
        let buttons = ["editor.recruit", "editor.save", "editor.cancel"];
        let with = |panel: &[&'static str]| [panel, &buttons[..]].concat();
        assert_eq!(
            ids(&mut app),
            with(&["editor.front.a", "editor.front.down"])
        );
        let down = components::read(app.world_mut(), "editor.front.down").unwrap();
        let recruit = components::activate(app.world_mut(), "editor.recruit");
        assert_eq!(recruit, Err(Unavailable::Disabled));
        // What it lists that isn't offered can be used, to no end.
        let listed = components::read(app.world_mut(), "editor.front.a").unwrap();
        assert!(!listed.disabled && listed.dimmed.is_some());

        let mut editor = app.world_mut().resource_mut::<Editor>();
        let open = editor.0.as_mut().unwrap();
        open.panels[0].turn(true);
        open.ready = true;
        open.offered.insert("b".into());
        open.design.units = vec![Some("a".into())];
        app.update();
        let panel = ["b", "up", "down", "placed"].map(|part| format!("editor.front.{part}"));
        let panel = panel.each_ref().map(String::as_str);
        assert_eq!(ids(&mut app), [&panel[..], &buttons[..]].concat());
        let still = components::read(app.world_mut(), "editor.front.down").unwrap();
        assert_eq!(still.entity, down.entity);
        let listed = components::read(app.world_mut(), "editor.front.b").unwrap();
        assert_eq!(listed.dimmed, None);
        // What's placed is only there to be looked at.
        for id in ["editor.front.placed", "editor.front.b", "editor.recruit"] {
            components::activate(app.world_mut(), id).unwrap();
        }
        let mut asked = app.world_mut().resource_mut::<Messages<Intent>>();
        let asked: Vec<_> = asked.drain().map(|i| i.0).collect();
        assert_eq!(asked, ["EditorPlace 0 b", RECRUIT]);

        // A button drawn for one uses it.
        let mut commands = app.world_mut().commands();
        let mut button = commands.spawn_empty();
        draws(&mut button, Part::Scroll(0, true));
        let entity = button.id();
        app.world_mut().flush();
        app.world_mut().trigger(Activate { entity });
        app.world_mut().flush();
        let mut asked = app.world_mut().resource_mut::<Messages<Intent>>();
        let asked: Vec<_> = asked.drain().map(|i| i.0).collect();
        assert_eq!(asked, ["EditorScroll 0 down"]);

        app.world_mut().resource_mut::<Editor>().0 = None;
        app.update();
        assert!(ids(&mut app).is_empty());
    }

    /// Runs with K2 in `K2_INSTALL`; without it, it passes having checked
    /// nothing.
    #[test]
    fn a_company_is_drawn_up_a_position_at_a_time() {
        let Some(install) = std::env::var_os("K2_INSTALL") else {
            eprintln!("skipped: set K2_INSTALL");
            return;
        };
        let mut game = tgdata::GameData::open(std::path::Path::new(&install)).unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        for depot in ["k2", "common"] {
            game.add_depot(&data.join(depot)).unwrap();
        }
        let setup = tghost::Setup {
            map: game.find_map("(1v1)Battleground").unwrap(),
            ..default()
        };
        let started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
        let sim = &started.world;
        let settlement = (sim.settlements.iter()).position(|s| s.owner != 0).unwrap();
        let owner = sim.settlements[settlement].owner;
        let at = (sim.centre_of(settlement).unwrap(), settlement);
        let looks = read(&game).unwrap();
        assert_eq!(looks.places["SlotDefinitionPanel_4"].columns(), [1, 4]);
        assert_eq!(looks.places["SlotDefinitionPanel_1"].columns(), [0, 5]);
        let names = (game.listings().iter())
            .map(|(id, l)| (id.clone(), l.name.clone()))
            .collect();
        let board = Board {
            sim,
            looks: &looks,
            names: &names,
        };
        let mut open = Open::new(&board, at, owner, None).unwrap();
        assert_eq!(open.design.template, None);
        assert!(open.panels[0].primary && !open.ready);
        assert!(open.panels.iter().all(|p| open.placed(p).is_none()));
        let slots: Vec<usize> = open.panels[1..].iter().map(|p| p.slot).collect();
        assert!(slots.is_sorted());

        // Each list's in the order of its units' names, and a press on one
        // that isn't offered does nothing.
        let front = open.panels.iter().find(|p| !p.primary && p.required);
        let front = front.expect("a front line").clone();
        let called = |unit: &Id| names[unit].to_lowercase();
        assert!(front.others.units.is_sorted_by_key(called));
        let was = open.clone();
        for listed in open.listed(&front).iter().filter(|l| !l.offered) {
            open.asked(&board, &Intent(front.place(&listed.unit)));
            assert_eq!(open, was);
        }

        // The front line picks the template, with the captain it has.
        let offered = (open.listed(&front).into_iter())
            .find(|l| l.offered)
            .expect("a unit for the front");
        open.asked(&board, &Intent(front.place(&offered.unit)));
        assert!(open.design.template.is_some() && open.ready);
        let captain = open.panels[0].clone();
        assert!(open.placed(&captain).is_some());
        assert!(open.company(sim).is_some());

        // What's required to be filled has to be before it's recruited.
        open.empty(sim, captain.slot);
        assert_eq!(open.placed(&captain), None);
        assert!(!open.ready);

        // An emptied position is kept as one, and comes back as one.
        let favourites = favourites::kept_and_read(sim, &open.design);
        assert_eq!(favourites, Some(open.design.clone()));
        open.load(&board, None);
        assert_eq!(open.design.template, None);
    }
}
