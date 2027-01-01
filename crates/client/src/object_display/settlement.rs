//! A settlement's places for structures
//! ([object-display#places-shown]): what fills each, and what using them
//! does.
//!
//! [object-display#places-shown]: ../../../../docs/spec/object-display.toml

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;
use data::Id;
use render::camera::RtsCamera;
use sim::{Target, World};

use super::names::named;
use super::{Looks, ShownAlone, building_name, look_at, seen_now};
use crate::actions::{Menu, Page};
use crate::fog::{Fog, Look};
use crate::messages::{About, Failed};
use crate::ui::DOUBLE_CLICK;
use crate::{Loaded, Local, Selection, Sim};

/// The most places the display has, and how many go across before the next
/// row.
const MOST: usize = 7;
const ACROSS: usize = 4;

/// The strings' keys for what an empty place says under the pointer.
pub(super) const EMPTY_NAME: &str =
    "template_game_SettlementStructure_StructureButton_tooltip_name";
const EMPTY_SAYS: &str = "template_game_SettlementStructure_StructureButton_tooltip";

/// The strings' key for what the player's told when a settlement can't
/// build now.
const CANT_BUILD: &str = "ui_error_build_structure_cannot_currently|s";

/// How far the pointer may stray between the clicks of a double-click.
const STRAY: f32 = 4.0;

/// What fills one of a settlement's places, as the player knows it.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Structure {
    pub(crate) building: usize,
    pub(crate) template: Id,
    /// Whether it's a site, or being upgraded.
    pub(crate) going_up: bool,
}

/// The places of the settlement whose centre is the building at `b`; none
/// while the player only remembers the centre
/// ([object-display#others-settlement-places]).
///
/// [object-display#others-settlement-places]: ../../../../docs/spec/object-display.toml
pub(crate) fn places(sim: &World, fog: Option<&Fog>, b: usize) -> Vec<Option<Structure>> {
    if !seen_now(sim, fog, Target::Building(b)) {
        return Vec::new();
    }
    let known = |i: usize| fog.is_none_or(|f| f.lifted || f.building(i) != Look::Hidden);
    let places = sim.structure_places(b, known).unwrap_or_default();
    let structure = |i: usize| Structure {
        building: i,
        template: fog
            .map_or(&sim.buildings[i].template, |f| f.template(sim, i))
            .clone(),
        // Out of sight, whether it's still going up isn't known.
        going_up: seen_now(sim, fog, Target::Building(i)) && sim.buildings[i].going_up(),
    };
    (places.into_iter().take(MOST))
        .map(|place| place.map(structure))
        .collect()
}

/// What an empty place is called.
pub(crate) fn empty_called(looks: &Looks) -> String {
    looks.said(EMPTY_NAME)
}

/// What an empty place says under the pointer.
pub(crate) fn empty_says(looks: &Looks) -> String {
    format!("{}\n{}", looks.said(EMPTY_NAME), looks.said(EMPTY_SAYS))
}

/// What scripts call each of `places`: a structure by its id, and the empty
/// ones in turn.
pub(super) fn called(sim: &World, places: &[Option<Structure>]) -> Vec<String> {
    let id = |s: &Structure| format!("object.structure.{}", sim.buildings[s.building].id);
    let empty = (places.iter()).map(|place| place.is_none().then_some("empty"));
    (places.iter().zip(named("object.structure", empty)))
        .filter_map(|(place, empty)| place.as_ref().map(id).or(empty))
        .collect()
}

/// How far from the corner of the `area` they share the `i`th place, each
/// `place` in size, goes ([object-display#places-layout]).
///
/// [object-display#places-layout]: ../../../../docs/spec/object-display.toml
pub(crate) fn place_at(i: usize, area: Vec2, place: Vec2) -> Vec2 {
    let step = ((area.x - place.x) / (ACROSS - 1) as f32).floor();
    Vec2::new(
        (i % ACROSS) as f32 * step,
        (i / ACROSS) as f32 * (area.y - place.y),
    )
}

/// A place with the building at this index in it, which using it selects
/// ([object-display#filled-place-click]), and whether the display is to
/// show that on its own, as a settlement's centre's place has it.
///
/// [object-display#filled-place-click]: ../../../../docs/spec/object-display.toml
#[derive(Component, Clone, Copy)]
pub(super) struct Enters(pub(super) usize, pub(super) bool);

/// An empty place of the settlement whose centre is the building at this
/// index, which using it builds in.
#[derive(Component, Clone, Copy)]
pub(super) struct BuildsIn(pub(super) usize);

