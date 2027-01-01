//! What lives in a building coming out of it on foot: its companies of
//! workers, the work they're given and their going home again. "Work",
//! "Coming out and going back" and "Healing and replacing" in
//! `docs/spec/settlements.toml`. What they're kept as inside is a
//! [`Berth`](crate::Berth) each, as an airfield's planes are.

use std::iter::once;

use data::Id;

use crate::delivery::spot;
use crate::hash::{digest, digest_enum};
use crate::morale::Mind;
use crate::summons::{REGIMENT_RINGS, ring_step, rings};
use crate::{EXACT_REACH, Order, Piece, State, Target, World, bounding_radius, heading};

/// What a company that came out of the building its members live in goes
/// by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Housed {
    /// The building's id.
    pub home: u32,
    /// Whether they still belong there: not once an enemy has taken it
    /// ([settlements#home-lost]).
    ///
    /// [settlements#home-lost]: ../../../docs/spec/settlements.toml
    pub belongs: bool,
    /// Whether it only goes in, as the company that founded a settlement
    /// does, whoever has its home by then
    /// ([construction#settlers-on-the-way]).
    ///
    /// [construction#settlers-on-the-way]: ../../../docs/spec/construction.toml
    settling: bool,
    /// The id of the building it was last given to work on.
    job: Option<u32>,
    pub(crate) way: Way,
}

/// How far a company has got with going home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// It's out at its work, or a fight.
    Out,
    /// It's walking home together.
    Home,
    /// It's there, each member making its own way inside.
    In,
}

digest!(Housed {
    home,
    belongs,
    settling,
    job,
    way
});
digest_enum!(Way { Out, Home, In });

impl Housed {
    /// A company out of the building whose id is `home`, with nothing to do
    /// yet.
    pub(crate) fn out_of(home: u32) -> Housed {
        Housed {
            home,
            belongs: true,
            settling: false,
            job: None,
            way: Way::Out,
        }
    }
}

/// The kinds of work a building sends its workers out for, most urgent
/// first ([settlements#worker-jobs]).
///
/// [settlements#worker-jobs]: ../../../docs/spec/settlements.toml
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Work {
    /// Building or upgrading.
    Raise,
    MendHome,
    Mend,
    MendWall,
    RaiseWall,
    UpgradeWall,
}

impl Work {
    /// Whether it's given up while its side is short
    /// ([settlements#jobs-while-short]).
    ///
    /// [settlements#jobs-while-short]: ../../../docs/spec/settlements.toml
    fn waits_for_income(self) -> bool {
        matches!(self, Work::MendHome | Work::Mend | Work::MendWall)
    }
}

digest_enum!(Work {
    Raise,
    MendHome,
    Mend,
    MendWall,
    RaiseWall,
    UpgradeWall
});

/// The work a building has for those living in it, each by the id of the
/// building it's on, the oldest find first.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Jobs {
    /// On itself and its settlement's structures.
    town: Vec<(Work, u32)>,
    /// On its settlement's walls.
    walls: Vec<(Work, u32)>,
}

digest!(Jobs { town, walls });

impl World {
    /// Has each building find work for its workers and send them out to it,
    /// and moves on the companies that are out.
    pub(crate) fn keep_denizens(&mut self) {
        self.empty_places();
        for b in 0..self.buildings.len() {
            if self.on_beat(b) && self.sends_out(b) {
                self.find_jobs(b);
                self.send_company(b);
            }
        }
        for r in 0..self.organizations.len() {
            if let Some(housed) = self.organizations[r].housed
                && !self.destroyed(r)
            {
                self.keep_housed(r, housed);
            }
        }
    }

    /// Empties the place of each denizen that's died or been taken off the
    /// map while out, to be grown back ([settlements#dying-outside]).
    ///
    /// [settlements#dying-outside]: ../../../docs/spec/settlements.toml
    fn empty_places(&mut self) {
        for building in &mut self.buildings {
            for place in &mut building.airbase.hangar {
                if place.outside.is_some_and(|u| !self.units[u].alive()) {
                    (place.outside, place.health) = (None, 0.0);
                }
            }
        }
    }

    /// Whether the building at `b` has denizens to send out for anything
    /// ([construction#under-construction]).
    ///
    /// [construction#under-construction]: ../../../docs/spec/construction.toml
    fn sends_out(&self, b: usize) -> bool {
        let building = &self.buildings[b];
        !building.gone() && !building.constructing && self.houses_denizens(&building.template)
    }

    /// Whether `unit`, living in a building of `template`, is one of its
    /// workers rather than a fighter ([settlements#worker-denizens]).
    ///
    /// [settlements#worker-denizens]: ../../../docs/spec/settlements.toml
    pub(crate) fn works(&self, template: &Id, unit: &Id) -> bool {
        let companies = self.rules.airfields.get(template).map(|a| &a.companies);
        (companies.into_iter().flatten())
            .filter(|c| c.works)
            .any(|c| (0..self.slots_of(&c.template)).any(|s| self.fits_slot(&c.template, s, unit)))
    }

    /// How many slots companies of `template` have.
    fn slots_of(&self, template: &Id) -> usize {
        (self.rules.blueprints.get(template)).map_or(0, |b| b.kinds().len())
    }

    fn fits_slot(&self, company: &Id, slot: usize, unit: &Id) -> bool {
        let Some(blueprint) = self.rules.blueprints.get(company) else {
            return false;
        };
        match blueprint.layout().locked.get(slot) {
            Some(true) => blueprint.units()[slot].as_ref() == Some(unit),
            _ => self.has_kind(unit, &blueprint.kinds()[slot]),
        }
    }

