//! Groups: regiments ordered as one with Group Behavior on, timed so that
//! those moving arrive together.

use tgmap::Tile;
use tgmap::pathing::CELL_SIZE;

use crate::BEAT;
use crate::{Command, Refused, World, distance, onto_map, within};
use crate::{Piece, Shelled};

/// Regiments ordered together as one.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub id: u32,
    pub owner: u32,
    /// Indices into [`World::organizations`], in the group's order:
    /// highest priority first, and among equals as they joined
    /// ([movement#group-order]).
    ///
    /// [movement#group-order]: ../../../docs/spec/movement.toml
    pub organizations: Vec<usize>,
    /// The enemy thing its order is on, if any.
    pub heading_for: Option<Piece>,
    /// The orders queued for it as a whole, each its regiments' together,
    /// first first.
    pub queue: Vec<Vec<Command>>,
    /// The order it's carrying out, as each of its regiments took it on
    /// the order's own point; none once it's done.
    pub orders: Vec<Command>,
    /// That order as it was given, before any regiment that couldn't
    /// carry it out took a move there in its stead.
    pub given: Option<Command>,
    /// Which of its organizations chooses where they explore, while its
    /// order is to: the first taking part that could, until it leaves
    /// ([movement#group-explore]).
    ///
    /// [movement#group-explore]: ../../../docs/spec/movement.toml
    pub explorer: Option<usize>,
    /// The spot that one last chose, which the group's circle has gone to:
    /// what's moving instead of exploring is held to the circle there if
    /// it plans again on the way ([movement#group-explore-stand-in]).
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    pub circle: Option<[f32; 2]>,
    /// The way it faces on the map.
    pub facing: [f32; 2],
    /// Each regiment's place from its centre, in its order: sideways,
    /// then ahead.
    pub places: Vec<[f32; 2]>,
    /// Where each regiment, in its order, was last sent in place of its
    /// order's own point or thing: its place round it; none while it
    /// heads for that itself.
    pub aims: Vec<Option<[f32; 2]>>,
    /// Where it was put when it last finished an order.
    pub at: Option<[f32; 2]>,
    /// The formation its regiments were all in when it last looked, if
    /// they were in one.
    pub shared: Option<String>,
    /// While it's in a fight, the game time it next sees to it.
    pub fight: Option<f32>,
    /// The game time it last took up an order, which it looks at its
    /// regiments each second from.
    pub ordered: f32,
    /// Whether it times every regiment that's moving, taking part or
    /// not, as a computer player's does.
    pub times_all: bool,
}

impl Group {
    /// Where among its regiments the organization at `r` is.
    fn slot(&self, r: usize) -> Option<usize> {
        self.organizations.iter().position(|&o| o == r)
    }
}

crate::digest!(Group {
    id,
    owner,
    organizations,
    heading_for,
    queue,
    orders,
    given,
    explorer,
    circle,
    facing,
    places,
    aims,
    at,
    shared,
    fight,
    ordered,
    times_all,
});

/// The way a fresh group faces.
const FACING: [f32; 2] = [0.0, -1.0];

/// `place`, in a group's frame, laid onto the map for a group facing
/// `facing`.
fn on_map([x, y]: [f32; 2], [fx, fy]: [f32; 2]) -> [f32; 2] {
    [x * fy + y * fx, -x * fx + y * fy]
}

/// Where what a bombard is on is.
fn shelled_point(world: &World, target: Shelled) -> [f32; 2] {
    match target {
        Shelled::Thing(p) => world.middle(p),
        Shelled::Place(at) => at,
        Shelled::Unit(u) => world.units[u].position,
    }
}

/// `command` sent on to `to` instead, if it's an order on a place a
/// group's regiments head for their places round.
fn aimed(command: &Command, aim: [f32; 2]) -> Option<Command> {
    let mut command = command.clone();
    match &mut command {
        Command::Move { to, .. }
        | Command::Guard { to, .. }
        | Command::Run { to, .. }
        | Command::Attack { to, .. } => *to = aim,
        _ => return None,
    }
    Some(command)
}

/// The point an order on a place is to, if it's one.
fn order_to(command: &Command) -> Option<[f32; 2]> {
    match *command {
        Command::Move { to, .. }
        | Command::Guard { to, .. }
        | Command::Run { to, .. }
        | Command::Attack { to, .. } => Some(to),
        _ => None,
    }
}

/// The thing `command` is on, if any.
pub(crate) fn order_piece(command: &Command) -> Option<Piece> {
    match *command {
        Command::MoveOnto { piece, .. }
        | Command::GuardPiece { piece, .. }
        | Command::Repair { piece, .. } => Some(piece),
        Command::Pursue { enemy, .. } => Some(enemy),
        Command::Bombard {
            target: Shelled::Thing(p),
            ..
        } => Some(p),
        _ => None,
    }
}

/// The flare `command` is on, by its id, if any.
fn order_flare(command: &Command) -> Option<u32> {
    match *command {
        Command::MoveOntoFlare { flare, .. } | Command::GuardFlare { flare, .. } => Some(flare),
        _ => None,
    }
}

/// The middle of `points`, the map's corner for none.
fn mean(points: impl ExactSizeIterator<Item = [f32; 2]>) -> [f32; 2] {
    let n = points.len().max(1) as f32;
    points.fold([0.0, 0.0], |[x, y], [a, b]| [x + a / n, y + b / n])
}

impl World {
    /// Gives `orders` to the regiments they're to as one group: a fresh
    /// group of the two or more of the player's they're to, whether or not
    /// they take them, each leaving any it was in, timed together from now
    /// on, facing as the group last made for the player's `selection`
    /// group does if that's still there. Each takes its order as
    /// [`World::stand_in`] has it. Fewer than two take them each on their
    /// own. Refused only if one is itself a group's.
    pub(crate) fn order_group(
        &mut self,
        player: u32,
        orders: Vec<Command>,
        selection: Option<u8>,
    ) -> Result<(), Refused> {
        if orders.iter().any(|o| matches!(o, Command::Group { .. })) {
            return Err(Refused::Unable);
        }
        let mut ordered = self.grouped(player, &orders);
        if ordered.len() < 2 {
            return self.each_alone(player, orders);
        }
        ordered.sort_by_key(|&r| std::cmp::Reverse(self.group_priority(r)));
        let facing = (self.last_groups.get(&(player, selection)))
            .and_then(|&id| self.find_group(id))
            .map_or(FACING, |g| g.facing);
        for &r in &ordered {
            self.leave_group(r);
        }
        let id = self.next_group;
        self.next_group += 1;
        self.last_groups.insert((player, selection), id);
        for &r in &ordered {
            self.organizations[r].group = Some(id);
            self.organizations[r].taking_part = true;
        }
        let shared = self.shared_formation(&ordered).cloned();
        let times_all = self.sides.computers.contains_key(&player);
        self.groups.push(Group {
            id,
            owner: player,
            places: vec![[0.0, 0.0]; ordered.len()],
            aims: vec![None; ordered.len()],
            organizations: ordered,
            heading_for: None,
            queue: Vec::new(),
            orders: Vec::new(),
            given: None,
            explorer: None,
            circle: None,
            facing,
            at: None,
            shared,
            fight: None,
            ordered: self.time,
            times_all,
        });
        self.take_up(id, orders, false)
    }

    /// How early the organization at `r` comes among its group's: its own
    /// template's priority, which a unit on its own has too, or else that
    /// of the unit type that stands for it.
    fn group_priority(&self, r: usize) -> i32 {
        let o = &self.organizations[r];
        let of = |t: &tgdata::Id| self.rules.group_priorities.get(t).copied();
        (of(&o.template))
            .or_else(|| of(o.foremost.as_ref()?))
            .unwrap_or(0)
    }

    /// What the regiment `order` is to takes of it as one of a group: the
    /// order if it may be given, else for one on a place or a thing a
    /// plain move to there, if it can take that.
    pub(crate) fn stand_in(&self, player: u32, order: Command) -> Option<Command> {
        if self.check(player, &order).is_ok() {
            return Some(order);
        }
        let organization = crate::commands::ordered(&order)?;
        let moving = match order_flare(&order) {
            Some(flare) => Command::MoveOntoFlare {
                organization,
                flare,
            },
            None => match crate::queue::marked(&order)?.at {
                crate::Aimed::Place(to) => Command::Move {
                    organization,
                    to,
                    facing: None,
                },
                crate::Aimed::Thing(piece) => Command::MoveOnto {
                    organization,
                    piece,
                },
            },
        };
        self.check(player, &moving).is_ok().then_some(moving)
    }

    /// Gives each of `orders` on its own.
    fn each_alone(&mut self, player: u32, orders: Vec<Command>) -> Result<(), Refused> {
        let mut done = Err(Refused::Unable);
        for order in orders {
            match self.give_order(player, order, false) {
                Ok(()) => done = Ok(()),
                Err(e) if done.is_err() => done = Err(e),
                Err(_) => {}
            }
        }
        done
    }

