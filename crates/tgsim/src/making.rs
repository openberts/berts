//! Things the map's triggers make in play, and the names they give them.

use tgdata::{Id, Shape};
use tgmap::Domain;
use tgmap::pathing::CELL_SIZE;
use tgmap::triggers::{Parameter, Value};

use crate::summons::{FACING, rings};
use crate::{Notice, Prop, World};

/// How many rings round the place a clear spot is looked for in, a half
/// tile apart.
const RINGS: u32 = 8;

/// How many rings round where a transport brings a regiment its banner
/// may stand in instead, a world unit apart.
pub(crate) const BANNER_RINGS: u32 = 4;

impl World {
    /// Makes `template` for the side `owner` at the clear spot nearest
    /// `at`, giving it `name` unless that's empty. Whether anything was
    /// made: nothing is for a name something in the world bears already.
    pub(crate) fn make_named(
        &mut self,
        template: &Id,
        owner: u32,
        at: [f32; 2],
        name: &str,
    ) -> bool {
        if !name.is_empty() && self.name_taken(name) {
            return false;
        }
        let id = match self.make(template, owner, at) {
            Some(id) => id,
            None => {
                log::debug!("triggers can't make {template} at {at:?}");
                return false;
            }
        };
        if !name.is_empty() {
            self.triggers.names.push((name.to_string(), id));
        }
        true
    }

    /// Makes `template` at the clear spot nearest `at`, returning its id.
    fn make(&mut self, template: &Id, owner: u32, at: [f32; 2]) -> Option<u32> {
        self.sides.player(owner)?;
        if let Some(kind) = self.rules.props.get(template).copied() {
            let to = self.made_spot(at, Some(kind.shape), Domain::Land)?;
            let to = self.stood_at(template, to);
            let ground = crate::delivery::spot(to, FACING, Some(kind.shape));
            if kind.blocks
                && !(self.stays(to, kind.shape, Domain::Land)
                    && self.zones_admit(owner, template, &ground))
            {
                return None;
            }
            let marker = (self.rules.zones.marks(template)).then(|| tgmap::Marker {
                obstacle: kind.blocks.then_some(ground),
                under: None,
            });
            if let Some(o) = marker.as_ref().and_then(|m| m.obstacle.clone()) {
                self.pathing.block(&o);
                self.put_over_units(&o);
                self.scenery.push(o);
            }
            let id = self.take_ids(1);
            self.props.push(Prop {
                id,
                template: template.clone(),
                owner: kind.ownable.then_some(owner),
                position: to,
                facing: FACING,
                died: None,
                gone: false,
                marker,
            });
            return Some(id);
        }
        let Some(organization) = self.rules.raisable.get(template) else {
            let building = self.rules.made_buildings.get(template)?.clone();
            return self.make_building(building, owner, at);
        };
        let mut organization = organization.clone();
        organization.owner = owner;
        let r = match organization.lone() {
            // Its own shape is tested whether it blocks or not.
            true => {
                let member = &organization.members[0];
                let (shape, domain) = self.made_body(&member.template);
                let to = self.made_spot(at, shape.or(member.shape), domain)?;
                organization.place(to, FACING);
                self.add_new_organization(organization)
            }
            false => {
                let shape = self.rules.organization_shapes.get(template).copied();
                let to = self.made_spot(at, shape, Domain::Land)?;
                self.summon_regiment(organization, to, FACING)?
            }
        };
        self.score_raised(r);
        Some(self.organizations[r].id)
    }

    /// Puts `building` up for `owner` at the clear spot nearest `at`,
    /// standing and finished, returning its id.
    fn make_building(
        &mut self,
        mut building: tgmap::Building,
        owner: u32,
        at: [f32; 2],
    ) -> Option<u32> {
        // A free marker blocks, so there's never a clear spot on one
        // ([settlements#trigger-made-building]).
        //
        // [settlements#trigger-made-building]: ../../../docs/spec/settlements.toml
        if (self.rules.zones.required).contains_key(&building.template) {
            return None;
        }
        let (shape, domain) = self.made_body(&building.template);
        let shape = shape.or(building.obstacle.as_ref().map(|o| o.shape));
        let to = self.made_spot(at, shape, domain)?;
        let to = self.stood_at(&building.template, to);
        let blocks = building.obstacle.as_ref().map(|o| o.shape);
        let stays = |shape| {
            let ground = crate::delivery::spot(to, FACING, Some(shape));
            self.stays(to, shape, domain) && self.zones_admit(owner, &building.template, &ground)
        };
        if blocks.is_some_and(|shape| !stays(shape)) {
            return None;
        }
        (building.id, building.owner) = (self.take_ids(1), owner);
        self.set_down(&mut building, to, FACING);
        self.add_buildings(std::slice::from_ref(&building));
        Some(building.id)
    }

