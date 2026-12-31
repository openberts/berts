//! Settlements and the wall pieces in them, the `settlement` and `wall` of
//! `rmp.ksy`.

use super::actor::Updatable;
use super::organization::Damage;
use super::{ReadAs, Thing};
use crate::{Cursor, Error, Field, Result, Writer, record};

record! {
    /// The Wall component, the `wall` of `rmp.ksy`.
    Wall(v) {
        @version("wall", 1..=1),
        updatable: Updatable,
        settlement: u32,
    }
}

/// The Settlement component, the `settlement` of `rmp.ksy`.
#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub version: u32,
    pub updatable: Updatable,
    pub level: u32,
    /// Its centre, then its structures, then its wall pieces in the order
    /// of their places.
    pub parts: Vec<Thing>,
    /// How many of `parts` are structures.
    pub structures: usize,
    /// For each wall place, what the record holds before its piece: 0
    /// where there's none.
    pub walls: Vec<u32>,
    pub walls_changed: f32,
    pub damage: Damage,
    pub layout: Option<SettlementLayout>,
    /// The wall place its workers start from, and which way round they go.
    pub workers: (u32, u8),
}

/// The layout a [`Settlement`] places its structures by.
#[derive(Debug, Clone, PartialEq)]
pub struct SettlementLayout {
    pub id: String,
    /// The next place in it to try.
    pub next: u32,
}

impl Settlement {
    pub const MAX_VERSION: u32 = 8;

    pub fn centre(&self) -> Option<&Thing> {
        self.parts.first()
    }

    pub fn structures(&self) -> &[Thing] {
        self.parts.get(1..1 + self.structures).unwrap_or(&[])
    }

    /// The piece at each wall place, if there's one.
    pub fn wall_pieces(&self) -> impl Iterator<Item = Option<&Thing>> {
        let mut pieces = self.parts.iter().skip(1 + self.structures);
        (self.walls.iter()).map(move |&w| (w != 0).then(|| pieces.next()).flatten())
    }

    /// Empties the wall places whose pieces `keep` doesn't pick, given
    /// each place's index and piece.
    pub fn retain_walls(&mut self, mut keep: impl FnMut(usize, &Thing) -> bool) {
        let mut at = 1 + self.structures;
        for (place, held) in self.walls.iter_mut().enumerate() {
            if *held == 0 || at >= self.parts.len() {
                continue;
            }
            if keep(place, &self.parts[at]) {
                at += 1;
            } else {
                self.parts.remove(at);
                *held = 0;
            }
        }
    }

    /// Reads a settlement `depth` records down.
    pub(super) fn parse_nested(cur: &mut Cursor, depth: u32) -> Result<Self> {
        let v = cur.version("settlement", 8..=Self::MAX_VERSION)?;
        let updatable = Updatable::parse(cur)?;
        let level = cur.u32()?;
        let mut parts = vec![Thing::parse_member(cur, depth + 1)?];
        let structures = cur.u32()? as usize;
        for _ in 0..structures {
            parts.push(Thing::parse_member(cur, depth + 1)?);
        }
        let mut walls = Vec::new();
        for _ in 0..cur.u32()? {
            let held = cur.u32()?;
            if held != 0 {
                parts.push(Thing::parse_member(cur, depth + 1)?);
            }
            walls.push(held);
        }
        Ok(Settlement {
            version: v,
            updatable,
            level,
            parts,
            structures,
            walls,
            walls_changed: cur.f32()?,
            damage: Damage::parse(cur)?,
            layout: match cur.u8()? {
                0 => None,
                _ => Some(SettlementLayout {
                    id: cur.string()?,
                    next: cur.u32()?,
                }),
            },
            workers: (cur.u32()?, cur.u8()?),
        })
    }

