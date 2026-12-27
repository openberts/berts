//! Props: what neither fights nor moves but stands in play, such as the
//! sight-givers and objective markers campaigns place and make.

use tgdata::Id;

use crate::World;

#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// Its object's id, which triggers name it by.
    pub id: u32,
    pub template: Id,
    /// `None` for one that can't be owned.
    pub owner: Option<u32>,
    pub position: [f32; 2],
    pub facing: [f32; 2],
    /// The game time it was destroyed, which leaves remains of one with
    /// health of its own.
    pub died: Option<f32>,
    /// Taken off the map, which leaves nothing.
    pub gone: bool,
    /// For one that marks where some building has to stand, the ground it
    /// takes and what's on it.
    pub marker: Option<tgmap::Marker>,
}

impl Prop {
    pub(crate) fn placed(prop: &tgmap::Prop) -> Prop {
        Prop {
            marker: prop.marker.clone(),
            id: prop.id,
            template: prop.template.clone(),
            owner: prop.owner,
            position: prop.position,
            facing: prop.facing,
            died: None,
            gone: false,
        }
    }

    /// Still in the world, if only as remains.
    pub fn there(&self) -> bool {
        !self.gone
    }

    /// Under a building that stands on it, so not drawn
    /// ([settlements#marker-in-use]).
    ///
    /// [settlements#marker-in-use]: ../../../docs/spec/settlements.toml
    pub fn covered(&self) -> bool {
        self.marker.as_ref().is_some_and(|m| m.under.is_some())
    }

    /// In play: neither destroyed nor taken off the map.
    pub fn standing(&self) -> bool {
        !self.gone && self.died.is_none()
    }
}

impl World {
    /// Destroys the prop at `p` as if killed: one with no health of its
    /// own goes at once, one with health lies as remains. Whether it was
    /// standing.
    pub(crate) fn destroy_prop(&mut self, p: usize) -> bool {
        if !self.props[p].standing() {
            return false;
        }
        if self.props[p].marker.is_some() {
            return self.remove_prop(p);
        }
        let template = &self.props[p].template;
        let health = self.rules.props.get(template).and_then(|t| t.health);
        let now = self.time;
        let prop = &mut self.props[p];
        match health {
            Some(_) => prop.died = Some(now),
            None => prop.gone = true,
        }
        true
    }

    /// Takes the prop at `p` off the map, and any building standing on it
    /// ([settlements#marker-removed]). Whether it was there.
    ///
    /// [settlements#marker-removed]: ../../../docs/spec/settlements.toml
    pub(crate) fn remove_prop(&mut self, p: usize) -> bool {
        if self.props[p].standing() {
            self.lift_marker(p);
        }
        let under = self.props[p].marker.as_mut().and_then(|m| m.under.take());
        let prop = &mut self.props[p];
        let there = prop.there();
        prop.gone = true;
        let building = under.and_then(|id| self.buildings.iter().position(|b| b.id == id));
        if let Some(b) = building.filter(|&b| self.building_on_map(b)) {
            self.remove(b, crate::State::Sold(self.time));
        }
        there
    }
}

crate::hash::digest!(Prop {
    id,
    template,
    owner,
    position,
    facing,
    died,
    gone,
    marker,
});

crate::hash::digest!(tgmap::Marker { under } skip {
    // As the map has it.
    obstacle,
});
