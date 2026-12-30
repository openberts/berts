//! The Organization and Element components, laid out as `organization` and
//! `element` in [`rmp.ksy`].
//!
//! [`rmp.ksy`]: ../../../../docs/formats/rmp.ksy

use super::actor::Updatable;
use super::{ReadAs, Thing};
use crate::{Cursor, Error, Field, Result, Writer};

/// The Organization component, the `organization` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct Organization {
    pub updatable: Updatable,
    pub version: u32,
    pub layout: String,
    pub slots: Vec<String>,
    /// The `member` of each filled position, in position order.
    pub members: Vec<Thing>,
    pub positions: Vec<Position>,
    pub leader: i32,
    pub morale: f32,
    pub formation: i32,
    pub desired_formation: i32,
    pub fighting: Fighting,
    pub level: f32,
    pub time: f32,
    pub position: [f32; 2],
    pub hq: Option<u32>,
    pub transport: Option<u32>,
}

/// An `organization_position`, less its member, with its entry in each of
/// the per-position lists that follow it: `position_templates`,
/// `slot_positions` and `replenished`.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub index: i32,
    pub template: String,
    pub offset: [f32; 2],
    pub replenished: f32,
}

/// The organization's fields from `efficiency` to `damage`.
#[derive(Debug, Clone, PartialEq)]
pub struct Fighting {
    pub efficiency: f32,
    pub formation_aggressive: u8,
    pub aggressive: u8,
    pub damage: Damage,
}

/// A `damage` of `rmp.ksy`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Damage {
    pub attacker: u32,
    pub credited: u32,
    pub name: String,
    pub amount: f32,
    pub time: f32,
    pub use_kind: u32,
    pub cause: u32,
}

/// The Element component, the `element` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementState {
    pub version: u32,
    pub updatable: Updatable,
    pub damages: Vec<Damage>,
}

impl Organization {
    const MAX_VERSION: u32 = 10;

    #[cfg(test)]
    pub(super) fn parse(cur: &mut Cursor) -> Result<Self> {
        Organization::parse_nested(cur, 0)
    }

