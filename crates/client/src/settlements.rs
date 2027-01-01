//! The Settlement Management page, one of the [display
//! panels](crate::displays): the player's own settlements, each with its
//! name, what it counts for in the economy, and its places for structures
//! on one line ([object-display#management-page-places]), in the order the
//! player came by them ([object-display#management-page-list]). What it
//! lists is [`Listed`] and its controls are [`Part`]s, shared by both
//! interfaces, which each draw them.
//!
//! [object-display#management-page-list]: ../../../docs/spec/object-display.toml
//! [object-display#management-page-places]: ../../../docs/spec/object-display.toml

use bevy::prelude::*;
use sim::World;

use crate::components::{Control, ControlOf};
use crate::displays::{self, Displays, Panel};
use crate::fog::Fog;
use crate::hud;
use crate::intent::{Intent, asked};
use crate::object_display::{self, Looks, PageDoes, Structure};
use crate::placing::AutoPlacing;
use crate::{Local, Screen, Sim};

/// The button that opens and closes it, which its key presses too.
pub(crate) const BUTTON: &str = "ButtonCityManagement";
/// Its layout, and where the hotkey files bind the keys heard while it's
/// up.
pub(crate) const WIDGET: &str = "CityManagement";
/// What either interface's button that opens it is
/// [`called`](crate::ui::called).
pub(crate) const CALLED: &str = "panel.settlements";

/// The page's button that has the game pick where structures go.
pub(crate) const AUTO_PLACE: &str = "ButtonAutoPlacement";

/// The strings' keys for the page's heading, and for what its button says
/// beside it and under the pointer.
pub(crate) const TITLE: &str = "city_management_display_Child_text";
pub(crate) const AUTO_PLACE_SAYS: &str = "city_management_display_Child_text_2";
pub(crate) const AUTO_PLACE_TIP: &str = "city_management_display_ButtonAutoPlacement_tooltip";

/// Whether `game` has the page.
pub(crate) fn offered(game: &data::GameData) -> bool {
    game.interface_flags().side_panel && game.game_widgets().iter().any(|w| w.name == WIDGET)
}

/// The settlements the page lists, brought up to date while it's open, and
/// changed only when they do.
#[derive(Resource, Default)]
pub(crate) struct Listed(pub Vec<Row>);

/// The ids of the centres of the player's settlements, in the order they
/// came by them, and who that player is. Those they start with are in the
/// map's order.
#[derive(Resource, Default)]
struct Gained {
    player: Option<u32>,
    centres: Vec<u32>,
}

impl Gained {
    /// Brings it up to date with what `player` has in `sim`.
    fn follow(&mut self, sim: &World, player: Option<u32>) {
        if self.player != player {
            *self = Gained {
                player,
                centres: Vec::new(),
            };
        }
        let has = |b: usize| {
            let centre = &sim.buildings[b];
            Some(centre.owner) == player
                && centre.standing()
                && !centre.constructing
                && sim.settlement_of(b).is_some()
        };
        let now: Vec<u32> = (0..sim.buildings.len())
            .filter(|&b| has(b))
            .map(|b| sim.buildings[b].id)
            .collect();
        self.centres.retain(|id| now.contains(id));
        for id in now {
            if !self.centres.contains(&id) {
                self.centres.push(id);
            }
        }
    }
}

/// One settlement's row.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Row {
    pub name: String,
    pub besieged: bool,
    /// Its centre, which has the first place.
    pub centre: Structure,
    /// What fills each of its places for structures.
    pub places: Vec<Option<Structure>>,
}

/// What the page's controls are on.
#[derive(Component)]
pub(crate) struct PageControls;

/// One of the page's controls, by its settlement's row.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Centre(usize),
    /// One of the places for structures, by its place among them.
    Place(usize, usize),
}

/// Where the page's rows are brought up to date and its controls
/// described, for what draws them to go after.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Refresh;

pub struct SettlementsPlugin;