    /// A company of `template` made up from the denizens inside the
    /// building at `b`, and which of its members comes from which place, in
    /// the order they're to be put out ([settlements#company-members-placed]);
    /// none if they can't make one. It's complete unless it may come out
    /// `short`, which leaves some of its members out
    /// ([settlements#company-make-up]).
    ///
    /// [settlements#company-members-placed]: ../../../docs/spec/settlements.toml
    /// [settlements#company-make-up]: ../../../docs/spec/settlements.toml
    pub(crate) fn make_up(
        &self,
        b: usize,
        template: &Id,
        short: bool,
    ) -> Option<(map::Organization, Vec<(usize, usize)>)> {
        let hangar = &self.buildings[b].airbase.hangar;
        let blueprint = self.rules.blueprints.get(template)?;
        // One that can't heal inside goes out wounded rather than never.
        let fit = |place: &crate::Berth| {
            let heals = self.rules.resupply_rates.get(&place.template);
            place.ready()
                || short
                    && place.home()
                    && place.health > 0.0
                    && heals.is_none_or(|&rate| rate <= 0.0)
        };
        let mut inside: Vec<usize> = (0..hangar.len()).filter(|&i| fit(&hangar[i])).collect();
        let mut taken: Vec<Vec<usize>> = Vec::new();
        let mut units = Vec::new();
        for (slot, number) in blueprint.numbers().into_iter().enumerate() {
            let required = blueprint.layout().required.get(slot) == Some(&true);
            let least = if short { 1 } else { number };
            let of = |unit: &Id| -> Vec<usize> {
                (inside.iter().copied())
                    .filter(|&i| hangar[i].template == *unit)
                    .take(number)
                    .collect()
            };
            let filled = (inside.iter().map(|&i| &hangar[i].template))
                .filter(|unit| self.fits_slot(template, slot, unit))
                .map(|unit| (unit.clone(), of(unit)))
                .find(|(_, places)| places.len() >= least);
            let Some((unit, places)) = filled else {
                if required {
                    return None;
                }
                units.push(None);
                continue;
            };
            inside.retain(|i| !places.contains(i));
            taken.push(places);
            units.push(Some(unit));
        }
        if taken.is_empty() {
            return None;
        }
        let company = blueprint.raise(&units, |u| self.lone_member(u))?;
        let mut open: Vec<usize> = (0..company.members.len()).collect();
        let made = (taken.iter().rev().flatten())
            .filter_map(|&place| {
                let of = &hangar[place].template;
                let i = (open.iter()).position(|&m| company.members[m].template == *of)?;
                Some((open.remove(i), place))
            })
            .collect();
        Some((company, made))
    }

    /// Sends the first company the building at `b` has something for and
    /// can make up out to it ([settlements#one-company-per-second],
    /// [settlements#which-company]).
    ///
    /// [settlements#one-company-per-second]: ../../../docs/spec/settlements.toml
    /// [settlements#which-company]: ../../../docs/spec/settlements.toml
    fn send_company(&mut self, b: usize) {
        let job = self.first_job(b);
        let enemy = self.nearest_intruder_of(b);
        if job.is_none() && enemy.is_none() {
            return;
        }
        let companies = self.rules.airfields[&self.buildings[b].template]
            .companies
            .clone();
        for company in &companies {
            let works = company.works && job.is_some();
            if !works && !self.militia_wanted(b, company) {
                continue;
            }
            // Militia face the job too, if there's one waiting.
            let towards = match (job, enemy) {
                (Some(job), _) => self.buildings[job].position,
                (None, Some(enemy)) => self.middle(enemy),
                (None, None) => self.buildings[b].position,
            };
            let short = job.is_none() && self.may_come_out_short(b, company);
            let Some((made_up, made)) = self.make_up(b, &company.template, short) else {
                continue;
            };
            if let Some(r) = self.let_out(b, made_up, &made, towards) {
                self.organizations[r].housed = Some(Housed::out_of(self.buildings[b].id));
                if !company.works {
                    self.tell_dispatched(b);
                }
            }
            return;
        }
    }

    /// Puts `company`, `made` up from the denizens of the building at `b`,
    /// on the map by it on the side `towards`, returning its index; none
    /// with nowhere clear for it ([settlements#where-company-appears]) or
    /// for any of its members ([settlements#company-members-placed]).
    ///
    /// [settlements#company-members-placed]: ../../../docs/spec/settlements.toml
    /// [settlements#where-company-appears]: ../../../docs/spec/settlements.toml
    pub(crate) fn let_out(
        &mut self,
        b: usize,
        mut company: map::Organization,
        made: &[(usize, usize)],
        towards: [f32; 2],
    ) -> Option<usize> {
        let building = &self.buildings[b];
        let (at, owner) = (building.position, building.owner);
        let facing = heading(at, towards).unwrap_or(building.facing);
        let leader = company.primary.unwrap_or(0);
        let shape = company.members.get(leader)?.shape;
        let reach = building.radius() + shape.map_or(0.0, bounding_radius);
        let mut blocking = self.blocking();
        let (at, facing) = (self
            .recruit_spots(at, facing, reach, self.rules.recruit_search_step)
            .into_iter())
        .find(|&(p, f)| self.first_clear(once(p), f, shape, &blocking).is_some())?;
        company.owner = owner;
        company.place(at, facing);
        company.position = Some(at);
        // Each finds room clear of those already there.
        let mut out = vec![None; company.members.len()];
        let mut first = None;
        for &(m, place) in made {
            let member = &mut company.members[m];
            let shape = member.shape;
            let spots = rings(member.position, facing, ring_step(shape), REGIMENT_RINGS);
            let Some(stand) = self.first_clear(spots, facing, shape, &blocking) else {
                continue;
            };
            member.position = stand;
            if shape.is_some() {
                blocking.push(spot(stand, facing, shape));
            }
            out[m] = Some(place);
            first = first.or(Some(m));
        }
        let first = first?;
        if company.primary.is_none() {
            company.leader = Some(first);
        }
        let r = self.add_new_organization(company);
        log::debug!(
            "{} {} came out of {} {}",
            self.organizations[r].template,
            self.organizations[r].id,
            self.buildings[b].template,
            self.buildings[b].id,
        );
        self.organizations[r].uncommanded = true;
        for property in self.passes_down(b, &self.rules.passed_to_denizens) {
            self.gain_own(crate::targets::Thing::Organization(r), property);
        }
        let now = self.time;
        for (&place, u) in out.iter().zip(self.organizations[r].units.clone()) {
            match place {
                Some(place) => self.buildings[b].airbase.hangar[place].outside = Some(u),
                None => {
                    self.units[u].disband(now);
                }
            }
        }
        Some(r)
    }

    /// What there is to do on the building at `i` for the workers of the one
    /// at `b`. One in no settlement isn't theirs to repair
    /// ([settlements#worker-jobs]).
    ///
    /// [settlements#worker-jobs]: ../../../docs/spec/settlements.toml
    fn work_on(&self, b: usize, i: usize) -> Option<Work> {
        let building = &self.buildings[i];
        if building.gone() || !self.damaged(Target::Building(i)) {
            return None;
        }
        let wall = self.rules.zones.wall_pieces.contains(&building.template);
        let work = match (building.going_up(), wall) {
            (true, false) => Work::Raise,
            (false, false) if i == b && !self.in_settlement(b) => return None,
            (false, false) if i == b => Work::MendHome,
            (false, false) => Work::Mend,
            (false, true) => Work::MendWall,
            (true, true) if building.constructing => Work::RaiseWall,
            (true, true) => Work::UpgradeWall,
        };
        let short = work.waits_for_income() && self.short(self.buildings[b].owner).is_some();
        (!short).then_some(work)
    }

