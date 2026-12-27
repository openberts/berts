//! Finding a way across the tile grid: A* over tiles, then pulled straight
//! wherever the ground between two points is clear.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use tgmap::pathing::{CELL_SIZE, DIAGONAL};
use tgmap::{Domain, Pathing, Tile};

/// The most tile steps a way takes, a diagonal one counting as one.
pub const MOST_STEPS: u32 = 254;

/// What a diagonal counts for in a tile's nearness to where a way it can't
/// finish is going: the movement spec's 1.414, not [`DIAGONAL`].
const NEARNESS_DIAGONAL: f32 = 1.414;

/// A way found across the tiles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Way {
    /// Waypoints from where it starts, not including that.
    pub points: Vec<[f32; 2]>,
    /// Whether it's only the first stage of a way longer than
    /// [`MOST_STEPS`], ending at the tile reached nearest where it's going.
    pub stage: bool,
}

/// The way from `from` towards `to`. Where `to` can't be reached the way
/// ends at the reachable tile nearest it, or where that's the tile `from`
/// is in, goes straight at `to` ([movement#blocked-tiles-not-areas]). One
/// that would be longer than [`MOST_STEPS`] ends at the nearest tile
/// reached by then; `None` where that's the tile `from` is in, or `from` is
/// off the map. `extra` is what a step from one tile to the next
/// costs beyond its length, in tiles, never less than nothing.
///
/// [movement#blocked-tiles-not-areas]: ../../../docs/spec/movement.toml
pub fn find(
    pathing: &Pathing,
    domain: Domain,
    from: [f32; 2],
    to: [f32; 2],
    extra: impl Fn(Tile, Tile) -> f32,
) -> Option<Way> {
    let start = Tile::at(from);
    let goal = Tile::at(to);
    let (tiles, stage) = search(pathing, domain, start, to, extra);
    let &end = tiles.last()?;
    let last = match end == goal {
        true => to,
        false if end == start && stage => return None,
        false if end == start => to,
        false => end.centre(),
    };
    let points = bends(pathing, domain, &tiles, last);
    Some(Way { points, stage })
}

/// Whether a mover on `domain` can get from `from` to `to`.
pub fn reaches(pathing: &Pathing, domain: Domain, from: [f32; 2], to: [f32; 2]) -> bool {
    let goal = Tile::at(to);
    pathing.passable(goal, domain)
        && search(pathing, domain, Tile::at(from), to, |_, _| 0.0)
            .0
            .last()
            == Some(&goal)
}

