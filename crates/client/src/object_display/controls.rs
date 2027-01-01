//! What the object display can be used for: a control for each [`Part`] of
//! what's shown, for either interface to draw. They're described afresh
//! whenever the display is laid out afresh, so a control is only ever one
//! thing's.

use bevy::prelude::*;
use sim::{Target, World};

use super::names::{
    PORTRAIT_CALLED, card_button_called, organization_called, places_called, queue_called,
    template_name, unit_called,
};
use super::settlement::{self, BuildsIn, EMPTY_NAME, Enters, build_in, enter};
use super::{
    Actor, CommandsAll, Detail, Looks, Mode, Pick, Place, Queued, Recruiter, ShowAlone, Showing,
    building_name, cancel, captain, card_groups, command_all, lone, newest_first,
    organization_name, pick, show_alone,
};
use crate::Sim;
use crate::actions::card_asks;
use crate::components::{Control, ControlOf};
use crate::intent::{Asks, LeftOnly};

/// The object display, whose controls are its [`Part`]s and the
/// [formations](crate::formations) to choose between.
#[derive(Component)]
pub(crate) struct ObjectControls;

/// Which part of the display a control is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Portrait,
    /// The card of the unit at this index.
    Unit(usize),
    Banner,
    /// One of an HQ's places, by its place among them.
    Place(usize),
    /// One of a settlement's places, by its place among them.
    Structure(usize),
    /// One of the commissions waiting, by its place in the queue.
    Queued(usize),
    /// The card of the organization at this index.
    Card(usize),
    /// The button under that card.
    CardOrder(usize),
}

/// What using a part does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Does {
    ShowAlone(Target),
    Pick(usize),
    Cancel(Recruiter, usize),
    /// Selects the building at this index.
    Enter(usize),
    /// Builds in the settlement whose centre is the building at this index.
    BuildIn(usize),
    CommandAll(usize),
    /// The order of the card of the organization at this index.
    Order(usize),
    /// Nothing, as a portrait of all that's selected.
    Nothing,
}

#[derive(Debug)]
struct Described {
    part: Part,
    id: String,
    words: String,
    does: Does,
}