    /// The building whose id is `id`, by index.
    pub(crate) fn building_by_id(&self, id: u32) -> Option<usize> {
        self.buildings.iter().position(|b| b.id == id)
    }

    /// Finds what there is for the workers of the building at `b` to do
    /// ([settlements#worker-jobs], [settlements#workers-under-siege]).
    ///
    /// [settlements#worker-jobs]: ../../../docs/spec/settlements.toml
    /// [settlements#workers-under-siege]: ../../../docs/spec/settlements.toml
    fn find_jobs(&mut self, b: usize) {
        let id = self.buildings[b].id;
        let mut jobs = self.jobs.remove(&id).unwrap_or_default();
        if self.buildings[b].besieged.is_some() {
            return;
        }
        let settlement = self.settlement_of(b);
        let structures = settlement.map(|s| self.settlements[s].structures.as_slice());
        let found: Vec<(Work, u32)> = once(id)
            .chain(structures.into_iter().flatten().copied())
            .chain(self.children_going_up(id))
            .filter_map(|id| Some((self.work_on(b, self.building_by_id(id)?)?, id)))
            .collect();
        jobs.town.retain(|job| found.contains(job));
        for job in found {
            if !jobs.town.contains(&job) {
                jobs.town.push(job);
            }
        }
        match settlement {
            Some(s) if jobs.town.is_empty() => self.find_wall_jobs(s, b, &mut jobs.walls),
            _ => jobs.walls.clear(),
        }
        if jobs != Jobs::default() {
            self.jobs.insert(id, jobs);
        }
    }

    /// Goes round the walls of the settlement at `s`, centred on the
    /// building at `b`, for as much work as its limit leaves room for,
    /// putting up the site of what's missing and starting on what's below
    /// its level ([settlements#wall-order],
    /// [settlements#wall-job-limit], [settlements#connected-wall]).
    ///
    /// [settlements#wall-order]: ../../../docs/spec/settlements.toml
    /// [settlements#wall-job-limit]: ../../../docs/spec/settlements.toml
    /// [settlements#connected-wall]: ../../../docs/spec/settlements.toml
    fn find_wall_jobs(&mut self, s: usize, b: usize, walls: &mut Vec<(Work, u32)>) {
        if !self.walled(s, b) {
            walls.clear();
            return;
        }
        *walls = (walls.iter())
            .filter_map(|&(_, id)| Some((self.work_on(b, self.building_by_id(id)?)?, id)))
            .collect();
        let out: Vec<usize> = self.out_of(self.buildings[b].id).collect();
        let at: Vec<u32> = out.iter().filter_map(|&r| self.works_at(r)).collect();
        let held = |id: u32| at.contains(&id);
        // Should fewer be out than were, what they're at is kept.
        walls.sort_by_key(|&(_, id)| !held(id));
        let limit = out.len().max(1);
        walls.truncate(limit);
        let short = self.short(self.buildings[b].owner).is_some();
        // An upgrade no one's at gives way to a missing piece.
        let waiting = |walls: &[(Work, u32)]| {
            (walls.iter()).rposition(|&(work, id)| work == Work::UpgradeWall && !held(id))
        };
        let room = |walls: &[(Work, u32)]| walls.len() < limit || waiting(walls).is_some();
        let start = |walls: &mut Vec<(Work, u32)>, job: (Work, u32)| {
            if walls.iter().any(|&(_, id)| id == job.1) {
                return;
            }
            if walls.len() >= limit
                && let Some(i) = waiting(walls)
            {
                walls.remove(i);
            }
            walls.push(job);
        };
        if room(walls)
            && !short
            && self.start_ring(s, b)
            && let Some(piece) = self.any_piece(s, |w, i| w.work_on(b, i).is_some())
            && let Some(work) = self.work_on(b, piece)
        {
            start(walls, (work, self.buildings[piece].id));
        }
        // Those that needed no work to be upgraded, which had their turn.
        let mut done = 0;
        for place in self.wall_round(s) {
            let full = walls.len() + done >= limit;
            let Some(piece) = self.wall_there(s, place) else {
                if !short
                    && !self.is_corner(s, place)
                    && (!full || room(walls))
                    && let Some(piece) = self.start_wall(s, b, place)
                    && let Some(work) = self.work_on(b, piece)
                {
                    start(walls, (work, self.buildings[piece].id));
                }
                continue;
            };
            if full {
                continue;
            }
            let mut work = self.work_on(b, piece);
            // Corners are upgraded as what's beside them is.
            if work.is_none() && !self.is_corner(s, place) && self.start_wall_upgrade(s, b, place) {
                work = self.work_on(b, piece);
                done += usize::from(work.is_none());
            }
            let id = self.buildings[piece].id;
            if let Some(work) = work
                && !walls.iter().any(|&(_, w)| w == id)
            {
                walls.push((work, id));
            }
        }
    }

