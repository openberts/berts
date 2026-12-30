//! Minds: what an organization or a unit has been ordered to do and how far
//! it's got, laid out as `organization_mind`, `element_mind`, `mind_base`
//! and `command` in [`rmp.ksy`]. A plane's is in [`super::flight`].
//!
//! [`rmp.ksy`]: ../../../../docs/formats/rmp.ksy

use super::actor::Updatable;
use super::flight::AircraftMind;
use crate::{Cursor, Field, Result, Writer, record};

/// The Mind component of an organization, a unit or a plane.
#[derive(Debug, Clone, PartialEq)]
pub enum Mind {
    Organization(OrganizationMind),
    Element(ElementMind),
    Aircraft(AircraftMind),
}

/// A state's activity while it's the one the mind is in.
pub const ACTIVE: u32 = 2;

/// A facing that's none.
pub const NO_FACING: [f32; 2] = [0.0, -1.0];

/// The `mind_base` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct MindBase {
    pub updatable: Updatable,
    pub version: u32,
    pub denizen_jobs: u32,
    /// The building it came from or is to go into, by thing id; 0 for
    /// none.
    pub home: u32,
    /// Orders queued after the current one, first to be taken first.
    pub commands: Vec<Command>,
    pub attack_target: u32,
    /// The names of the states it's in.
    pub states: Vec<String>,
    /// The order it's carrying out, if it has one.
    pub command: Option<Command>,
}

/// A `command` of `rmp.ksy`: an order for an actor.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub version: u32,
    pub name: String,
    pub flags: u32,
    pub target: u32,
    pub template: String,
    pub position: [f32; 2],
    pub facing: [f32; 2],
    pub speed: f32,
    pub queued: u8,
    pub option: u8,
    pub formation: String,
    /// The layout's record as bytes, where flag 0x20 is set.
    pub layout: Option<Vec<u8>>,
    pub property: String,
}

impl Command {
    pub const TARGET: u32 = 0x1;
    pub const POSITION: u32 = 0x4;
    pub const FACING: u32 = 0x8;
    pub const SPEED: u32 = 0x10;
    pub const LAYOUT: u32 = 0x20;
    pub const FORMATION: u32 = 0x80;
    pub const OPTION: u32 = 0x200;
    const VERSION: u32 = 3;

    /// An order `name` with nothing set.
    pub fn new(name: &str) -> Command {
        Command {
            version: Self::VERSION,
            name: name.to_string(),
            flags: 0,
            target: 0,
            template: String::new(),
            position: [0.0; 2],
            facing: [0.0; 2],
            speed: 0.0,
            queued: 0,
            option: 0,
            formation: String::new(),
            layout: None,
            property: String::new(),
        }
    }

    /// Its target's thing id, where it counts.
    pub fn target(&self) -> Option<u32> {
        (self.flags & Self::TARGET != 0 && self.target != 0).then_some(self.target)
    }

    /// Its position, where it counts.
    pub fn position(&self) -> Option<[f32; 2]> {
        (self.flags & Self::POSITION != 0).then_some(self.position)
    }

    /// Its facing, where it counts.
    pub fn facing(&self) -> Option<[f32; 2]> {
        (self.flags & Self::FACING != 0).then_some(self.facing)
    }

    /// The speed it's to be carried out at, where it counts and isn't
    /// full speed.
    pub fn speed(&self) -> Option<f32> {
        (self.flags & Self::SPEED != 0 && self.speed > 0.0).then_some(self.speed)
    }

    /// Its formation's id, where it counts.
    pub fn formation(&self) -> Option<&str> {
        let set = self.flags & Self::FORMATION != 0;
        (set && !self.formation.is_empty()).then_some(&self.formation)
    }