/// Each part of the display of `mode` that can be used.
fn described(sim: &World, looks: &Looks, mode: &Mode, detail: &Detail) -> Vec<Described> {
    let organization = |r| organization_name(sim, &looks.names, &looks.strings, &looks.map, r);
    let building = |b: usize| {
        let template = detail
            .building
            .as_ref()
            .unwrap_or(&sim.buildings[b].template);
        building_name(sim, &looks.names, &looks.strings, &looks.map, b, template)
    };
    let template = |t: &str| template_name(&looks.names, t);
    let mut out = Vec::new();
    let mut part = |part, id: String, words: String, does| {
        out.push(Described {
            part,
            id,
            words,
            does,
        });
    };
    let actor = match mode {
        Mode::SimpleActor(actor) | Mode::Company(actor) | Mode::Settlement(actor) => actor,
        Mode::Group(rs) => {
            for r in newest_first(rs) {
                let id = organization_called(sim, r);
                part(Part::Card(r), id, organization(r), Does::Pick(r));
                if !lone(sim, r) {
                    let id = card_button_called(sim, r);
                    part(Part::CardOrder(r), id, String::new(), Does::Order(r));
                }
            }
            return out;
        }
    };
    let company = matches!(mode, Mode::Company(_));
    // An organization's portrait shows its captain on its own, and that of
    // a building one is unpacked into, the building. A lone thing's is
    // already the whole selection.
    let (words, alone) = match *actor {
        Actor::Organization(r) => {
            let alone = (!lone(sim, r)).then(|| Target::Unit(captain(sim, looks, r)));
            (organization(r), alone)
        }
        Actor::Building(b) => {
            let from = sim.buildings[b].unpacked_from.filter(|&r| !lone(sim, r));
            let more = company && from.is_some() || matches!(mode, Mode::Settlement(_));
            let alone = more.then_some(Target::Building(b));
            (building(b), alone)
        }
        Actor::Unit(_, u) => (template(sim.units[u].template.as_str()), None),
        Actor::Flare(id) => match sim.flare(id) {
            Some(flare) => (template(flare.template.as_str()), None),
            None => return out,
        },
    };
    let does = alone.map_or(Does::Nothing, Does::ShowAlone);
    part(Part::Portrait, PORTRAIT_CALLED.into(), words, does);
    if let (Mode::Settlement(_), &Actor::Building(b)) = (mode, actor) {
        let names = settlement::called(sim, &detail.structures);
        for (i, (place, id)) in detail.structures.iter().zip(names).enumerate() {
            let (words, does) = match place {
                Some(s) => {
                    let (of, template) = (s.building, &s.template);
                    let (names, strings) = (&looks.names, &looks.strings);
                    let name = building_name(sim, names, strings, &looks.map, of, template);
                    (name, Does::Enter(of))
                }
                None => (looks.said(EMPTY_NAME), Does::BuildIn(b)),
            };
            part(Part::Structure(i), id, words, does);
        }
        return out;
    }
    let (flag, housing) = match *actor {
        Actor::Organization(r) if company => {
            if !lone(sim, r) && detail.slots.is_empty() {
                for u in card_groups(sim, looks, r).concat() {
                    let words = template(sim.units[u].template.as_str());
                    let does = Does::ShowAlone(Target::Unit(u));
                    part(Part::Unit(u), unit_called(sim, u), words, does);
                }
            }
            (Some(r), None)
        }
        Actor::Building(b) if company => (sim.buildings[b].unpacked_from, Some(b)),
        _ => {
            let names = queue_called(&detail.queued);
            let queue = detail.queued.iter().zip(names).enumerate();
            let queue = detail.recruiter.into_iter().flat_map(|of| {
                let waiting = queue.clone();
                waiting.map(move |(place, queued)| (of, place, queued))
            });
            for (of, place, (queued, id)) in queue {
                let (id, does) = (id.unwrap_or_default(), Does::Cancel(of, place));
                part(Part::Queued(place), id, template(queued), does);
            }
            return out;
        }
    };
    if let Some(r) = flag {
        let words = organization(r);
        part(
            Part::Banner,
            "object.banner".into(),
            words,
            Does::CommandAll(r),
        );
    }
    let names = places_called(sim, &detail.slots, housing);
    for (i, (place, id)) in detail.slots.iter().zip(names).enumerate() {
        let (Some(id), Some((words, does))) = (
            id,
            match (*place, housing) {
                (Place::Organization(r), _) => Some((organization(r), Does::Pick(r))),
                (Place::Queued(n), Some(b)) => {
                    let queued = sim.buildings[b].queue.get(n);
                    let words = queued.map(|c| template(c.template().as_str()));
                    words.map(|w| (w, Does::Cancel(Recruiter::Building(b), n)))
                }
                (Place::Flown(d), _) => {
                    let delivery = &sim.deliveries[d];
                    let plane = delivery.plane.map(|u| sim.units[u].organization);
                    Some((template(delivery.template.as_str()), carried_by(plane)))
                }
                (Place::Queued(_), None) | (Place::Empty, _) => None,
            },
        ) else {
            continue;
        };
        part(Part::Place(i), id, words, does);
    }
    out
}

/// What using an HQ's place does while an aircraft brings what it's for:
/// selects the aircraft, by the organization it is, if it's one that can be.
fn carried_by(plane: Option<usize>) -> Does {
    plane.map_or(Does::Nothing, Does::Pick)
}

/// Describes the parts of what's shown now, as either interface is to lay
/// it out.
pub(crate) fn describe(
    mut commands: Commands,
    showing: Res<Showing>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    display: Single<Entity, With<ObjectControls>>,
    had: Query<Entity, With<Part>>,
) {
    if !showing.is_changed() || showing.icons_only {
        return;
    }
    for part in &had {
        commands.entity(part).despawn();
    }
    let Some((mode, detail)) = &showing.now else {
        return;
    };
    for now in described(&sim.0, &looks, mode, detail) {
        let control = Control::new(now.id, now.words);
        let mut control = commands.spawn((control, ControlOf(*display), now.part));
        match now.does {
            Does::ShowAlone(of) => _ = control.insert(ShowAlone(of)).observe(show_alone),
            Does::Pick(r) => _ = control.insert(Pick(r)).observe(pick),
            Does::Cancel(of, place) => _ = control.insert(Queued(of, place)).observe(cancel),
            Does::Enter(b) => _ = control.insert(Enters(b, false)).observe(enter),
            Does::BuildIn(b) => _ = control.insert(BuildsIn(b)).observe(build_in),
            Does::CommandAll(r) => _ = control.insert(CommandsAll(r)).observe(command_all),
            // Hidden until it's known to have an order to give.
            Does::Order(r) => {
                let asks = Asks::new(card_asks(&sim.0, r));
                control.insert((asks, Visibility::Hidden));
            }
            Does::Nothing => {}
        }
    }
}