    /// Whether something static that blocks with `shape` can stay at `to`,
    /// where it was found room: the spot's looked at again with the room
    /// buildings keep round them, so one set down beside a building is
    /// dropped rather than moved on.
    fn stays(&self, to: [f32; 2], shape: Shape, domain: Domain) -> bool {
        let padded = shape.padded(self.rules.building_padding);
        let room = crate::delivery::spot(to, FACING, Some(padded));
        (self.pathing).room_for(&room, domain, &self.blocking())
    }

    /// The shape a thing of `template` needs room for where it's made,
    /// whether or not it blocks, and the ground it stands on.
    pub(crate) fn made_body(&self, template: &Id) -> (Option<Shape>, Domain) {
        let body = self.rules.bodies.get(template);
        let domain = match body.is_some_and(|b| b.water) {
            true => Domain::Naval,
            false => Domain::Land,
        };
        (body.map(|b| b.shape), domain)
    }

    /// The first clear spot for something of `shape` at or round `at`,
    /// facing the default way, as it's made facing wherever it is.
    fn made_spot(&self, at: [f32; 2], shape: Option<Shape>, domain: Domain) -> Option<[f32; 2]> {
        let spots = rings(at, FACING, CELL_SIZE / 2.0, RINGS);
        self.first_clear_on(spots, FACING, shape, domain, &self.blocking())
    }

    /// Whether something still in the world bears `name`, of any kind: the
    /// map's areas, cameras and sides too ([triggers#create-failures]).
    ///
    /// [triggers#create-failures]: ../../../docs/spec/triggers.toml
    pub(crate) fn name_taken(&self, name: &str) -> bool {
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        self.triggers.areas.iter().any(|a| same(&a.name))
            || self.triggers.cameras.iter().any(|c| same(&c.name))
            || self.sides.players.iter().any(|p| same(&p.name))
            || (self.triggers.names.iter())
                .any(|(n, id)| same(n) && self.found_by_id(*id).is_some())
    }

    /// Whether `organization`, which a transport brings to bear `name`,
    /// can't appear for that being taken, its side told if so. A single
    /// thing takes no name, so none stops it
    /// ([deliveries#trigger-delivery-name]).
    ///
    /// [deliveries#trigger-delivery-name]: ../../../docs/spec/deliveries.toml
    pub(crate) fn refused_its_name(
        &mut self,
        player: u32,
        organization: &tgmap::Organization,
        name: &str,
    ) -> bool {
        let template = &organization.template;
        let single = matches!(&organization.members[..], [m] if m.template == *template);
        if name.is_empty() || single || !self.name_taken(name) {
            return false;
        }
        log::debug!("{template} can't appear as {name}, which something else is called");
        let template = template.clone();
        self.notices.push(Notice::NotCreated { player, template });
        true
    }

    /// Where the banner of `organization`, which a transport of `player`'s
    /// brings to `at`, stands as it appears facing `facing`: there, or
    /// the nearest open spot, each ring looked round starting the way
    /// `first` points; none, with the side told, where none is open.
    pub(crate) fn banner_spot(
        &mut self,
        player: u32,
        organization: &tgmap::Organization,
        at: [f32; 2],
        facing: [f32; 2],
        first: [f32; 2],
    ) -> Option<[f32; 2]> {
        let leader = organization.primary.unwrap_or(0);
        let shape = organization.members.get(leader)?.shape;
        let spots = rings(at, first, 1.0, BANNER_RINGS);
        let stand = self.first_clear(spots, facing, shape, &self.blocking());
        if stand.is_none() {
            let template = organization.template.clone();
            log::debug!("{template} can't appear at {at:?}, with no open spot near");
            self.notices.push(Notice::NotCreated { player, template });
        }
        stand
    }

    /// Gives the regiment at `r`, just put on the map by a transport,
    /// `name`, unless that's empty or it's a single thing.
    pub(crate) fn name_delivered(&mut self, r: usize, name: String) {
        if !name.is_empty() && !self.lone(r) {
            let id = self.organizations[r].id;
            self.triggers.names.push((name, id));
        }
    }
}

/// The templates `triggers`' creating effects name, which a match needs
/// to be able to make.
pub fn made_templates(triggers: &tgmap::Triggers) -> impl Iterator<Item = Id> + '_ {
    let creating = |e: &&tgmap::triggers::Element| {
        use crate::triggers::elements::Effect as E;
        matches!(
            E::parse(&e.name),
            Some(
                E::ActorCreateNamed
                    | E::UnitCreateNamed
                    | E::OrganizationCreateNamed
                    | E::BuildingCreateNamed
            )
        )
    };
    (triggers.triggers.iter())
        .flat_map(|t| &t.effects)
        .filter(creating)
        .filter_map(|e| made_template(e.parameters.first()))
}

