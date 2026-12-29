//! The settlements a map stores, each holding its parts, and those that
//! come with centres put in place as a match starts: "Settlements stored
//! in a map" in `docs/spec/settlements.toml`.

use std::collections::{HashMap, HashSet};

use tgck::map::Thing;
use tgdata::{Id, SettlementPlan, ZoneRules};

use crate::units::{ground_position, owner};
use crate::{Bodies, Building, body_of, same_spot, template_id};

/// A settlement, grouping its centre building with the rest of its town.
#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub id: u32,
    pub template: Id,
    pub owner: u32,
    /// Its centre's id, among [`Map::buildings`](crate::Map::buildings).
    pub centre: u32,
    /// Its other structures' ids, likewise.
    pub structures: Vec<u32>,
    /// The id of the piece at each of its [plan's](SettlementPlan::places)
    /// wall places, likewise, if there's one.
    pub walls: Vec<Option<u32>>,
    /// The layout the game places its structures by, once it's been given
    /// one.
    pub layout: Option<Layout>,
}

/// The [layout](tgdata::StructureLayout) a settlement was given.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub id: Id,
    /// The next place in it to try.
    pub next: usize,
}

impl Settlement {
    /// One just founded, with nothing but its centre.
    pub fn new(id: u32, template: Id, owner: u32, centre: u32, rules: &ZoneRules) -> Settlement {
        let places = rules.plans.get(&template).map_or(0, |p| p.places.len());
        Settlement {
            id,
            template,
            owner,
            centre,
            structures: Vec::new(),
            walls: vec![None; places],
            layout: None,
        }
    }

    /// The ids of its structures and wall pieces.
    pub fn town(&self) -> impl Iterator<Item = u32> + '_ {
        (self.structures.iter().copied()).chain(self.walls.iter().flatten().copied())
    }
}

/// The settlements of `centres`, each a centre's id with its settlement's
/// template, numbered from `next`. A centre that wasn't placed brings none.
pub(crate) fn founded(
    centres: &[(u32, Id)],
    buildings: &[Building],
    next: u32,
    rules: &ZoneRules,
) -> Vec<Settlement> {
    let placed: HashMap<u32, u32> = buildings.iter().map(|b| (b.id, b.owner)).collect();
    (centres.iter())
        .filter_map(|(centre, template)| Some((*centre, template, *placed.get(centre)?)))
        .zip(next..)
        .map(|((centre, template, owner), id)| {
            Settlement::new(id, template.clone(), owner, centre, rules)
        })
        .collect()
}

/// Takes the settlements that can't load whole off `things`, giving back
/// why, and has the rest's centres stand on their markers, which join
/// those `used` ([settlements#stored-settlement-refused],
/// [settlements#stored-centre-marker]). Whether each has room comes later.
///
/// [settlements#stored-settlement-refused]: ../../../docs/spec/settlements.toml
/// [settlements#stored-centre-marker]: ../../../docs/spec/settlements.toml
pub(crate) fn check(
    things: &mut Vec<Thing>,
    used: &mut Vec<Thing>,
    bodies: &Bodies,
    rules: &ZoneRules,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let stored: Vec<u32> = (things.iter())
        .filter(|t| t.settlement().is_some())
        .map(|t| t.head.id)
        .collect();
    for id in stored {
        let Some(i) = things.iter().position(|t| t.head.id == id) else {
            continue;
        };
        let named = format!("{id} {}", things[i].head.template);
        let fits = fit(&mut things[i], bodies, rules, &mut warnings)
            .and_then(|()| stand(things, i, used, rules));
        if let Err(why) = fits {
            warnings.push(format!("{named}: {why}"));
            things.retain(|t| t.head.id != id);
        }
    }
    warnings
}

/// Whether the settlement `t` is one its definition can have, less any
/// wall pieces of the wrong kind for their places.
fn fit(
    t: &mut Thing,
    bodies: &Bodies,
    rules: &ZoneRules,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let plan: &SettlementPlan = (rules.plans.get(&template_id(t)))
        .filter(|_| body_of(bodies, t).is_some())
        .ok_or("no such template")?;
    let id = t.head.id;
    let Some(settlement) = t.actor_mut().and_then(|a| a.settlement_mut()) else {
        return Ok(());
    };
    if let Some(p) = (settlement.parts.iter()).find(|p| body_of(bodies, p).is_none()) {
        return Err(format!("no such template as its {}", p.head.template));
    }
    let centre = settlement.centre().ok_or("no centre")?;
    let level = (plan.level_of(&template_id(centre)))
        .ok_or_else(|| format!("no level with centre {}", centre.head.template))?;
    if settlement.structures > plan.levels[level].max_structures {
        return Err(format!("{} structures", settlement.structures));
    }
    if settlement.walls.len() != plan.places.len() {
        return Err(format!("{} wall places", settlement.walls.len()));
    }
    settlement.retain_walls(|place, piece| {
        let takes = plan.takes(level, place, &template_id(piece));
        if !takes {
            warnings.push(format!(
                "{} {}: not a piece for place {place} of {id}'s wall",
                piece.head.id, piece.head.template
            ));
        }
        takes
    });
    Ok(())
}