    /// The companies out of the building whose id is `home` that it sent out
    /// and that belong to it, by index into [`World::organizations`].
    pub(crate) fn out_of(&self, home: u32) -> impl Iterator<Item = usize> + '_ {
        (0..self.organizations.len()).filter(move |&r| {
            let housed = self.organizations[r].housed;
            housed.is_some_and(|h| h.belongs && !h.settling && h.home == home) && !self.destroyed(r)
        })
    }

    /// The id of the building the organization at `r` is working on or on
    /// its way to.
    fn works_at(&self, r: usize) -> Option<u32> {
        match self.organizations[r].task.mending? {
            Piece::Building(b) => Some(self.buildings[b].id),
            Piece::Organization(_) => None,
        }
    }

    /// The most urgent work the building at `b` has, by the index of the
    /// building it's on.
    fn first_job(&self, b: usize) -> Option<usize> {
        let jobs = self.jobs.get(&self.buildings[b].id)?;
        let first = |of: &[(Work, u32)]| {
            (of.iter())
                .filter_map(|&(_, id)| {
                    let i = self.building_by_id(id)?;
                    Some((self.work_on(b, i)?, i))
                })
                // The first of equals.
                .min_by_key(|&(work, _)| work)
                .map(|(_, i)| i)
        };
        first(&jobs.town).or_else(|| first(&jobs.walls))
    }

    /// What the organization at `r`, out of the building at `b`, is to work
    /// on: the same as the others of its town, but a wall piece of its own
    /// ([settlements#jobs-shared]).
    ///
    /// [settlements#jobs-shared]: ../../../docs/spec/settlements.toml
    fn job_for(&self, r: usize, b: usize) -> Option<usize> {
        let first = self.first_job(b)?;
        let home = self.buildings[b].id;
        let jobs = &self.jobs[&home];
        let mut walls: Vec<(Work, usize)> = (jobs.walls.iter())
            .filter_map(|&(_, id)| {
                let i = self.building_by_id(id)?;
                Some((self.work_on(b, i)?, i))
            })
            .collect();
        if !walls.iter().any(|&(_, i)| i == first) {
            return Some(first);
        }
        walls.sort_by_key(|&(work, _)| work);
        let own = self.works_at(r);
        let others: Vec<(usize, u32)> = (self.out_of(home))
            .filter(|&o| o != r)
            .filter_map(|o| Some((o, self.works_at(o)?)))
            .collect();
        let id = |i: usize| self.buildings[i].id;
        // Of two at one piece, it's the first's own: the other joined in.
        let joined = own.is_some_and(|own| others.iter().any(|&(o, id)| o < r && id == own));
        let kept = (walls.iter()).find(|&&(_, i)| !joined && own == Some(id(i)));
        let free = || {
            walls
                .iter()
                .find(|&&(_, i)| !others.iter().any(|&(_, o)| o == id(i)))
        };
        kept.or_else(free).map(|&(_, i)| i).or(Some(first))
    }

    /// Whether the organization at `r` still belongs to the building it
    /// came out of, which steadies it ([morale#home-companies-steady]).
    ///
    /// [morale#home-companies-steady]: ../../../docs/spec/morale.toml
    pub(crate) fn has_home(&self, r: usize) -> bool {
        self.home_of(r).is_some()
    }

    /// The building the organization at `r` came out of, while it stands
    /// and they still belong there.
    pub(crate) fn home_of(&self, r: usize) -> Option<usize> {
        let housed = self.organizations[r].housed.filter(|h| h.belongs)?;
        (self.building_by_id(housed.home)).filter(|&b| !self.buildings[b].gone())
    }

    /// Whether the company at `r` has as many left as its required slots
    /// ask for. One that's been saved and loaded has no trace of its dead.
    fn complete(&self, r: usize) -> bool {
        let Some(blueprint) = self.rules.blueprints.get(&self.organizations[r].template) else {
            return true;
        };
        let required = &blueprint.layout().required;
        let least: usize = (blueprint.numbers().into_iter().enumerate())
            .filter(|&(slot, _)| required.get(slot) == Some(&true))
            .map(|(_, number)| number)
            .sum();
        self.survivors(r).count() >= least
    }

    /// Whether the organization at `r` is on its way home, which it lets no
    /// enemy hold up ([settlements#workers-attacked]).
    ///
    /// [settlements#workers-attacked]: ../../../docs/spec/settlements.toml
    pub(crate) fn going_home(&self, r: usize) -> bool {
        (self.organizations[r].housed).is_some_and(|h| h.way != Way::Out)
    }

    /// Moves the company at `r` on, unless it's fighting or getting over
    /// one: to its work, home, or whatever losing its home has it do
    /// ([settlements#home-lost]).
    ///
    /// [settlements#home-lost]: ../../../docs/spec/settlements.toml
    fn keep_housed(&mut self, r: usize, housed: Housed) {
        let organization = &self.organizations[r];
        if !organization.engaged.is_empty()
            || !matches!(organization.mind, Mind::Steady | Mind::Exhausted)
        {
            return;
        }
        let idle = housed.way != Way::Out || self.nothing_to_do(r);
        // A settler goes on to the wreck.
        let there = |b: &usize| {
            let building = &self.buildings[*b];
            !building.gone() || housed.settling && matches!(building.state, State::Destroyed(_))
        };
        let home = self.building_by_id(housed.home).filter(there);
        let Some(b) = home else {
            if idle {
                self.vanish(r);
            }
            return;
        };
        let (owner, holder) = (self.organizations[r].owner, self.buildings[b].owner);
        if !housed.belongs && !self.sides.friendly(owner, holder) {
            if housed.way != Way::Out {
                self.set_way(r, Way::Out);
            }
            if idle {
                self.order_pursue(r, Piece::Building(b), None);
            }
            return;
        }
        if housed.settling {
            // It has only to get there.
        } else if housed.belongs && self.fights_for(r, b) {
            self.keep_militia(r, b, housed);
        } else if housed.belongs {
            self.give_job(r, b, housed);
        } else if idle && housed.way == Way::Out {
            self.send_home(r, b);
        }
        match (self.organizations[r].housed).map(|h| h.way) {
            Some(Way::Home) => self.walk_home(r, b),
            Some(Way::In) => self.walk_in(r, b),
            Some(Way::Out) | None => {}
        }
    }

    /// Gives the company at `r` its work afresh, once a second and as soon
    /// as it's done with what it had, or sends it home for want of any
    /// ([settlements#changing-jobs]). One that has lost a member, or has one
    /// inside already, takes none.
    ///
    /// [settlements#changing-jobs]: ../../../docs/spec/settlements.toml
    fn give_job(&mut self, r: usize, b: usize, housed: Housed) {
        let organization = &self.organizations[r];
        let left_off = housed.way == Way::Out && organization.task.mending.is_none();
        let done = left_off
            && (housed.job.and_then(|id| self.building_by_id(id)))
                .is_none_or(|i| self.work_on(b, i).is_none());
        // One just loaded waits for its home to look for work.
        let looked = housed.job.is_some() || self.jobs.contains_key(&housed.home);
        if !(done && looked) && !self.on_beat(b) {
            return;
        }
        let able = self.complete(r)
            && organization.units.iter().all(|&u| {
                let unit = &self.units[u];
                unit.alive() && self.works(&self.buildings[b].template, &unit.template)
            });
        let job = self.job_for(r, b).filter(|_| able);
        match job {
            Some(i) if organization.task.mending != Some(Piece::Building(i)) => {
                for u in organization.units.clone() {
                    self.units[u].astray = None;
                }
                let id = self.buildings[i].id;
                if let Some(housed) = &mut self.organizations[r].housed {
                    (housed.job, housed.way) = (Some(id), Way::Out);
                }
                self.order_repair(r, Piece::Building(i));
            }
            Some(_) => {}
            None if housed.way == Way::Out => self.send_home(r, b),
            None => {}
        }
    }

    pub(crate) fn set_way(&mut self, r: usize, way: Way) {
        if let Some(housed) = &mut self.organizations[r].housed {
            housed.way = way;
        }
    }

    /// Sends the company at `r` back to the building at `b`
    /// ([settlements#company-goes-back]).
    ///
    /// [settlements#company-goes-back]: ../../../docs/spec/settlements.toml
    pub(crate) fn send_home(&mut self, r: usize, b: usize) {
        self.set_way(r, Way::Home);
        let at = self.buildings[b].position;
        self.advance(r, at, Order::Move, None, None);
    }

    /// Has the company at `r`, walking home to the building at `b`, split up
    /// to go inside once it's near, or go in from where it is once it can't
    /// get any nearer.
    fn walk_home(&mut self, r: usize, b: usize) {
        let stopped = !self.underway(r);
        if !stopped && !self.on_beat(r) {
            return;
        }
        if self.in_zone(&self.control_zone(r), Target::Building(b)) {
            self.order_stop(r);
            self.set_way(r, Way::In);
            for u in self.survivors(r).collect::<Vec<_>>() {
                let at = self.outline_aim(b, self.units[u].position);
                if !self.send_astray(u, at, 0.0) {
                    self.go_inside(u, b);
                }
            }
        } else if stopped {
            for u in self.survivors(r).collect::<Vec<_>>() {
                self.go_inside(u, b);
            }
        }
    }

    /// Has the company at `r` leave off what it's doing and go inside the
    /// building at `b` for good, no longer anyone's to command, unless it
    /// has a home already
    /// ([construction#settlement-founded]).
    ///
    /// [construction#settlement-founded]: ../../../docs/spec/construction.toml
    pub(crate) fn settle_in(&mut self, r: usize, b: usize) {
        if self.organizations[r].housed.is_some() {
            return;
        }
        self.order_stop(r);
        let home = Housed {
            settling: true,
            ..Housed::out_of(self.buildings[b].id)
        };
        let organization = &mut self.organizations[r];
        (organization.housed, organization.uncommanded) = (Some(home), true);
        self.send_home(r, b);
    }

    /// The thing id of the building the company at `r` is going inside for
    /// good, if it is.
    pub fn settling_in(&self, r: usize) -> Option<u32> {
        let housed = self.organizations[r].housed.filter(|h| h.settling)?;
        Some(housed.home)
    }

    /// Has each company a save had going inside a building for good carry
    /// on, unless it's one of the building's own.
    pub(crate) fn resume_settling(&mut self, settling: &std::collections::HashMap<u32, u32>) {
        for r in 0..self.organizations.len() {
            let organization = &self.organizations[r];
            let home = settling.get(&organization.id);
            let b = home.and_then(|&home| self.building_by_id(home));
            if let Some(b) = b.filter(|_| organization.uncommanded) {
                self.settle_in(r, b);
            }
        }
    }

    /// Has each member of the company at `r` go inside the building at `b`
    /// as it reaches it, or stops short of it.
    fn walk_in(&mut self, r: usize, b: usize) {
        for u in self.survivors(r).collect::<Vec<_>>() {
            let gap = self.soft_gap(Target::Unit(u), Target::Building(b));
            let there = gap.is_none_or(|gap| gap <= EXACT_REACH);
            if there || self.units[u].astray.is_none() || !self.units[u].moving() {
                self.go_inside(u, b);
            }
        }
    }

    /// Takes the unit at `u` off the map and into the building at `b`,
    /// to its own place with the health it has. One that's lost its place
    /// mends the most wounded inside of its kind by its own health instead
    /// ([settlements#home-lost]), unless it's a settler's.
    ///
    /// [settlements#home-lost]: ../../../docs/spec/settlements.toml
    fn go_inside(&mut self, u: usize, b: usize) {
        let health = self.health_share(Target::Unit(u)).unwrap_or(1.0);
        let template = &self.buildings[b].template;
        let hangar = &self.buildings[b].airbase.hangar;
        let works = self.works(template, &self.units[u].template);
        let own = hangar.iter().position(|p| p.outside == Some(u));
        let worst = || self.most_wounded(template, hangar, works);
        let organization = &self.organizations[self.units[u].organization];
        let settling = organization.housed.is_some_and(|h| h.settling);
        if let Some(i) = own.or_else(worst).filter(|_| !settling) {
            let place = &mut self.buildings[b].airbase.hangar[i];
            let had = if own.is_some() { 0.0 } else { place.health };
            (place.outside, place.health) = (None, (had + health).min(1.0));
        }
        let unit = &mut self.units[u];
        unit.astray = None;
        unit.disband(self.time);
    }

    /// Takes the company at `r` off the map for want of a home.
    fn vanish(&mut self, r: usize) {
        let now = self.time;
        for &u in &self.organizations[r].units {
            self.units[u].disband(now);
        }
    }

    /// Has the building at `b`, as an enemy takes it, count all who lived
    /// there as dead, and those of them that are out no longer belong to it
    /// ([settlements#home-lost]).
    ///
    /// [settlements#home-lost]: ../../../docs/spec/settlements.toml
    pub(crate) fn turn_out(&mut self, b: usize) {
        if !self.houses_denizens(&self.buildings[b].template) {
            return;
        }
        for place in &mut self.buildings[b].airbase.hangar {
            (place.outside, place.health) = (None, 0.0);
        }
        let id = self.buildings[b].id;
        self.jobs.remove(&id);
        for r in self.out_of(id).collect::<Vec<_>>() {
            let organization = &mut self.organizations[r];
            organization.task.mending = None;
            organization.task.at_work = false;
            // Militia guard it no more, but come back to attack it.
            (organization.task.guard).take_if(|g| g.of == Some(Piece::Building(b)));
            if let Some(housed) = &mut organization.housed {
                (housed.belongs, housed.job) = (false, None);
            }
        }
    }

    /// Moves the denizens of the building at `b`, just upgraded from one of
    /// `was`, into the places it has now
    /// ([settlements#denizens-upgraded]).
    ///
    /// [settlements#denizens-upgraded]: ../../../docs/spec/settlements.toml
    pub(crate) fn move_denizens(&mut self, b: usize, was: &Id) {
        let template = self.buildings[b].template.clone();
        let mut places = self.hangar(&template, false);
        let old = std::mem::take(&mut self.buildings[b].airbase.hangar);
        let mut left = Vec::new();
        for denizen in old {
            let lives = denizen.outside.is_some() || denizen.health > 0.0;
            let empty = |p: &&mut crate::Berth| {
                p.template == denizen.template && p.home() && p.health <= 0.0
            };
            if !lives {
                continue;
            }
            match places.iter_mut().find(empty) {
                Some(place) => *place = denizen,
                // One that's out finds it has none once it's back.
                None if denizen.outside.is_none() => left.push(denizen),
                None => {}
            }
        }
        for denizen in left {
            let works = self.works(was, &denizen.template);
            if let Some(i) = self.most_wounded(&template, &places, works) {
                places[i].health = (places[i].health + denizen.health).min(1.0);
            }
        }
        self.buildings[b].airbase.hangar = places;
    }

    /// The place of the most wounded inside, of `places` in a building of
    /// `template`, of those that work there or of the rest.
    fn most_wounded(&self, template: &Id, places: &[crate::Berth], works: bool) -> Option<usize> {
        (places.iter().enumerate())
            .filter(|(_, p)| p.home() && self.works(template, &p.template) == works)
            .min_by(|(_, p), (_, q)| p.health.total_cmp(&q.health))
            .map(|(i, _)| i)
    }

    /// Has the companies out of the building at `b` go over to `owner` with
    /// it, to be given their work afresh ([settlements#home-lost]).
    ///
    /// [settlements#home-lost]: ../../../docs/spec/settlements.toml
    pub(crate) fn go_over(&mut self, b: usize, owner: u32) {
        let id = self.buildings[b].id;
        for r in self.out_of(id).collect::<Vec<_>>() {
            self.change_side(r, owner);
        }
        self.jobs.remove(&id);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use data::{Airfield, DenizenCompany, Id, Shape, WallPiece, WallPlace};
    use map::{Domain, Pathing};

    use crate::construction::tests::engineers;
    use crate::testing::*;
    use crate::{Piece, State, World, distance};

    pub(crate) const HALL: usize = 0;
    pub(crate) const MILL: usize = 1;

    /// Player 1's town on open ground: a hall at 40,40 where two guards and
    /// four workers live, who come out in twos, and a mill at 60,40. It has
    /// a wall with nothing standing at its two corners and two segments.
    pub(crate) fn town() -> World {
        let mut w = open_ground();
        let engineers = engineers();
        w.rules.economy = engineers.rules.economy.clone();
        let mut worker = member(1, [0.0, 0.0], 3.0);
        worker.template = "worker".into();
        worker.shape = Some(Shape::Circle { radius: 0.5 });
        let mut fighter = engineers.units[0].fighter.clone().unwrap();
        fighter.target = Shape::Circle { radius: 0.5 };
        fighter.soft = fighter.target;
        // As K2's workers have it, one repair for sites and all, by a
        // property of their company's.
        fighter.repairs.truncate(1);
        fighter.repairs[0].requires = vec!["worker".into()];
        fighter.repairs[0].targets = data::Targets {
            required: vec!["constructable".into()],
            excluded: vec!["enemy".into()],
        };
        worker.fighter = Some(fighter);
        let lone = organization(1, "worker", 0, worker.clone());
        w.rules.raisable.insert("worker".into(), lone);
        let kind = |kind: &str| data::Kind {
            properties: vec![kind.into()],
            flags: Vec::new(),
            soft: Shape::Circle { radius: 0.5 },
        };
        w.rules.kinds.insert("workers".into(), kind("worker"));
        w.rules.kinds.insert("worker".into(), kind("front"));
        w.rules.kinds.insert("guard".into(), kind("front"));
        let slots = vec![vec![[-1.0, 0.0], [1.0, 0.0]]];
        let layout = data::Layout {
            formations: vec![data::Formation {
                id: "line".into(),
                slots: slots.clone(),
                aggressive: false,
                organized: true,
                herding: false,
                effect: Default::default(),
                types: Vec::new(),
            }],
            default: 0,
            combat: None,
            retreat: None,
            primary: Some(0),
            locked: vec![true],
            required: vec![true],
            kinds: vec!["front".into()],
            names: Vec::new(),
            broken: Default::default(),
            broken_types: Vec::new(),
        };
        let mut company = organization(1, "workers", 0, worker.clone());
        company.members.push(worker);
        company.formations[0].offsets = slots.concat();
        (company.operational_range, company.control_range) = (Some(20.0), Some(14.0));
        let units = vec![Some("worker".into())];
        let blueprint = map::Blueprint::new(layout, units, company);
        w.rules.blueprints.insert("workers".into(), blueprint);
        let stock = ["guard", "guard", "worker", "worker", "worker", "worker"];
        let lives = |template: &str, works| DenizenCompany {
            template: template.into(),
            works,
            offensive: !works,
            defensive: false,
        };
        w.rules.airfields.insert(
            "hall".into(),
            Airfield {
                stock: stock.map(Id::from).to_vec(),
                companies: vec![lives("militia", false), lives("workers", true)],
                ..Default::default()
            },
        );
        for unit in ["guard", "worker"] {
            w.rules.resupply_rates.insert(unit.into(), 0.1);
        }
        let place = |piece, at, shape| WallPlace {
            piece,
            at,
            facing: [0.0, -1.0],
            shape,
        };
        let corner = Shape::Circle { radius: 1.0 };
        let segment = Shape::Rect {
            width: 6.0,
            height: 1.0,
        };
        let piece = |n| {
            [Some("tower".into()), Some("wall".into()), None::<Id>].map(|p| p.filter(|_| n > 0))
        };
        let level = |n: usize, centre: &str| data::SettlementLevel {
            centre: centre.into(),
            max_structures: 4,
            pieces: piece(n),
        };
        let plan = data::SettlementPlan {
            levels: vec![level(1, "hut"), level(1, "hall")],
            places: vec![
                place(WallPiece::Corner, [-5.0, -16.0], corner),
                place(WallPiece::Segment, [0.0, -16.0], segment),
                place(WallPiece::Corner, [5.0, -16.0], corner),
                place(WallPiece::Segment, [0.0, 16.0], segment),
            ],
            ..Default::default()
        };
        w.rules.zones.plans.insert("settlement".into(), plan);
        w.rules
            .zones
            .centres
            .insert("hall".into(), "settlement".into());
        for (template, shape) in [("tower", corner), ("wall", segment)] {
            let mut b = constructable(template, 0, [0.0, 0.0]);
            b.fighter.target = shape;
            b.fighter.soft = shape;
            let o = b.obstacle.as_mut().unwrap();
            (o.shape, o.soft) = (shape, shape);
            w.rules.zones.wall_pieces.insert(template.into());
            w.rules.wall_buildings.insert(template.into(), b);
        }
        let buildings = [
            constructable("hall", 50, [40.0, 40.0]),
            constructable("mill", 51, [60.0, 40.0]),
        ];
        let mut w = with_buildings(w, &buildings);
        w.settlements.push(map::Settlement {
            id: 60,
            template: "settlement".into(),
            owner: 1,
            centre: 50,
            structures: vec![51],
            walls: Vec::new(),
            layout: None,
        });
        w
    }

    /// The town with room for its wall.
    fn walled() -> World {
        let mut w = town();
        w.settlements[0].walls = vec![None; 4];
        w
    }

    fn constructable(template: &str, id: u32, at: [f32; 2]) -> map::Building {
        let mut b = building_of(template, id, 1, at);
        b.fighter.flags.push("constructable".into());
        b
    }

    /// The companies out.
    fn out(w: &World) -> Vec<usize> {
        (0..w.organizations.len())
            .filter(|&r| !w.destroyed(r))
            .collect()
    }

    fn places(w: &World) -> Vec<f32> {
        let hangar = &w.buildings[HALL].airbase.hangar;
        hangar.iter().map(|p| p.health).collect()
    }

    fn all_home(w: &World) -> bool {
        out(w).is_empty() && (w.buildings[HALL].airbase.hangar.iter()).all(|p| p.home())
    }

    /// The pieces at the wall's places, and whether each is a site.
    fn wall(w: &World) -> Vec<Option<bool>> {
        (0..4)
            .map(|p| Some(w.buildings[w.wall_there(0, p)?].constructing))
            .collect()
    }

    #[test]
    fn workers_come_out_mend_what_is_damaged_and_go_back_in() {
        // `settlements#one-company-per-second`, `settlements#jobs-shared`,
        // `settlements#company-goes-back`
        let mut w = town();
        run(&mut w, 3.0);
        assert!(out(&w).is_empty());
        w.buildings[MILL].health = 60.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        let r = out(&w)[0];
        let company = &w.organizations[r];
        assert!(company.uncommanded && company.owner == 1 && company.units.len() == 2);
        assert!(distance(w.units[company.units[0]].position, [40.0, 40.0]) < 12.0);
        assert!(!w.commands(1, r));
        // The rest follow a second later, on the same job.
        run_until(&mut w, 1.5, |w| out(w).len() == 2);
        run(&mut w, 1.5);
        assert_eq!(out(&w).len(), 2);
        let on = |r: usize| w.organizations[r].task.mending;
        assert_eq!([on(0), on(1)], [Some(Piece::Building(MILL)); 2]);
        run_until(&mut w, 60.0, |w| w.buildings[MILL].health >= 100.0);
        run_until(&mut w, 40.0, all_home);
        assert_eq!(places(&w), [1.0; 6]);
        run(&mut w, 3.0);
        assert!(out(&w).is_empty());
    }

    #[test]
    fn a_site_comes_before_repairs_and_the_hall_before_its_structures() {
        // `settlements#worker-jobs`
        let mut w = town();
        w.buildings[MILL].health = 60.0;
        w.buildings[HALL].health = 60.0;
        w.find_jobs(HALL);
        assert_eq!(w.first_job(HALL), Some(HALL));
        (w.buildings[MILL].constructing, w.buildings[MILL].health) = (true, 1.0);
        w.find_jobs(HALL);
        assert_eq!(w.first_job(HALL), Some(MILL));
    }

    #[test]
    fn a_building_in_no_settlement_is_never_mended_by_its_own_workers() {
        // `settlements#worker-jobs`
        let mut w = town();
        w.settlements.clear();
        w.buildings[HALL].health = 49.0;
        run(&mut w, 60.0);
        assert!(out(&w).is_empty());
        assert_eq!(w.buildings[HALL].health, 49.0);
        // Going up is still theirs to see to.
        w.buildings[HALL].constructing = true;
        assert_eq!(w.work_on(HALL, HALL), Some(super::Work::Raise));
    }

    #[test]
    fn a_short_side_or_a_siege_stops_repairs() {
        // `settlements#jobs-while-short`, `settlements#workers-under-siege`
        let mut w = walled();
        w.buildings[MILL].health = 60.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        w.buildings[HALL].besieged = Some(f32::INFINITY);
        run(&mut w, 1.1);
        assert!(w.organizations[0].task.mending.is_none());
        run_until(&mut w, 30.0, all_home);
        run(&mut w, 2.0);
        assert!(out(&w).is_empty());
        assert_eq!(wall(&w), [None; 4]);
    }

    #[test]
    fn one_who_dies_out_leaves_an_empty_place_and_the_other_goes_home() {
        // `settlements#dying-outside`, `settlements#changing-jobs`
        let mut w = town();
        w.rules.resupply_rates.clear();
        w.buildings[MILL].health = 10.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        let [a, b] = w.organizations[0].units[..] else {
            panic!("a company of two");
        };
        w.units[b].health *= 0.5;
        w.kill(a);
        run_until(&mut w, 30.0, |w| w.destroyed(0));
        let mut health = places(&w)[2..].to_vec();
        health.sort_by(f32::total_cmp);
        assert_eq!(health[..2], [0.0, 0.5]);
    }

    #[test]
    fn a_company_whose_home_is_gone_finishes_its_work_and_vanishes() {
        // `settlements#home-lost`
        let mut w = town();
        w.buildings[MILL].health = 80.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        w.settlements.clear();
        w.remove(HALL, State::Destroyed(w.time));
        run(&mut w, 2.0);
        assert_eq!(out(&w), [0]);
        run_until(&mut w, 60.0, |w| w.buildings[MILL].health >= 100.0);
        run(&mut w, 2.0);
        assert!(out(&w).is_empty());
    }

    #[test]
    fn a_company_whose_home_is_taken_attacks_it_until_its_its_sides_again() {
        // `settlements#home-lost`
        let mut w = town();
        w.rules.resupply_rates.clear();
        w.buildings[MILL].health = 60.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        w.change_hands(HALL, 2);
        assert_eq!(places(&w), [0.0; 6]);
        assert_eq!(w.organizations[0].owner, 1);
        run(&mut w, 2.0);
        assert!(!w.has_home(0));
        assert_eq!(w.organizations[0].task.mending, None);
        let after = w.organizations[0].order;
        assert!(!w.nothing_to_do(0), "{after:?}");
        // Going in, they mend those counted dead.
        w.order_stop(0);
        w.hand_over(HALL, 3);
        w.rules
            .airfields
            .get_mut(&Id::from("hall"))
            .unwrap()
            .companies[1]
            .works = true;
        run_until(&mut w, 30.0, |w| w.destroyed(0));
        assert_eq!(places(&w), [0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_company_goes_over_with_a_home_given_away() {
        // `settlements#home-lost`
        let mut w = town();
        w.buildings[MILL].health = 60.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        w.hand_over(HALL, 3);
        assert!(w.organizations[0].owner == 3 && w.has_home(0));
    }

    #[test]
    fn a_company_missing_someone_goes_home_even_once_loaded() {
        // `settlements#changing-jobs`
        let mut w = town();
        w.buildings[MILL].health = 10.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        // A save holds only the living.
        let lost = w.organizations[0].units.pop().unwrap();
        w.units[lost].left = Some(crate::Left::Disbanded(w.time));
        run(&mut w, 1.1);
        assert!(w.going_home(0));
    }

    #[test]
    fn a_company_with_a_home_never_loses_heart() {
        // `morale#home-companies-steady`
        let mut w = town();
        w.buildings[MILL].health = 10.0;
        run_until(&mut w, 1.5, |w| out(w).len() == 1);
        let at = w.units[w.organizations[0].units[0]].position;
        let mut foe = member(90, [at[0], at[1] + 4.0], 0.0);
        foe.fighter = Some(soldier(Vec::new()));
        let foe = w.add_new_organization(organization(91, "squad", 2, foe));
        engage(&mut w, 0, vec![Piece::Organization(foe)]);
        let company = &mut w.organizations[0];
        (company.morale, company.morale_max) = (0.5, 30.0);
        w.rules.morale_breakpoints.insert("workers".into(), 20.0);
        w.lose_morale(0, 5.0, false);
        assert_eq!(w.organizations[0].morale, 0.5);
        run(&mut w, 1.1);
        assert!(!w.organizations[0].routing());
        // Without one it breaks like any other.
        w.organizations[0].housed = None;
        engage(&mut w, 0, vec![Piece::Organization(foe)]);
        run(&mut w, 1.1);
        assert!(w.organizations[0].routing());
    }

    #[test]
    fn denizens_heal_one_worker_and_one_fighter_at_a_time_from_the_last_back() {
        // `settlements#denizens-heal`
        let mut w = town();
        let hangar = &mut w.buildings[HALL].airbase.hangar;
        for (place, health) in hangar.iter_mut().zip([0.0, 0.0, 0.0, 0.5, 0.5, 0.0]) {
            place.health = health;
        }
        run(&mut w, 1.0);
        let h = places(&w);
        assert!(h[1] > 0.09 && h[4] > 0.59, "{h:?}");
        assert_eq!([h[0], h[2], h[3], h[5]], [0.0, 0.0, 0.5, 0.0]);
    }

    #[test]
    fn walls_go_up_a_piece_a_company_and_bring_their_corners() {
        // `settlements#wall-job-limit`, `settlements#wall-corners`
        let mut w = walled();
        run_until(&mut w, 1.5, |w| wall(w).contains(&Some(true)));
        let sites = |w: &World| wall(w).iter().filter(|p| **p == Some(true)).count();
        assert_eq!(sites(&w), 1);
        w.tick();
        let up = wall(&w);
        assert_eq!((up[0], up[2]), (Some(false), Some(false)));
        run_until(&mut w, 200.0, |w| wall(w) == [Some(false); 4]);
        assert!(!(w.notices.iter()).any(|n| matches!(n, crate::Notice::Constructed { .. })));
        run_until(&mut w, 40.0, all_home);
        // A corner lost stays lost while its neighbours stand.
        let corner = w.wall_there(0, 0).unwrap();
        w.remove(corner, State::Sold(w.time));
        run(&mut w, 2.0);
        assert_eq!(wall(&w)[0], None);
        // With neither neighbour left, the other goes.
        w.buildings[HALL].besieged = Some(f32::INFINITY);
        for place in [1, 3] {
            let piece = w.wall_there(0, place).unwrap();
            w.remove(piece, State::Sold(w.time));
        }
        run(&mut w, 0.5);
        assert_eq!(wall(&w), [None; 4]);
    }

    #[test]
    fn a_first_level_gets_no_walls() {
        // `settlements#when-walls-stand`
        let mut w = walled();
        let plan = w
            .rules
            .zones
            .plans
            .get_mut(&Id::from("settlement"))
            .unwrap();
        plan.levels.remove(0);
        run(&mut w, 3.0);
        assert_eq!(wall(&w), [None; 4]);
        let plan = w
            .rules
            .zones
            .plans
            .get_mut(&Id::from("settlement"))
            .unwrap();
        plan.walled_at_first = true;
        run(&mut w, 1.5);
        assert!(wall(&w).contains(&Some(true)));
    }

    #[test]
    fn a_connected_wall_goes_up_and_falls_as_one() {
        // `settlements#connected-wall`
        let mut w = walled();
        let plan = w
            .rules
            .zones
            .plans
            .get_mut(&Id::from("settlement"))
            .unwrap();
        plan.connected = true;
        run_until(&mut w, 1.5, |w| wall(w) == [Some(true); 4]);
        run_until(&mut w, 100.0, |w| wall(w).contains(&Some(false)));
        assert_eq!(wall(&w), [Some(false); 4]);
        let piece = w.wall_there(0, 1).unwrap();
        w.buildings[piece].health = 30.0;
        w.share_ring_health(piece);
        let healths =
            |w: &World| -> Vec<f32> { (w.buildings[2..].iter()).map(|b| b.health).collect() };
        assert_eq!(healths(&w), [30.0; 4]);
        w.fall(piece, None);
        assert!(w.buildings[2..].iter().all(|b| b.gone()));
    }

    #[test]
    fn a_wall_that_heals_itself_goes_up_all_round_without_workers() {
        // `settlements#walls-without-workers`
        let mut w = walled();
        w.rules.airfields.clear();
        for template in ["settlement", "wall", "tower"] {
            w.rules.regrowths.insert(template.into(), 10.0);
        }
        run_until(&mut w, 1.5, |w| wall(w) == [Some(true); 4]);
        run(&mut w, 12.0);
        assert_eq!(wall(&w), [Some(false); 4]);
    }

    #[test]
    fn a_wall_place_something_stands_on_waits() {
        // `settlements#wall-order`
        let mut w = walled();
        w.pathing = Pathing::uniform(40, Domain::Land);
        let mut m = member(9, [40.0, 24.0], 0.0);
        m.shape = Some(Shape::Circle { radius: 0.5 });
        w.add_new_organization(organization(9, "squad", 2, m));
        assert_eq!(w.start_wall(0, HALL, 1), None);
        assert!(w.start_wall(0, HALL, 3).is_some());
    }
}