    pub(super) fn parse(cur: &mut Cursor) -> Result<Self> {
        let v = Self::VERSION;
        cur.expect("command version", v)?;
        let name = cur.string()?;
        let flags = cur.u32()?;
        Ok(Command {
            version: v,
            name,
            flags,
            target: cur.u32()?,
            template: cur.string()?,
            position: cur.f32s()?,
            facing: cur.f32s()?,
            speed: cur.f32()?,
            queued: cur.u8()?,
            option: cur.u8()?,
            formation: cur.string()?,
            layout: cur.optional(flags & Self::LAYOUT != 0, |cur| {
                let start = cur.pos();
                super::flight::Layout::parse(cur)?;
                Ok(cur.since(start).to_vec())
            })?,
            property: cur.string()?,
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        let v = self.version;
        w.u32(v);
        w.string(&self.name)?;
        w.u32(self.flags);
        w.u32(self.target);
        w.string(&self.template)?;
        w.f32s(&self.position);
        w.f32s(&self.facing);
        w.f32(self.speed);
        w.u8(self.queued);
        w.u8(self.option);
        w.string(&self.formation)?;
        let layout = self.layout.as_deref();
        let has_layout = self.flags & Self::LAYOUT != 0;
        w.optional(has_layout, "command's layout", layout, Writer::bytes)?;
        w.string(&self.property)
    }
}

/// A mind's state with no orders, in the newest version, `updatable`
/// unscheduled.
impl Default for MindBase {
    fn default() -> MindBase {
        MindBase {
            updatable: Updatable { version: 1, id: -1 },
            version: Self::VERSION,
            denizen_jobs: 0,
            home: 0,
            commands: Vec::new(),
            attack_target: 0,
            states: Vec::new(),
            command: None,
        }
    }
}

impl MindBase {
    const VERSION: u32 = 3;

    pub(super) fn parse(cur: &mut Cursor) -> Result<Self> {
        let updatable = Updatable::parse(cur)?;
        let v = Self::VERSION;
        cur.expect("mind version", v)?;
        Ok(MindBase {
            updatable,
            version: v,
            denizen_jobs: cur.u32()?,
            home: cur.u32()?,
            commands: cur.list(Command::parse)?,
            attack_target: cur.u32()?,
            states: cur.strings()?,
            command: cur.flagged("mind's command flag", Command::parse)?,
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        let v = self.version;
        self.updatable.write(w)?;
        w.u32(v);
        w.u32(self.denizen_jobs);
        w.u32(self.home);
        w.list("commands", &self.commands, |w, c| c.write(w))?;
        w.u32(self.attack_target);
        w.strings("states", &self.states)?;
        w.flagged(self.command.as_ref(), |w, c| c.write(w))
    }
}

/// A `path` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct MovePath {
    /// Its points, its end first and the next last.
    pub points: Vec<PathPoint>,
    /// The index of the point it's heading for; -1 for none.
    pub current: i32,
}

impl Default for MovePath {
    fn default() -> Self {
        MovePath {
            points: Vec::new(),
            current: -1,
        }
    }
}

impl Field for MovePath {
    fn parse(cur: &mut Cursor) -> Result<Self> {
        cur.expect("path version", 0)?;
        Ok(MovePath {
            points: Field::parse(cur)?,
            current: cur.i32()?,
        })
    }
    fn write(&self, w: &mut Writer) -> Result<()> {
        w.u32(0);
        self.points.write(w)?;
        w.i32(self.current);
        Ok(())
    }
}

record! {
    /// A `path_point` of `rmp.ksy`.
    #[derive(Copy)]
    PathPoint {
        at: [f32; 2],
        /// The way along the leg that ends here, a unit vector.
        heading: [f32; 2],
        /// [`PathPoint::PLANNED`], or another kind.
        kind: u32,
        /// How many times the unit has failed to reach it.
        failures: u32,
        unused: u32,
        /// On a copy of a leader's route, the leader's point this one was
        /// made from; on a route of its own, the point itself.
        source: [f32; 2],
    }
}

impl PathPoint {
    /// The kind of a point of a planned route.
    pub const PLANNED: u32 = 1;

    /// A point of a planned route at `at`, made from `source`, ending a
    /// leg along `heading`.
    pub fn new(at: [f32; 2], heading: [f32; 2], source: [f32; 2]) -> PathPoint {
        PathPoint {
            at,
            heading,
            kind: PathPoint::PLANNED,
            failures: 0,
            unused: 0,
            source,
        }
    }
}

record! {
    /// A unit's `move_blocked`: the last thing that blocked its move.
    #[derive(Copy)]
    Blocked {
        kind: u32,
        blocker: u32,
        tile: [i32; 2],
        direction: [f32; 2],
    }
}

impl Default for Blocked {
    fn default() -> Self {
        Blocked {
            kind: 0,
            blocker: 0,
            tile: [0, 0],
            direction: NO_FACING,
        }
    }
}

record! {
    /// An `element_mind_rest` of `rmp.ksy`: a unit's states. Each
    /// `*_activity` is [`ACTIVE`] for the state it's in.
    ElementMindRest(v) {
        aggressiveness: u32,
        sleep_activity: u32,
        sleep_next_pack_check: f32,
        move_activity: u32,
        move_target: u32,
        move_destination: [f32; 2],
        move_facing: [f32; 2],
        move_speed: f32,
        move_plans: u32,
        move_stage: u32,
        move_closeness: u32,
        move_planned_destination: [f32; 2],
        move_turn_lead: f32,
        move_last_sidestep: f32 where v >= 12,
        move_path: MovePath,
        move_blocked: Blocked,
        move_kept_up: f32,
        kill_activity: u32,
        kill_target: u32,
        engage_activity: u32,
        engage_target: u32,
        engage_old: u32,
        engage_unused: u32,
        engage_retarget: u8,
        repair_activity: u32,
        repair_approaching: u8,
        repair_target: u32,
        repair_raze: u8,
        join_activity: u32,
        join_target: u32,
        reattach_activity: u32,
        engage_after: f32,
        bombard_activity: u32,
        bombard_target: u32,
        bombard_location: [f32; 2],
        bombard_target_name: String,
        unpack_activity: u32,
        unpack_location: [f32; 2],
        unpack_facing: [f32; 2] where v >= 13,
        unload_next: f32 where v >= 11,
        deploy_location: [f32; 2] where v >= 11,
        deploy_blocked: u32 where v >= 11,
        deploy_target: u32 where v >= 11,
        unload_activity: u32 where v >= 14,
        deploy_activity: u32 where v >= 14,
    }
}

record! {
    /// An `organization_mind_rest` of `rmp.ksy`: an organization's states.
    /// Each `*_activity` is [`ACTIVE`] for the state it's in.
    OrganizationMindRest(v) {
        actors: Vec<u32>,
        sleep_activity: u32,
        sleep_placing: u8,
        sleep_placings: u32,
        sleep_on_leader: u8,
        rampage_activity: u32,
        rampage_gathering: u8,
        move_activity: u32,
        move_target: u32,
        move_destination: [f32; 2],
        move_facing: [f32; 2],
        move_speed: f32,
        move_plans: u32,
        move_requested_destination: [f32; 2],
        move_path: MovePath,
        move_formation: i32,
        kill_activity: u32,
        kill_target: u32,
        bombard_activity: u32,
        bombard_target: u32,
        bombard_target_name: String,
        bombard_location: [f32; 2],
        siege_activity: u32,
        siege_target: u32,
        siege_city: u32,
        chasing_activity: u32,
        chasing_target: u32,
        construct_activity: u32,
        construct_approaching: u8,
        construct_template: String,
        construct_location: [f32; 2],
        construct_value: i32,
        construct_facing: [f32; 2] where v >= 20,
        repair_activity: u32,
        repair_approaching: u8,
        repair_target: u32,
        repair_raze: u8,
        guard_activity: u32,
        guard_doing: u32,
        guard_sent_back: u8,
        guard_target: u32,
        guard_location: [f32; 2],
        guard_facing: [f32; 2],
        regroup_activity: u32,
        reform_activity: u32,
        reform_started: f32,
        engage_activity: u32,
        engage_targets: Vec<[u32; 2]>,
        engage_siege_city: u32 where v >= 18,
        engage_all_fighting: u8 where v >= 19,
        engage_old: u8,
        retreat_activity: u32,
        retreat_location: [f32; 2],
        retreat_started: f32,
        rout_activity: u32,
        rout_old: [u8; 8],
        rout_started: f32,
        explore_activity: u32,
        explore_around: [f32; 2],
        explore_heading: [f32; 2],
        explore_heading_score: f32 where v >= 17,
        explore_heading_known: u32 where v >= 17,
        explore_kind: u32 where v >= 17,
        join_activity: u32,
        join_target: u32,
        join_arrived: u8,
        join_portal: u8,
        join_through: Vec<u32>,
        exhausted_activity: u32,
        unpack_activity: u32,
        unpack_location: [f32; 2],
        unpack_facing: [f32; 2] where v >= 21,
        unpack_tries: u32,
        pack_activity: u32,
    }
}

/// An `element_mind` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementMind {
    pub version: u32,
    pub base: MindBase,
    pub rest: ElementMindRest,
}

/// An `organization_mind` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct OrganizationMind {
    pub version: u32,
    pub base: MindBase,
    pub facing: [f32; 2],
    pub rest: OrganizationMindRest,
}

impl ElementMind {
    const MAX_VERSION: u32 = 14;

