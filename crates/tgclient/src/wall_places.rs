//! What stands at each place of a settlement's wall, built or not: drawn
//! only by the effects its template has for being created, which show
//! where the wall will go.

use std::collections::HashMap;

use bevy::prelude::*;
use tgdata::{Footing, Id};
use tgmap::Obstacle;
use tgrender::MapObject;
use tgrender::models::pose;
use tgrender::screen::ScreenTest;
use tgsim::{State, World};

use crate::fog::Fog;
use crate::ui::visible;
use crate::views::thing_at;
use crate::{Loaded, Local, Screen, Sim};

/// Stands in the map for one wall place, so effects can play on it.
#[derive(Component)]
pub(crate) struct WallPlaceView;

/// The wall places drawn, by their settlement's id: none for one that's
/// gone.
#[derive(Resource, Default)]
pub(crate) struct WallPlaces(HashMap<u32, Vec<Place>>);

struct Place {
    view: Entity,
    owner: u32,
    ground: Obstacle,
    /// The finished piece there, and its template.
    piece: Option<(u32, Id)>,
    /// That was finished with this already there, so hides it.
    covered: bool,
    /// Whether it showed when the person last saw it, if they have.
    known: Option<bool>,
    end: End,
}

/// How far a wall place's effects have got with going.
#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    No,
    /// Its settlement went, and it's still drawn for whoever remembers it.
    Due,
    /// It's been shown or hidden as it's to go, and goes next step: what's
    /// showing fades, and what's hidden goes at once.
    Now,
}

impl Place {
    /// Notes the finished `piece` there now
    /// ([settlements#placeholder-decal-shown]). One there from the start
    /// was never finished over this, so doesn't hide it
    /// ([settlements#stored-settlement-loads]).
    ///
    /// [settlements#placeholder-decal-shown]: ../../../docs/spec/settlements.toml
    /// [settlements#stored-settlement-loads]: ../../../docs/spec/settlements.toml
    fn hold(&mut self, piece: Option<(u32, Id)>) {
        if piece != self.piece {
            self.covered = piece.is_some();
            self.piece = piece;
        }
    }

    /// Whether it's to show, to someone who sees it now or not
    /// ([settlements#placeholder-decal-fog]).
    ///
    /// [settlements#placeholder-decal-fog]: ../../../docs/spec/settlements.toml
    fn look(&mut self, seen: bool) -> bool {
        if self.end == End::Due && (seen || self.known.is_none()) {
            self.end = End::Now;
            return seen;
        }
        if seen {
            self.known = Some(!self.covered);
        }
        self.known.unwrap_or(false)
    }

    /// Whether it's to show while the cheat has the fog lifted, which is
    /// only from the screen: nothing's remembered for having been shown.
    fn look_unfogged(&self) -> bool {
        self.end == End::No && !self.covered
    }
}

/// The finished piece at a wall place, and its template.
fn piece_at(sim: &World, settlement: usize, place: usize) -> Option<(u32, Id)> {
    let piece = &sim.buildings[sim.wall_piece(settlement, place)?];
    Some((piece.id, piece.template.clone()))
}

/// Puts what stands at each settlement's wall places on the map as it's
/// founded, shows it where the person sees or remembers it, and takes it
/// away once the settlement goes.
pub(crate) fn show(
    mut commands: Commands,
    sim: Res<Sim>,
    loaded: Res<Loaded>,
    local: Res<Local>,
    fog: Res<Fog>,
    mut places: ResMut<WallPlaces>,
    mut views: Query<&mut Visibility, With<WallPlaceView>>,
) {
    if !fog.fresh() {
        return;
    }
    let sim = &sim.0;
    for (s, settlement) in sim.settlements.iter().enumerate() {
        let centre = sim.centre_there(s);
        let made = (places.0.entry(settlement.id))
            .or_insert_with(|| put(&mut commands, sim, &loaded, s, centre));
        // A trigger takes a centre away with no wreck, and then these go
        // at once, remembered or not ([settlements#placeholder-decal-end]).
        //
        // [settlements#placeholder-decal-end]: ../../../docs/spec/settlements.toml
        let removed = (sim.buildings.iter())
            .any(|b| b.id == settlement.centre && matches!(b.state, State::Sold(_)));
        // They stay as they are from when it dies till its wreck goes.
        let stands = centre.is_some_and(|c| !sim.buildings[c].gone());
        made.retain_mut(|place| {
            if place.end == End::Now {
                commands.entity(place.view).despawn();
                return false;
            }
            true
        });
        for (i, place) in made.iter_mut().enumerate() {
            place.owner = settlement.owner;
            if stands {
                place.hold(piece_at(sim, s, i));
            } else if centre.is_none() {
                place.end = End::Due;
            }
            let seen = fog.shows_standing(sim, local.0, place.owner, &place.ground);
            let shown = match removed {
                true => {
                    place.end = End::Now;
                    false
                }
                false if fog.lifted => place.look_unfogged(),
                false => place.look(seen),
            };
            if let Ok(mut visibility) = views.get_mut(place.view) {
                visibility.set_if_neq(visible(shown));
            }
        }
    }
}