impl Plugin for SettlementsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Listed>()
            .init_resource::<Gained>()
            .add_systems(
                OnEnter(Screen::Match),
                |mut listed: ResMut<Listed>, mut gained: ResMut<Gained>| {
                    listed.0.clear();
                    *gained = Gained::default();
                },
            )
            .add_systems(
                Update,
                (
                    (
                        gain.run_if(resource_exists_and_changed::<Sim>),
                        refresh,
                        describe,
                    )
                        .chain()
                        .in_set(Refresh)
                        .after(displays::Keys)
                        .before(hud::Draw)
                        .run_if(resource_exists::<Looks>),
                    toggle_auto_placing
                        .after(crate::keys::send)
                        .before(hud::controls::Keep),
                )
                    .run_if(in_state(Screen::Match)),
            );
    }
}

/// Notes the settlements the player gains and loses, whether or not the
/// page is open to list them.
fn gain(sim: Res<Sim>, local: Res<Local>, mut gained: ResMut<Gained>) {
    gained.follow(&sim.0, local.0);
}

/// The row of each settlement whose centre's id is among `centres`.
fn rows(sim: &World, looks: &Looks, fog: Option<&Fog>, centres: &[u32]) -> Vec<Row> {
    (centres.iter())
        .filter_map(|&id| {
            let b = sim.buildings.iter().position(|b| b.id == id)?;
            sim.structure_places(b, |_| true)?;
            let building = &sim.buildings[b];
            Some(Row {
                name: object_display::building_called(sim, looks, b),
                besieged: building.besieged.is_some(),
                centre: Structure {
                    building: b,
                    template: building.template.clone(),
                    going_up: building.going_up(),
                },
                places: object_display::places(sim, fog, b),
            })
        })
        .collect()
}

/// Brings the [`Listed`] rows up to date while the page's open: at once on
/// opening, then once a second.
#[allow(clippy::too_many_arguments)]
fn refresh(
    displays: Res<Displays>,
    mut refreshed: bevy::ecs::system::Local<Option<f64>>,
    mut listed: ResMut<Listed>,
    looks: Res<Looks>,
    real: Res<Time<Real>>,
    sim: Res<Sim>,
    gained: Res<Gained>,
    fog: Option<Res<Fog>>,
) {
    if !displays.due(Panel::Settlements, &mut refreshed, real.elapsed_secs_f64()) {
        return;
    }
    let rows = rows(&sim.0, &looks, fog.as_deref(), &gained.centres);
    if listed.0 != rows {
        listed.0 = rows;
    }
}

/// Describes each row's places whenever the rows change.
fn describe(
    mut commands: Commands,
    listed: Res<Listed>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    page: Single<Entity, With<PageControls>>,
    had: Query<Entity, With<Part>>,
) {
    if !listed.is_changed() {
        return;
    }
    for part in &had {
        commands.entity(part).despawn();
    }
    let id = |b: usize| sim.0.buildings[b].id;
    for (r, row) in listed.0.iter().enumerate() {
        let of = format!("settlements.{}", id(row.centre.building));
        let mut part = |part: Part, called: String, words: String, does: PageDoes| {
            let control = (Control::new(called, words), ControlOf(*page), part);
            object_display::does(&mut commands.spawn(control), does);
        };
        let centre = row.centre.building;
        part(
            Part::Centre(r),
            format!("{of}.centre"),
            row.name.clone(),
            PageDoes::EnterCentre(centre),
        );
        let mut empty = 0;
        for (i, place) in row.places.iter().enumerate() {
            let (called, words, does) = match place {
                Some(s) => (
                    format!("{of}.structure.{}", id(s.building)),
                    object_display::building_called(&sim.0, &looks, s.building),
                    PageDoes::Enter(s.building),
                ),
                None => {
                    empty += 1;
                    let nth = if empty > 1 {
                        format!(":{empty}")
                    } else {
                        String::new()
                    };
                    (
                        format!("{of}.empty{nth}"),
                        object_display::empty_called(&looks),
                        PageDoes::BuildIn(centre),
                    )
                }
            };
            part(Part::Place(r, i), called, words, does);
        }
    }
}

/// Has the game pick where structures go, or leaves it to the player, as
/// the page's button asks ([settlements#structure-place-choice]).
///
/// [settlements#structure-place-choice]: ../../../docs/spec/settlements.toml
fn toggle_auto_placing(mut intents: MessageReader<Intent>, mut placing: ResMut<AutoPlacing>) {
    if asked(&mut intents, AUTO_PLACE) {
        placing.0 = !placing.0;
    }
}