    fn parse(cur: &mut Cursor) -> Result<Self> {
        let v = cur.version("element mind", 10..=Self::MAX_VERSION)?;
        Ok(ElementMind {
            version: v,
            base: MindBase::parse(cur)?,
            rest: ElementMindRest::parse(cur, v)?,
        })
    }

    fn write(&self, w: &mut Writer) -> Result<()> {
        let v = self.version;
        w.u32(v);
        self.base.write(w)?;
        self.rest.write(w, v)
    }
}

/// The mind of a unit with no orders, resting, in the newest version.
impl Default for ElementMind {
    fn default() -> ElementMind {
        let v = Self::MAX_VERSION;
        let mut rest = ElementMindRest::empty(v);
        rest.aggressiveness = 1;
        rest.sleep_activity = ACTIVE;
        rest.move_facing = NO_FACING;
        rest.move_blocked = Blocked::default();
        rest.engage_unused = 3;
        rest.unpack_facing = Some(NO_FACING);
        let base = MindBase {
            states: vec!["uai_sleep".into()],
            ..MindBase::default()
        };
        ElementMind {
            version: v,
            base,
            rest,
        }
    }
}

/// The mind of an organization with no orders, in the newest version.
impl Default for OrganizationMind {
    fn default() -> OrganizationMind {
        let v = Self::MAX_VERSION;
        let mut rest = OrganizationMindRest::empty(v);
        rest.move_facing = NO_FACING;
        rest.construct_value = -1;
        rest.construct_facing = Some(NO_FACING);
        rest.guard_facing = NO_FACING;
        rest.explore_around = NO_FACING;
        rest.explore_heading = NO_FACING;
        rest.explore_heading_score = Some(-10000.0);
        rest.explore_kind = Some(1);
        rest.unpack_facing = Some(NO_FACING);
        OrganizationMind {
            version: v,
            base: MindBase::default(),
            facing: [0.0, 0.0],
            rest,
        }
    }
}

impl OrganizationMind {
    const MAX_VERSION: u32 = 21;

