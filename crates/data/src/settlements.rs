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
    /// What each settlement is made of.
    pub plans: HashMap<Id, SettlementPlan>,
    /// The settlement each centre building founds.
    pub centres: HashMap<Id, Id>,
    /// What keeps ground clear for a settlement to come.
    pub reserving: HashSet<Id>,
    /// What each building has to stand on, such as a marker.
    pub required: HashMap<Id, Id>,
    /// The structures that stand only inside a settlement.
    pub structures: HashSet<Id>,
    /// What stands for each building that upgrades, once built: itself, and
    /// all it upgrades into.
    pub forms: HashMap<Id, Vec<Id>>,
    /// What walls are made of, and what stands in their place until then.
    pub wall_pieces: HashSet<Id>,
    /// The wall pieces that let their owner's friends through.
    pub gates: HashSet<Id>,
    /// What blocks and can't be cleared away: it's invulnerable, or is
    /// captured rather than destroyed.
    pub lasting: HashSet<Id>,
    /// How far from its settlement's centre a structure the game places
    /// off its layout goes if it can, as a multiple of the two's sizes.
    pub spacing: f32,
}

/// What a settlement is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettlementPlan {
    /// From the first, a village, up.
    pub levels: Vec<SettlementLevel>,
    /// Where its wall's pieces go, in the order maps store them: from the
    /// corner before side 0, round side by side.
    pub places: Vec<WallPlace>,
    /// What stands at its corner, segment and gate places, built or not.
    pub placeholders: [Option<Id>; 3],
    /// Whether it has walls at its first level.
    pub walled_at_first: bool,
    /// Whether its wall goes up, and is damaged, as one.
    pub connected: bool,
    /// The share of a hit on a piece of its wall that each piece beside
    /// that takes too.
    pub spread: f32,
    /// What it can build besides its centres, in its menu's order.
    pub structures: Vec<SettlementStructure>,
    /// The layouts the game may place them by for the player, one of them
    /// to a settlement.
    pub layouts: Vec<StructureLayout>,
}

/// Where a settlement's structures go when the game places them, tried in
/// turn: measured from the settlement, and not turning with it.
#[derive(Debug, Clone, PartialEq)]
pub struct StructureLayout {
    pub id: Id,
    pub places: Vec<[f32; 2]>,
}

/// Something a settlement can build.
#[derive(Debug, Clone, PartialEq)]
pub struct SettlementStructure {
    pub template: Id,
    /// What stands for it once built: itself, and all it upgrades into.
    pub forms: Vec<Id>,
}

/// What a settlement is at one of its levels.
#[derive(Debug, Clone, PartialEq)]
pub struct SettlementLevel {
    pub centre: Id,
    pub max_structures: usize,
    /// Its wall's corner, segment and gate.
    pub pieces: [Option<Id>; 3],
}

/// Which of a wall's pieces goes in a place, as [`SettlementLevel::pieces`] has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallPiece {
    Corner,
    Segment,
    Gate,
}

/// Where a piece of a settlement's wall goes, measured from the settlement:
/// the wall doesn't turn with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallPlace {
    pub piece: WallPiece,
    pub at: [f32; 2],
    pub facing: [f32; 2],
    /// The ground its piece takes, the same at every level.
    pub shape: Shape,
}

impl SettlementPlan {
    /// The level whose centre is of `template`, from 0.
    pub fn level_of(&self, template: &Id) -> Option<usize> {
        self.levels.iter().position(|l| l.centre == *template)
    }

    /// What stands at the wall place `place`, built or not.
    pub fn placeholder(&self, place: usize) -> Option<&Id> {
        self.placeholders[self.places.get(place)?.piece as usize].as_ref()
    }

    /// Whether a piece of `template` can stand at the wall place `place`
    /// of a settlement at `level`: it's that level's or a lower one's.
    pub fn takes(&self, level: usize, place: usize, template: &Id) -> bool {
        let Some(place) = self.places.get(place) else {
            return false;
        };
        (self.levels.iter().take(level + 1))
            .any(|l| l.pieces[place.piece as usize].as_ref() == Some(template))
    }
}

/// The regular polygon a settlement's walls stand along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walls {
    pub sides: u32,
    /// From the settlement to each corner.
    pub radius: f32,
}

