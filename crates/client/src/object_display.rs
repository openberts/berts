//! The object display: what's selected, worked out as [`Showing`] for
//! either interface to draw, with the markers their parts share so that
//! one set of systems keeps both up to date. It shows in one of the game's
//! four [`Mode`]s:
//!
//! - Simple actor, for a building or a unit on its own: its portrait over
//!   its health, and what a building, or a unit that recruits, has been
//!   asked to commission, the first with its progress; clicking one calls
//!   it off.
//! - Company, for an organization: its officer's portrait over the
//!   organization's health, a card per other unit with the unit's health, and
//!   its banner under its attack efficiency, marked where that's heading. An
//!   HQ, packed or not, has instead of the cards a place for each
//!   organization it takes, with the organization attached there or the one
//!   it's been asked for.
//! - Group, for several: a card each, up to [`MAX_SELECTED`], with the
//!   banner between its efficiency and morale, its captain's health, and
//!   a small bar for each of its [`small_bars`]; clicking one selects it
//!   alone.
//! - Settlement, for a settlement's centre: a simple actor with a place for
//!   each structure the settlement can have, in place of what's commissioned.
//!
//! Beside the title of an organization or a building is an icon for each
//! property it holds that has one, a building one unpacked into showing
//! the organization's. A part that stands for a thing, such as a unit's
//! card, says of that thing what [`Says`] has under the pointer.
//!
//! The portrait of one thing is drawn from a model: the face its template
//! names, an organization's being its commanding officer's, its owner's faction
//! where its template says so, else all of its own model. Its flat picture
//! stands in only where none of those can be drawn.

mod cards;
mod choosing;
mod controls;
mod ledger;
mod names;
mod parts;
mod portrait;
mod refresh;
mod settlement;
mod tips;

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use data::{Id, PropertyLook};
use render::portrait::Stage;
use sim::{Pause, Target, World};

use crate::ui::{self, Hint, visible};
use crate::{Loaded, Local, Orders, Screen, Selection, Sim, banners};

pub(crate) use cards::MakeUp;
pub(crate) use cards::{captain, card_groups, card_places, lone, newest_first, small_bars};
pub use choosing::choose;
use choosing::formation_property;
pub(crate) use controls::{ObjectControls, Part, describe, draws};
pub(crate) use ledger::economy_line;
pub(crate) use names::{building_called, building_name, numbered, organization_name};
pub(crate) use parts::{Holding, Parts, Shows, ShowsFrom};
use portrait::PORTRAIT_DENSITY;
pub(crate) use portrait::{MatchSun, PORTRAIT, PORTRAIT_BOX, PORTRAIT_IN};
pub use portrait::{Portrait, portray, show_portrait};
pub(crate) use refresh::{Glance, known_share, marked};
pub use refresh::{Refresh, arm, defend, fill_bars, state, tell};
pub use settlement::{Entered, enter_again};
pub(crate) use settlement::{PageDoes, Structure, does, empty_called, place_at, places};

/// How many organizations can be selected at once, as many as the group
/// display has cards for.
pub const MAX_SELECTED: usize = 6;
/// How many of an HQ's places the display has room for, and how many go
/// across before the next row.
const MAX_SLOTS: usize = 6;
const SLOTS_ACROSS: usize = 3;
/// How far from the corner of the `area` they share the `i`th of an HQ's
/// `count` places, each `slot` in size, goes: across then down, spread
/// evenly over it.
pub(crate) fn spread(i: usize, count: usize, area: Vec2, slot: Vec2) -> Vec2 {
    let rows = count.div_ceil(SLOTS_ACROSS).max(2);
    let gap = |area: f32, slot: f32, n: usize| (area - n as f32 * slot) / (n - 1) as f32;
    let step = slot + Vec2::new(gap(area.x, slot.x, SLOTS_ACROSS), gap(area.y, slot.y, rows));
    Vec2::new((i % SLOTS_ACROSS) as f32, (i / SLOTS_ACROSS) as f32) * step
}

/// The strings' key for what an HQ's empty place says under the pointer.
pub(crate) const EMPTY_SLOT: &str =
    "object_display_CompanyDisplay_HQAttached_HQAttachedOrganization_ToolTip";

/// How many properties' icons the display has places for: the rest are
/// gathered behind a marker.
pub(crate) const MAX_PROPERTIES: usize = 7;

/// How many of a building's commissions the display has places for when
/// its layout doesn't say: the rest are shown only to be there.
pub(crate) const MAX_QUEUED: usize = 6;

/// What the display shows now.
#[derive(Resource, Default)]
pub struct Showing {
    pub(crate) now: Option<(Mode, Detail)>,
    /// Whether all that's changed since it was last different is which
    /// properties' icons show.
    pub(crate) icons_only: bool,
}

/// Has the interface just put up lay its display out afresh, as it would
/// once what's shown changes.
pub fn redraw(mut showing: ResMut<Showing>) {
    showing.icons_only = false;
}