    /// Has the group `id` take up `orders` as its order, each regiment
    /// as [`World::stand_in`] has it: facing its point, as the order was
    /// given, its places worked out afresh, each regiment sent for its
    /// place round the point, or only `tried` for one it had queued.
    /// Returns whether any took it; with none taking it, the group drops
    /// it at its centre.
    fn take_up(&mut self, id: u32, orders: Vec<Command>, tried: bool) -> Result<(), Refused> {
        let player = self.group(id).owner;
        let given = orders.first().cloned();
        // A stand-in move is the group's order like the rest: it heads for
        // its regiment's place and keeps pace.
        let mut orders: Vec<Command> = (orders.into_iter())
            .filter_map(|o| self.stand_in(player, o))
            .collect();
        // In its own order, which puts the one the rest explore after early.
        orders.sort_by_key(|o| crate::commands::ordered(o).and_then(|r| self.group(id).slot(r)));
        let heading_for = self.heading_for(player, given.as_slice());
        let members = self.group(id).organizations.clone();
        let centre = (self.group(id).at).unwrap_or_else(|| self.group_centre(&members));
        let facing = self.order_facing(given.as_slice(), centre);
        // Each goes at its own speed until the group first times them.
        self.own_speeds(&members);
        let now = self.time;
        let g = self.group_mut(id);
        g.ordered = now;
        g.heading_for = heading_for;
        g.given = given;
        (g.explorer, g.circle) = (None, None);
        g.at = None;
        g.fight = None;
        if let Some(f) = facing {
            g.facing = f;
        }
        self.mark_taking_part(id);
        self.pick_explorer(id);
        self.work_out_places(id);
        let mut done = Err(Refused::Unable);
        let mut taken = Vec::new();
        for order in orders {
            let r = crate::commands::ordered(&order);
            let aim = self.place_aim(id, &order);
            if let Some(r) = r {
                self.set_aim(id, r, aim);
            }
            let given = self.aimed_order(&order, aim);
            let took = match tried {
                true => self.try_order(player, given, true),
                false => self.give_order(player, given, true),
            };
            match took {
                Ok(()) => {
                    done = Ok(());
                    taken.push(order);
                }
                Err(e) => {
                    if let Some(r) = r {
                        self.set_aim(id, r, None);
                    }
                    if done.is_err() {
                        done = Err(e);
                    }
                }
            }
        }
        let none = taken.is_empty();
        self.group_mut(id).orders = taken;
        if none {
            self.finish_order(id, None);
        }
        done
    }

    /// The regiments of `player`'s that `orders` are to, in order.
    fn grouped(&self, player: u32, orders: &[Command]) -> Vec<usize> {
        let mut ordered: Vec<usize> = Vec::new();
        for o in orders.iter().filter_map(crate::commands::ordered) {
            if self.commands(player, o) && !ordered.contains(&o) {
                ordered.push(o);
            }
        }
        ordered
    }

    /// Whether `orders` from `player` are to enough of its regiments to
    /// make a group of.
    pub(crate) fn group_sized(&self, player: u32, orders: &[Command]) -> bool {
        self.grouped(player, orders).len() >= 2
    }

    /// The group a Shift-queued order from `player` to its current
    /// `selection` group goes to: the one last made for it, while that has
    /// regiments.
    pub(crate) fn selections_group(&self, player: u32, selection: Option<u8>) -> Option<u32> {
        let id = *self.last_groups.get(&(player, selection))?;
        let g = self.find_group(id)?;
        (g.owner == player && !g.organizations.is_empty()).then_some(id)
    }

    /// `orders` given to what's selected, as the group `id` takes them:
    /// one for each of its regiments, whether selected or not, on the
    /// orders' point (the middle of where they'd each have gone) or thing.
    pub(crate) fn group_orders(&self, id: u32, orders: &[Command]) -> Vec<Command> {
        let Some(first) = orders.first() else {
            return Vec::new();
        };
        let points: Vec<[f32; 2]> = orders.iter().filter_map(order_to).collect();
        let middle = mean(points.iter().copied());
        let order = match points.is_empty() {
            true => first.clone(),
            false => aimed(first, middle).unwrap_or_else(|| first.clone()),
        };
        (self.group(id).organizations.iter())
            .filter_map(|&r| order.to_organization(r))
            .collect()
    }

    /// Has the group `id` take up `orders` it had queued.
    pub(crate) fn take_up_queued(&mut self, id: u32, orders: Vec<Command>) -> Result<(), Refused> {
        self.take_up(id, orders, true)
    }

    pub(crate) fn group(&self, id: u32) -> &Group {
        self.find_group(id).expect("a group")
    }

    fn group_mut(&mut self, id: u32) -> &mut Group {
        self.find_group_mut(id).expect("a group")
    }

    /// The group `id`, if it's still about.
    pub(crate) fn find_group(&self, id: u32) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    fn find_group_mut(&mut self, id: u32) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    /// Where the regiment `order` is to heads in place of the order's own
    /// point or thing, as one of the group `id`: its place round it, for
    /// an order on a place other than a bombard or a move onto what it
    /// can't attack; for an attack, guard or bombard, only while it stands
    /// outside the circle of the group's zone round its target.
    fn place_aim(&self, id: u32, order: &Command) -> Option<[f32; 2]> {
        let r = crate::commands::ordered(order)?;
        let order = self.under_flare(order)?;
        let (point, always) = match order {
            Command::Move { to, .. }
            | Command::Guard { to, .. }
            | Command::Run { to, .. }
            | Command::Attack { to, .. } => (to, true),
            Command::MoveOnto { piece, .. } => (self.middle(piece), !self.attacks(r, piece, None)),
            Command::GuardPiece { piece, .. } => (self.middle(piece), false),
            Command::Pursue { enemy, .. } => (self.middle(enemy), false),
            Command::Bombard { target, .. } => (shelled_point(self, target), false),
            _ => return None,
        };
        let reach = self.zone_radius(&self.group(id).organizations);
        (always || !within(self.regiment_position(r), point, reach))
            .then(|| self.place_round(id, r, point))
            .flatten()
    }

    /// `command`, or for one on a flare, the order it is on the thing or
    /// place the flare's on, if that's still there to be seen.
    pub(crate) fn under_flare(&self, command: &Command) -> Option<Command> {
        let (Some(flare), Some(r)) = (order_flare(command), crate::commands::ordered(command))
        else {
            return Some(command.clone());
        };
        let owner = self.organizations[r].owner;
        self.on_flare(owner, r, flare, command).ok()
    }

    /// The point `command` is on, if it's on a place or a thing.
    fn order_point(&self, command: &Command) -> Option<[f32; 2]> {
        let on = crate::queue::marked(&self.under_flare(command)?)?;
        Some(match on.at {
            crate::Aimed::Place(to) => to,
            crate::Aimed::Thing(piece) => self.middle(piece),
        })
    }

    /// Whether the thing or flare the group `id`'s order is on is gone.
    fn order_gone(&self, id: u32) -> bool {
        (self.group(id).orders.iter()).any(|o| match order_flare(o) {
            Some(flare) => self.flare(flare).is_none(),
            None => order_piece(o).is_some_and(|p| self.left(p)),
        })
    }

    /// Whether any of the group `id`'s regiments taking part can carry
    /// out its order on a place or a thing, rather than a move standing in
    /// for it. An order with no target always can be.
    fn can_carry_out(&self, id: u32) -> bool {
        let g = self.group(id);
        let Some(given) = (g.given.as_ref()).filter(|o| self.order_point(o).is_some()) else {
            return true;
        };
        (g.organizations.iter())
            .filter(|&&r| self.organizations[r].taking_part)
            .filter_map(|&r| given.to_organization(r))
            .any(|o| self.check(g.owner, &o).is_ok())
    }

    /// Has the group `id`, told to explore with none to choose where, take
    /// the first of its regiments taking part that can explore to. Returns
    /// whether it did.
    fn pick_explorer(&mut self, id: u32) -> bool {
        let g = self.group(id);
        if g.explorer.is_some() || !matches!(g.given, Some(Command::Explore { .. })) {
            return false;
        }
        let first = (g.organizations.iter().copied())
            .find(|&r| self.organizations[r].taking_part && self.explores(r));
        self.group_mut(id).explorer = first;
        first.is_some()
    }

    /// `order` as a group hands it to a regiment heading for `aim`
    /// in place of its point or thing: an order on a place sent on to
    /// there, a move onto a thing it heads for its place round kept (it
    /// makes for its aim, as [`World::group_aim`] has it), anything else a
    /// move there.
    fn aimed_order(&self, order: &Command, aim: Option<[f32; 2]>) -> Command {
        let (Some(to), Some(organization)) = (aim, crate::commands::ordered(order)) else {
            return order.clone();
        };
        let under = self.under_flare(order);
        match under.as_ref().unwrap_or(order) {
            &Command::MoveOnto { piece, .. } if !self.attacks(organization, piece, None) => {
                order.clone()
            }
            under => aimed(under, to).unwrap_or(Command::Move {
                organization,
                to,
                facing: None,
            }),
        }
    }

    /// Notes `aim` as where the regiment at `r` of the group `id` heads.
    fn set_aim(&mut self, id: u32, r: usize, aim: Option<[f32; 2]>) {
        let g = self.group_mut(id);
        if let Some(i) = g.slot(r) {
            g.aims[i] = aim;
        }
    }

    /// Where the organization at `r` heads for its group in place of its
    /// order's own point or thing, if anywhere.
    pub(crate) fn group_aim(&self, r: usize) -> Option<[f32; 2]> {
        let id = self.organizations[r].group?;
        let g = self.find_group(id)?;
        let i = g.slot(r)?;
        *g.aims.get(i)?
    }

    /// Sends afresh each of the group `id`'s regiments whose aim for its
    /// order has changed since it was last sent; those it sent.
    fn reaim(&mut self, id: u32) -> Vec<usize> {
        let (owner, given) = self.members_orders(id);
        let mut sent = Vec::new();
        for &(r, ref order) in &given {
            let aim = self.place_aim(id, order);
            if aim == self.group_aim(r) {
                continue;
            }
            if !self.send_to_aim(id, owner, r, order, aim) {
                self.set_aim(id, r, None);
            }
            sent.push(r);
        }
        sent
    }

    /// The group `id`'s owner, and each of its orders to one of its own
    /// regiments, with that regiment.
    fn members_orders(&self, id: u32) -> (u32, Vec<(usize, Command)>) {
        let g = self.group(id);
        let given = (g.orders.iter())
            .filter_map(|o| {
                let r = crate::commands::ordered(o).filter(|r| g.organizations.contains(r))?;
                Some((r, o.clone()))
            })
            .collect();
        (g.owner, given)
    }

    /// The order the organization at `r` is under as one of its group,
    /// whatever the group has it doing meanwhile.
    pub(crate) fn group_order(&self, r: usize) -> Option<&Command> {
        let g = self.find_group(self.organizations[r].group?)?;
        (g.orders.iter()).find(|&o| crate::commands::ordered(o) == Some(r))
    }