#[derive(PartialEq)]
struct Open {
    estimate: f32,
    tile: usize,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.estimate.total_cmp(&self.estimate)
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The tiles from `start` to the tile `to` is in, or to the explored tile
/// whose centre is nearest `to` if there's no way there or the search got
/// [`MOST_STEPS`] out first, and whether it did. The start tile is left even
/// if it's blocked. `extra` is as [`find`] has it.
fn search(
    pathing: &Pathing,
    domain: Domain,
    start: Tile,
    to: [f32; 2],
    extra: impl Fn(Tile, Tile) -> f32,
) -> (Vec<Tile>, bool) {
    let side = pathing.side;
    let goal = Tile::at(to);
    let Some(s) = start.index(side) else {
        return (Vec::new(), false);
    };
    let estimate = |t: Tile| {
        let (dx, dy) = ((t.x - goal.x).abs() as f32, (t.y - goal.y).abs() as f32);
        dx.min(dy) * DIAGONAL + (dx.max(dy) - dx.min(dy))
    };
    let n = side * side;
    let mut cost = vec![f32::INFINITY; n];
    let mut came_from = vec![usize::MAX; n];
    let mut steps = vec![0u32; n];
    let mut cut = false;
    let mut open = BinaryHeap::new();
    cost[s] = 0.0;
    open.push(Open {
        estimate: estimate(start),
        tile: s,
    });
    let nearness = |t: Tile| {
        let c = t.centre();
        let (dx, dy) = ((c[0] - to[0]).abs(), (c[1] - to[1]).abs());
        dx.min(dy) * NEARNESS_DIAGONAL + (dx.max(dy) - dx.min(dy))
    };
    let mut nearest = (nearness(start), s);
    while let Some(Open { tile: i, .. }) = open.pop() {
        let at = Tile::of_index(i, side);
        if at == goal {
            nearest.1 = i;
            break;
        }
        let near = nearness(at);
        if near < nearest.0 {
            nearest = (near, i);
        }
        if cut {
            break;
        }
        for (dx, dy) in NEIGHBOURS {
            let next = at.offset(dx, dy);
            let Some(j) = next.index(side).filter(|_| pathing.passable(next, domain)) else {
                continue;
            };
            // No squeezing diagonally between two blocked tiles.
            let diagonal = dx != 0 && dy != 0;
            if diagonal
                && !(pathing.passable(at.offset(dx, 0), domain)
                    && pathing.passable(at.offset(0, dy), domain))
            {
                continue;
            }
            let step = if diagonal { DIAGONAL } else { 1.0 };
            let c = cost[i] + step + extra(at, next);
            if c < cost[j] && steps[i] >= MOST_STEPS {
                // One step further than a way goes: it settles for what
                // it's reached.
                cut = true;
                continue;
            }
            if c < cost[j] {
                steps[j] = steps[i] + 1;
                cost[j] = c;
                came_from[j] = i;
                open.push(Open {
                    estimate: c + estimate(next),
                    tile: j,
                });
            }
        }
    }
    let mut out = vec![Tile::of_index(nearest.1, side)];
    let mut i = nearest.1;
    while came_from[i] != usize::MAX {
        i = came_from[i];
        out.push(Tile::of_index(i, side));
    }
    out.reverse();
    (out, cut)
}

const NEIGHBOURS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// The points of the way over `tiles` that ends at `to`, in the last of
/// them: `to`, and the centre of each tile it has to bend at
/// ([movement#route-point-placement]).
///
/// [movement#route-point-placement]: ../../../docs/spec/movement.toml
fn bends(pathing: &Pathing, domain: Domain, tiles: &[Tile], to: [f32; 2]) -> Vec<[f32; 2]> {
    let step = |i: usize| (tiles[i].x - tiles[i - 1].x, tiles[i].y - tiles[i - 1].y);
    let mut points = vec![to];
    let mut put = tiles.len() - 1;
    let mut last = to;
    // Steps all one way are a straight leg, even off a closed tile.
    while !(1..put).all(|i| step(i) == step(put)) {
        // The tile next to it is a step away, so always clear.
        let shut = (0..put - 1)
            .rev()
            .find(|&i| !clear(pathing, domain, tiles[i].centre(), last));
        let Some(shut) = shut else {
            break;
        };
        put = shut + 1;
        last = tiles[put].centre();
        points.push(last);
    }
    points.reverse();
    points
}

/// Whether every tile the straight line from `a` to `b` passes through is
/// passable.
pub(crate) fn clear(pathing: &Pathing, domain: Domain, a: [f32; 2], b: [f32; 2]) -> bool {
    tiles_along(a, b).all(|tile| pathing.passable(tile, domain))
}

/// Whether the straight line from `a` to `b` passes through no tile whose
/// ground is closed to a mover on `domain`, whatever stands on it.
pub(crate) fn open(pathing: &Pathing, domain: Domain, a: [f32; 2], b: [f32; 2]) -> bool {
    tiles_along(a, b).all(|tile| pathing.crossable(tile, domain))
}

/// The tiles the straight line from `from` to `to` passes through, in
/// order, both ends' included ([movement#line-over-tiles]).
///
/// [movement#line-over-tiles]: ../../../docs/spec/movement.toml
pub(crate) fn tiles_along(from: [f32; 2], to: [f32; 2]) -> impl Iterator<Item = Tile> {
    let last = Tile::at(to);
    let way = crate::displacement(from, to);
    // How far along the line, as a fraction of it, it leaves a tile on an
    // axis, given the tile's place on that axis.
    let leaves = move |axis: usize, at: i32| {
        let edge = (at + i32::from(way[axis] > 0.0)) as f32 * CELL_SIZE;
        (edge - from[axis]) / way[axis]
    };
    std::iter::successors(Some(Tile::at(from)), move |&tile| {
        let (dx, dy) = ((last.x - tile.x).signum(), (last.y - tile.y).signum());
        // Through a corner, it's the tile along y that counts.
        let along_y = match (dx, dy) {
            (0, 0) => return None,
            (0, _) => true,
            (_, 0) => false,
            _ => leaves(1, tile.y) <= leaves(0, tile.x),
        };
        Some(match along_y {
            true => tile.offset(0, dy),
            false => tile.offset(dx, 0),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way where every step costs its length alone.
    fn find(pathing: &Pathing, domain: Domain, from: [f32; 2], to: [f32; 2]) -> Option<Way> {
        super::find(pathing, domain, from, to, |_, _| 0.0)
    }

    /// A 10-tile map with a wall down column 5 from row 0 to row 7.
    fn walled() -> Pathing {
        let mut p = Pathing::uniform(10, Domain::Land);
        for y in 0..8 {
            p.set_blocked(Tile::new(5, y));
        }
        p
    }

    #[test]
    fn straight_across_open_ground() {
        let p = Pathing::uniform(10, Domain::Land);
        assert_eq!(
            find(&p, Domain::Land, [1.0, 1.0], [15.0, 9.0])
                .unwrap()
                .points,
            [[15.0, 9.0]]
        );
    }

    #[test]
    fn around_a_wall() {
        let p = walled();
        let way = find(&p, Domain::Land, [3.0, 3.0], [17.0, 3.0])
            .unwrap()
            .points;
        assert_eq!(way.last(), Some(&[17.0, 3.0]));
        // It has to pass below the wall's end at row 7.
        assert!(way.len() >= 2);
        assert!(way.iter().any(|&[_, y]| y >= 16.0));
        let mut at = [3.0, 3.0];
        for &w in &way {
            assert!(clear(&p, Domain::Land, at, w), "{at:?} to {w:?}");
            at = w;
        }
    }

    #[test]
    fn to_the_nearest_reachable_tile() {
        let mut p = Pathing::uniform(10, Domain::Land);
        for y in 0..10 {
            p.set_blocked(Tile::new(5, y));
        }
        let way = find(&p, Domain::Land, [3.0, 3.0], [17.0, 3.0]).unwrap();
        assert_eq!(way.points, [[9.0, 3.0]]);
        assert!(!way.stage);
    }

    #[test]
    fn nearest_by_the_destination_itself_not_its_tile() {
        let mut p = Pathing::uniform(10, Domain::Land);
        p.set_blocked(Tile::new(7, 5));
        // Every tile beside it is a step from its tile, but one centre is
        // nearest the point.
        let way = find(&p, Domain::Land, [3.0, 3.0], [15.9, 10.5]).unwrap();
        assert_eq!(way.points.last(), Some(&Tile::new(8, 5).centre()));
    }

    #[test]
    fn nowhere_off_the_map() {
        let p = Pathing::uniform(10, Domain::Land);
        assert_eq!(find(&p, Domain::Land, [-5.0, 3.0], [3.0, 3.0]), None);
    }

    #[test]
    fn a_way_stops_at_254_tile_steps_for_the_tile_reached_nearest() {
        let p = Pathing::uniform(300, Domain::Land);
        // 280 tiles east: cut 254 steps out, the nearest reached.
        let way = find(&p, Domain::Land, [1.0, 1.0], [561.0, 1.0]).unwrap();
        assert!(way.stage);
        assert_eq!(way.points, [Tile::new(254, 0).centre()]);
        // 254 steps diagonally is just within it.
        let way = find(&p, Domain::Land, [1.0, 1.0], [509.0, 509.0]).unwrap();
        assert!(!way.stage);
        assert_eq!(way.points, [[509.0, 509.0]]);
    }

    #[test]
    fn a_way_cut_short_where_it_starts_is_none() {
        // A winding corridor: east along row 0 then back west along row 2,
        // so 254 steps out it's no nearer the end of row 2 than the start.
        let mut p = Pathing::uniform(300, Domain::Land);
        for x in 0..299 {
            p.set_blocked(Tile::new(x, 1));
        }
        for x in 0..300 {
            p.set_blocked(Tile::new(x, 3));
        }
        assert_eq!(find(&p, Domain::Land, [1.0, 1.0], [1.0, 5.0]), None);
    }

    /// [movement#line-over-tiles]'s examples: through a corner, the tile
    /// north or south of the one it's leaving counts.
    ///
    /// [movement#line-over-tiles]: ../../../docs/spec/movement.toml
    #[test]
    fn a_line_through_corners_counts_the_tiles_along_y() {
        let line = |from: (i32, i32), to: (i32, i32)| -> Vec<(i32, i32)> {
            let centre = |(x, y)| Tile::new(x, y).centre();
            tiles_along(centre(from), centre(to))
                .map(|t| (t.x, t.y))
                .collect()
        };
        assert_eq!(
            line((10, 10), (12, 12)),
            [(10, 10), (10, 11), (11, 11), (11, 12), (12, 12)]
        );
        assert_eq!(
            line((12, 12), (10, 10)),
            [(12, 12), (12, 11), (11, 11), (11, 10), (10, 10)]
        );
        assert_eq!(line((3, 3), (3, 3)), [(3, 3)]);
    }

    #[test]
    fn a_line_counts_a_tile_it_only_clips() {
        // It's in the tile at 1, 0 for a twentieth of a unit.
        let tiles: Vec<_> = tiles_along([1.0, 1.0], [3.0, 3.05]).collect();
        assert_eq!(
            tiles,
            [(0, 0), (0, 1), (1, 1)].map(|(x, y)| Tile::new(x, y))
        );
        let tiles: Vec<_> = tiles_along([1.0, 1.0], [3.05, 3.0]).collect();
        assert_eq!(
            tiles,
            [(0, 0), (1, 0), (1, 1)].map(|(x, y)| Tile::new(x, y))
        );
    }

    #[test]
    fn bends_are_placed_from_the_destination_back() {
        // Round a wall's end. Working forwards it would run from 4, 7
        // straight to 5, 8 and bend there.
        let p = walled();
        let tiles: Vec<Tile> = [(4, 7), (4, 8), (5, 8), (6, 8), (6, 7), (6, 6)]
            .map(|(x, y)| Tile::new(x, y))
            .into();
        let to = [13.5, 13.5];
        // From 6, 6 back: 5, 8 is behind the wall's end, so it bends at
        // 6, 8, and from there runs to 4, 8 but not to 4, 7.
        assert_eq!(
            bends(&p, Domain::Land, &tiles, to),
            [Tile::new(4, 8).centre(), Tile::new(6, 8).centre(), to]
        );
    }

    #[test]
    fn off_a_closed_tile_it_bends_at_the_first_tile_unless_its_all_one_way() {
        let mut p = Pathing::uniform(10, Domain::Land);
        p.set_blocked(Tile::new(2, 2));
        let from = Tile::new(2, 2).centre();
        let to = Tile::new(6, 3).centre();
        let way = find(&p, Domain::Land, from, to).unwrap().points;
        assert_eq!(way.len(), 2, "{way:?}");
        assert_eq!(Tile::at(way[0]).x, 3);
        let to = Tile::new(6, 6).centre();
        assert_eq!(find(&p, Domain::Land, from, to).unwrap().points, [to]);
    }
}