/// What of the display's layout can change while it shows the same thing.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Detail {
    /// For an HQ, what's in each of its places.
    pub(crate) slots: Vec<Place>,
    /// For a settlement, what's in each of its places.
    pub(crate) structures: Vec<Option<Structure>>,
    /// For each organization whose banner shows, the badge it wears and
    /// whether it's out of supply.
    pub(crate) banners: Vec<(usize, Option<banners::Worn>, bool)>,
    /// The properties whose icons show, those held longest first, each
    /// with what tints its icon.
    pub(crate) properties: Vec<(Id, Tint)>,
    /// The units in each place of the organizations shown, which a
    /// replacement changes.
    pub(crate) members: Vec<usize>,
    /// Whether the building shown has a supply stockpile bar: a relay's,
    /// once it's done unpacking.
    pub(crate) stockpile: bool,
    /// The thing shown alone, as the fog tells whether it's seen now.
    pub(crate) seen_as: Option<Target>,
    /// The template of the building shown, which an upgrade changes.
    pub(crate) building: Option<Id>,
    /// Who holds what's shown, which a trigger's hand-over changes.
    pub(crate) owners: Vec<u32>,
    /// What has the queue shown, if anything shown has one.
    pub(crate) recruiter: Option<Recruiter>,
    /// The templates of what's in that queue, if the player may see it:
    /// only its owner's side and their allies do.
    pub(crate) queued: Vec<String>,
}

/// What a property's icon is tinted by: where its holder has it from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tint {
    /// Its own, or its activity's: untinted.
    Plain,
    /// Its side's, such as a technology, or its own research.
    Side,
    /// What a building hands its side.
    Support,
    /// An ability's, used by its holder's side or an ally.
    Friendly,
    /// An ability's, used by an enemy.
    Enemy,
    /// An ability's, used by a side that's neither: untinted.
    Neutral,
}

/// The actor state a building is in while under siege, whose properties
/// it holds then.
const UNDER_SIEGE: &str = "under_siege";

/// Part of the display that shows only while the thing shown is seen now,
/// not only remembered: the property icons and the supply stockpile bar.
#[derive(Component, Clone, Copy)]
pub struct WhileSeen(pub(crate) Target);

/// What's in one of an HQ's places.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    Empty,
    /// The organization attached there.
    Organization(usize),
    /// What the place is held for, by where it is in the HQ's queue.
    Queued(usize),
    /// The aircraft bringing the organization the place is held for, by index
    /// into the sim's deliveries.
    Flown(usize),
}

/// Which of the game's displays shows, and what of; a change in it lays
/// the display out afresh.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Mode {
    /// A building's, or that of a unit on its own, such as a truck.
    SimpleActor(Actor),
    /// An organization's, or an HQ's, packed or not.
    Company(Actor),
    /// A settlement's, by its centre.
    Settlement(Actor),
    /// That of several organizations, in the order they were selected.
    /// Its name is the first's, which has been selected longest, and its
    /// cards go newest first: see [`newest_first`].
    Group(Vec<usize>),
}

impl Mode {
    /// The one thing it shows, if it shows one.
    pub(crate) fn actor(&self) -> Option<&Actor> {
        match self {
            Mode::SimpleActor(actor) | Mode::Company(actor) | Mode::Settlement(actor) => {
                Some(actor)
            }
            Mode::Group(_) => None,
        }
    }

    /// Whether there are formations beside it to choose between, for what
    /// has them.
    pub(crate) fn chooses_formation(&self) -> bool {
        matches!(self, Mode::Company(Actor::Organization(_)) | Mode::Group(_))
    }
}

/// What a display of one thing shows.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Actor {
    Organization(usize),
    Building(usize),
    /// One unit of the selected organization, on its own: the
    /// organization's index, then the unit's.
    Unit(usize, usize),
    /// A flare, by its id.
    Flare(u32),
}

/// What of what's selected the display shows on its own, if anything: one
/// of the organization's units, or the building of a Division HQ or at a
/// settlement's centre. It holds while that organization, or that building,
/// alone stays selected.
#[derive(Resource, Default)]
pub struct ShownAlone(pub(crate) Option<Target>);

/// A control that turns the display to a unit, or to the building of a
/// Division HQ or at a settlement's centre, on its own, with what's selected
/// left as it is.
#[derive(Component, Clone, Copy)]
pub struct ShowAlone(pub(crate) Target);

/// A portrait or a unit's card used: shows its unit or building on its own,
/// if that's still its organization's and the organization, or the
/// building, alone is selected.
pub(crate) fn show_alone(
    activate: On<Activate>,
    parts: Query<&ShowAlone>,
    sim: Res<Sim>,
    selection: Res<Selection>,
    mut alone: ResMut<ShownAlone>,
) {
    let Ok(&ShowAlone(of)) = parts.get(activate.entity) else {
        return;
    };
    if !stands_alone(&sim.0, of) {
        return;
    }
    let building = matches!(of, Target::Building(b) if selection.building() == Some(b));
    let organization = owning(&sim.0, of).is_some_and(|r| selection.organizations() == [r]);
    if organization || building {
        alone.0 = Some(of);
    }
}