    /// Where the regiment at `r` of the group `id` stands round `point`:
    /// its place laid onto the map as the group faces, pulled in to the
    /// first tile centre inside the circle of the group's zone radius.
    pub(crate) fn place_round(&self, id: u32, r: usize, point: [f32; 2]) -> Option<[f32; 2]> {
        self.place_within(id, r, point, point)
    }

    /// Notes `to` as the spot the leader of the exploring group of the
    /// organization at `r` has chosen.
    pub(crate) fn move_circle(&mut self, r: usize, to: [f32; 2]) {
        if let Some(g) = (self.organizations[r].group).and_then(|id| self.find_group_mut(id)) {
            g.circle = Some(to);
        }
    }

    /// Where the organization at `r`, planning again on a move that stands
    /// in for exploring with its group, heads now that the group's circle
    /// has gone to the spot its leader chose; none if it's on no such move
    /// ([movement#group-explore-stand-in]).
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    pub(crate) fn place_now(&self, r: usize) -> Option<[f32; 2]> {
        let o = &self.organizations[r];
        let on_move = o.order == crate::Order::Move && o.task.guard.is_none();
        let g = self.find_group(o.group?)?;
        match self.group_order(r)? {
            &Command::Move { to, .. } if on_move => self.place_within(g.id, r, to, g.circle?),
            _ => None,
        }
    }

    /// As [`place_round`](Self::place_round), the circle round `centre`:
    /// with none of the way in to `point` inside it, the middle of
    /// `point`'s own tile.
    fn place_within(
        &self,
        id: u32,
        r: usize,
        point: [f32; 2],
        centre: [f32; 2],
    ) -> Option<[f32; 2]> {
        let g = self.group(id);
        let i = g.slot(r)?;
        let [dx, dy] = on_map(*g.places.get(i)?, g.facing);
        let at = [point[0] + dx, point[1] + dy];
        let reach = self.zone_radius(&g.organizations);
        let size = self.pathing.size();
        if within(at, centre, reach) {
            return Some(onto_map(at, size));
        }
        // One whose place is the point itself has no way in to it.
        let length = distance(at, point).max(f32::EPSILON);
        let step = CELL_SIZE / 2.0;
        let pulled = (0..=(length / step).ceil() as u32)
            .map(|n| {
                let t = (n as f32 * step / length).min(1.0);
                Tile::at(crate::lerp(at, point, t)).centre()
            })
            .find(|&c| within(c, centre, reach))
            .unwrap_or(Tile::at(point).centre());
        Some(onto_map(pulled, size))
    }

    /// Works out the group `id`'s places afresh, as it faces.
    fn work_out_places(&mut self, id: u32) {
        let g = self.group(id);
        let places = self.group_places(&g.organizations, g.facing);
        self.group_mut(id).places = places;
    }

    /// Gives the group `id`'s order to its regiments again, each planning
    /// afresh for its place round the order's point, what they have
    /// queued kept, its places turned to the way it faces now. An order
    /// on a thing that's gone is dropped instead.
    fn order_again(&mut self, id: u32) {
        if self.order_gone(id) {
            self.finish_order(id, None);
            return;
        }
        let g = self.group(id);
        let centre = self.group_centre(&g.organizations);
        if let Some(f) = self.order_facing(g.given.as_slice(), centre) {
            self.group_mut(id).facing = f;
        }
        self.pick_explorer(id);
        self.group_mut(id).circle = None;
        let (owner, given) = self.members_orders(id);
        for (r, order) in given {
            let aim = self.place_aim(id, &order);
            self.send_to_aim(id, owner, r, &order, aim);
        }
        self.mark_taking_part(id);
    }

    /// Which way a group at `centre` turns to face for `orders`: the way
    /// they were dragged out, or else towards their point, if they have
    /// one.
    fn order_facing(&self, orders: &[Command], centre: [f32; 2]) -> Option<[f32; 2]> {
        let dragged = orders.iter().find_map(|o| match *o {
            Command::Move { facing, .. }
            | Command::Guard { facing, .. }
            | Command::Run { facing, .. }
            | Command::Attack { facing, .. } => facing.and_then(crate::normalised),
            _ => None,
        });
        if dragged.is_some() {
            return dragged;
        }
        (orders.iter())
            .find_map(|o| self.order_point(o))
            .and_then(|at| crate::heading(centre, at))
    }

    /// Notes `aim` as where the regiment at `r` of the group `id` heads
    /// and hands it `order` aimed there; whether it took it.
    fn send_to_aim(
        &mut self,
        id: u32,
        owner: u32,
        r: usize,
        order: &Command,
        aim: Option<[f32; 2]>,
    ) -> bool {
        self.set_aim(id, r, aim);
        let given = self.aimed_order(order, aim);
        self.hand(owner, r, given)
    }

    /// Gives `order` to the organization at `r` for its group, keeping
    /// what it has queued; whether it took it.
    fn hand(&mut self, owner: u32, r: usize, order: Command) -> bool {
        let queue = std::mem::take(&mut self.organizations[r].queue);
        let taken = self.give_order(owner, order, true).is_ok();
        self.organizations[r].queue = queue;
        taken
    }

    /// Ends the group `id`'s order: puts it at `point` (its centre with
    /// none), its regiments back at their own speeds, and, unless the
    /// order was to stop or more are queued, sends each to its place round
    /// there.
    fn finish_order(&mut self, id: u32, point: Option<[f32; 2]>) {
        let g = self.group(id);
        let at = point.unwrap_or_else(|| self.group_centre(&g.organizations));
        let stopped = g.orders.iter().any(|o| matches!(o, Command::Stop { .. }));
        let g = self.group_mut(id);
        g.orders = Vec::new();
        g.given = None;
        (g.explorer, g.circle) = (None, None);
        g.aims.fill(None);
        g.at = Some(at);
        let (owner, members, queued) = (g.owner, g.organizations.clone(), !g.queue.is_empty());
        self.own_speeds(&members);
        if stopped || queued {
            return;
        }
        self.send_to_places(id, owner, &members, at);
    }

    /// Sends each of `members` of the group `id` on a move to its place
    /// round `at`.
    fn send_to_places(&mut self, id: u32, owner: u32, members: &[usize], at: [f32; 2]) {
        for &r in members {
            if let Some(to) = self.place_round(id, r, at) {
                let organization = r;
                self.hand(
                    owner,
                    r,
                    Command::Move {
                        organization,
                        to,
                        facing: None,
                    },
                );
            }
        }
    }

    /// Whether the group `id`'s order is done: every regiment at rest or
    /// reforming, and not to explore on after, or the thing it's on gone or
    /// none taking part able to carry it out; and where it's then put, if
    /// not at its centre.
    fn order_done(&self, id: u32) -> Option<Option<[f32; 2]>> {
        if self.order_gone(id) || !self.can_carry_out(id) {
            return Some(None);
        }
        let g = self.group(id);
        let done = g.organizations.iter().all(|&r| {
            let o = &self.organizations[r];
            let reforming = matches!(o.mind, crate::morale::Mind::Reforming { .. });
            self.doing_nothing(r) || reforming && o.task.explore.is_none()
        });
        done.then(|| g.orders.iter().find_map(|o| self.order_point(o)))
    }

    /// Has the group `id`, when its regiments have just come to share a
    /// formation they didn't before, under an order on a place or a thing
    /// give that order again, and under any other or none send them to
    /// their new places round its centre; in a fight, nothing.
    fn reorder_on_sharing(&mut self, id: u32) {
        let g = self.group(id);
        let shared = self.shared_formation(&g.organizations).cloned();
        let fresh = shared.is_some() && shared != g.shared;
        self.group_mut(id).shared = shared;
        if !fresh || self.group(id).fight.is_some() {
            return;
        }
        self.work_out_places(id);
        let g = self.group(id);
        match g.orders.iter().any(|o| self.order_point(o).is_some()) {
            true => self.order_again(id),
            false => {
                let (owner, members) = (g.owner, g.organizations.clone());
                let centre = self.group_centre(&members);
                self.send_to_places(id, owner, &members, centre);
            }
        }
    }

    /// The formation all of `organizations` were last given, if it's the
    /// same, whatever a fight or an attack has each in.
    fn shared_formation(&self, organizations: &[usize]) -> Option<&String> {
        let formation = |r: usize| {
            let o = &self.organizations[r];
            o.formations.get(o.formation).map(|f| &f.id)
        };
        let first = organizations.first().and_then(|&r| formation(r))?;
        (organizations.iter())
            .all(|&r| formation(r) == Some(first))
            .then_some(first)
    }

    /// The enemy thing `orders` are on, whose guard zone a group times its
    /// arrival by.
    fn heading_for(&self, player: u32, orders: &[Command]) -> Option<Piece> {
        orders.iter().find_map(|o| {
            let piece = order_piece(&self.under_flare(o)?)?;
            let owner = self.piece_owner(piece);
            (self.sides.relation(player, owner) == crate::Relation::Enemy).then_some(piece)
        })
    }

    /// How far round `piece` its guard zone reaches, if it has one: a
    /// regiment's is its living units' widest.
    fn guard_range(&self, piece: Piece) -> Option<f32> {
        let zones = &self.rules.guard_zones;
        match piece {
            Piece::Building(b) => {
                let building = &self.buildings[b];
                building
                    .standing()
                    .then(|| zones.get(&building.template).copied())?
            }
            Piece::Organization(r) => (self.survivors(r))
                .filter_map(|u| zones.get(&self.units[u].template).copied())
                .reduce(f32::max),
        }
    }