/// Stands the centre of the settlement at `i` in `things` on its marker,
/// which joins those `used`.
fn stand(
    things: &mut Vec<Thing>,
    i: usize,
    used: &mut Vec<Thing>,
    rules: &ZoneRules,
) -> Result<(), String> {
    let settlement = things[i].settlement().ok_or("no centre")?;
    let centre = settlement.centre().ok_or("no centre")?;
    let id = centre.head.id;
    let Some(needed) = rules.required.get(&template_id(centre)) else {
        return Ok(());
    };
    let trailer = centre.actor().and_then(|a| a.trailer());
    let on = trailer.and_then(|t| t.required_object).unwrap_or(0);
    let at = ground_position(centre);
    if let Some(marker) = used.iter_mut().find(|t| on != 0 && t.head.id == on) {
        marker.placement.actor = id;
        return Ok(());
    }
    let free = things.iter().position(|t| match on {
        0 => template_id(t) == *needed && same_spot(ground_position(t), at),
        on => t.head.id == on,
    });
    let mut marker = things.remove(free.ok_or("no marker under its centre")?);
    marker.placement.actor = id;
    used.push(marker);
    Ok(())
}

/// Puts the parts of each settlement among `things` in its place, giving
/// back the settlements, less any `gone`, whose parts go with it.
pub(crate) fn unpacked(things: &mut Vec<Thing>, gone: &HashSet<u32>) -> Vec<Settlement> {
    let mut out = Vec::new();
    let mut flat = Vec::with_capacity(things.len());
    for mut t in std::mem::take(things) {
        let Some(s) = t.settlement() else {
            flat.push(t);
            continue;
        };
        let centre = s.centre();
        if let (Some(centre), false) = (centre, gone.contains(&t.head.id))
            && let Some(owner) = owner(&t).or_else(|| owner(centre))
        {
            out.push(Settlement {
                id: t.head.id,
                template: template_id(&t),
                owner,
                centre: centre.head.id,
                structures: s.structures().iter().map(|t| t.head.id).collect(),
                walls: s.wall_pieces().map(|p| Some(p?.head.id)).collect(),
                layout: s.layout.iter().flatten().next().map(|l| Layout {
                    id: l.id.as_str().into(),
                    next: l.next as usize,
                }),
            });
        }
        flat.append(t.members_mut().unwrap_or(&mut Vec::new()));
    }
    *things = flat;
    out
}

#[cfg(test)]
mod tests {
    use tgdata::{Body, SettlementLevel, Shape, WallPiece, WallPlace};

    use super::*;
    use crate::fixtures::{placed, stored_settlement};
    use crate::pathing::{Domain, Pathing};
    use crate::{Zoning, marker_under};

    /// Settlements "town" with centres "hall" and "keep" on "marker"s, a
    /// structure at the first level and two at the second, and a wall of
    /// two places whose pieces overlap, "wall" or from the second level
    /// "stone".
    fn rules() -> ZoneRules {
        let ids = |ids: &[&str]| ids.iter().map(|&i| Id::from(i)).collect();
        let level = |centre: &str, max_structures, wall: &str| SettlementLevel {
            centre: centre.into(),
            max_structures,
            pieces: [None, Some(wall.into()), None],
        };
        let place = |x| WallPlace {
            piece: WallPiece::Segment,
            at: [x, -8.0],
            facing: [0.0, -1.0],
            shape: SHAPE,
        };
        ZoneRules {
            radius: 10.0,
            plans: [(
                Id::from("town"),
                SettlementPlan {
                    levels: vec![level("hall", 1, "wall"), level("keep", 2, "stone")],
                    places: vec![place(0.0), place(2.0)],
                    ..SettlementPlan::default()
                },
            )]
            .into(),
            centres: ["hall", "keep"]
                .map(|c| (Id::from(c), Id::from("town")))
                .into(),
            reserving: ids(&["marker"]),
            required: ["hall", "keep"]
                .map(|c| (Id::from(c), Id::from("marker")))
                .into(),
            structures: ids(&["mill"]),
            wall_pieces: ids(&["wall", "stone"]),
            ..ZoneRules::default()
        }
    }

    const SHAPE: Shape = Shape::Rect {
        width: 4.0,
        height: 1.0,
    };

    fn bodies() -> Bodies {
        let body = Body {
            blocking: Some(SHAPE),
            shape: SHAPE,
            soft: SHAPE,
            fixed: true,
            ..Body::default()
        };
        let mut bodies: Bodies = ["hall", "keep", "marker", "mill", "wall", "stone", "rock"]
            .map(|t| (Id::from(t), body.clone()))
            .into();
        bodies.insert("town".into(), Body::default());
        bodies
    }

    fn at(id: u32, template: &str, position: [f32; 2]) -> Thing {
        let mut t = placed(id, template, 1, None, None);
        t.head.position = [position[0], position[1], 0.0];
        t
    }

    const AT: [f32; 2] = [40.0, 40.0];