/// Whether `of` can be shown on its own, as part of something else that's
/// selected.
fn stands_alone(sim: &World, of: Target) -> bool {
    let centre = |b| sim.settlement_of(b).is_some() && !sim.buildings[b].gone();
    owning(sim, of).is_some() || matches!(of, Target::Building(b) if centre(b))
}

/// A control that gives Command All for the organization at its index: the
/// selection becomes every organization of its HQ, or of it as one.
#[derive(Component, Clone, Copy)]
pub struct CommandsAll(pub(crate) usize);

/// A banner of the player's own used: selects
/// every organization attached to the HQ its organization is, or is
/// attached to; one with no HQ is left as it is. Another side's isn't
/// commanded, and would give away where its others stand.
fn command_all(
    activate: On<Activate>,
    parts: Query<&CommandsAll>,
    sim: Res<Sim>,
    local: Res<Local>,
    mut selection: ResMut<Selection>,
) {
    let Ok(&CommandsAll(r)) = parts.get(activate.entity) else {
        return;
    };
    if local.0 != Some(sim.0.organizations[r].owner) {
        return;
    }
    let Some(hq) = hq_for(&sim.0, r) else {
        return;
    };
    *selection = Selection::of(sim.0.attached(hq).collect());
}

/// The HQ the organization at `r` is, packed or unpacked, or else the
/// one it's attached to.
fn hq_for(sim: &World, r: usize) -> Option<u32> {
    let organization = &sim.organizations[r];
    let own = match organization.unpacked_into {
        Some(b) => sim.hq_of(b),
        None => sim.packed_hq(r),
    };
    own.or(organization.hq)
}

/// The organization `of` is part of, while it stands: a living unit's, or
/// the one a building unpacked from while it's still that one's.
fn owning(sim: &World, of: Target) -> Option<usize> {
    match of {
        Target::Unit(u) => (sim.units.get(u).filter(|unit| unit.alive())).map(|u| u.organization),
        Target::Building(b) => {
            let building = sim.buildings.get(b).filter(|b| !b.gone())?;
            let r = building.unpacked_from?;
            (sim.organizations[r].unpacked_into == Some(b)).then_some(r)
        }
    }
}

/// What a right click on a part of the display centres the camera on.
#[derive(Component, Clone, Copy)]
pub struct Centres(pub(crate) Says);

/// Makes a right click on `part` centre the camera on `of`.
pub(crate) fn centres(part: &mut EntityCommands, of: Says) {
    part.insert((Centres(of), Pickable::default()))
        .observe(centre);
}

/// Centres the camera on what a right-clicked part stands for.
fn centre(
    click: On<PointerClick>,
    parts: Query<&Centres>,
    sim: Res<Sim>,
    loaded: Res<Loaded>,
    mut cameras: Query<&mut render::camera::RtsCamera>,
) {
    if click.button != PointerButton::Secondary {
        return;
    }
    let at = (parts.get(click.entity).ok()).and_then(|c| centred(&sim.0, c.0));
    if let Some(at) = at {
        look_at(&loaded, &mut cameras, at);
    }
}

/// Centres the camera on the ground at `[x, y]`.
fn look_at(loaded: &Loaded, cameras: &mut Query<&mut render::camera::RtsCamera>, [x, y]: [f32; 2]) {
    let height = loaded.map.ground.height_at([x, y]);
    for mut camera in cameras {
        camera.send_to(render::space::world(x, y, height));
    }
}

/// Where centring on `of` looks: a unit while it lives, else its
/// organization, which is its building while it's unpacked into one.
fn centred(sim: &World, of: Says) -> Option<[f32; 2]> {
    let r = match of {
        Says::Unit(u) if sim.units[u].alive() => return Some(sim.position(Target::Unit(u))),
        Says::Unit(u) => sim.units[u].organization,
        Says::Organization(r) => r,
        Says::Building(b) => return Some(sim.position(Target::Building(b))),
        Says::Delivery(d) => return sim.deliveries.get(d).map(|d| d.position),
        Says::Flare(id) => return sim.flare(id).map(|f| sim.flare_position(f)),
        Says::Queued { .. } => return None,
    };
    Some(match sim.organizations[r].unpacked_into {
        Some(b) => sim.position(Target::Building(b)),
        None => sim.centre(r),
    })
}