impl Walls {
    /// Whether `point` is inside those of a settlement at `centre`.
    pub fn enclose(&self, centre: [f32; 2], point: [f32; 2]) -> bool {
        let step = 2.0 * PI / self.sides as f32;
        let out = self.radius * libm::cosf(step / 2.0);
        (0..self.sides).all(|k| {
            let way = 1.5 * PI + step * k as f32;
            let [x, y] = [point[0] - centre[0], point[1] - centre[1]];
            x * libm::cosf(way) + y * libm::sinf(way) < out
        })
    }

    /// Those of `sides` sides `diameter` across, enlarged so that whole
    /// segments fill each side between its corner pieces, at least a gate's
    /// length of them, with how many that is ([settlements#wall-shape]).
    /// `None` for a shape the game refuses.
    ///
    /// [settlements#wall-shape]: ../../../docs/spec/settlements.toml
    fn fitted(
        sides: u32,
        diameter: f32,
        segment: f32,
        corner: f32,
        gate: f32,
    ) -> Option<(Walls, usize)> {
        if sides < 3 || diameter < 2.0 || segment <= 0.0 {
            return None;
        }
        // Half the length of a side whose corners are 1 out.
        let half = libm::sinf(PI / sides as f32);
        let filled = (diameter * half - 2.0 * corner).max(gate);
        // A side that whole segments fill already isn't given another for
        // rounding's sake.
        let segments = (filled / segment - 0.001).ceil().max(1.0);
        let walls = Walls {
            sides,
            radius: (segments * segment + 2.0 * corner) / (2.0 * half),
        };
        Some((walls, segments as usize))
    }

    /// Where its pieces go: a corner at each vertex, and along each side
    /// `segments` segments, a gate in the middle taking some of them's
    /// place on `gates` of the sides ([settlements#wall-shape]).
    ///
    /// [settlements#wall-shape]: ../../../docs/spec/settlements.toml
    fn places(&self, segments: usize, gates: u32, shapes: [Shape; 3]) -> Vec<WallPlace> {
        let [corner, segment, gate] = shapes;
        let length = |shape| match shape {
            Shape::Rect { width, .. } => width,
            _ => 0.0,
        };
        let taken = ((length(gate) / length(segment)).round() as usize).min(segments);
        let step = 2.0 * PI / self.sides as f32;
        let vertex = |k: u32| {
            let angle = 1.5 * PI + step * (k as f32 - 0.5);
            [libm::cosf(angle), libm::sinf(angle)]
        };
        let mut out = Vec::new();
        let mut owed = 0;
        for k in 0..self.sides {
            let (from, to) = (vertex(k), vertex(k + 1));
            out.push(WallPlace {
                piece: WallPiece::Corner,
                at: from.map(|c| c * self.radius),
                facing: from,
                shape: corner,
            });
            let out_way = 1.5 * PI + step * k as f32;
            let facing = [libm::cosf(out_way), libm::sinf(out_way)];
            // The segments lie centred on the side, between its corners.
            let mut along = -(segments as f32) * length(segment) / 2.0;
            let mut put = |piece, shape| {
                let middle = along + length(shape) / 2.0;
                along += length(shape);
                let side = [to[0] - from[0], to[1] - from[1]];
                let long = libm::hypotf(side[0], side[1]);
                let at =
                    [0, 1].map(|i| (from[i] + to[i]) / 2.0 * self.radius + side[i] / long * middle);
                out.push(WallPlace {
                    piece,
                    at,
                    facing,
                    shape,
                });
            };
            owed += gates;
            let gated = owed >= self.sides;
            let before = if gated {
                owed -= self.sides;
                // Where the segments left are odd, the gate comes after the
                // larger share, as in the shipped maps' Undead walls.
                (segments - taken).div_ceil(2)
            } else {
                segments
            };
            (0..before).for_each(|_| put(WallPiece::Segment, segment));
            if gated {
                put(WallPiece::Gate, gate);
                (before + taken..segments).for_each(|_| put(WallPiece::Segment, segment));
            }
        }
        out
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

    /// Whether a building of `template` is one of `into`, or upgrades into
    /// it however many times over.
    pub fn becomes(&self, template: &Id, into: &Id) -> bool {
        template == into || (self.forms.get(template)).is_some_and(|f| f.contains(into))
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
        let layouts: HashMap<Id, StructureLayout> = self
            .read_all(|n| n.ends_with(".tgi"), "SettlementLayout")
            .into_iter()
            .filter_map(|l: defs::SettlementLayout| {
                let id = l.ids?;
                let places = l.position.iter().filter_map(|p| p.pos).collect();
                Some((id.clone(), StructureLayout { id, places }))
            })
            .collect();
        let upgrades = self.upgrades();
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
            gates: self.templates_where(|t| {
                (t.wall_component.as_ref()).is_some_and(|w| w.gate == Some(true))
            }),
            forms: (upgrades.keys())
                .map(|t| (t.clone(), forms(t, &upgrades)))
                .collect(),
            spacing: self
                .svar(|v| v.min_auto_construct_distance_from_settlement_center)
                .unwrap_or(0.0),
            ..ZoneRules::default()
        };
        for (template, settlement) in &settlements {
            let structures: Vec<SettlementStructure> = (settlement.available_structures.iter())
                .flat_map(|a| &a.structure)
                .filter_map(|s| s.structure_ids.clone())
                .map(|template| SettlementStructure {
                    forms: forms(&template, &upgrades),
                    template,
                })
                .collect();
            (rules.structures).extend(structures.iter().map(|s| s.template.clone()));
            rules.wall_pieces.extend(wall_pieces(settlement, &sets));
            let Some((walls, corner, places)) = walls(settlement, &sets, &shapes) else {
                log::warn!("{template}: no walls fit it");
                continue;
            };
            rules.walls.insert(template.clone(), walls);
            let levels = levels(settlement, &sets);
            let plan = SettlementPlan {
                levels,
                places,
                placeholders: placeholders(settlement),
                connected: settlement.connected_wall == Some(true),
                spread: settlement.wall_neighbor_damage_factor.unwrap_or(1.0),
                walled_at_first: settlement.first_level_has_walls == Some(true),
                structures,
                layouts: (settlement.structure_layouts.iter())
                    .flat_map(|l| &l.layout)
                    .filter_map(|l| layouts.get(l.layout_ids.as_ref()?).cloned())
                    .collect(),
            };
            rules.plans.insert(template.clone(), plan);
            rules.radius = rules.radius.max(walls.radius + corner + BEYOND_WALLS);
        }
        rules
    }
}

