//! The zones settlements claim, and what they keep out: "Settlement zones"
//! and "Buildings near settlements" in `docs/spec/settlements.toml`.

use tgdata::{Id, Shape, Walls, ZoneRules};

use crate::obstacle::Obstacle;
use crate::pathing::{Pathing, spanned};
use crate::tile::Tile;

/// How near two spots are one, for rounding's sake.
const SAME: f32 = 0.01;

/// Whether two things stand on one spot, as a building does on its marker.
pub fn same_spot(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < SAME && (a[1] - b[1]).abs() < SAME
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    libm::hypotf(a[0] - b[0], a[1] - b[1])
}

/// Something that claims a zone: a settlement, or what keeps ground clear
/// for one to come.
#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub template: Id,
    pub owner: Option<u32>,
    pub position: [f32; 2],
}

/// Something to be placed among the zones.
#[derive(Debug, Clone, Copy)]
pub struct Newcomer<'a> {
    pub template: &'a Id,
    pub owner: Option<u32>,
    /// The ground its blocking shape takes up.
    pub ground: &'a Obstacle,
    /// It blocks, and never moves.
    pub blocks: bool,
    /// It's one of a map's own things, loading.
    pub stored: bool,
}

/// The zones there are and what lies in them, for placing something new.
pub struct Zones<'a> {
    pub rules: &'a ZoneRules,
    pub claims: Vec<Claim>,
}

impl Zones<'_> {
    /// Whether the zones let `new` stand where it is, among the `lasting`
    /// things a settlement can't have in its zone
    /// ([`keeps_settlements_off`]).
    pub fn admit<'o>(
        &self,
        pathing: &Pathing,
        lasting: impl IntoIterator<Item = &'o Obstacle>,
        new: &Newcomer,
    ) -> bool {
        if self.rules.settles(new.template) {
            self.clear_for_settling(pathing, lasting, new)
        } else if new.blocks && !self.rules.wall_pieces.contains(new.template) {
            match self.rules.structures.contains(new.template) {
                true => new.stored || self.holds_structure(new),
                false => self.spares(new),
            }
        } else {
            true
        }
    }

    /// [settlements#zone-spacing]
    ///
    /// [settlements#zone-spacing]: ../../../docs/spec/settlements.toml
    fn clear_for_settling<'o>(
        &self,
        pathing: &Pathing,
        lasting: impl IntoIterator<Item = &'o Obstacle>,
        new: &Newcomer,
    ) -> bool {
        let at = new.ground.position;
        let zone = self.zone(at);
        let stands_on = self.rules.required.contains_key(new.template);
        let apart = |c: &Claim| {
            (stands_on && self.rules.marks(&c.template)) || !self.zone(c.position).overlaps(&zone)
        };
        let own = |o: &Obstacle| stands_on && same_spot(o.position, at);
        pathing.on_map(&zone)
            && pathing.land_under(&zone)
            && self.claims.iter().all(apart)
            && (lasting.into_iter()).all(|o| own(o) || !o.overlaps(&zone))
    }

    /// Whether a settlement's structure stands inside the walls of one of
    /// its own side's, wholly in its zone
    /// ([settlements#structure-inside-walls]).
    ///
    /// [settlements#structure-inside-walls]: ../../../docs/spec/settlements.toml
    fn holds_structure(&self, new: &Newcomer) -> bool {
        let ground = new.ground;
        (self.claims.iter())
            .filter(|c| c.owner.is_some() && c.owner == new.owner)
            .filter(|c| self.within_walls(c, new.ground.position) && !self.on_wall(c, new.ground))
            .any(|c| {
                let middle = Tile::at(c.position).centre();
                tiles_under(ground).all(|tile| apart(middle, tile.centre()) <= self.rules.radius)
            })
    }

    /// Whether anything else that blocks keeps off the ground settlements
    /// need ([settlements#other-buildings-near-settlements]).
    ///
    /// [settlements#other-buildings-near-settlements]: ../../../docs/spec/settlements.toml
    fn spares(&self, new: &Newcomer) -> bool {
        let lasting = self.rules.lasting.contains(new.template);
        self.claims.iter().all(|c| {
            let settled = self.rules.walls.contains_key(&c.template);
            // Any other claim is a placeholder's.
            let placeholder = !settled && !self.rules.marks(&c.template);
            let shut = lasting || (placeholder && !new.stored);
            let walled = !new.stored
                && (self.within_walls(c, new.ground.position) || self.on_wall(c, new.ground));
            !walled && !(shut && self.zone(c.position).overlaps(new.ground))
        })
    }

    /// Whether `at` is inside the line of the walls of the settlement that
    /// makes `claim`, if it's one.
    pub fn within_walls(&self, claim: &Claim, at: [f32; 2]) -> bool {
        let walls: Option<&Walls> = self.rules.walls.get(&claim.template);
        let [x, y] = claim.position;
        walls.is_some_and(|w| w.hold([at[0] - x, at[1] - y]))
    }

    /// Whether `ground` takes any that the settlement making `claim` keeps
    /// for its wall, built or not ([settlements#wall-placeholders]).
    ///
    /// [settlements#wall-placeholders]: ../../../docs/spec/settlements.toml
    fn on_wall(&self, claim: &Claim, ground: &Obstacle) -> bool {
        let plan = self.rules.plans.get(&claim.template);
        let [x, y] = claim.position;
        // Only what's near enough to meet the ring is tested piece by piece.
        let near = self.zone(claim.position).overlaps(ground);
        plan.filter(|_| near).is_some_and(|plan| {
            (plan.places.iter()).any(|p| {
                let at = [x + p.at[0], y + p.at[1]];
                Obstacle::new(at, p.facing, p.shape).overlaps(ground)
            })
        })
    }

    fn zone(&self, at: [f32; 2]) -> Obstacle {
        let radius = self.rules.radius;
        Obstacle::new(at, [0.0, -1.0], Shape::Circle { radius })
    }
}