/// A bar filled to a share of its width.
#[derive(Component, Clone, Copy)]
pub enum Fill {
    /// A unit's health.
    Unit(usize),
    /// An organization's units' health, evened out over them.
    Organization(usize),
    Building(usize),
    /// How far along the first commission in a queue is.
    Progress(Recruiter),
    /// How much of a relay's supply stockpile is left.
    Stockpile(usize),
    /// The health of a delivery's aircraft, which nothing hurts.
    Flight,
    /// The health of a position in an organization that no one fills.
    Vacant,
    /// An organization's attack efficiency.
    Efficiency(usize),
    /// An organization's morale.
    Morale(usize),
}

/// A marker on one of an organization's bars, by the organization's index.
#[derive(Component, Clone, Copy)]
pub enum Marker {
    /// On its efficiency bar, at the efficiency it's easing towards.
    Efficiency(usize),
    /// On its morale bar, at its breakpoint, the morale it breaks at.
    Breakpoint(usize),
}

impl Marker {
    /// The organization whose bar it's on.
    pub(crate) fn organization(self) -> usize {
        match self {
            Marker::Efficiency(r) | Marker::Breakpoint(r) => r,
        }
    }
}

/// The widget whose layout the efficiency bar's marker comes from, and
/// the marker's own widget within it.
const EFFICIENCY_BAR: &str = "AttackEfficiency";
const EFFICIENCY_TARGET: &str = "TargetPercentage";

/// Whose tooltip a part of the display gives under the pointer.
#[derive(Component, Clone, Copy)]
pub enum Says {
    Unit(usize),
    Building(usize),
    Organization(usize),
    /// An aircraft bringing something in, by index into the sim's
    /// deliveries.
    Delivery(usize),
    /// A flare, by its id.
    Flare(u32),
    /// What a building or unit is commissioning, by place in its queue,
    /// and whether it shows in an HQ's place, where one that waits still
    /// says how far along it is.
    Queued {
        of: Recruiter,
        place: usize,
        held: bool,
    },
}

/// What makes a part of the display give `of`'s tooltip.
pub(crate) fn says(of: Says) -> impl Bundle {
    (of, Hint(String::new()))
}

/// The line saying what an organization or building is doing.
#[derive(Component, Clone, Copy)]
pub enum Status {
    Organization(usize),
    /// A building, which says what its organization's doing if it's an
    /// HQ unpacked from one.
    Building(usize),
    /// A Division HQ's building shown on its own, which says what it's
    /// doing itself.
    Structure(usize),
    /// A unit shown on its own, which counts for nothing by itself.
    Unit(usize),
}

/// The figure by the shield: the defence of what's selected, as it stands,
/// and the colour it's in while that's its plain one, the theme's if none.
#[derive(Component, Clone, Copy)]
pub struct Defends(pub(crate) Target, pub(crate) Option<Color>);

/// The shield and its figure together, which give the defence's tooltip.
#[derive(Component, Clone, Copy)]
pub struct Shield(pub(crate) Target);

/// The figure by a weapon's icon: the main damage of the selected thing's
/// weapon, by its place among the thing's weapons, as it stands, and the
/// colour it's in while that's its plain one, the theme's if none.
#[derive(Component, Clone, Copy)]
pub struct Strikes(
    pub(crate) Target,
    pub(crate) usize,
    pub(crate) Option<Color>,
);

/// A weapon's icon and its figure together, which give the weapon's
/// tooltip.
#[derive(Component, Clone, Copy)]
pub struct Armed(pub(crate) Target, pub(crate) usize);

/// The most weapons the display shows of one thing.
pub(crate) const MOST_WEAPONS: usize = 5;
/// The game's colour for the name of an owner the player is neutral
/// towards.
const NEUTRAL: Color = Color::srgb(0.8, 0.8, 0.8);

/// A unit's picture, darkened once it's dead.
#[derive(Component)]
pub struct UnitPicture(pub(crate) usize);

/// An organization's card, which selects it alone.
#[derive(Component)]
pub struct Pick(pub(crate) usize);

/// One of what a building or unit is commissioning, by place in its
/// queue, which calls it off.
#[derive(Component)]
pub struct Queued(pub(crate) Recruiter, pub(crate) usize);

/// What has a queue of commissions: a building, or a lone unit that
/// recruits from its own list, such as a battleship, whose queue shows as
/// a building's does ([recruiting#battleship-queue]).
///
/// [recruiting#battleship-queue]: ../../../docs/spec/recruiting.toml
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Recruiter {
    Building(usize),
    /// By index into the sim's units.
    Unit(usize),
}

impl Recruiter {
    /// What it's been asked for, first the one under way.
    pub(crate) fn queue(self, sim: &World) -> &VecDeque<sim::Commission> {
        static EMPTY: VecDeque<sim::Commission> = VecDeque::new();
        match self {
            Recruiter::Building(b) => &sim.buildings[b].queue,
            Recruiter::Unit(u) => sim.yard(u).map_or(&EMPTY, |y| &y.queue),
        }
    }