/// A building of `template` and all it upgrades into.
fn forms(template: &Id, upgrades: &HashMap<Id, Vec<Id>>) -> Vec<Id> {
    crate::recruiting::meeting(template, |s| vec![s.clone()], upgrades)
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
    (built.filter_map(|id| crate::not_null(id.clone())))
        .chain(placeholders(settlement).into_iter().flatten())
}

/// The placeholders of a settlement's corners, segments and gates.
fn placeholders(settlement: &defs::SettlementComponent) -> [Option<Id>; 3] {
    let id = |of: fn(&defs::WallPlaceholders) -> &Option<Id>| {
        (settlement.placeholders.as_ref()).and_then(|p| crate::not_null(of(p).clone()))
    };
    [
        id(|p| &p.wall_corner_placeholder_ids),
        id(|p| &p.wall_segment_placeholder_ids),
        id(|p| &p.gate_placeholder_ids),
    ]
}

/// What a settlement is at each of its levels.
fn levels(
    settlement: &defs::SettlementComponent,
    sets: &HashMap<Id, defs::WallSet>,
) -> Vec<SettlementLevel> {
    (settlement.levels.iter())
        .flat_map(|l| &l.level)
        .filter_map(|l| {
            let set = l.wallset_ids.as_ref().and_then(|s| sets.get(s));
            let piece = |id: fn(&defs::WallSet) -> &Option<Id>| {
                set.and_then(|s| crate::not_null(id(s).clone()))
            };
            Some(SettlementLevel {
                centre: l.settlement_center_ids.clone()?,
                max_structures: l.max_structures.unwrap_or(0) as usize,
                pieces: [
                    piece(|s| &s.wall_corner_ids),
                    piece(|s| &s.wall_segment_ids),
                    piece(|s| &s.gate_ids),
                ],
            })
        })
        .collect()
}