/// Puts on the map what stands at the wall places of the settlement at
/// `s`, if its `centre` is there, hidden until it's looked at.
fn put(
    commands: &mut Commands,
    sim: &World,
    loaded: &Loaded,
    s: usize,
    centre: Option<usize>,
) -> Vec<Place> {
    let settlement = &sim.settlements[s];
    let plan = sim.rules().zones.plans.get(&settlement.template);
    let (Some(centre), Some(plan)) = (centre, plan) else {
        return Vec::new();
    };
    let [x, y] = sim.buildings[centre].position;
    let ground = &loaded.map.ground;
    (plan.places.iter().enumerate())
        .filter_map(|(i, place)| {
            let template = plan.placeholder(i)?;
            let at = [x + place.at[0], y + place.at[1]];
            let on = Footing::Ground;
            let thing = thing_at(ground, on, 0, template.as_str(), at, place.facing);
            let (translation, rotation) = pose(ground, at, place.facing, None, on);
            let stands = Obstacle::new(at, place.facing, place.shape);
            let ([left, bottom], [right, top]) = stands.bounds(place.shape);
            let view = commands
                .spawn((
                    WallPlaceView,
                    MapObject(thing),
                    Transform::from_translation(translation).with_rotation(rotation),
                    Visibility::Hidden,
                    ScreenTest::sphere(Vec2::new(right - left, top - bottom).length() / 2.0),
                    DespawnOnExit(Screen::Match),
                ))
                .id();
            Some(Place {
                view,
                owner: settlement.owner,
                ground: stands,
                piece: piece_at(sim, s, i),
                covered: false,
                known: None,
                end: End::No,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(piece: Option<(u32, Id)>) -> Place {
        Place {
            view: Entity::PLACEHOLDER,
            owner: 1,
            ground: Obstacle::new([0.0; 2], [0.0, -1.0], tgdata::Shape::Point),
            piece,
            covered: false,
            known: None,
            end: End::No,
        }
    }

    fn piece(id: u32, template: &str) -> Option<(u32, Id)> {
        Some((id, template.into()))
    }

    #[test]
    fn a_wall_place_shows_until_a_piece_is_finished_there_and_again_once_its_gone() {
        let mut p = place(None);
        assert!(p.look(true));
        p.hold(piece(5, "wall"));
        assert!(!p.look(true));
        p.hold(None);
        assert!(p.look(true));
    }

    #[test]
    fn a_piece_there_from_the_start_hides_nothing_until_its_upgraded_or_replaced() {
        let mut p = place(piece(5, "wall"));
        p.hold(piece(5, "wall"));
        assert!(p.look(true));
        p.hold(piece(5, "stone_wall"));
        assert!(!p.look(true));
    }

    #[test]
    fn a_wall_place_out_of_sight_shows_as_it_was_last_seen() {
        let mut p = place(None);
        assert!(!p.look(false), "never seen");
        assert!(p.look(true));
        p.hold(piece(5, "wall"));
        assert!(p.look(false));
        assert!(!p.look(true));
        p.hold(None);
        assert!(!p.look(false));
    }

    #[test]
    fn a_wall_place_the_fog_cheat_shows_isnt_remembered() {
        let mut p = place(None);
        assert!(p.look_unfogged());
        assert!(!p.look(false));
        p.hold(piece(5, "wall"));
        assert!(!p.look_unfogged());
    }

    #[test]
    fn a_lost_settlements_wall_places_go_when_next_seen() {
        let mut p = place(None);
        p.look(true);
        p.hold(piece(5, "wall"));
        p.end = End::Due;
        // Remembered bare, then shown whatever covered it, to fade out.
        assert!(p.look(false) && p.end == End::Due);
        assert!(p.look(true) && p.end == End::Now);
        let mut unknown = place(None);
        unknown.end = End::Due;
        assert!(!unknown.look(false) && unknown.end == End::Now);
    }
}