    /// Reads an organization `depth` records down.
    pub(super) fn parse_nested(cur: &mut Cursor, depth: u32) -> Result<Self> {
        let updatable = Updatable::parse(cur)?;
        let v = cur.version("organization", 8..=Self::MAX_VERSION)?;
        cur.expect("organization layout version", 0)?;
        let layout = cur.string()?;
        let slots = cur.strings()?;
        let n = cur.u32()?;
        let mut positions = Vec::new();
        let mut members = Vec::new();
        for _ in 0..n {
            let index = cur.i32()?;
            if index >= 0 {
                members.push(Thing::parse_member(cur, depth + 1)?);
            }
            positions.push(Position {
                index,
                template: String::new(),
                offset: [0.0; 2],
                replenished: 0.0,
            });
        }
        for p in &mut positions {
            p.template = cur.string()?;
        }
        let leader = cur.i32()?;
        let morale = cur.f32()?;
        let formation = cur.i32()?;
        let desired_formation = cur.i32()?;
        for p in &mut positions {
            p.offset = cur.f32s()?;
        }
        for p in &mut positions {
            p.replenished = cur.f32()?;
        }
        let fighting = Fighting {
            efficiency: cur.f32()?,
            formation_aggressive: cur.u8()?,
            aggressive: cur.u8()?,
            damage: Damage::parse(cur)?,
        };
        let level = cur.f32()?;
        let time = cur.f32()?;
        let position = cur.f32s()?;
        let hq = cur.optional(v >= 9, Cursor::u32)?;
        let transport = cur.optional(v >= 10, Cursor::u32)?;
        Ok(Organization {
            updatable,
            version: v,
            layout,
            slots,
            members,
            positions,
            leader,
            morale,
            formation,
            desired_formation,
            fighting,
            level,
            time,
            position,
            hq,
            transport,
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        let v = self.version;
        let filled = self.positions.iter().filter(|p| p.index >= 0).count();
        if filled != self.members.len() {
            return Err(Error::Unwritable(format!(
                "{} members for {filled} filled positions",
                self.members.len()
            )));
        }
        self.updatable.write(w)?;
        w.u32(v);
        w.u32(0);
        w.string(&self.layout)?;
        w.strings("slots", &self.slots)?;
        w.count("positions", self.positions.len())?;
        let mut members = self.members.iter();
        for p in &self.positions {
            w.i32(p.index);
            if p.index >= 0 {
                members.next().unwrap().write(w, ReadAs::Member)?;
            }
        }
        for p in &self.positions {
            w.string(&p.template)?;
        }
        w.i32(self.leader);
        w.f32(self.morale);
        w.i32(self.formation);
        w.i32(self.desired_formation);
        for p in &self.positions {
            w.f32s(&p.offset);
        }
        for p in &self.positions {
            w.f32(p.replenished);
        }
        let fighting = &self.fighting;
        w.f32(fighting.efficiency);
        w.u8(fighting.formation_aggressive);
        w.u8(fighting.aggressive);
        fighting.damage.write(w)?;
        w.f32(self.level);
        w.f32(self.time);
        w.f32s(&self.position);
        for (from, what, value) in [(9, "hq", self.hq), (10, "transport", self.transport)] {
            w.optional(v >= from, what, value, Writer::u32)?;
        }
        Ok(())
    }
}

impl Damage {
    pub(super) fn parse(cur: &mut Cursor) -> Result<Self> {
        Ok(Damage {
            attacker: cur.u32()?,
            credited: cur.u32()?,
            name: cur.string()?,
            amount: cur.f32()?,
            time: cur.f32()?,
            use_kind: cur.u32()?,
            cause: cur.u32()?,
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        w.u32(self.attacker);
        w.u32(self.credited);
        w.string(&self.name)?;
        w.f32(self.amount);
        w.f32(self.time);
        w.u32(self.use_kind);
        w.u32(self.cause);
        Ok(())
    }
}

impl ElementState {
    pub(super) fn parse(cur: &mut Cursor) -> Result<Self> {
        Ok(ElementState {
            version: cur.version("element", 3..=3)?,
            updatable: Updatable::parse(cur)?,
            damages: cur.list(Damage::parse)?,
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        w.u32(self.version);
        self.updatable.write(w)?;
        w.list("damages", &self.damages, |w, d| d.write(w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn damage() -> Damage {
        Damage {
            attacker: 1,
            credited: 2,
            name: "dmg_bullet".into(),
            amount: 3.0,
            time: 4.0,
            use_kind: 1,
            cause: 4,
        }
    }

    fn empty(version: u32) -> Organization {
        Organization {
            updatable: Updatable { version: 1, id: 7 },
            version,
            layout: "herd_ambient_small".into(),
            slots: vec!["sheep_ewe".into()],
            members: Vec::new(),
            positions: vec![Position {
                index: -1,
                template: String::new(),
                offset: [1.5, -2.0],
                replenished: 0.0,
            }],
            leader: -1,
            morale: 1.0,
            formation: 0,
            desired_formation: 1,
            fighting: Fighting {
                efficiency: 1.0,
                formation_aggressive: 0,
                aggressive: 1,
                damage: damage(),
            },
            level: 1.0,
            time: 0.0,
            position: [10.0, 20.0],
            hq: (version >= 9).then_some(0),
            transport: (version >= 10).then_some(0),
        }
    }

    #[test]
    fn round_trips_each_version() {
        for version in 8..=Organization::MAX_VERSION {
            let org = empty(version);
            let mut w = Writer::default();
            org.write(&mut w).unwrap();
            let mut cur = Cursor::new(&w.buf);
            assert_eq!(Organization::parse(&mut cur).unwrap(), org);
            assert!(cur.at_end(), "version {version}");
        }
        let mut wrong = empty(8);
        wrong.hq = Some(3);
        assert!(wrong.write(&mut Writer::default()).is_err(), "no hq in v8");
    }

    #[test]
    fn round_trips_elements() {
        let element = ElementState {
            version: 3,
            updatable: Updatable { version: 1, id: 9 },
            damages: vec![damage()],
        };
        let mut w = Writer::default();
        element.write(&mut w).unwrap();
        let mut cur = Cursor::new(&w.buf);
        assert_eq!(ElementState::parse(&mut cur).unwrap(), element);
        assert!(cur.at_end());
    }
}