/// How far a list `shown` tall, scrolled `at` with `was` rows each `tall`,
/// is scrolled with `now` of them, rows coming and going at its end
/// whichever settlements were gained and lost
/// ([interface#viewport-items-change]).
///
/// [interface#viewport-items-change]: ../../../docs/spec/interface.toml
pub(crate) fn scrolled(at: f32, was: usize, now: usize, tall: f32, shown: f32) -> f32 {
    let most = |rows: usize| (rows as f32 * tall - shown).max(0.0);
    let lost = was.saturating_sub(now) as f32;
    let at = (at - lost * tall).max(0.0);
    match now > was && at >= most(was) {
        true => most(now),
        false => at.min(most(now)),
    }
}

/// How places go along a settlement's line, from its layout.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Along {
    /// How wide the line is.
    pub width: f32,
    /// How wide a place is.
    pub place: f32,
    /// Between the line's ends and the places nearest them.
    pub border: f32,
    /// Between the centre's place and the first structure's.
    pub gap: f32,
}

impl Along {
    /// The most places for structures there's room for, which sets how far
    /// apart they are however many there are.
    const MOST: f32 = 7.0;

    /// How far along the line the `i`th structure's place starts, a unit
    /// being `scale` of the screen's pixels.
    pub(crate) fn structure(&self, i: usize, scale: f32) -> f32 {
        let first = self.border + self.place + self.gap;
        let last = self.width - self.border - self.place;
        let step = (last - first) / (Self::MOST - 1.0);
        first + i as f32 * (step * scale).floor() / scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Selection;
    use crate::actions::{Menu, Page};
    use crate::components;
    use crate::messages::Failed;
    use crate::object_display::tests::town;
    use crate::object_display::{Entered, ShownAlone};
    use sim::Target;

    #[test]
    fn the_page_waits_for_a_match() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            SettlementsPlugin,
        ))
        .insert_state(Screen::MainMenu);
        app.update();
    }

    #[test]
    fn places_go_along_the_line_as_if_there_were_seven() {
        // `object-display#management-page-places`
        let along = Along {
            width: 370.0,
            place: 38.0,
            border: 5.0,
            gap: 20.0,
        };
        assert_eq!(along.structure(0, 1.0), 63.0);
        assert_eq!(along.structure(1, 1.0), 107.0);
        assert_eq!(along.structure(6, 1.0) + 38.0, 365.0);
        // A step of 44 is 51.56 pixels at 900 high, of which 51 are kept.
        let scale = 900.0 / 768.0;
        assert_eq!(along.structure(1, scale), 63.0 + 51.0 / scale);
    }

    #[test]
    fn a_row_is_the_players_own_settlement_and_red_under_siege() {
        // `object-display#management-page-places`
        let mut sim = town();
        let looks = Looks::default();
        let row = |sim: &World, player| {
            let mut gained = Gained::default();
            gained.follow(sim, Some(player));
            rows(sim, &looks, None, &gained.centres)
        };
        let listed = row(&sim, 1);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].centre.building, 0);
        let filled: Vec<_> = (listed[0].places.iter())
            .map(|p| p.as_ref().map(|s| s.building))
            .collect();
        assert_eq!(filled, [Some(1), None]);
        assert!(!listed[0].besieged);
        sim.buildings[0].besieged = Some(0.0);
        assert!(row(&sim, 1)[0].besieged);
        assert!(row(&sim, 2).is_empty());
        // One being upgraded keeps its row, but a site or a wreck has none.
        sim.buildings[0].constructing = true;
        assert!(row(&sim, 1).is_empty());
        sim.buildings[0].constructing = false;
        sim.buildings[0].state = sim::State::Disabled;
        assert!(row(&sim, 1).is_empty());
    }

    #[test]
    fn settlements_run_in_the_order_they_were_gained() {
        // `object-display#management-page-list`
        let mut sim = town();
        for (id, settlement) in [(20, 21), (22, 23)] {
            let mut centre = sim.buildings[0].clone();
            centre.id = id;
            sim.buildings.push(centre);
            let mut made = sim.settlements[0].clone();
            (made.id, made.centre, made.structures) = (settlement, id, Vec::new());
            sim.settlements.push(made);
        }
        let mut gained = Gained::default();
        gained.follow(&sim, Some(1));
        assert_eq!(gained.centres, [9, 20, 22]);
        // Lost, and then won back.
        sim.buildings[0].owner = 2;
        gained.follow(&sim, Some(1));
        assert_eq!(gained.centres, [20, 22]);
        sim.buildings[0].owner = 1;
        gained.follow(&sim, Some(1));
        assert_eq!(gained.centres, [20, 22, 9]);
    }

    #[test]
    fn the_list_follows_its_end_as_it_grows_and_gives_up_what_goes() {
        // `interface#viewport-items-change`, `object-display#management-page-list`
        let at = |from, was, now| scrolled(from, was, now, 77.0, 455.0);
        assert_eq!(at(0.0, 5, 6), 7.0);
        // Filled in one go.
        assert_eq!(at(0.0, 0, 5), 0.0);
        assert_eq!(at(0.0, 0, 8), 161.0);
        // Scrolled back from the end, it stays.
        assert_eq!(at(50.0, 8, 9), 50.0);
        assert_eq!(at(161.0, 8, 9), 238.0);
        assert_eq!(at(161.0, 8, 7), 84.0);
        assert_eq!(at(50.0, 8, 7), 0.0);
        assert_eq!(at(7.0, 6, 5), 0.0);
        assert_eq!(at(50.0, 8, 8), 50.0);
    }

    /// The town's page open to player 1, with nothing selected.
    fn open() -> App {
        let mut app = App::new();
        app.insert_resource(Sim(town()))
            .insert_resource(Local(Some(1)))
            .insert_resource(Displays::showing(Panel::Settlements))
            .insert_resource(AutoPlacing(true))
            .insert_resource(Page::Orders)
            .init_resource::<Looks>()
            .init_resource::<Listed>()
            .init_resource::<Gained>()
            .init_resource::<Selection>()
            .init_resource::<ShownAlone>()
            .init_resource::<Entered>()
            .init_resource::<object_display::Showing>()
            .init_resource::<Time<Real>>()
            .add_message::<Failed>()
            .add_message::<Intent>()
            .add_systems(
                Update,
                (
                    (gain, refresh, describe).chain(),
                    toggle_auto_placing,
                    object_display::choose,
                ),
            );
        app.world_mut().spawn((PageControls, Node::default()));
        app.update();
        app
    }

    fn used(app: &mut App, id: &str) -> (Option<usize>, Option<Target>, Page) {
        components::activate(app.world_mut(), id).unwrap();
        app.update();
        let world = app.world();
        (
            world.resource::<Selection>().building(),
            world.resource::<ShownAlone>().0,
            *world.resource::<Page>(),
        )
    }

    #[test]
    fn a_place_selects_its_structure_and_the_centres_shows_it_alone() {
        // `object-display#filled-place-click`, `object-display#settlement-portrait-click`
        let mut app = open();
        let (centre, mill) = ("settlements.9.centre", "settlements.9.structure.11");
        let alone = Some(Target::Building(0));
        assert_eq!(used(&mut app, centre), (Some(0), alone, Page::Orders));
        assert_eq!(used(&mut app, mill), (Some(1), None, Page::Orders));
        // Selected again any other way, its places are back.
        used(&mut app, centre);
        *app.world_mut().resource_mut::<Selection>() = Selection::Building(0);
        app.update();
        assert_eq!(app.world().resource::<ShownAlone>().0, None);
    }

    #[test]
    fn an_empty_place_selects_the_centre_and_opens_the_menu_of_structures() {
        // `object-display#empty-place-click`
        let mut app = open();
        let menu = Page::Menu(Menu::Structures);
        let alone = Some(Target::Building(0));
        let empty = "settlements.9.empty";
        assert_eq!(used(&mut app, empty), (Some(0), alone, menu));
    }

    #[test]
    fn its_button_turns_placing_structures_over() {
        // `settlements#structure-place-choice`
        let mut app = open();
        let placing = |app: &App| app.world().resource::<AutoPlacing>().0;
        for on in [false, true] {
            app.world_mut().write_message(Intent::from(AUTO_PLACE));
            app.update();
            assert_eq!(placing(&app), on);
        }
    }
}