    /// Takes the organization at `r` out of its group, which goes if
    /// that leaves it empty.
    pub(crate) fn leave_group(&mut self, r: usize) {
        self.own_speeds(&[r]);
        let Some(id) = self.organizations[r].group.take() else {
            return;
        };
        if let Some(g) = self.find_group_mut(id)
            && let Some(i) = g.slot(r)
        {
            g.organizations.remove(i);
            g.explorer = g.explorer.filter(|&l| l != r);
            if i < g.places.len() {
                g.places.remove(i);
            }
            if i < g.aims.len() {
                g.aims.remove(i);
            }
        }
        self.groups.retain(|g| !g.organizations.is_empty());
    }

    /// The radius of the zone of a group of `organizations`: the widest
    /// control zone among them, and no narrower than the data's least
    /// [group zone range](crate::Rules::group_zone_range_min).
    pub(crate) fn zone_radius(&self, organizations: &[usize]) -> f32 {
        (organizations.iter())
            .map(|&r| self.organizations[r].control_range)
            .fold(self.rules.group_zone_range_min, f32::max)
    }

    /// Marks those of the group `id`'s regiments inside its zone, round
    /// its centre, as taking part in its timing, and the rest as not.
    fn mark_taking_part(&mut self, id: u32) {
        let Some(g) = self.find_group(id) else {
            return;
        };
        let centre = self.group_centre(&g.organizations);
        let reach = self.zone_radius(&g.organizations);
        let inside: Vec<(usize, bool)> = (g.organizations.iter())
            .map(|&r| (r, within(self.regiment_position(r), centre, reach)))
            .collect();
        for (r, inside) in inside {
            self.organizations[r].taking_part = inside;
        }
    }

    /// Where `organizations`, a group's or a selection's, are centred: the
    /// average of their positions, leaving out, the furthest first, any
    /// further from it than the data's least group zone range
    /// ([movement#spread-from-selection-centre]).
    ///
    /// [movement#spread-from-selection-centre]: ../../../docs/spec/movement.toml
    pub fn group_centre(&self, organizations: &[usize]) -> [f32; 2] {
        // Two this near as far are as far, so rounding doesn't choose.
        const AS_FAR: f32 = 0.001;
        let mut near: Vec<[f32; 2]> = (organizations.iter())
            .map(|&r| self.regiment_position(r))
            .collect();
        loop {
            let middle = mean(near.iter().copied());
            let furthest = (near.iter().map(|&at| distance(at, middle)).enumerate())
                .reduce(|a, b| if b.1 + AS_FAR >= a.1 { b } else { a });
            match furthest {
                Some((i, far)) if far > self.rules.group_zone_range_min => near.remove(i),
                _ => return middle,
            };
        }
    }

    /// Has each of `organizations` go at its own speed, no longer timed
    /// by its group.
    fn own_speeds(&mut self, organizations: &[usize]) {
        for &r in organizations {
            let o = &mut self.organizations[r];
            // A unit on its own takes a group's speed up at once, faster
            // or slower ([movement#timed-speed-bounds]).
            //
            // [movement#timed-speed-bounds]: ../../../docs/spec/movement.toml
            if o.group_speed.take().is_some() {
                o.given_speed = f32::INFINITY;
            }
        }
    }

    /// Each tick, for each group: takes out what's doing something the
    /// data has it leave to do, gone or no longer its owner's; sees to a
    /// fight it's in; and once a second otherwise looks for a fight,
    /// finishes an order that's done, takes up the next it has queued, and
    /// times its regiments.
    pub(crate) fn keep_groups(&mut self) {
        let now = self.time;
        let leaving: Vec<usize> = (0..self.organizations.len())
            .filter(|&r| {
                let o = &self.organizations[r];
                let owner = o.group.and_then(|id| self.find_group(id)).map(|g| g.owner);
                o.group.is_some()
                    && (self.destroyed(r)
                        || owner != Some(o.owner)
                        || self.conduct(self.activity(r)).remove_from_group)
            })
            .collect();
        for r in leaving {
            self.leave_group(r);
        }
        let ids: Vec<u32> = self.groups.iter().map(|g| g.id).collect();
        for id in ids {
            if self.find_group(id).is_none() {
                continue;
            }
            if let Some(due) = self.group(id).fight {
                if now >= due {
                    self.see_to_fight(id);
                }
                continue;
            }
            if !crate::falls_due(now, self.step(), self.group(id).ordered, BEAT) {
                continue;
            }
            let idle = self.group(id).orders.is_empty();
            self.reorder_on_sharing(id);
            if self.group_in_fight(id) {
                self.mark_taking_part(id);
                self.work_out_places(id);
                self.own_speeds(&self.group(id).organizations.clone());
                let next = now + self.step();
                let g = self.group_mut(id);
                g.fight = Some(next);
                g.aims.fill(None);
                continue;
            }
            if self.group(id).orders.is_empty() {
                // One it's only now done with, it takes the next after at
                // its next look.
                if idle {
                    self.take_group_queued(id);
                }
                continue;
            }
            let sent = match self.order_gone(id) {
                true => Vec::new(),
                false => self.reaim(id),
            };
            if let Some(point) = self.order_done(id) {
                self.finish_order(id, point);
                continue;
            }
            // Its leader gone, it explores from the start behind another.
            if self.pick_explorer(id) {
                self.order_again(id);
                continue;
            }
            self.time_group(id, &sent);
        }
    }

    /// Sees to the fight the group `id` is in, once a second: each of its
    /// regiments taking part that isn't fighting itself guards the last in
    /// its order that is, or else stops. With none fighting, the fight is
    /// over: those taking part stop, and the group gives its order again,
    /// or with none, is put at its centre.
    fn see_to_fight(&mut self, id: u32) {
        let g = self.group(id);
        let fighting =
            |w: &World, r: usize| !w.organizations[r].engaged.is_empty() || w.under_siege(r);
        let last = (g.organizations.iter().copied()).rfind(|&r| fighting(self, r));
        let idle: Vec<usize> = (g.organizations.iter().copied())
            .filter(|&r| self.organizations[r].taking_part && !fighting(self, r))
            .collect();
        let (owner, ordered) = (g.owner, !g.orders.is_empty());
        let Some(last) = last else {
            for &organization in &idle {
                self.hand(owner, organization, Command::Stop { organization });
            }
            self.group_mut(id).fight = None;
            match ordered {
                false => self.finish_order(id, None),
                true => self.order_again(id),
            }
            return;
        };
        for organization in idle {
            let piece = Piece::Organization(last);
            let guard = Command::GuardPiece {
                organization,
                piece,
            };
            if !self.hand(owner, organization, guard) {
                self.hand(owner, organization, Command::Stop { organization });
            }
        }
        self.group_mut(id).fight = Some(self.time + BEAT);
    }

    /// Whether the group `id` is in a fight, as the first of its
    /// regiments taking part that is engaged or under siege has it: under
    /// siege, or engaged other than with what it was sent to attack.
    fn group_in_fight(&self, id: u32) -> bool {
        let g = self.group(id);
        let first = (g.organizations.iter().copied()).find(|&r| {
            let o = &self.organizations[r];
            o.taking_part && (!o.engaged.is_empty() || self.under_siege(r))
        });
        first.is_some_and(|r| {
            let engaged = &self.organizations[r].engaged;
            self.under_siege(r) || !self.attack_target(r).is_some_and(|t| engaged.contains(&t))
        })
    }

    /// Whether the organization at `r` is under siege, as only a lone
    /// unit can be.
    pub(crate) fn under_siege(&self, r: usize) -> bool {
        self.lone(r) && self.survivors(r).any(|u| self.units[u].besieged.is_some())
    }

    /// What the organization at `r` was sent to attack: the enemy it's
    /// pursuing or was moved onto, itself or by its group on the way
    /// there, or failing those while it's engaged, the first of its queued
    /// orders on an enemy.
    fn attack_target(&self, r: usize) -> Option<Piece> {
        let o = &self.organizations[r];
        let enemy = |p: Piece| self.hostile(r, p).then_some(p);
        let ordered = match o.order {
            crate::Order::Pursue(t) => Some(t),
            _ => o.task.follow.and_then(enemy),
        };
        let grouped = || {
            let g = o.group.and_then(|id| self.find_group(id))?;
            (g.orders.iter())
                .filter(|c| crate::commands::ordered(c) == Some(r))
                .find_map(|c| queued_target(&self.under_flare(c)?).and_then(enemy))
        };
        let queued = || {
            (!o.engaged.is_empty())
                .then(|| {
                    o.queue
                        .iter()
                        .find_map(|c| queued_target(c).and_then(enemy))
                })
                .flatten()
        };
        ordered.or_else(grouped).or_else(queued)
    }

    /// Hands each of the group `id`'s regiments taking part and moving the
    /// speed that makes its time there the longest's: its own speed times
    /// its time over the longest. On an enemy thing with a guard zone, each
    /// times its arrival at the zone's edge, a little out, less how far
    /// ahead of the group's centre it is.
    fn time_group(&mut self, id: u32, sent: &[usize]) {
        let g = self.group(id);
        let zone = g.heading_for.and_then(|p| self.guard_range(p));
        let buffer = self.rules.group_supply_zone_buffer;
        let times: Vec<(usize, f32, f32)> = (g.organizations.iter().enumerate())
            .filter(|&(_, &r)| {
                (g.times_all || self.organizations[r].taking_part)
                    && self.underway(r)
                    && !sent.contains(&r)
            })
            .filter_map(|(i, &r)| {
                let speed = self.unhurried_speed(r);
                let l = self.pacer_unit(r)?;
                let mut left = self.units[l].route_left();
                if let (Some(range), Some(&[_, ahead])) = (zone, g.places.get(i)) {
                    left = (left - (range + buffer + ahead)).max(0.0);
                }
                (speed > 0.0).then_some((r, speed, left / speed))
            })
            .collect();
        let longest = times.iter().map(|&(_, _, t)| t).fold(0.0, f32::max);
        self.own_speeds(&g.organizations.clone());
        if longest <= 0.0 {
            return;
        }
        for (r, speed, time) in times {
            let o = &mut self.organizations[r];
            o.group_speed = Some(speed * time / longest);
            o.given_speed = f32::INFINITY;
        }
    }