/// The template a creating effect's parameter names, whichever kind of
/// template the effect offers.
pub(crate) fn made_template(p: Option<&Parameter>) -> Option<Id> {
    match p.map(|p| (p.source.as_str(), &p.value))? {
        (
            "mi_actor_data_named"
            | "mi_transported_actor_data"
            | "mi_unit_data"
            | "mi_organization_data",
            Value::String(n),
        ) if !n.is_empty() => Some(Id::from(n.as_str())),
        _ => None,
    }
}

/// The map position a parameter gives.
pub(crate) fn location(p: Option<&Parameter>) -> Option<[f32; 2]> {
    match p.map(|p| (p.source.as_str(), &p.value))? {
        ("mi_location", Value::Location([x, y, _])) => Some([*x, *y]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use tgdata::{Id, Shape};
    use tgmap::{Domain, Tile};

    use crate::testing::*;

    /// A lone thing of `template` that player 1 can have made, standing on
    /// water if it `floats`, two tiles across.
    fn raisable(w: &mut crate::World, template: &str, floats: bool) {
        let mut m = member(0, [0.0, 0.0], 1.0);
        m.template = template.into();
        w.rules
            .raisable
            .insert(template.into(), organization(0, template, 0, m));
        let body = crate::Body {
            shape: Shape::Circle { radius: 1.0 },
            water: floats,
            ethereal: false,
        };
        w.rules.bodies.insert(template.into(), body);
    }

    #[test]
    fn what_floats_is_made_on_water_and_anything_needs_room_for_its_shape() {
        let mut w = battle(&[1, 2], vec![soldier(vec![]), soldier(vec![])], at_war());
        for y in 0..w.pathing.side as i32 {
            for x in 0..4 {
                w.pathing.set(Tile::new(x, y), Domain::Naval);
            }
        }
        raisable(&mut w, "boat", true);
        raisable(&mut w, "ghost", false);
        // Aimed at land just off the water, the boat goes onto the water.
        assert!(w.make_named(&Id::from("boat"), 1, [8.5, 20.0], "Boat"));
        let boat = w.units.last().unwrap();
        assert!(boat.position[0] < 8.0, "{:?}", boat.position);
        assert_eq!(boat.domain, Domain::Naval);
        // Made beside a unit, something that doesn't block still needs
        // room for its shape.
        w.units[0].shape = Some(Shape::Circle { radius: 0.5 });
        let [x, y] = w.units[0].position;
        let at = [x + 1.2, y];
        assert!(w.make_named(&Id::from("ghost"), 1, at, ""));
        assert_ne!(w.units.last().unwrap().position, at);
    }

    #[test]
    fn a_blocking_prop_set_down_too_near_something_is_dropped() {
        let mut w = battle(&[1, 2], vec![soldier(vec![]), soldier(vec![])], at_war());
        w.units[0].shape = Some(Shape::Circle { radius: 0.5 });
        let marker = |blocks| tgmap::PropTemplate {
            ownable: false,
            health: Some(500.0),
            shape: Shape::Circle { radius: 0.5 },
            blocks,
        };
        w.rules.props.insert("compass".into(), marker(true));
        w.rules.props.insert("flag".into(), marker(false));
        let [x, y] = w.units[0].position;
        // Room for its own shape, but not for the room kept round it.
        let at = [x + 2.5, y];
        assert!(!w.make_named(&Id::from("compass"), 1, at, "Compass"));
        assert!(w.props.is_empty());
        assert!(!w.name_taken("Compass"));
        // What doesn't block stays where it's found room.
        assert!(w.make_named(&Id::from("flag"), 1, at, "Flag"));
        assert_eq!(w.props[0].position, at);
        // A tile-locked one is looked at again where it stands, here just
        // clear.
        w.rules.tile_locked.insert("compass".into());
        assert!(w.make_named(&Id::from("compass"), 1, [x + 2.6, y], ""));
        assert_eq!(w.props[1].position, [x + 3.0, y]);
    }

    #[test]
    fn a_name_the_maps_areas_cameras_or_sides_bear_is_taken() {
        // `triggers#create-failures`
        let mut w = battle(&[1, 2], vec![soldier(vec![]), soldier(vec![])], at_war());
        assert!(!w.name_taken("Beach") && !w.name_taken("kingdom_0"));
        w.triggers.areas = [tgmap::Area {
            id: 90,
            name: "beach".into(),
            position: [10.0, 10.0],
            facing: [0.0, 1.0],
            outline: tgmap::AreaShape::Circle,
            radius: 5.0,
        }]
        .into();
        w.triggers.cameras = [tgmap::Camera {
            id: 91,
            name: "Overlook".into(),
            position: [0.0; 3],
            facing: [0.0, 1.0, 0.0],
            zoom: 1.0,
        }]
        .into();
        w.sides.players[0].name = "kingdom_0".into();
        for name in ["Beach", "overlook", "Kingdom_0"] {
            assert!(w.name_taken(name), "{name}");
        }
        assert!(!w.name_taken(""));
    }
}