/// The tiles a structure on `ground` is on, going by their middles
/// ([settlements#structure-inside-walls]).
///
/// [settlements#structure-inside-walls]: ../../../docs/spec/settlements.toml
pub fn tiles_under(ground: &Obstacle) -> impl Iterator<Item = Tile> + '_ {
    let under = |tile: &Tile| match ground.shape {
        Shape::Point => false,
        Shape::Circle { radius } => apart(ground.position, tile.centre()) < radius,
        Shape::Rect { .. } => ground.distance(tile.centre()) == 0.0,
    };
    std::iter::once(Tile::at(ground.position))
        .chain(spanned(ground.bounds(ground.shape)).filter(under))
}

/// Whether something of `template`, blocking, keeps settlements from
/// claiming the ground it's on.
pub fn keeps_settlements_off(rules: &ZoneRules, template: &Id) -> bool {
    rules.lasting.contains(template)
        && !rules.centres.contains_key(template)
        && !rules.wall_pieces.contains(template)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Domain;

    /// Zones 10 across with walls 7 out, of one settlement "town" whose
    /// centre "hall" stands on a "marker".
    pub(crate) fn rules() -> ZoneRules {
        let ids = |ids: &[&str]| ids.iter().map(|&i| Id::from(i)).collect();
        let walls = Walls {
            sides: 4,
            radius: 7.0 * std::f32::consts::SQRT_2,
        };
        ZoneRules {
            radius: 10.0,
            walls: [(Id::from("town"), walls)].into(),
            centres: [(Id::from("hall"), Id::from("town"))].into(),
            reserving: ids(&["marker", "placeholder"]),
            required: [("hall", "marker"), ("camp", "marker"), ("mine", "vein")]
                .map(|(b, m)| (Id::from(b), Id::from(m)))
                .into(),
            structures: ids(&["smithy"]),
            wall_pieces: ids(&["wall"]),
            lasting: ids(&["hall", "lair", "rock", "marker", "vein"]),
            ..ZoneRules::default()
        }
    }

    fn claim(template: &str, owner: Option<u32>, position: [f32; 2]) -> Claim {
        Claim {
            template: template.into(),
            owner,
            position,
        }
    }

    fn square(at: [f32; 2]) -> Obstacle {
        let side = Shape::Rect {
            width: 4.0,
            height: 4.0,
        };
        Obstacle::new(at, [0.0, -1.0], side)
    }

    /// Whether player 1's `template` can stand at `at` among `claims` and
    /// `lasting`, on a map 80 across whose west edge is water.
    fn admits(template: &str, at: [f32; 2], claims: &[Claim], lasting: &[Obstacle]) -> bool {
        admits_as(false, template, at, claims, lasting)
    }

    /// As [`admits`], as one of the map's own things if `stored`.
    fn admits_as(
        stored: bool,
        template: &str,
        at: [f32; 2],
        claims: &[Claim],
        lasting: &[Obstacle],
    ) -> bool {
        let mut pathing = Pathing::uniform(40, Domain::Land);
        for y in 0..40 {
            pathing.set(Tile::new(0, y), Domain::Naval);
        }
        let rules = rules();
        let zones = Zones {
            rules: &rules,
            claims: claims.to_vec(),
        };
        let new = Newcomer {
            template: &template.into(),
            owner: Some(1),
            ground: &square(at),
            blocks: true,
            stored,
        };
        zones.admit(&pathing, lasting, &new)
    }

    #[test]
    fn a_settlement_needs_its_zone_on_the_map_and_on_land() {
        assert!(admits("hall", [40.0, 40.0], &[], &[]));
        assert!(!admits("hall", [40.0, 9.0], &[], &[]));
        assert!(!admits("hall", [11.0, 40.0], &[], &[]));
        assert!(admits("hall", [12.5, 40.0], &[], &[]));
        // Anything else needs only its own ground.
        assert!(admits("fort", [40.0, 9.0], &[], &[]));
    }

    #[test]
    fn zones_keep_two_radii_apart_but_for_markers_from_what_stands_on_them() {
        let there = [40.0, 40.0];
        let settled = [claim("town", Some(1), there)];
        for template in ["hall", "camp", "marker", "placeholder"] {
            assert!(!admits(template, [59.0, 40.0], &settled, &[]), "{template}");
            assert!(admits(template, [60.0, 40.0], &settled, &[]), "{template}");
        }
        let bare = [claim("marker", None, there)];
        assert!(admits("hall", [50.0, 40.0], &bare, &[]));
        assert!(!admits("placeholder", [50.0, 40.0], &bare, &[]));
    }

    #[test]
    fn what_lasts_keeps_a_settlement_off_but_for_its_own_marker() {
        let at = [40.0, 40.0];
        assert!(!admits("hall", at, &[], &[square([50.0, 40.0])]));
        assert!(admits("hall", at, &[], &[square([53.0, 40.0]), square(at)]));
        assert!(!admits("placeholder", at, &[], &[square(at)]));
    }

    #[test]
    fn a_settlements_wall_places_are_kept_clear_for_its_wall() {
        let place = tgdata::WallPlace {
            piece: tgdata::WallPiece::Segment,
            at: [0.0, -9.0],
            facing: [0.0, -1.0],
            shape: Shape::Rect {
                width: 6.0,
                height: 1.0,
            },
        };
        let mut rules = rules();
        let plan = tgdata::SettlementPlan {
            places: vec![place],
            ..Default::default()
        };
        rules.plans.insert("town".into(), plan);
        let zones = Zones {
            rules: &rules,
            claims: vec![claim("town", Some(1), [40.0, 40.0])],
        };
        let admits = |at, stored| {
            let new = Newcomer {
                template: &"fort".into(),
                owner: Some(1),
                ground: &square(at),
                blocks: true,
                stored,
            };
            zones.admit(&Pathing::uniform(40, Domain::Land), &[], &new)
        };
        assert!(!admits([40.0, 29.0], false));
        assert!(admits([40.0, 28.0], false));
        // What the map stores stands where it was saved.
        assert!(admits([40.0, 29.0], true));
    }

    #[test]
    fn a_structure_stands_inside_its_own_sides_walls() {
        let own = [claim("town", Some(1), [40.0, 40.0])];
        assert!(admits("smithy", [45.0, 40.0], &own, &[]));
        // Past the walls, or in a corner with a tile whose middle is out of
        // the zone, which goes by the middle of the settlement's own tile.
        assert!(!admits("smithy", [47.5, 40.0], &own, &[]));
        assert!(!admits("smithy", [33.1, 33.1], &own, &[]));
        let ally = [claim("town", Some(2), [40.0, 40.0])];
        assert!(!admits("smithy", [45.0, 40.0], &ally, &[]));
        assert!(!admits("smithy", [45.0, 40.0], &[], &[]));
        assert!(admits_as(true, "smithy", [45.0, 40.0], &[], &[]));
    }

    #[test]
    fn other_buildings_keep_out_of_walls_and_placeholders_zones() {
        let there = [40.0, 40.0];
        let settled = [claim("town", Some(1), there)];
        assert!(!admits("fort", [45.0, 40.0], &settled, &[]));
        assert!(admits("fort", [48.0, 40.0], &settled, &[]));
        assert!(!admits("lair", [48.0, 40.0], &settled, &[]));
        assert!(admits("lair", [53.0, 40.0], &settled, &[]));
        assert!(admits("wall", [47.0, 40.0], &settled, &[]));
        let bare = [claim("marker", None, there)];
        assert!(admits("fort", [45.0, 40.0], &bare, &[]));
        assert!(!admits("lair", [45.0, 40.0], &bare, &[]));
        let to_come = [claim("placeholder", Some(2), there)];
        assert!(!admits("fort", [48.0, 40.0], &to_come, &[]));
        // A map's own things need only leave zones clear of what lasts.
        assert!(admits_as(true, "fort", [48.0, 40.0], &to_come, &[]));
        assert!(admits_as(true, "fort", [45.0, 40.0], &settled, &[]));
        assert!(!admits_as(true, "lair", [48.0, 40.0], &settled, &[]));
    }
}