    fn parse(cur: &mut Cursor) -> Result<Self> {
        let v = cur.version("organization mind", 16..=Self::MAX_VERSION)?;
        Ok(OrganizationMind {
            version: v,
            base: MindBase::parse(cur)?,
            facing: cur.f32s()?,
            rest: OrganizationMindRest::parse(cur, v)?,
        })
    }

    fn write(&self, w: &mut Writer) -> Result<()> {
        let v = self.version;
        w.u32(v);
        self.base.write(w)?;
        w.f32s(&self.facing);
        self.rest.write(w, v)
    }
}

impl Mind {
    /// Reads the mind of an organization (`organization` true) or a unit.
    pub(super) fn parse(cur: &mut Cursor, organization: bool) -> Result<Self> {
        Ok(match organization {
            true => Mind::Organization(OrganizationMind::parse(cur)?),
            false => Mind::Element(ElementMind::parse(cur)?),
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        match self {
            Mind::Organization(m) => m.write(w),
            Mind::Element(m) => m.write(w),
            Mind::Aircraft(m) => m.write(w),
        }
    }

    pub fn base(&self) -> &MindBase {
        match self {
            Mind::Organization(m) => &m.base,
            Mind::Element(m) => &m.base,
            Mind::Aircraft(m) => &m.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut MindBase {
        match self {
            Mind::Organization(m) => &mut m.base,
            Mind::Element(m) => &mut m.base,
            Mind::Aircraft(m) => &mut m.base,
        }
    }

    pub(super) fn updatable(&self) -> Updatable {
        self.base().updatable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(mind: &Mind, organization: bool) {
        let mut w = Writer::default();
        mind.write(&mut w).unwrap();
        let bytes = w.buf;
        let mut cur = Cursor::new(&bytes);
        assert_eq!(&Mind::parse(&mut cur, organization).unwrap(), mind);
        assert!(cur.at_end());
    }

    fn queued() -> Vec<Command> {
        let mut layout = Command::new("commission");
        layout.flags = Command::LAYOUT;
        let mut w = Writer::default();
        w.string("layout_id").unwrap();
        w.u32(0);
        w.string("layout_id").unwrap();
        w.strings("slots", &["a".into(), String::new()]).unwrap();
        layout.layout = Some(w.buf);
        vec![layout, Command::new("move")]
    }

    #[test]
    fn minds_of_every_version_write_back_as_read() {
        for v in 16..=OrganizationMind::MAX_VERSION {
            let base = MindBase {
                commands: queued(),
                ..Default::default()
            };
            let mind = OrganizationMind {
                version: v,
                base,
                facing: [0.0, 1.0],
                rest: OrganizationMindRest::empty(v),
            };
            round_trip(&Mind::Organization(mind), true);
        }
        for v in 10..=ElementMind::MAX_VERSION {
            let mind = ElementMind {
                version: v,
                base: MindBase::default(),
                rest: ElementMindRest::empty(v),
            };
            round_trip(&Mind::Element(mind), false);
        }
    }

    #[test]
    fn a_new_mind_rests_and_writes_back_as_read() {
        let unit = ElementMind::default();
        assert_eq!(unit.base.states, ["uai_sleep"]);
        assert_eq!(unit.rest.sleep_activity, ACTIVE);
        round_trip(&Mind::Element(unit), false);
        round_trip(&Mind::Organization(OrganizationMind::default()), true);
    }

    #[test]
    fn a_mind_missing_a_field_its_version_has_is_not_written() {
        let mut mind = OrganizationMind::default();
        mind.rest.unpack_facing = None;
        let mut w = Writer::default();
        assert!(Mind::Organization(mind).write(&mut w).is_err());
    }
}
