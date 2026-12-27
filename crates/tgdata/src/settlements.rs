//! Settlements: the invisible things that group a centre building with the
//! rest of its town.

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;

use crate::{GameData, Id, Shape, defs};

/// How far past its walls' corners a settlement's zone reaches
/// ([settlements#zone-size]).
///
/// [settlements#zone-size]: ../../../docs/spec/settlements.toml
const BEYOND_WALLS: f32 = 2.0;

/// What keeps the ground round settlements clear, by template. Empty in a
/// game without settlements.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneRules {
    /// How far every settlement's zone reaches, whichever settlement's.
    pub radius: f32,
    /// The line each settlement's walls take, built or not.
    pub walls: HashMap<Id, Walls>,
    /// The settlement each centre building founds.
    pub centres: HashMap<Id, Id>,
    /// What keeps ground clear for a settlement to come.
    pub reserving: HashSet<Id>,
    /// What each building has to stand on, such as a marker.
    pub required: HashMap<Id, Id>,
    /// The structures that stand only inside a settlement.
    pub structures: HashSet<Id>,
    /// What walls are made of, and what stands in their place until then.
    pub wall_pieces: HashSet<Id>,
    /// What blocks and can't be cleared away: it's invulnerable, or is
    /// captured rather than destroyed.
    pub lasting: HashSet<Id>,
}

/// The regular polygon a settlement's walls stand along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walls {
    pub sides: u32,
    /// From the settlement to each corner.
    pub radius: f32,
}

impl Walls {
    /// Those of `sides` sides `diameter` across, enlarged so that whole
    /// segments fill each side between its corner pieces, at least a gate's
    /// length of them ([settlements#wall-shape]). `None` for a shape the
    /// game refuses.
    ///
    /// [settlements#wall-shape]: ../../../docs/spec/settlements.toml
    fn fitted(sides: u32, diameter: f32, segment: f32, corner: f32, gate: f32) -> Option<Walls> {
        if sides < 3 || diameter < 2.0 || segment <= 0.0 {
            return None;
        }
        // Half the length of a side whose corners are 1 out.
        let half = libm::sinf(PI / sides as f32);
        let filled = (diameter * half - 2.0 * corner).max(gate);
        // A side that whole segments fill already isn't given another for
        // rounding's sake.
        let segments = (filled / segment - 0.001).ceil().max(1.0);
        Some(Walls {
            sides,
            radius: (segments * segment + 2.0 * corner) / (2.0 * half),
        })
    }

    /// Whether `[x, y]`, measured from the settlement, is inside the line.
    pub fn hold(&self, [x, y]: [f32; 2]) -> bool {
        let step = 2.0 * PI / self.sides as f32;
        let apothem = self.radius * libm::cosf(step / 2.0);
        // Side 0 faces the map's -y.
        (0..self.sides).all(|k| {
            let out = 1.5 * PI + step * k as f32;
            x * libm::cosf(out) + y * libm::sinf(out) < apothem
        })
    }
}

impl ZoneRules {
    /// Whether a thing of `template` brings a settlement with it, so must
    /// have a zone's ground clear ([settlements#zone-spacing]).
    ///
    /// [settlements#zone-spacing]: ../../../docs/spec/settlements.toml
    pub fn settles(&self, template: &Id) -> bool {
        self.reserving.contains(template)
            || self.walls.contains_key(template)
            || self.centres.contains_key(template)
            || (self.required.get(template)).is_some_and(|r| self.reserving.contains(r))
    }

    /// Whether things of `template` mark where some building stands.
    pub fn marks(&self, template: &Id) -> bool {
        self.required.values().any(|r| r == template)
    }
}

impl GameData {
    /// The settlement template that goes with each centre building, by the
    /// centre's template id.
    pub fn settlements(&self) -> HashMap<Id, Id> {
        let centres = self.by_template(|t| t.settlement_component.as_ref().map(centres));
        by_centre(centres)
    }

    /// What keeps the ground round settlements clear.
    pub fn zone_rules(&self) -> ZoneRules {
        let settlements = self.by_template(|t| t.settlement_component.clone());
        let sets: HashMap<Id, defs::WallSet> = self
            .read_all(|n| n.ends_with(".tgi"), "WallSet")
            .into_iter()
            .filter_map(|s: defs::WallSet| Some((s.ids.clone()?, s)))
            .collect();
        let shapes: HashMap<Id, Shape> = (self.bodies().into_iter())
            .map(|(t, b)| (t, b.shape))
            .collect();
        let mut rules = ZoneRules {
            centres: self.settlements(),
            reserving: self.templates_where(|t| t.needs_space_for_settlement_zone == Some(true)),
            required: self.by_template(|t| {
                let c = t.construction_component.as_ref()?;
                crate::not_null(c.required_object_ids.clone())
            }),
            lasting: self.templates_where(|t| {
                let captured = (t.body_component.as_ref()).and_then(|b| b.captureable);
                let blocks = t.has(|f| f.blocking) && !t.has(|f| f.ethereal);
                blocks && (t.has(|f| f.invulnerable) || captured == Some(true))
            }),
            ..ZoneRules::default()
        };
        for (template, settlement) in &settlements {
            let structures = (settlement.available_structures.iter()).flat_map(|a| &a.structure);
            (rules.structures).extend(structures.filter_map(|s| s.structure_ids.clone()));
            rules.wall_pieces.extend(wall_pieces(settlement, &sets));
            let Some((walls, corner)) = walls(settlement, &sets, &shapes) else {
                log::warn!("{template}: no walls fit it");
                continue;
            };
            rules.walls.insert(template.clone(), walls);
            rules.radius = rules.radius.max(walls.radius + corner + BEYOND_WALLS);
        }
        rules
    }
}