    /// A town 50 of `centre` on the marker `on`, with `mills` mills and
    /// both wall places filled with `wall`.
    fn town(centre: &str, on: u32, mills: u32, wall: &str) -> Thing {
        stored_settlement(
            50,
            "town",
            (at(51, centre, AT), on),
            (0..mills)
                .map(|i| at(60 + i, "mill", [35.0, 44.0 + i as f32 * 3.0]))
                .collect(),
            vec![
                Some(at(70, wall, [40.0, 32.0])),
                Some(at(71, wall, [42.0, 32.0])),
            ],
        )
    }

    /// The ids left of `things` with `used` markers, what each of those is
    /// under, and how many warnings there were.
    fn checked(mut things: Vec<Thing>, mut used: Vec<Thing>) -> (Vec<u32>, Vec<u32>, usize) {
        let warnings = check(&mut things, &mut used, &bodies(), &rules());
        (
            things.iter().map(|t| t.head.id).collect(),
            used.iter().map(|t| t.placement.actor).collect(),
            warnings.len(),
        )
    }

    #[test]
    fn a_settlement_its_definition_cant_have_is_left_off_whole() {
        let used = || vec![at(9, "marker", AT)];
        let kept = (vec![50], vec![51], 0);
        assert_eq!(checked(vec![town("hall", 9, 1, "wall")], used()), kept);
        assert_eq!(checked(vec![town("keep", 9, 2, "wall")], used()), kept);
        let refused = [
            // More structures than its level has.
            town("hall", 9, 2, "wall"),
            // No level with that centre, and parts of no known template.
            town("rock", 9, 1, "wall"),
            town("hall", 9, 1, "hedge"),
            {
                let mut t = town("hall", 9, 1, "wall");
                let s = t.actor_mut().unwrap().settlement_mut().unwrap();
                s.walls.push(0);
                t
            },
        ];
        for t in refused {
            assert_eq!(checked(vec![t], used()), (vec![], vec![0], 1));
        }
    }

    #[test]
    fn a_wall_piece_of_a_higher_level_costs_only_itself() {
        let mut things = vec![town("hall", 9, 0, "stone")];
        let mut used = vec![at(9, "marker", AT)];
        let warnings = check(&mut things, &mut used, &bodies(), &rules());
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        let [stored] = &unpacked(&mut things, &HashSet::new())[..] else {
            panic!("no settlement");
        };
        assert_eq!(stored.walls, [None, None]);
        assert_eq!(things.len(), 1);
    }

    #[test]
    fn a_centre_stands_on_the_marker_it_names_or_a_free_one_under_it() {
        let hall = |on| town("hall", on, 0, "wall");
        let free = |id, x| at(id, "marker", [x, 40.0]);
        let taken = (vec![50], vec![51], 0);
        // Named among the free ones, wherever it is, or just there.
        assert_eq!(checked(vec![free(9, 60.0), hall(9)], vec![]), taken);
        assert_eq!(checked(vec![free(9, 40.0), hall(0)], vec![]), taken);
        let refused = |things| checked(things, vec![]).2 == 1;
        assert!(refused(vec![free(9, 60.0), hall(0)]));
        assert!(refused(vec![free(9, 40.0), hall(8)]));
    }

    #[test]
    fn a_settlement_is_placed_with_all_its_parts_or_none() {
        let (rules, bodies) = (rules(), bodies());
        let pathing = Pathing::uniform(80, Domain::Land);
        let markers = [marker_under(&at(9, "marker", AT), 51, &bodies)];
        let crowded = |things: &[Thing]| {
            let zoning = Zoning {
                rules: &rules,
                markers: &markers,
                replaced: &HashSet::new(),
            };
            crate::placed(things, &bodies, &pathing, zoning).crowded
        };
        let whole = town("hall", 9, 1, "wall");
        // Its wall pieces overlap, which is nothing between walls, and it
        // claims its zone.
        assert!(crowded(std::slice::from_ref(&whole)).is_empty());
        let near = [whole.clone(), at(80, "marker", [55.0, 40.0])];
        assert_eq!(crowded(&near), [80].into());
        // One with no room for a piece goes whole, its zone with it.
        let rocky = [
            at(79, "rock", [44.0, 32.0]),
            whole,
            at(80, "marker", [55.0, 40.0]),
        ];
        assert_eq!(crowded(&rocky), [50, 51, 60, 70, 71].into());
    }

    #[test]
    fn a_settlements_parts_take_its_place_among_the_things() {
        let mut things = vec![
            at(1, "rock", [0.0; 2]),
            town("hall", 9, 1, "wall"),
            at(2, "rock", [9.0; 2]),
        ];
        let mut gone = things.clone();
        let stored = unpacked(&mut things, &HashSet::new());
        let ids = |things: &[Thing]| things.iter().map(|t| t.head.id).collect::<Vec<_>>();
        assert_eq!(ids(&things), [1, 51, 60, 70, 71, 2]);
        let expected = Settlement {
            id: 50,
            template: "town".into(),
            owner: 1,
            centre: 51,
            structures: vec![60],
            walls: vec![Some(70), Some(71)],
            layout: None,
        };
        assert_eq!(stored, [expected]);
        assert!(unpacked(&mut gone, &[50].into()).is_empty());
    }
}