    /// Game seconds spent on the first of its queue.
    fn progress(self, sim: &World) -> f32 {
        match self {
            Recruiter::Building(b) => sim.buildings[b].progress,
            Recruiter::Unit(u) => sim.yard(u).map_or(0.0, |y| y.progress),
        }
    }

    /// Why its queue is held up, if it is.
    fn paused(self, sim: &World) -> Option<&Pause> {
        match self {
            Recruiter::Building(b) => sim.buildings[b].paused.as_ref(),
            Recruiter::Unit(u) => sim.yard(u).and_then(|y| y.paused.as_ref()),
        }
    }

    fn owner(self, sim: &World) -> u32 {
        match self {
            Recruiter::Building(b) => sim.buildings[b].owner,
            Recruiter::Unit(u) => sim.organizations[sim.units[u].organization].owner,
        }
    }

    /// The command calling off the commission with id `commission`.
    fn cancel(self, sim: &World, commission: u32) -> sim::Command {
        match self {
            Recruiter::Building(building) => sim::Command::CancelCommission {
                building,
                commission,
            },
            Recruiter::Unit(u) => sim::Command::CancelFrom {
                organization: sim.units[u].organization,
                commission,
            },
        }
    }
}

/// What the display is drawn with, loaded with the match.
#[derive(Resource)]
#[cfg_attr(test, derive(Default))]
pub struct Looks {
    /// Templates' and technologies' names, by id.
    pub(crate) names: HashMap<Id, String>,
    /// What each template says of itself and shows its defence by.
    pub(crate) listings: Arc<HashMap<Id, data::Listing>>,
    /// Each resource's glyph, by the resource's id.
    pub(crate) glyphs: HashMap<Id, Handle<Image>>,
    /// The paths of our own interface's icons for resources, by the
    /// resource's id, drawn in place of their glyphs.
    pub(crate) icons: HashMap<Id, String>,
    pub(crate) strings: Arc<data::Strings>,
    /// What each actor state is called, by its id.
    pub(crate) state_names: HashMap<Id, String>,
    /// The map's own text, for the names it gives things and sides.
    pub(crate) map: Arc<data::Strings>,
    /// How each property that has an icon shows, by id: the shared ones,
    /// and under ids of their own those of `formations`.
    pub(crate) properties: HashMap<Id, PropertyLook>,
    /// The properties an organization in each formation holds, by the
    /// formation's id.
    pub(crate) formations: HashMap<Id, Vec<Id>>,
    /// The property an organization of each template holds while its
    /// formation is broken, by template, for those with one that shows.
    pub(crate) broken: HashMap<Id, Id>,
    /// The properties a building holds while it's under siege.
    pub(crate) besieged: Vec<Id>,
    /// What tints the icons of properties from a side and from a
    /// building, by [`Tint::Side`] and [`Tint::Support`].
    pub(crate) side_tint: Color,
    pub(crate) support_tint: Color,
    /// What tints the icons of properties abilities gave, by
    /// [`Tint::Friendly`] and [`Tint::Enemy`].
    pub(crate) friendly_tint: Color,
    pub(crate) enemy_tint: Color,
    /// How each formation shows on its button, by its id.
    pub(crate) formation_looks: Arc<HashMap<Id, data::FormationLook>>,
    /// Each technology's research button icon, by id, for what's being
    /// researched.
    pub(crate) technologies: HashMap<Id, String>,
    /// What an organization of each template is made up of, as its template
    /// has it, for those with a layout: see [`Looks::make_up`].
    pub(crate) make_ups: HashMap<Id, MakeUp>,
    /// The names of experience levels, by their properties' ids.
    pub(crate) levels: HashMap<Id, String>,
    /// The game's words for speeds, each with the speeds it's for.
    pub(crate) speeds: Vec<([f32; 2], String)>,
    /// What colours a tooltip's figure above, below and at its plain value.
    pub(crate) modifiers: [Color; 3],
    /// The templates that can be recruited, in the order the data has them.
    pub(crate) recruitables: Vec<Id>,
    /// What each building can be rebuilt into, by template.
    pub(crate) upgrades: HashMap<Id, Vec<Id>>,
    /// The properties each template gives others, by template.
    pub(crate) supports: HashMap<Id, Vec<Id>>,
    /// The archive path of the picture marking a point on an
    /// organization's bars, if the layouts have one: the efficiency
    /// bar's, which the morale bar shares.
    pub(crate) marker: Option<String>,
}

/// A property that shows on a row: its id, its icon's path, its tooltip and
/// the colour its icon's in.
pub(crate) type PropertyTip = (Id, String, String, Color);