/// Every piece of a settlement's walls at any level, and what stands in
/// their places.
fn wall_pieces<'a>(
    settlement: &'a defs::SettlementComponent,
    sets: &'a HashMap<Id, defs::WallSet>,
) -> impl Iterator<Item = Id> + 'a {
    let built = (settlement.levels.iter())
        .flat_map(|l| &l.level)
        .filter_map(|l| sets.get(l.wallset_ids.as_ref()?))
        .flat_map(|s| [&s.wall_segment_ids, &s.wall_corner_ids, &s.gate_ids]);
    let placeholders = settlement.placeholders.iter().flat_map(|p| {
        [
            &p.wall_segment_placeholder_ids,
            &p.wall_corner_placeholder_ids,
            &p.gate_placeholder_ids,
        ]
    });
    (built.chain(placeholders)).filter_map(|id| crate::not_null(id.clone()))
}

/// The line of a settlement's walls with its corner pieces' radius, going
/// by its first level's pieces.
fn walls(
    settlement: &defs::SettlementComponent,
    sets: &HashMap<Id, defs::WallSet>,
    shapes: &HashMap<Id, Shape>,
) -> Option<(Walls, f32)> {
    let shape = settlement.shape.as_ref()?;
    let first = settlement.levels.as_ref()?.level.first()?;
    let set = sets.get(first.wallset_ids.as_ref()?)?;
    let length = |id: &Option<Id>| match shapes.get(id.as_ref()?)? {
        Shape::Rect { width, .. } => Some(*width),
        _ => None,
    };
    let Shape::Circle { radius: corner } = *shapes.get(set.wall_corner_ids.as_ref()?)? else {
        return None;
    };
    let gate = match crate::not_null(set.gate_ids.clone()) {
        Some(gate) => length(&Some(gate))?,
        None => 0.0,
    };
    let walls = Walls::fitted(
        shape.num_wall_sides?,
        shape.wall_diameter?,
        length(&set.wall_segment_ids)?,
        corner,
        gate,
    )?;
    Some((walls, corner))
}

/// The centres a settlement has, one per level.
pub(crate) fn centres(settlement: &defs::SettlementComponent) -> Vec<Id> {
    (settlement.levels.iter())
        .flat_map(|l| &l.level)
        .filter_map(|l| l.settlement_center_ids.clone())
        .collect()
}

/// Each centre with its settlement, the first by id where several name it.
fn by_centre(centres: HashMap<Id, Vec<Id>>) -> HashMap<Id, Id> {
    let mut out: HashMap<Id, Id> = HashMap::new();
    for (settlement, centres) in centres {
        for centre in centres {
            let kept = out.entry(centre).or_insert_with(|| settlement.clone());
            if settlement < *kept {
                *kept = settlement.clone();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_names_a_centre_of_its_settlement() {
        let parsed = tgi::parse(
            "[Thing]\n{\n\tids = human_settlement\n\t[SettlementComponent]\n\t{\n\
             \t\t[Levels]\n\t\t{\n\
             \t\t\t[Level]\n\t\t\tsettlement_center_ids = human_center_village\n\
             \t\t\t[Level]\n\t\t\tmax_structures = 3\n\t\t\tsettlement_center_ids = human_center_town\n\
             \t\t}\n\t}\n}\n",
        );
        let files = [("settlements/human_settlement.tgi".to_string(), parsed)];
        let files = crate::scoped(&files);
        let thing = files[0].read::<defs::Thing>("Thing").next().unwrap();
        let found = centres(thing.settlement_component.as_ref().unwrap());
        assert_eq!(
            found,
            [
                Id::from("human_center_village"),
                Id::from("human_center_town")
            ]
        );
    }

    #[test]
    fn walls_grow_until_whole_segments_fill_their_sides() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        // Six sides 19 long hold five segments of 4 between corners 1 across.
        let six = Walls::fitted(6, 38.0, 4.0, 1.0, 4.0).unwrap();
        assert!(near(six.radius, 22.0), "{six:?}");
        // Sides that already fit exactly aren't enlarged.
        let same = Walls::fitted(6, 44.0, 4.0, 1.0, 4.0).unwrap();
        assert!(near(same.radius, 22.0), "{same:?}");
        // A side is never too short for its gate.
        let gated = Walls::fitted(6, 4.0, 4.0, 1.0, 8.0).unwrap();
        assert!(near(gated.radius, 10.0), "{gated:?}");
        assert_eq!(Walls::fitted(2, 38.0, 4.0, 1.0, 4.0), None);
    }

    #[test]
    fn walls_face_a_side_down_the_map() {
        let square = Walls {
            sides: 4,
            radius: 10.0 * std::f32::consts::SQRT_2,
        };
        assert!(square.hold([9.5, 9.5]) && square.hold([0.0, -9.9]));
        assert!(!square.hold([0.0, -10.1]) && !square.hold([10.1, 0.0]));
        let three = Walls {
            sides: 3,
            radius: 10.0,
        };
        assert!(three.hold([0.0, 9.0]) && three.hold([0.0, -4.9]));
        assert!(!three.hold([0.0, -5.1]));
    }

    #[test]
    fn a_centre_two_settlements_name_goes_with_the_first_by_id() {
        let ids = |ids: &[&str]| ids.iter().map(|&id| Id::from(id)).collect::<Vec<_>>();
        let found = by_centre(HashMap::from([
            (Id::from("b_settlement"), ids(&["shared", "b_centre"])),
            (Id::from("a_settlement"), ids(&["shared"])),
        ]));
        assert_eq!(found[&Id::from("shared")], Id::from("a_settlement"));
        assert_eq!(found[&Id::from("b_centre")], Id::from("b_settlement"));
    }
}