/// What using a place on the [settlements' page](crate::settlements) does,
/// to the building at the index given.
pub(crate) enum PageDoes {
    /// Selects a settlement's centre, shown on its own.
    EnterCentre(usize),
    /// Selects a structure.
    Enter(usize),
    /// Builds in the settlement with this centre.
    BuildIn(usize),
}

/// Has `control`, being spawned, do what a place on the page `does`.
pub(crate) fn does(control: &mut EntityCommands, does: PageDoes) {
    match does {
        PageDoes::EnterCentre(b) => control.insert(Enters(b, true)).observe(enter),
        PageDoes::Enter(b) => control.insert(Enters(b, false)).observe(enter),
        PageDoes::BuildIn(b) => control.insert(BuildsIn(b)).observe(build_in),
    };
}

/// The structure last selected by its place, for a second click there to
/// look at: the first takes the place itself away.
#[derive(Resource, Default)]
pub struct Entered {
    last: Option<(usize, Duration, Option<Vec2>)>,
    /// Whether the press under way is that second click, which isn't one on
    /// whatever has taken the place's place.
    pub(super) again: bool,
}

impl Entered {
    /// The structure a press at `pointer`, `now`, makes a double-click on.
    fn twice(&mut self, now: Duration, pointer: Option<Vec2>) -> Option<usize> {
        let (b, when, at) = self.last.take()?;
        let near = at?.distance(pointer?) <= STRAY;
        (near && now - when <= DOUBLE_CLICK).then_some(b)
    }
}

/// A filled place used: selects its structure alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn enter(
    activate: On<Activate>,
    places: Query<&Enters>,
    time: Res<Time<Real>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    sim: Res<Sim>,
    fog: Option<Res<Fog>>,
    mut entered: ResMut<Entered>,
    mut selection: ResMut<Selection>,
    mut alone: ResMut<ShownAlone>,
) {
    let Ok(&Enters(b, by_itself)) = places.get(activate.entity) else {
        return;
    };
    // One only remembered can't be kept selected, so what is stays.
    if !seen_now(&sim.0, fog.as_deref(), Target::Building(b)) {
        return;
    }
    let pointer = window.and_then(|w| w.cursor_position());
    entered.last = Some((b, time.elapsed(), pointer));
    *selection = Selection::Building(b);
    if by_itself {
        alone.0 = Some(Target::Building(b));
    }
}