impl Looks {
    /// What `organization` is made up of while it's whole: to its own design
    /// where it has one, else as its template has it.
    pub(crate) fn make_up(&self, organization: &sim::Organization) -> Option<Cow<'_, MakeUp>> {
        let own = self.make_ups.get(&organization.template)?;
        Some(match &organization.design {
            Some(design) if own.fits(design) => Cow::Owned(own.designed(design)),
            _ => Cow::Borrowed(own),
        })
    }

    /// The icon, tooltip and tint of each of `properties` that has a
    /// look, as many as the display has places for, and a tooltip listing
    /// the rest if there are more.
    pub(crate) fn property_tips(
        &self,
        properties: &[(Id, Tint)],
    ) -> (Vec<PropertyTip>, Option<String>) {
        let mut tips: Vec<_> = (properties.iter())
            .filter_map(|(id, tint)| Some((id, self.properties.get(id)?, tint)))
            .map(|(id, look, tint)| {
                let said = std::iter::once(look.name.clone()).chain(look.lines.iter().cloned());
                (
                    id.clone(),
                    look.icon.clone(),
                    said.collect::<Vec<_>>().join("\n"),
                    self.tint(*tint),
                )
            })
            .collect();
        let more = tips.split_off(tips.len().min(MAX_PROPERTIES));
        let more = (!more.is_empty()).then(|| {
            let tip = std::iter::once(self.said("additional_properties"));
            tip.chain(more.into_iter().map(|(_, _, tip, _)| tip))
                .collect::<Vec<_>>()
                .join("\n")
        });
        (tips, more)
    }

    /// The colour a property's icon is in, by where it came from.
    pub(crate) fn tint(&self, tint: Tint) -> Color {
        match tint {
            Tint::Plain | Tint::Neutral => Color::WHITE,
            Tint::Side => self.side_tint,
            Tint::Support => self.support_tint,
            Tint::Friendly => self.friendly_tint,
            Tint::Enemy => self.enemy_tint,
        }
    }

    /// What the game's strings have under `key`.
    pub(crate) fn said(&self, key: &str) -> String {
        self.strings.get(key).cloned().unwrap_or_default()
    }

    /// The game's word for `speed`, if it has one.
    pub(crate) fn pace(&self, speed: f32) -> Option<&str> {
        let mut paces = self.speeds.iter();
        let (_, word) = paces.find(|(r, _)| (r[0]..r[1]).contains(&speed))?;
        Some(word)
    }

    /// What the game calls a template, technology or property.
    pub(crate) fn named(&self, id: &Id) -> Option<String> {
        (self.names.get(id).cloned())
            .or_else(|| self.properties.get(id).map(|l| l.name.clone()))
            .filter(|n| !n.is_empty())
    }

    /// The game's name for an actor state, e.g. `mind_resting`.
    fn state(&self, ids: &str) -> String {
        (self.state_names.get(&Id::from(ids)).cloned()).unwrap_or_default()
    }
}

/// Loads what selections are shown with, and the stage portraits are
/// posed on, for either interface.
pub fn setup(
    mut commands: Commands,
    loaded: Res<Loaded>,
    mut cache: ResMut<ui::ImageCache>,
    mut images: ResMut<Assets<Image>>,
) {
    let width = (PORTRAIT.x * PORTRAIT_DENSITY).round() as u32;
    let stage = Stage::new(&mut commands, &mut images, width);
    commands
        .entity(stage.camera())
        .insert(DespawnOnExit(Screen::Match));
    commands.insert_resource(stage);
    let game = &loaded.game;
    let layouts = game.layouts();
    let components = game.organization_components();
    let make_ups = (components.into_iter()).filter_map(|(id, o)| {
        let layout = Arc::new(layouts.get(&o.layout)?.clone());
        Some((id, MakeUp::of(&layout, &o.slots)))
    });
    let (technologies, listings) = (game.technologies(), game.listings());
    let names = (technologies
        .iter()
        .map(|(id, t)| (id.clone(), t.name.clone())))
    .chain((listings.iter()).map(|(id, l)| (id.clone(), l.name.clone())));
    let glyphs = crate::ui::glyphs(game, &mut images, &mut cache);
    let mut properties: HashMap<Id, PropertyLook> = (*game.property_looks()).clone();
    let mut formations = HashMap::new();
    for (formation, look) in game.formation_looks().iter() {
        let held = look.properties.iter().enumerate().map(|(n, look)| {
            let id = formation_property(formation, n);
            properties.insert(id.clone(), look.clone());
            id
        });
        formations.insert(formation.clone(), held.collect());
    }
    let mut broken = HashMap::new();
    for (template, look) in game.broken_looks() {
        let id = Id::from(format!("{template}/broken"));
        properties.insert(id.clone(), look);
        broken.insert(template, id);
    }
    let colour = |c: Option<[f32; 3]>, or: Color| c.map_or(or, Color::srgb_from_array);
    commands.insert_resource(Looks {
        make_ups: make_ups.collect(),
        levels: game.level_names(),
        speeds: game.speed_words(),
        modifiers: {
            let [up, down, level] = game.modifier_colours();
            [
                colour(up, Color::srgb(0.0, 1.0, 0.0)),
                colour(down, Color::srgb(1.0, 0.0, 0.0)),
                colour(level, Color::WHITE),
            ]
        },
        recruitables: game.recruitables(),
        upgrades: game.upgrades(),
        supports: game.support_properties(),
        names: names.collect(),
        listings: listings.clone(),
        glyphs,
        icons: crate::ui::resource_icons(game),
        strings: game.strings(),
        state_names: game.state_names(),
        map: loaded.map.strings.clone(),
        properties,
        formations,
        broken,
        besieged: game.state_properties(UNDER_SIEGE),
        side_tint: colour(
            game.technology_property_colour(),
            Color::srgb(1.0, 1.0, 0.0),
        ),
        support_tint: colour(game.support_property_colour(), Color::srgb(0.0, 0.0, 1.0)),
        friendly_tint: colour(game.friendly_property_colour(), Color::srgb(0.0, 1.0, 0.0)),
        enemy_tint: colour(game.enemy_property_colour(), Color::srgb(1.0, 0.0, 0.0)),
        formation_looks: game.formation_looks(),
        technologies: (technologies.iter())
            .filter_map(|(id, t)| Some((id.clone(), t.icon.clone()?)))
            .collect(),
        marker: efficiency_target(&game.game_widgets()),
    });
    commands.insert_resource(Showing::default());
    commands.insert_resource(ShownAlone::default());
    commands.insert_resource(Entered::default());
}