    /// Each of `organizations`' places in their group facing `facing`,
    /// from its centre, x to its right and y ahead: all in one formation,
    /// the positions its group formation gives them in turn; otherwise,
    /// or past its last position, where each stands, one not taking part
    /// put at the zone's least radius in its own direction. Either way set
    /// about the centre.
    fn group_places(&self, organizations: &[usize], facing: [f32; 2]) -> Vec<[f32; 2]> {
        let given = self.shared_formation(organizations).and_then(|id| {
            self.rules
                .group_formations
                .get(&tgdata::Id::from(id.as_str()))
        });
        let centre = self.group_centre(organizations);
        let least = self.rules.group_zone_range_min;
        let standing = |r: usize| {
            let at = tgmap::to_local(centre, facing, self.regiment_position(r));
            match self.organizations[r].taking_part {
                true => at,
                false => crate::normalised(at).map_or(at, |[x, y]| [x * least, y * least]),
            }
        };
        let places: Vec<[f32; 2]> = (organizations.iter().enumerate())
            .map(|(i, &r)| match given.and_then(|p| p.get(i)) {
                Some(&at) => at,
                None => standing(r),
            })
            .collect();
        let [mx, my] = mean(places.iter().copied());
        places.iter().map(|[x, y]| [x - mx, y - my]).collect()
    }

    /// Whether the organization at `r` is waiting for the rest of its
    /// group: handed too low a speed to crawl at, it stands.
    pub(crate) fn waiting_for_group(&self, r: usize) -> bool {
        self.organizations[r]
            .group_speed
            .is_some_and(|s| s < self.rules.group_speed_minimum)
    }
}