/// Has `button`, being spawned, draw `part`, of the display or of the
/// settlements' page, and use it when pressed with the left mouse button.
pub(crate) fn draws<T: Component + PartialEq + std::fmt::Debug>(
    button: &mut EntityCommands,
    part: T,
) {
    let pressed = (bevy::ui_widgets::Button, LeftOnly, Pickable::default());
    crate::drawn::draws_the(button.insert(pressed), part);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components;
    use crate::object_display::tests::unpacked_hq;

    fn does(sim: &World, mode: Mode, detail: Detail) -> Vec<(Part, Does)> {
        let parts = described(sim, &Looks::default(), &mode, &detail);
        parts.into_iter().map(|d| (d.part, d.does)).collect()
    }

    #[test]
    fn an_organizations_parts_are_its_portrait_its_units_cards_and_its_banner() {
        let sim = crate::orders::testing::fresh();
        let company = Mode::Company(Actor::Organization(0));
        let parts = does(&sim, company, Detail::default());
        let looks = Looks::default();
        let alone = |u| Does::ShowAlone(Target::Unit(u));
        let mut expected = vec![(Part::Portrait, alone(captain(&sim, &looks, 0)))];
        let cards = card_groups(&sim, &looks, 0).concat();
        assert!(!cards.is_empty());
        expected.extend(cards.into_iter().map(|u| (Part::Unit(u), alone(u))));
        expected.push((Part::Banner, Does::CommandAll(0)));
        assert_eq!(parts, expected);
    }

    #[test]
    fn a_group_has_a_card_each_the_newest_first() {
        let sim = crate::orders::testing::fresh();
        let parts = does(&sim, Mode::Group(vec![0, 1]), Detail::default());
        assert_eq!(
            parts,
            [
                (Part::Card(1), Does::Pick(1)),
                (Part::CardOrder(1), Does::Order(1)),
                (Part::Card(0), Does::Pick(0)),
                (Part::CardOrder(0), Does::Order(0)),
            ]
        );
    }

    #[test]
    fn an_hqs_portrait_shows_its_building_and_its_places_pick_whats_there() {
        let sim = unpacked_hq();
        let detail = || Detail {
            slots: vec![Place::Organization(1), Place::Empty],
            ..default()
        };
        let parts = does(&sim, Mode::Company(Actor::Building(0)), detail());
        assert_eq!(
            parts,
            [
                (Part::Portrait, Does::ShowAlone(Target::Building(0))),
                (Part::Banner, Does::CommandAll(0)),
                (Part::Place(0), Does::Pick(1)),
            ]
        );
        // On its own already, its portrait has nothing more to show.
        let alone = does(&sim, Mode::SimpleActor(Actor::Building(0)), detail());
        assert_eq!(alone, [(Part::Portrait, Does::Nothing)]);
    }

    #[test]
    fn an_hq_place_held_by_a_transport_selects_the_transport() {
        assert_eq!(carried_by(Some(3)), Does::Pick(3));
        assert_eq!(carried_by(None), Does::Nothing);
    }

    #[test]
    fn everything_queued_can_be_called_off_however_many_a_layout_draws() {
        let sim = unpacked_hq();
        let of = Recruiter::Building(0);
        let detail = Detail {
            recruiter: Some(of),
            queued: vec!["truck".into(); 9],
            ..default()
        };
        let mode = Mode::SimpleActor(Actor::Building(0));
        let parts = described(&sim, &Looks::default(), &mode, &detail);
        assert_eq!(parts.len(), 10);
        assert_eq!(parts[1].does, Does::Cancel(of, 0));
        assert_eq!(parts[1].id, "object.queued.truck");
        assert_eq!(parts[2].id, "object.queued.truck:2");
    }

    #[test]
    fn a_part_is_used_with_nothing_drawn_and_goes_with_what_its_of() {
        let sim = crate::orders::testing::fresh();
        let id = organization_called(&sim, 1);
        let mut app = App::new();
        app.insert_resource(Sim(sim))
            .init_resource::<Looks>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(crate::Selection::Organizations(vec![0, 1]))
            .insert_resource(Showing {
                now: Some((Mode::Group(vec![0, 1]), Detail::default())),
                icons_only: false,
            })
            .add_systems(Update, describe);
        app.world_mut().spawn((ObjectControls, Node::default()));
        app.update();
        components::activate(app.world_mut(), &id).unwrap();
        let selected = app.world().resource::<crate::Selection>().organizations();
        assert_eq!(selected, [1]);
        app.world_mut().resource_mut::<Showing>().now = None;
        app.update();
        assert!(components::list(app.world_mut()).is_empty());
    }
}