/// Centres the camera on a structure whose place has been double-clicked.
#[allow(clippy::too_many_arguments)]
pub fn enter_again(
    mouse: Res<ButtonInput<MouseButton>>,
    time: Res<Time<Real>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    selection: Res<Selection>,
    sim: Res<Sim>,
    loaded: Res<Loaded>,
    mut entered: ResMut<Entered>,
    mut cameras: Query<&mut RtsCamera>,
) {
    // It's let go of a frame after the button is, once the press is used.
    let held = mouse.pressed(MouseButton::Left) || mouse.just_released(MouseButton::Left);
    if entered.again && !held {
        entered.again = false;
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    entered.again = false;
    let pointer = window.and_then(|w| w.cursor_position());
    let Some(b) = entered.twice(time.elapsed(), pointer) else {
        return;
    };
    if selection.building() == Some(b) {
        entered.again = true;
        look_at(&loaded, &mut cameras, sim.0.position(Target::Building(b)));
    }
}

/// An empty place used: opens the player's own settlement's menu of
/// structures, or says it can't build now
/// ([object-display#empty-place-click]).
///
/// [object-display#empty-place-click]: ../../../../docs/spec/object-display.toml
#[allow(clippy::too_many_arguments)]
pub(super) fn build_in(
    activate: On<Activate>,
    places: Query<&BuildsIn>,
    sim: Res<Sim>,
    local: Res<Local>,
    looks: Res<Looks>,
    mut selection: ResMut<Selection>,
    mut alone: ResMut<ShownAlone>,
    mut page: ResMut<Page>,
    mut failed: MessageWriter<Failed>,
) {
    let Ok(&BuildsIn(b)) = places.get(activate.entity) else {
        return;
    };
    let sim = &sim.0;
    if local.0 != Some(sim.buildings[b].owner) {
        return;
    }
    if sim.builds_structures(b) {
        if selection.building() != Some(b) {
            *selection = Selection::Building(b);
        }
        *page = Page::Menu(Menu::Structures);
        alone.0 = Some(Target::Building(b));
        return;
    }
    let template = &sim.buildings[b].template;
    let name = building_name(sim, &looks.names, &looks.strings, &looks.map, b, template);
    failed.write(Failed {
        text: crate::actions::fill(&looks.said(CANT_BUILD), &[&name]),
        about: Some(About::Building(b)),
        at: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components;
    use crate::object_display::controls::{ObjectControls, describe};
    use crate::object_display::tests::town;
    use crate::object_display::{Actor, Detail, Mode, Showing};

    #[test]
    fn places_fill_two_rows_from_the_areas_corners() {
        // `object-display#places-layout`
        let at = |i| place_at(i, Vec2::new(208.0, 114.0), Vec2::new(47.0, 53.0));
        let top: Vec<f32> = (0..4).map(|i| at(i).x).collect();
        assert_eq!(top, [0.0, 53.0, 106.0, 159.0]);
        assert_eq!(at(4), Vec2::new(0.0, 61.0));
        assert_eq!(at(6), Vec2::new(106.0, 61.0));
    }

    /// The town's centre, building 0, on the display to player `local`.
    fn shown(sim: World, local: u32) -> App {
        let detail = Detail {
            structures: places(&sim, None, 0),
            ..default()
        };
        let mut looks = Looks::default();
        let text = [(CANT_BUILD.to_string(), "%s cannot build".to_string())];
        looks.strings = std::sync::Arc::new(text.into_iter().collect());
        looks.names.insert("hq".into(), "Town".into());
        let mut app = App::new();
        app.insert_resource(Sim(sim))
            .insert_resource(Local(Some(local)))
            .insert_resource(looks)
            .insert_resource(Selection::Building(0))
            .insert_resource(Showing {
                now: Some((Mode::Settlement(Actor::Building(0)), detail)),
                icons_only: false,
            })
            .insert_resource(Page::Orders)
            .init_resource::<ShownAlone>()
            .init_resource::<Entered>()
            .init_resource::<Time<Real>>()
            .add_message::<Failed>()
            .add_systems(Update, describe);
        app.world_mut().spawn((ObjectControls, Node::default()));
        app.update();
        app
    }

    #[test]
    fn a_filled_place_selects_its_structure() {
        // `object-display#filled-place-click`
        let mut app = shown(town(), 1);
        components::activate(app.world_mut(), "object.structure.11").unwrap();
        let selected = app.world().resource::<Selection>();
        assert_eq!(*selected, Selection::Building(1));
    }

    #[test]
    fn an_empty_place_opens_the_menu_of_structures_or_says_why_not() {
        // `object-display#empty-place-click`
        let used = |sim: World, local| {
            let mut app = shown(sim, local);
            components::activate(app.world_mut(), "object.structure.empty").unwrap();
            let world = app.world_mut();
            let mut failed = world.resource_mut::<Messages<Failed>>();
            let told: Vec<String> = failed.drain().map(|f| f.text).collect();
            let alone = world.resource::<ShownAlone>().0;
            (*world.resource::<Page>(), alone, told)
        };
        let menu = Page::Menu(Menu::Structures);
        let centre = Some(Target::Building(0));
        assert_eq!(used(town(), 1), (menu, centre, vec![]));
        // Another side's does nothing.
        assert_eq!(used(town(), 2), (Page::Orders, None, vec![]));
        let mut besieged = town();
        besieged.buildings[0].besieged = Some(0.0);
        let told = vec!["Town cannot build".to_string()];
        assert_eq!(used(besieged, 1), (Page::Orders, None, told));
    }

    #[test]
    fn a_double_click_on_a_place_is_two_presses_there_soon_enough() {
        // `object-display#filled-place-click`
        let twice = |ms, x| {
            let first = (3, Duration::ZERO, Some(Vec2::ZERO));
            let mut entered = Entered {
                last: Some(first),
                again: false,
            };
            entered.twice(Duration::from_millis(ms), Some(Vec2::new(x, 0.0)))
        };
        assert_eq!(twice(300, 1.0), Some(3));
        assert_eq!(twice(600, 1.0), None);
        assert_eq!(twice(300, 40.0), None);
    }

    #[test]
    fn a_site_shows_as_going_up() {
        // `object-display#place-look`
        let mut sim = town();
        let going_up = |sim: &World| places(sim, None, 0)[0].as_ref().map(|s| s.going_up);
        assert_eq!(going_up(&sim), Some(false));
        sim.buildings[1].constructing = true;
        assert_eq!(going_up(&sim), Some(true));
    }
}