/// The line of a settlement's walls with its corner pieces' radius and
/// where its pieces go, going by its first level's.
fn walls(
    settlement: &defs::SettlementComponent,
    sets: &HashMap<Id, defs::WallSet>,
    shapes: &HashMap<Id, Shape>,
) -> Option<(Walls, f32, Vec<WallPlace>)> {
    let shape = settlement.shape.as_ref()?;
    let first = settlement.levels.as_ref()?.level.first()?;
    let set = sets.get(first.wallset_ids.as_ref()?)?;
    let length = |shape: Shape| match shape {
        Shape::Rect { width, .. } => Some(width),
        _ => None,
    };
    let tower = *shapes.get(set.wall_corner_ids.as_ref()?)?;
    let Shape::Circle { radius: corner } = tower else {
        return None;
    };
    let segment = *shapes.get(set.wall_segment_ids.as_ref()?)?;
    let gate = match crate::not_null(set.gate_ids.clone()) {
        Some(gate) => Some(*shapes.get(&gate)?),
        None => None,
    };
    let gates = shape.num_wall_gates.unwrap_or(0);
    let (sides, diameter) = (shape.num_wall_sides?, shape.wall_diameter?);
    if gates > sides {
        return None;
    }
    let gate_length = gate.map_or(Some(0.0), length)?;
    let (walls, segments) = Walls::fitted(sides, diameter, length(segment)?, corner, gate_length)?;
    let gates = gate.map_or(0, |_| gates);
    let shapes = [tower, segment, gate.unwrap_or(segment)];
    Some((walls, corner, walls.places(segments, gates, shapes)))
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
        let (six, _) = Walls::fitted(6, 38.0, 4.0, 1.0, 4.0).unwrap();
        assert!(near(six.radius, 22.0), "{six:?}");
        // Sides that already fit exactly aren't enlarged.
        let (same, _) = Walls::fitted(6, 44.0, 4.0, 1.0, 4.0).unwrap();
        assert!(near(same.radius, 22.0), "{same:?}");
        // A side is never too short for its gate.
        let (gated, _) = Walls::fitted(6, 4.0, 4.0, 1.0, 8.0).unwrap();
        assert!(near(gated.radius, 10.0), "{gated:?}");
        assert_eq!(Walls::fitted(2, 38.0, 4.0, 1.0, 4.0), None);
    }

    #[test]
    fn a_walls_pieces_go_round_from_the_corner_before_its_first_side() {
        let tower = Shape::Circle { radius: 1.0 };
        let long = |width| Shape::Rect { width, height: 1.0 };
        let shapes = [tower, long(4.0), long(4.0)];
        let (walls, segments) = Walls::fitted(4, 28.0, 4.0, 1.0, 4.0).unwrap();
        assert_eq!(segments, 5);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 0.01;
        // Two gates for four sides go on every second one.
        let places = walls.places(segments, 2, shapes);
        let kinds: String = (places.iter())
            .map(|p| match p.piece {
                WallPiece::Corner => 'c',
                WallPiece::Segment => '-',
                WallPiece::Gate => 'g',
            })
            .collect();
        assert_eq!(kinds, "c-----c--g--c-----c--g--");
        // Side 0 runs along the map's -y from its lower corner.
        assert!(near(places[0].at, [-11.0, -11.0]), "{:?}", places[0]);
        assert!(near(places[1].at, [-8.0, -11.0]), "{:?}", places[1]);
        assert!(near(places[1].facing, [0.0, -1.0]));
        assert!(near(places[9].at, [11.0, 0.0]), "{:?}", places[9]);
        // An odd number of segments beside the gate puts it past the middle.
        let six = Walls::fitted(4, 36.0, 4.0, 1.0, 4.0).unwrap();
        assert_eq!(six.1, 6);
        let gate = (six.0.places(6, 4, shapes).iter()).position(|p| p.piece == WallPiece::Gate);
        assert_eq!(gate, Some(4));
    }

    #[test]
    fn a_wall_place_takes_its_levels_piece_or_a_lower_ones() {
        let level = |n: u32| SettlementLevel {
            centre: format!("hall_{n}").into(),
            max_structures: 1,
            pieces: [None, Some(format!("wall_{n}").into()), None],
        };
        let place = WallPlace {
            piece: WallPiece::Segment,
            at: [0.0; 2],
            facing: [0.0, -1.0],
            shape: Shape::Point,
        };
        let plan = SettlementPlan {
            levels: [1, 2].map(level).into(),
            places: vec![place],
            placeholders: [None, Some("stakes".into()), None],
            ..Default::default()
        };
        assert_eq!(plan.placeholder(0), Some(&"stakes".into()));
        assert_eq!(plan.placeholder(1), None);
        assert_eq!(plan.level_of(&"hall_2".into()), Some(1));
        let takes = |level, place, piece: &str| plan.takes(level, place, &piece.into());
        assert!(takes(1, 0, "wall_1") && takes(1, 0, "wall_2") && takes(0, 0, "wall_1"));
        assert!(!takes(0, 0, "wall_2") && !takes(1, 0, "tower") && !takes(1, 1, "wall_1"));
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