/// What a queued `command` would attack, if it's an order on a thing.
fn queued_target(command: &Command) -> Option<Piece> {
    match *command {
        Command::Queued { ref command } => queued_target(command),
        Command::Pursue { enemy, .. } => Some(enemy),
        Command::MoveOnto { piece, .. } => Some(piece),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::Command;
    use crate::testing::*;

    use tgmap::{Domain, Pathing};

    /// Player 7's two squads of one man each, side by side.
    fn grouped() -> crate::World {
        let mut w = world(Pathing::uniform(60, Domain::Land));
        let mut other = w.organizations[0].clone();
        other.units = Vec::new();
        let second = w.organizations.len();
        w.organizations.push(other);
        // The slower man moves into a squad of his own.
        w.organizations[0].units = vec![0];
        w.organizations[second].units = vec![1];
        w.units[1].organization = second;
        w.organizations[0].leader = Some(0);
        w.organizations[second].leader = Some(0);
        for r in [0, second] {
            w.organizations[r].speed = 2.0;
        }
        w.units[0].speed_max = 2.0;
        w.units[1].speed_max = 2.0;
        for (r, u) in [(0, 0), (second, 1)] {
            let at = w.units[u].position;
            put_organization(&mut w, r, at);
        }
        w
    }

    fn moves(to: [[f32; 2]; 2]) -> Command {
        group(vec![
            Command::Move {
                organization: 0,
                to: to[0],
                facing: None,
            },
            Command::Move {
                organization: 1,
                to: to[1],
                facing: None,
            },
        ])
    }

    #[test]
    fn a_group_keeps_to_a_disabled_building() {
        let mut house = building(50, 7, [30.0, 40.0]);
        house.obstacle = None;
        let mut w = with_buildings(grouped(), &[house]);
        w.buildings[0].state = crate::State::Disabled;
        let guard = |organization| Command::GuardPiece {
            organization,
            piece: crate::Piece::Building(0),
        };
        w.apply(7, group(vec![guard(0), guard(1)])).unwrap();
        run(&mut w, 3.0);
        assert_eq!(w.groups[0].orders.len(), 2);
    }

    #[test]
    fn a_group_slows_its_nearer_regiments_to_arrive_with_the_furthest() {
        let mut w = grouped();
        order(&mut w, 7, moves([[9.0, 50.0], [11.0, 30.0]]));
        assert_eq!(w.organizations[0].group, w.organizations[1].group);
        run(&mut w, 2.0);
        // Half as far to go, it goes at half the speed.
        let (near, far) = (
            w.organizations[1].group_speed,
            w.organizations[0].group_speed,
        );
        assert!((far.unwrap() - 2.0).abs() < 1e-3, "{far:?}");
        assert!((near.unwrap() - 1.0).abs() < 0.2, "{near:?}");
        run(&mut w, 25.0);
        let [a, b] = [w.units[0].position[1], w.units[1].position[1]];
        assert!(a > 40.0 && b > 25.0, "{a} {b}");
    }

    #[test]
    fn an_order_to_one_regiment_takes_it_out_of_its_group() {
        let mut w = grouped();
        let order = moves([[9.0, 50.0], [11.0, 30.0]]);
        w.apply(7, order).unwrap();
        move_to(&mut w, 7, 1, [11.0, 40.0]);
        assert_eq!(w.organizations[1].group, None);
        // Left alone, the group goes.
        assert_eq!(w.organizations[0].group.is_some(), w.groups.len() == 1);
    }

    #[test]
    fn a_group_order_one_regiment_takes_is_its_own() {
        let mut w = grouped();
        w.apply(7, moves([[9.0, 50.0], [11.0, 30.0]])).unwrap();
        let alone = group(vec![Command::Move {
            organization: 1,
            to: [11.0, 40.0],
            facing: None,
        }]);
        w.apply(7, alone).unwrap();
        assert_eq!(w.organizations[1].group, None);
        // Nor does a group's order nest another's.
        let nested = group(vec![moves([[9.0, 50.0], [11.0, 30.0]])]);
        assert!(w.apply(7, nested).is_err());
    }

    #[test]
    fn a_group_order_none_takes_changes_no_group() {
        let mut w = grouped();
        w.apply(7, moves([[9.0, 50.0], [11.0, 30.0]])).unwrap();
        let id = w.organizations[0].group;
        // Squads don't explore.
        let explore = |organization| Command::Explore {
            organization,
            to: [30.0, 30.0],
        };
        assert!(w.apply(7, group(vec![explore(0), explore(1)])).is_err());
        assert!(id.is_some());
        assert_eq!(
            [w.organizations[0].group, w.organizations[1].group],
            [id; 2]
        );
        assert_eq!(w.groups.len(), 1);
    }

    #[test]
    fn a_regiment_without_the_command_joins_the_group_and_moves_to_its_place_instead() {
        let mut w = grouped();
        // The second is a unit standing alone, which has no Guard.
        w.organizations[1].template = w.units[1].template.clone();
        let guard = |organization| Command::Guard {
            organization,
            to: [30.0, 50.0],
            facing: None,
        };
        assert!(w.check(7, &guard(1)).is_err());
        w.apply(7, group(vec![guard(0), guard(1)])).unwrap();
        let id = w.organizations[0].group;
        assert!(id.is_some());
        assert_eq!(w.organizations[1].group, id);
        assert!(w.organizations[0].task.guard.is_some());
        assert!(w.organizations[1].task.guard.is_none());
        // Its move is the group's order too, to its own place round the
        // point, not the point itself.
        let g = w.group(id.unwrap());
        assert_eq!(g.orders.len(), 2);
        let place = g.aims[1].expect("aimed at its place");
        assert!(near(w.destination(1), place), "{:?}", w.destination(1));
        assert_ne!(place, [30.0, 50.0]);
    }

    #[test]
    fn a_detach_order_goes_to_the_group_as_one_or_takes_one_out() {
        let mut w = grouped();
        for r in [0, 1] {
            w.organizations[r].hq = Some(99);
        }
        let detach = |organization| Command::Detach { organization };
        w.apply(7, group(vec![detach(0), detach(1)])).unwrap();
        let group = w.organizations[0].group;
        assert!(group.is_some() && w.organizations[1].group == group);
        // Given to one alone, it takes that one out.
        w.organizations[1].hq = Some(99);
        w.apply(7, detach(1)).unwrap();
        assert_eq!(w.organizations[1].group, None);
    }

    /// `grouped`, with player 8's two regiments beside it.
    fn grouped_with_enemies() -> crate::World {
        let mut w = grouped();
        let side = |id, relations: &[u32]| crate::Player {
            independent: false,
            ..player(id, None, relations, &[])
        };
        w.sides.players = vec![side(7, &[0, 3]), side(8, &[3, 0])];
        for _ in 0..2 {
            let mut enemy = w.organizations[0].clone();
            enemy.owner = 8;
            enemy.group = None;
            w.organizations.push(enemy);
        }
        w
    }

    #[test]
    fn a_group_fighting_what_it_was_sent_to_attack_isnt_in_a_fight() {
        use crate::Piece::Organization;
        let mut w = grouped_with_enemies();
        assert!(w.hostile(0, Organization(2)));
        w.apply(7, moves([[9.0, 50.0], [11.0, 30.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(!w.group_in_fight(id));
        w.organizations[0].order = crate::Order::Pursue(crate::Piece::Organization(2));
        engage(&mut w, 0, vec![Organization(2)]);
        assert!(!w.group_in_fight(id));
        // Drawn into another fight, it is.
        engage(&mut w, 0, vec![Organization(3)]);
        assert!(w.group_in_fight(id));
        // Engaged, a queued order on an enemy is what it's after.
        w.organizations[0].order = crate::Order::Move;
        let queued = pursue(0, 3);
        w.organizations[0].queue = vec![queued];
        assert!(!w.group_in_fight(id));
        // Only the first engaged is looked at.
        engage(&mut w, 1, vec![Organization(2)]);
        assert!(!w.group_in_fight(id));
    }

    #[test]
    fn a_group_with_a_lone_unit_under_siege_is_in_a_fight() {
        let mut w = grouped();
        w.apply(7, moves([[9.0, 50.0], [11.0, 30.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        w.units[1].besieged = Some(w.time + 100.0 * crate::TICK);
        // A regiment as a whole never is.
        assert!(!w.group_in_fight(id));
        w.units[1].template = w.organizations[1].template.clone();
        assert!(w.group_in_fight(id));
    }

    #[test]
    fn a_group_gives_its_order_again_once_its_regiments_share_a_new_formation() {
        let mut w = grouped();
        w.apply(7, moves([[9.0, 50.0], [11.0, 50.0]])).unwrap();
        run(&mut w, 1.0);
        let formation = |organization| Command::Formation {
            organization,
            formation: 1,
        };
        w.apply(7, formation(1)).unwrap();
        run(&mut w, 1.0);
        // The second stops short, as one whose move failed would.
        let stopped = w.units[1].position;
        w.units[1].course.goal = None;
        w.units[1].course.path.clear();
        put_organization(&mut w, 1, stopped);
        run(&mut w, 1.0);
        assert!(!w.underway(1));
        w.apply(7, formation(0)).unwrap();
        run(&mut w, 1.0);
        assert!(w.underway(1));
        assert_eq!(w.organizations[1].group, w.organizations[0].group);
    }

    #[test]
    fn a_group_gives_its_order_again_once_its_regiments_all_switch_to_another_formation() {
        let mut w = grouped();
        w.apply(7, moves([[9.0, 50.0], [11.0, 50.0]])).unwrap();
        run(&mut w, 1.0);
        // The second stops short, as one whose move failed would.
        let stopped = w.units[1].position;
        w.units[1].course.goal = None;
        w.units[1].course.path.clear();
        put_organization(&mut w, 1, stopped);
        w.drop_route(1);
        run(&mut w, 1.0);
        assert!(!w.underway(1));
        for organization in [0, 1] {
            let formation = Command::Formation {
                organization,
                formation: 1,
            };
            w.apply(7, formation).unwrap();
        }
        run(&mut w, 1.0);
        assert!(w.underway(1));
    }

    #[test]
    fn a_regiment_handed_too_low_a_speed_waits() {
        let mut w = grouped();
        let order = moves([[9.0, 55.0], [11.0, 12.0]]);
        w.apply(7, order).unwrap();
        run(&mut w, 2.0);
        assert!(w.waiting_for_group(1));
        let at = w.units[1].position;
        run(&mut w, 1.0);
        assert_eq!(w.units[1].position, at);
    }

    #[test]
    fn the_least_speed_a_group_hands_is_the_datas() {
        let mut w = grouped();
        // Higher than either regiment could go.
        w.rules.group_speed_minimum = 100.0;
        let order = moves([[9.0, 55.0], [11.0, 12.0]]);
        w.apply(7, order).unwrap();
        run(&mut w, 2.0);
        assert!(w.waiting_for_group(0) && w.waiting_for_group(1));
    }

    #[test]
    fn a_regiment_waiting_for_its_group_neither_moves_nor_turns() {
        let mut w = grouped();
        w.units[1].turn_radius = 3.0;
        let order = moves([[9.0, 55.0], [11.0, 12.0]]);
        w.apply(7, order).unwrap();
        while !w.waiting_for_group(1) {
            run(&mut w, 0.1);
        }
        // Facing away from where it's going.
        w.units[1].facing = [1.0, 0.0];
        let at = w.units[1].position;
        run(&mut w, 0.9);
        assert!(w.waiting_for_group(1));
        assert_eq!((w.units[1].position, w.units[1].facing), (at, [1.0, 0.0]));
    }

    #[test]
    fn regiments_all_in_one_formation_take_its_group_formations_places() {
        let mut w = grouped();
        let line = vec![[0.0, 6.0], [-13.5, 6.0], [13.5, 6.0]];
        w.rules.group_formations.insert("line".into(), line);
        let north = [0.0, 1.0];
        let places = w.group_places(&[0, 1], north);
        assert!(near(places[0], [6.75, 0.0]) && near(places[1], [-6.75, 0.0]));
        // In different formations, each keeps where it stands, set about
        // the centre: the first, at 9,10, 1 to the left.
        w.organizations[1].formation = 1;
        for r in [0, 1] {
            w.organizations[r].taking_part = true;
        }
        let places = w.group_places(&[0, 1], north);
        assert!(
            near(places[0], [-1.0, 0.0]) && near(places[1], [1.0, 0.0]),
            "{places:?}"
        );
    }

    #[test]
    fn regiments_past_the_group_formations_last_position_keep_where_they_stand() {
        let mut w = grouped();
        w.rules
            .group_formations
            .insert("line".into(), vec![[0.0, 6.0]]);
        for r in [0, 1] {
            w.organizations[r].taking_part = true;
        }
        // The second, 1 right of the centre, then set about it with the
        // first.
        let places = w.group_places(&[0, 1], [0.0, 1.0]);
        assert!(
            near(places[0], [-0.5, 3.0]) && near(places[1], [0.5, -3.0]),
            "{places:?}"
        );
    }

    #[test]
    fn regiments_are_placed_by_priority_then_as_ordered() {
        let mut w = grouped();
        let mut third = w.organizations[1].clone();
        third.id = 77;
        w.organizations.push(third);
        for (r, unit) in ["tank", "rifle", "rifle"].into_iter().enumerate() {
            w.organizations[r].template = format!("{unit} regiment").as_str().into();
            w.organizations[r].foremost = Some(unit.into());
        }
        let priorities = [("tank", 1), ("rifle", 3)].map(|(t, p)| (t.into(), p));
        w.rules.group_priorities.extend(priorities);
        let order = |w: &crate::World, of: [usize; 3]| {
            let mut w = w.clone();
            let moves = of.map(|organization| Command::Move {
                organization,
                to: [10.0, 50.0],
                facing: None,
            });
            w.apply(7, group(moves.to_vec())).unwrap();
            let id = w.organizations[0].group.unwrap();
            w.group(id).organizations.clone()
        };
        assert_eq!(order(&w, [0, 1, 2]), [1, 2, 0]);
        assert_eq!(order(&w, [2, 0, 1]), [2, 1, 0]);
        // A regiment's own goes before its unit's.
        w.rules.group_priorities.insert("tank regiment".into(), 4);
        assert_eq!(order(&w, [1, 0, 2]), [0, 1, 2]);
        // One with neither comes last.
        w.organizations[1].foremost = None;
        assert_eq!(order(&w, [1, 0, 2]), [0, 2, 1]);
    }

    /// `grouped`, whose line's group formation sets the two 12 apart.
    fn in_line() -> crate::World {
        let mut w = grouped();
        let line = vec![[-6.0, 0.0], [6.0, 0.0]];
        w.rules.group_formations.insert("line".into(), line);
        w
    }

    #[test]
    fn a_move_faces_the_group_its_way_and_sends_each_for_its_place_round_the_point() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 50.0], [10.0, 50.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(near(w.group(id).facing, [0.0, 1.0]));
        assert!(
            near(w.destination(0), [4.0, 50.0]),
            "{:?}",
            w.destination(0)
        );
        assert!(near(w.destination(1), [16.0, 50.0]));
    }

    #[test]
    fn a_groups_regiments_are_all_headed_for_its_point() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 50.0], [10.0, 50.0]])).unwrap();
        for r in [0, 1] {
            assert_eq!(w.heading(r), Some(crate::Aimed::Place([10.0, 50.0])));
        }
    }

    #[test]
    fn a_move_or_run_dragged_out_faces_the_group_that_way() {
        for running in [false, true] {
            let mut w = in_line();
            let (to, facing) = ([10.0, 50.0], Some([1.0, 0.0]));
            let dragged = |organization| match running {
                false => Command::Move {
                    organization,
                    to,
                    facing,
                },
                true => Command::Run {
                    organization,
                    to,
                    facing,
                },
            };
            w.apply(7, group(vec![dragged(0), dragged(1)])).unwrap();
            let id = w.organizations[0].group.unwrap();
            assert!(near(w.group(id).facing, [1.0, 0.0]));
            // Set out across the way it faces: north and south of the point.
            assert!(
                near(w.destination(0), [10.0, 56.0]),
                "{:?}",
                w.destination(0)
            );
            assert!(near(w.destination(1), [10.0, 44.0]));
        }
    }

    #[test]
    fn a_fresh_group_faces_as_the_last_made_for_its_selection_group() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 50.0], [10.0, 50.0]])).unwrap();
        let stop = |selection| Command::Group {
            orders: (0..2)
                .map(|organization| Command::Stop { organization })
                .collect(),
            selection,
        };
        // A stop leaves the way it faces as the group it replaces had it.
        w.apply(7, stop(None)).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(
            near(w.group(id).facing, [0.0, 1.0]),
            "{:?}",
            w.group(id).facing
        );
        // A saved group's last is none, so it starts facing as any fresh
        // group.
        w.apply(7, stop(Some(3))).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(near(w.group(id).facing, [0.0, -1.0]));
        // Once the stand-in's last group is gone, so is its facing.
        w.apply(7, moves([[10.0, 50.0], [10.0, 50.0]])).unwrap();
        for r in [0, 1] {
            w.leave_group(r);
        }
        w.apply(7, stop(None)).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(near(w.group(id).facing, [0.0, -1.0]));
    }

    #[test]
    fn a_group_attacking_the_ground_faces_as_it_was_dragged_out() {
        // `movement#group-facing`
        let mut w = in_line();
        let attack = group(
            (0..2)
                .map(|organization| Command::Attack {
                    organization,
                    to: [50.0, 50.0],
                    facing: Some([2.0, 0.0]),
                })
                .collect(),
        );
        w.apply(7, attack).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(near(w.group(id).facing, [1.0, 0.0]));
        // Its regiments turn to it too once there.
        run(&mut w, 1.0);
        for r in [0, 1] {
            assert_eq!(w.organizations[r].turn_to, Some([1.0, 0.0]));
        }
    }

    #[test]
    fn what_takes_a_regiment_out_of_its_group_is_what_the_data_says_does() {
        for leaves in [true, false] {
            let mut w = before(2, Vec::new());
            w.apply(
                1,
                both(|organization| Command::Attack {
                    organization,
                    to: [30.0, 30.0],
                    facing: None,
                }),
            )
            .unwrap();
            let conduct = w.rules.conducts.get_mut(&"mind_reforming".into()).unwrap();
            conduct.remove_from_group = leaves;
            w.organizations[0].mind = crate::Mind::Reforming { until: 100.0 };
            w.keep_groups();
            assert_eq!(w.organizations[0].group.is_none(), leaves);
            assert!(w.organizations[1].group.is_some());
        }
    }

    /// Player 1's regiments 0 and 1 at 20,10 and 40,10, side by side, and
    /// a third regiment, `owner`'s, at 30,40 ahead of them.
    fn before(owner: u32, weapons: Vec<crate::Weapon>) -> crate::World {
        let fighters = vec![
            soldier(weapons.clone()),
            soldier(weapons),
            soldier(Vec::new()),
        ];
        let mut w = battle(&[1, 1, owner], fighters, at_war());
        for (r, at) in [(0, [20.0, 10.0]), (1, [40.0, 10.0]), (2, [30.0, 40.0])] {
            w.units[r].position = at;
            put_organization(&mut w, r, at);
        }
        w
    }

    /// Both of regiments 0 and 1 given `order` as a group.
    fn both(order: impl Fn(usize) -> Command) -> Command {
        group(vec![order(0), order(1)])
    }

    #[test]
    fn a_group_moved_onto_a_thing_heads_for_its_places_round_it_and_follows_it() {
        let mut w = before(1, Vec::new());
        let onto = |organization| Command::MoveOnto {
            organization,
            piece: crate::Piece::Organization(2),
        };
        w.apply(1, both(onto)).unwrap();
        // Each heads for where it stands from the group's centre, round
        // the thing, rather than the thing.
        assert!(
            near(w.destination(0), [20.0, 40.0]),
            "{:?}",
            w.destination(0)
        );
        assert!(near(w.destination(1), [40.0, 40.0]));
        let away = Command::Move {
            organization: 2,
            to: [30.0, 70.0],
            facing: None,
        };
        w.apply(1, away).unwrap();
        run(&mut w, 40.0);
        // Re-aimed as it moves, they follow it each to its own side.
        let (left, right) = (w.centre(0), w.centre(1));
        assert!(left[0] < 23.0 && right[0] > 37.0, "{left:?} {right:?}");
        assert!(left[1] > 58.0 && right[1] > 58.0, "{left:?} {right:?}");
    }

    #[test]
    fn a_group_moved_onto_an_enemy_it_cant_attack_heads_for_its_places_round_it() {
        let mut w = before(2, Vec::new());
        let onto = |organization| Command::MoveOnto {
            organization,
            piece: crate::Piece::Organization(2),
        };
        w.apply(1, both(onto)).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!(matches!(w.group(id).orders[0], Command::MoveOnto { .. }));
        assert!(
            near(w.destination(0), [20.0, 40.0]),
            "{:?}",
            w.destination(0)
        );
        assert!(near(w.destination(1), [40.0, 40.0]));
    }

    #[test]
    fn a_group_sent_after_an_enemy_heads_for_its_places_round_it_then_for_the_enemy() {
        let mut w = before(2, vec![rifle(10.0, 1.0)]);
        w.apply(1, both(|r| pursue(r, 2))).unwrap();
        // Outside the group's zone round the enemy, each moves for its
        // place round it, the enemy still what it's after.
        assert_eq!(w.organizations[0].order, crate::Order::Move);
        assert!(
            near(w.destination(0), [20.0, 40.0]),
            "{:?}",
            w.destination(0)
        );
        assert_eq!(w.attack_target(0), Some(crate::Piece::Organization(2)));
        // Once inside, it goes for the enemy itself.
        let mut seconds = 0;
        while w.organizations[0].order != crate::Order::Pursue(crate::Piece::Organization(2))
            && seconds < 20
        {
            run(&mut w, 1.0);
            seconds += 1;
        }
        assert_eq!(
            w.organizations[0].order,
            crate::Order::Pursue(crate::Piece::Organization(2))
        );
        assert!(crate::distance(w.centre(0), w.centre(2)) <= 18.5);
    }

    /// `before`'s regiments 0 and 1 a step apart front to back, sent as a
    /// group onto `piece` at 30,40, `owner`'s regiment 2 or building,
    /// with regiment 2's men and buildings guarding `range` round them if
    /// any; the speeds each was handed.
    fn onto_guarded(piece: crate::Piece, owner: u32, range: Option<f32>) -> [f32; 2] {
        let mut w = before(owner, vec![rifle(10.0, 1.0)]);
        if piece == crate::Piece::Building(0) {
            w = with_buildings(w, &[building(9, owner, [30.0, 40.0])]);
            w.units[2].position = [55.0, 55.0];
            put_organization(&mut w, 2, [55.0, 55.0]);
        }
        w.units[1].position = [40.0, 0.0];
        put_organization(&mut w, 1, [40.0, 0.0]);
        if let Some(range) = range {
            for template in [w.units[2].template.clone(), "house".into()] {
                w.rules.guard_zones.insert(template, range);
            }
        }
        order(
            &mut w,
            1,
            both(|organization| Command::MoveOnto {
                organization,
                piece,
            }),
        );
        run(&mut w, 2.0);
        [0, 1].map(|r| w.organizations[r].group_speed.expect("timed"))
    }

    #[test]
    fn a_groups_regiments_set_off_at_once_and_are_first_timed_a_second_later() {
        let mut w = before(2, vec![rifle(10.0, 1.0)]);
        run(&mut w, 0.3);
        let (ordered, was) = (w.time, [w.centre(0), w.centre(1)]);
        let to = [[30.0, 50.0], [30.0, 50.0]];
        let orders = (to.into_iter().enumerate())
            .map(|(organization, to)| Command::Move {
                organization,
                to,
                facing: None,
            })
            .collect();
        w.apply(1, group(orders)).unwrap();
        run(&mut w, 2.0 * crate::TICK);
        assert!((0..2).all(|r| w.centre(r) != was[r]));
        while w.organizations[0].group_speed.is_none() {
            w.tick();
        }
        // The step that starts a second after the order.
        assert!((w.time - crate::TICK - ordered - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_group_on_an_enemy_thing_with_a_guard_zone_arrives_at_its_edge_front_first() {
        use crate::Piece::{Building, Organization};
        // Both have as far to go round it, 33 when they're first timed, a
        // second after the order; the front one, 5 ahead of the centre,
        // has 15 + 5 + 5 less of it to time and the back one 15 + 5 - 5,
        // so it goes at 8/18 of the back one's speed.
        for piece in [Building(0), Organization(2)] {
            let [front, back] = onto_guarded(piece, 2, Some(15.0));
            assert!(
                (front / back - 8.0 / 18.0).abs() < 0.05,
                "{piece:?} {front} {back}"
            );
        }
        // Without a guard zone, or on their own side's, they time it to
        // the end of their routes.
        for (owner, range) in [(2, None), (1, Some(15.0))] {
            for piece in [Building(0), Organization(2)] {
                let [front, back] = onto_guarded(piece, owner, range);
                assert!(
                    (front / back - 1.0).abs() < 0.05,
                    "{piece:?} {owner} {front} {back}"
                );
            }
        }
    }

    #[test]
    fn a_place_outside_the_groups_zone_is_pulled_in_toward_the_point() {
        let mut w = grouped();
        let wide = vec![[-40.0, 0.0], [40.0, 0.0]];
        w.rules.group_formations.insert("line".into(), wide);
        w.apply(7, moves([[30.0, 50.0], [30.0, 50.0]])).unwrap();
        for r in [0, 1] {
            let to = w.destination(r);
            assert!(crate::distance(to, [30.0, 50.0]) <= 18.0, "{to:?}");
            assert_eq!(tgmap::Tile::at(to).centre(), to);
        }
    }

    #[test]
    fn a_group_with_no_order_takes_a_queued_one_at_once() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 30.0], [10.0, 30.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!((0..crate::testing::steps_in(60.0)).any(|_| {
            w.tick();
            w.group(id).at.is_some()
        }));
        // Its regiments may still be settling into their places.
        let queued = crate::Command::Queued {
            command: Box::new(moves([[40.0, 30.0], [40.0, 30.0]])),
        };
        w.apply(7, queued).unwrap();
        assert!(w.group(id).queue.is_empty());
        assert_eq!(w.group(id).orders.len(), 2);
        let to = w.destination(1);
        assert!(
            (crate::distance(to, [40.0, 30.0]) - 6.0).abs() < 0.1,
            "{to:?}"
        );
    }

    #[test]
    fn a_group_holds_its_queued_orders_while_a_trigger_locks_one_of_it() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 30.0], [10.0, 30.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        assert!((0..crate::testing::steps_in(60.0)).any(|_| {
            w.tick();
            w.group(id).at.is_some()
        }));
        let locked = w.organizations[1].id;
        w.triggers.locks.things.insert(locked);
        let queued = crate::Command::Queued {
            command: Box::new(moves([[40.0, 30.0], [40.0, 30.0]])),
        };
        w.apply(7, queued).unwrap();
        run(&mut w, 2.0);
        assert_eq!(w.group(id).queue.len(), 1);
        w.triggers.locks.things.remove(&locked);
        run(&mut w, 2.0);
        assert!(w.group(id).queue.is_empty() && !w.group(id).orders.is_empty());
    }

    #[test]
    fn a_group_done_with_its_order_is_put_at_its_point_and_takes_up_the_next_from_there() {
        let mut w = in_line();
        w.apply(7, moves([[10.0, 30.0], [10.0, 30.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        let queued = crate::Command::Queued {
            command: Box::new(moves([[40.0, 30.0], [40.0, 30.0]])),
        };
        w.apply(7, queued).unwrap();
        assert!((0..crate::testing::steps_in(60.0)).any(|_| {
            w.tick();
            w.group(id).at.is_some()
        }));
        assert_eq!(w.group(id).at, Some([10.0, 30.0]));
        // From the last point, east.
        run(&mut w, 2.0);
        assert!(
            near(w.group(id).facing, [1.0, 0.0]),
            "{:?}",
            w.group(id).facing
        );
        assert_eq!(w.organizations[1].group, Some(id));
    }

    #[test]
    fn in_a_fight_the_rest_guard_the_last_engaged_then_take_up_the_order_again() {
        use crate::Piece::Organization;
        let mut w = grouped_with_enemies();
        w.apply(7, moves([[9.0, 50.0], [11.0, 50.0]])).unwrap();
        let id = w.organizations[0].group.unwrap();
        engage(&mut w, 0, vec![Organization(2)]);
        w.see_to_fight(id);
        let guarding = w.organizations[1].task.guard.and_then(|g| g.of);
        assert_eq!(guarding, Some(Organization(0)));
        assert_eq!(w.organizations[1].group, Some(id));
        // Fighting what it was sent to attack still counts here.
        w.organizations[0].order = crate::Order::Pursue(crate::Piece::Organization(2));
        w.see_to_fight(id);
        assert!(w.organizations[1].task.guard.is_some());
        // With none engaged, the fight is over and the move given again.
        w.organizations[0].engaged.clear();
        w.organizations[0].order = crate::Order::Move;
        w.group_mut(id).fight = Some(w.time);
        w.see_to_fight(id);
        assert_eq!(w.group(id).fight, None);
        assert_eq!(w.organizations[1].task.guard, None);
        assert!(w.underway(1));
    }

    #[test]
    fn a_computer_players_group_times_every_moving_regiment() {
        let mut w = grouped();
        w.sides.computers.insert(7, "computer".into());
        order(&mut w, 7, moves([[9.0, 50.0], [11.0, 30.0]]));
        let id = w.organizations[0].group.unwrap();
        assert!(w.group(id).times_all);
        w.organizations[1].taking_part = false;
        w.time_group(id, &[]);
        assert!(w.organizations[1].group_speed.is_some());
    }

    #[test]
    fn a_group_faces_whatever_place_or_thing_its_order_is_on() {
        // `movement#group-facing`
        let mut w = before(2, vec![rifle(10.0, 1.0), mortar(100.0)]);
        let east = crate::Shelled::Place([55.0, 10.0]);
        let orders = [
            (both(|r| pursue(r, 2)), [0.0, 1.0]),
            (
                both(|organization| Command::Attack {
                    organization,
                    to: [55.0, 10.0],
                    facing: None,
                }),
                [1.0, 0.0],
            ),
            (both(|r| pursue(r, 2)), [0.0, 1.0]),
            (
                both(|organization| Command::Bombard {
                    organization,
                    target: east,
                }),
                [1.0, 0.0],
            ),
        ];
        for (order, facing) in orders {
            w.apply(1, order.clone()).unwrap();
            let id = w.organizations[0].group.unwrap();
            assert!(near(w.group(id).facing, facing), "{order:?}");
        }
    }

    #[test]
    fn a_groups_centre_leaves_out_regiments_far_off() {
        // `movement#spread-from-selection-centre`
        let mut w = before(1, Vec::new());
        assert_eq!(w.group_centre(&[0, 1]), [30.0, 10.0]);
        put_organization(&mut w, 2, [30.0, 58.0]);
        assert_eq!(w.group_centre(&[0, 1, 2]), [30.0, 10.0]);
        // Of two as far, the later goes.
        assert_eq!(w.group_centre(&[0, 2]), [20.0, 10.0]);
        assert_eq!(w.group_centre(&[2, 0]), [30.0, 58.0]);
        // So the near two take part and the far one doesn't.
        let moves = (0..3).map(|organization| Command::Move {
            organization,
            to: [30.0, 30.0],
            facing: None,
        });
        w.apply(1, group(moves.collect())).unwrap();
        let taking_part = [0, 1, 2].map(|r| w.organizations[r].taking_part);
        assert_eq!(taking_part, [true, true, false]);
    }

    #[test]
    fn regiments_all_in_a_fights_formation_dont_share_one() {
        // `movement#group-resends-order`
        let mut w = grouped_with_enemies();
        w.organizations[1].formation = 1;
        for r in [0, 1] {
            w.organizations[r].combat = Some(1);
            engage(&mut w, r, vec![crate::Piece::Organization(2)]);
        }
        assert_eq!(w.organizations[0].current_formation(), 1);
        assert_eq!(w.shared_formation(&[0, 1]), None);
        w.organizations[0].formation = 1;
        assert!(w.shared_formation(&[0, 1]).is_some());
    }

    #[test]
    fn an_attack_is_given_again_when_its_group_comes_to_share_a_formation() {
        let mut w = grouped();
        w.organizations[1].formation = 1;
        let attack = |organization| Command::Attack {
            organization,
            to: [10.0, 50.0],
            facing: None,
        };
        w.apply(7, both(attack)).unwrap();
        let formation = Command::Formation {
            organization: 1,
            formation: 0,
        };
        w.apply(7, formation).unwrap();
        run(&mut w, 1.5);
        assert_eq!(w.groups[0].orders.len(), 2);
        for r in [0, 1] {
            assert_eq!(w.organizations[r].order, crate::Order::Attack);
        }
    }

    #[test]
    fn a_stand_in_move_onto_an_enemy_heads_for_its_place_until_near() {
        // `movement#group-stand-in-move`
        let mut w = before(2, vec![rifle(10.0, 1.0)]);
        w.units[0].fighter = Some(soldier(vec![mortar(100.0)]));
        let shell = |organization| Command::Bombard {
            organization,
            target: crate::Shelled::Thing(crate::Piece::Organization(2)),
        };
        assert!(w.check(1, &shell(0)).is_ok() && w.check(1, &shell(1)).is_err());
        w.apply(1, both(shell)).unwrap();
        assert!(near(w.destination(1), [40.0, 40.0]));
        assert_eq!(w.organizations[1].order, crate::Order::Move);
    }

    #[test]
    fn a_group_whose_target_goes_heads_for_its_places_at_its_own_speeds() {
        // `movement#group-order-done`
        let mut w = before(2, vec![rifle(10.0, 1.0)]);
        w.apply(1, both(|r| pursue(r, 2))).unwrap();
        run(&mut w, 1.2);
        // One held back for the other.
        w.organizations[0].group_speed = Some(0.0);
        assert!(w.waiting_for_group(0));
        w.units[2].died = Some(w.time);
        run(&mut w, 1.0);
        assert!(w.groups[0].orders.is_empty());
        assert!(
            [0, 1]
                .iter()
                .all(|&r| w.organizations[r].group_speed.is_none())
        );
    }

    #[test]
    fn a_group_drops_an_order_none_taking_part_can_carry_out() {
        // `movement#group-order-done`
        let mut w = before(2, vec![rifle(10.0, 1.0)]);
        w.units[0].fighter = Some(soldier(vec![mortar(5.0)]));
        let shell = |organization| Command::Bombard {
            organization,
            target: crate::Shelled::Place([30.0, 55.0]),
        };
        w.apply(1, both(shell)).unwrap();
        run(&mut w, 1.5);
        assert_eq!(w.groups[0].orders.len(), 2);
        w.organizations[0].taking_part = false;
        run(&mut w, 1.0);
        assert!(w.groups[0].orders.is_empty());
    }

    #[test]
    fn a_group_sent_to_a_flare_heads_for_its_places_round_it() {
        // `movement#group-place-aim`
        let mut w = before(1, Vec::new());
        w.flares.push(crate::Flare {
            id: 5,
            owner: 1,
            template: "flare".into(),
            on: None,
            over: None,
            at: [30.0, 40.0],
            placed: 0.0,
            ends: 1000.0,
            to: None,
            scripted: false,
            mends: false,
        });
        let guard = |organization| Command::GuardFlare {
            organization,
            flare: 5,
        };
        w.apply(1, both(guard)).unwrap();
        assert!(near(w.groups[0].facing, [0.0, 1.0]));
        assert!(near(w.destination(0), [20.0, 40.0]));
        assert!(near(w.destination(1), [40.0, 40.0]));
        assert_eq!(w.heading(0), Some(crate::Aimed::Place([30.0, 40.0])));
        // It's a thing, so with it gone so is the order.
        w.flares.clear();
        run(&mut w, 1.5);
        assert!(w.groups[0].orders.is_empty());
    }

    #[test]
    fn a_unit_on_its_own_speeds_up_again_as_its_group_times_it() {
        // `movement#timed-speed-bounds`
        let mut w = grouped();
        w.organizations[1].template = w.units[1].template.clone();
        order(&mut w, 7, moves([[10.0, 50.0], [10.0, 50.0]]));
        let speed = |w: &mut crate::World, handed| {
            w.organizations[1].group_speed = handed;
            let y = w.units[1].position[1];
            run(w, 0.25);
            w.units[1].position[1] - y
        };
        run(&mut w, 0.1);
        let slow = speed(&mut w, Some(1.0));
        w.own_speeds(&[1]);
        let fast = speed(&mut w, None);
        assert!(fast > 1.8 * slow, "{slow} {fast}");
    }

    #[test]
    fn a_group_takes_up_its_next_order_a_look_after_its_last_is_done() {
        // `movement#group-order-done`
        let mut w = in_line();
        w.apply(7, moves([[10.0, 30.0], [10.0, 30.0]])).unwrap();
        let queued = Command::Queued {
            command: Box::new(moves([[40.0, 30.0], [40.0, 30.0]])),
        };
        w.apply(7, queued).unwrap();
        run_until(&mut w, 60.0, |w| w.groups[0].orders.is_empty());
        let done = w.time;
        run_until(&mut w, 5.0, |w| !w.groups[0].orders.is_empty());
        assert!((w.time - done - 1.0).abs() < 0.01, "{}", w.time - done);
    }
}