    pub(super) fn write(&self, w: &mut Writer) -> Result<()> {
        let held = self.walls.iter().filter(|&&held| held != 0).count();
        if self.parts.len() != 1 + self.structures + held {
            return Err(Error::Unwritable(format!(
                "settlement of {} parts with {} structures and {held} wall pieces",
                self.parts.len(),
                self.structures
            )));
        }
        w.u32(self.version);
        self.updatable.write(w)?;
        w.u32(self.level);
        let mut parts = self.parts.iter();
        let mut part = |w: &mut Writer| match parts.next() {
            Some(t) => t.write(w, ReadAs::Member),
            None => Ok(()),
        };
        part(w)?;
        w.count("structures", self.structures)?;
        for _ in 0..self.structures {
            part(w)?;
        }
        w.count("wall places", self.walls.len())?;
        for &held in &self.walls {
            w.u32(held);
            if held != 0 {
                part(w)?;
            }
        }
        w.f32(self.walls_changed);
        self.damage.write(w)?;
        w.u8(self.layout.is_some().into());
        if let Some(l) = &self.layout {
            w.string(&l.id)?;
            w.u32(l.next);
        }
        let (place, way) = self.workers;
        w.u32(place);
        w.u8(way);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;
    use crate::map::{Actor, Component, Detail, Head, Placement, State, Trailer};

    fn world() -> Context {
        Context::world(28, false)
    }

    fn part(id: u32) -> Thing {
        Thing {
            head: Head {
                template: "part".into(),
                class: 3,
                id,
                name: String::new(),
                created: 0.0,
                position: [0.0; 3],
                facing: [0.0; 3],
                flags: 0,
            },
            placement: Placement {
                scale: 1.0,
                variation: 0,
                actor: 0,
                seen_by: 0,
                remembered: Vec::new(),
            },
            detail: Detail::Actor(Actor {
                version: 15,
                kingdom: 1,
                states: 0,
                template_components: 1 << 12,
                components: 1 << 12,
                state: State::Decoded {
                    components: vec![Component::Wall(Wall {
                        settlement: 9,
                        ..Wall::empty(1)
                    })],
                    trailer: Box::new(Trailer::empty(15)),
                },
            }),
        }
    }

    fn settlement() -> Settlement {
        Settlement {
            version: 8,
            updatable: Updatable { version: 1, id: 7 },
            level: 1,
            parts: [1, 2, 3, 4].map(part).into(),
            structures: 1,
            walls: vec![1, 0, 1],
            walls_changed: 2.0,
            damage: Damage {
                attacker: 0,
                credited: 0,
                name: String::new(),
                amount: 0.0,
                time: 0.0,
                use_kind: 0,
                cause: 0,
            },
            layout: Some(SettlementLayout {
                id: "ring".into(),
                next: 3,
            }),
            workers: (2, 1),
        }
    }

    fn written(s: &Settlement) -> Result<Vec<u8>> {
        let mut w = Writer::new_in(world());
        s.write(&mut w)?;
        Ok(w.buf)
    }

    #[test]
    fn reads_back_as_written() {
        let mapped = Settlement {
            layout: None,
            ..settlement()
        };
        for s in [settlement(), mapped] {
            let data = written(&s).unwrap();
            let mut cur = Cursor::new_in(&data, world());
            assert_eq!(Settlement::parse_nested(&mut cur, 0).unwrap(), s);
            assert!(cur.at_end());
        }
    }

    #[test]
    fn tells_its_parts_apart_and_loses_wall_pieces() {
        let mut s = settlement();
        let ids = |s: &Settlement| {
            let walls: Vec<_> = s.wall_pieces().map(|p| p.map(|p| p.head.id)).collect();
            (
                s.centre().unwrap().head.id,
                s.structures()[0].head.id,
                walls,
            )
        };
        assert_eq!(ids(&s), (1, 2, vec![Some(3), None, Some(4)]));
        s.retain_walls(|place, _| place != 0);
        assert_eq!(ids(&s), (1, 2, vec![None, None, Some(4)]));
        assert!(written(&s).is_ok());
        s.parts.pop();
        assert!(written(&s).is_err(), "a place's piece missing");
    }
}