/// The archive path of the picture marking where an efficiency bar is
/// heading, from the layouts.
fn efficiency_target(widgets: &[data::widgets::Widget]) -> Option<String> {
    let bar = widgets.iter().find_map(|w| w.find(EFFICIENCY_BAR))?;
    let marker = bar.find(EFFICIENCY_TARGET)?;
    (marker.parts.iter()).find_map(|p| p.texture.clone())
}

/// Hides what shows only while the thing shown is seen now, as the fog
/// covers it.
pub fn hide_remembered(
    sim: Res<Sim>,
    fog: Option<Res<crate::fog::Fog>>,
    mut parts: Query<(&WhileSeen, &mut Visibility)>,
) {
    for (of, mut shown) in &mut parts {
        shown.set_if_neq(visible(seen_now(&sim.0, fog.as_deref(), of.0)));
    }
}

/// Whether the player sees `of` now, rather than only remembering it.
fn seen_now(sim: &World, fog: Option<&crate::fog::Fog>, of: Target) -> bool {
    fog.is_none_or(|f| {
        f.lifted
            || match of {
                Target::Unit(u) => f.shows_organization(sim, sim.units[u].organization),
                Target::Building(b) => f.building(b) == crate::fog::Look::Shown,
            }
    })
}

pub(crate) fn picture_node(picture: Option<Handle<Image>>) -> ImageNode {
    ImageNode::new(picture.unwrap_or_default())
}

/// An organization's card used: selects it alone, in place of any
/// building, or takes it out of the selection if it's in it and the click
/// is one that [adds](crate::commanding::queuing).
pub(crate) fn pick(
    activate: On<Activate>,
    cards: Query<&Pick>,
    keys: Res<ButtonInput<KeyCode>>,
    mut selection: ResMut<Selection>,
) {
    let Ok(&Pick(r)) = cards.get(activate.entity) else {
        return;
    };
    if crate::commanding::queuing(&keys) && selection.organizations().contains(&r) {
        selection.retain_organizations(|&s| s != r);
    } else {
        *selection = Selection::Organizations(vec![r]);
    }
}

/// One of a building's or unit's commissions used: calls it off.
pub(crate) fn cancel(
    activate: On<Activate>,
    places: Query<&Queued>,
    local: Res<Local>,
    sim: Res<Sim>,
    entered: Option<Res<Entered>>,
    mut orders: ResMut<Orders>,
) {
    if entered.is_some_and(|e| e.again) {
        return;
    }
    if let (Ok(&Queued(of, place)), Some(player)) = (places.get(activate.entity), local.0) {
        // By id, as what's at that place may change before it's carried out.
        if let Some(c) = of.queue(&sim.0).get(place) {
            let _ = orders.give(&sim.0, player, of.cancel(&sim.0, c.id));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_shift_click_on_a_selected_card_takes_it_out() {
        let clicked = |selected: Selection, card: usize, key: Option<KeyCode>| {
            let mut app = App::new();
            app.insert_resource(selected)
                .init_resource::<ButtonInput<KeyCode>>()
                .add_observer(pick);
            if let Some(key) = key {
                let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
                keys.press(key);
            }
            let entity = app.world_mut().spawn(Pick(card)).id();
            app.world_mut().trigger(Activate { entity });
            app.world_mut().flush();
            app.world().resource::<Selection>().organizations().to_vec()
        };
        let three = || Selection::Organizations(vec![4, 5, 6]);
        assert_eq!(clicked(three(), 5, None), [5]);
        assert_eq!(clicked(three(), 5, Some(KeyCode::ShiftLeft)), [4, 6]);
        assert_eq!(clicked(three(), 5, Some(KeyCode::ControlLeft)), [4, 6]);
        // An HQ's place holds one that isn't selected.
        let hq = Selection::Building(0);
        assert_eq!(clicked(hq, 5, Some(KeyCode::ShiftLeft)), [5]);
    }

    #[test]
    fn the_efficiency_marker_comes_from_its_bars_layout() {
        use data::widgets::{ViewElement, Widget};
        let widget = |name: &str, parts, children| Widget {
            name: name.into(),
            kind: None,
            visible: true,
            view: None,
            parts,
            children,
            videos: Vec::new(),
            fields: Default::default(),
        };
        let decal = ViewElement {
            name: "Decal".into(),
            kind: None,
            bounds: Default::default(),
            when: Vec::new(),
            texture: Some("UI/Game/ObjectDisplay/TargetPercentageBar.tga".into()),
            colour: [1.0; 3],
            text: None,
            font: None,
            justify: None,
            tiles: None,
            scenes: Vec::new(),
            fields: Default::default(),
            children: Vec::new(),
        };
        let marker = widget(EFFICIENCY_TARGET, vec![decal], Vec::new());
        let bar = widget(EFFICIENCY_BAR, Vec::new(), vec![marker]);
        let display = widget("CompanyDisplay", Vec::new(), vec![bar]);
        let layouts = [widget("ObjectDisplay", Vec::new(), vec![display])];
        assert_eq!(
            efficiency_target(&layouts).as_deref(),
            Some("UI/Game/ObjectDisplay/TargetPercentageBar.tga")
        );
        assert_eq!(efficiency_target(&layouts[0].children[0].children), None);
    }

    #[test]
    fn centring_on_an_organization_looks_at_its_building_while_unpacked() {
        let mut sim = unpacked_hq();
        let u = sim.organizations[0].units[0];
        assert_eq!(
            centred(&sim, Says::Unit(u)),
            Some(sim.position(Target::Unit(u)))
        );
        assert_eq!(centred(&sim, Says::Organization(0)), Some(sim.centre(0)));
        sim.organizations[0].unpacked_into = Some(0);
        let building = Some(sim.position(Target::Building(0)));
        assert_eq!(centred(&sim, Says::Organization(0)), building);
        assert_eq!(centred(&sim, Says::Building(0)), building);
    }

    /// A match whose player 1 has a relay, building 0, unpacked from its
    /// organization 0.
    pub(super) fn unpacked_hq() -> World {
        let mut sim = hq_by(sim::Rules::default());
        sim.buildings[0].unpacked_from = Some(0);
        sim
    }

    /// A match played by `rules` whose player 1 has a relay, building 0.
    pub(super) fn hq_by(mut rules: sim::Rules) -> World {
        let supply = data::Supply {
            range: 30.0,
            relay: true,
            stockpile_max: 60.0,
        };
        rules.supplies.insert(Id::from("hq"), supply);
        let mut sim = crate::orders::testing::fresh_by(rules);
        let hq = map::Building {
            id: 9,
            template: "hq".into(),
            owner: 1,
            position: [20.0, 20.0],
            facing: [0.0, -1.0],
            fighter: Default::default(),
            health: 1.0,
            zone: None,
            members: Vec::new(),
            obstacle: None,
            deploy: None,
            organization: None,
            awake: false,
            stockpile: 0.0,
            states: Vec::new(),
            uncommanded: false,
        };
        sim.add_buildings(&[hq]);
        sim
    }

    /// A match whose player 1 has a settlement with places for two
    /// structures: its centre, building 0, and a mill, building 1.
    pub(crate) fn town() -> World {
        let mut rules = sim::Rules::default();
        let level = data::SettlementLevel {
            centre: "hq".into(),
            max_structures: 2,
            pieces: [None, None, None],
        };
        let plan = data::SettlementPlan {
            levels: vec![level],
            ..default()
        };
        rules.zones.plans.insert("town".into(), plan);
        let mut sim = hq_by(rules);
        sim.buildings[0].state = sim::State::Standing;
        let mut mill = sim.buildings[0].clone();
        (mill.id, mill.template) = (11, "mill".into());
        sim.buildings.push(mill);
        sim.settlements.push(map::Settlement {
            id: 10,
            template: "town".into(),
            owner: 1,
            centre: 9,
            structures: vec![11],
            walls: Vec::new(),
            layout: None,
        });
        sim
    }

    #[test]
    fn command_all_takes_the_hq_an_organization_is_attached_to() {
        let mut sim = crate::orders::testing::fresh();
        assert_eq!(hq_for(&sim, 0), None);
        sim.organizations[0].hq = Some(77);
        assert_eq!(hq_for(&sim, 0), Some(77));
    }
}
