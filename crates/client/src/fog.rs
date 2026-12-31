//! The fog of war as the person playing sees it: the ground darkened where
//! their side doesn't see, other sides' things hidden there, and buildings
//! once seen left as they were last seen until seen again.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use data::Id;
use render::fog::FogGrid;
use render::screen::{Blocks, Standing};
use render::shade::Shade;
use render::space::{map_point, world};
use render::{GroundFog, MapObject};
use sim::{Seen, World};

use crate::views::{BuildingView, UnitView};
use crate::{Loaded, Local, Sim};

/// How bright ground explored but not seen now looks, of its full
/// brightness.
const EXPLORED_LIGHT: f32 = 0.5;
/// How bright ground never seen looks.
const UNEXPLORED_LIGHT: f32 = 0.0;
/// How long the shade takes to follow a change of sight, in real seconds.
const FADE_SECONDS: f32 = 0.5;
/// How near a darker tile, in tiles, ground has that tile's shade outright.
const TOUCHING: f32 = 0.1;
/// The square of how far, in tiles, a darker tile's shade reaches.
const REACH_SQUARED: f32 = 0.9;

/// How bright ground looks under the fog, of its full brightness.
pub fn brightness(seen: Seen) -> f32 {
    match seen {
        Seen::Visible => 1.0,
        Seen::Explored => EXPLORED_LIGHT,
        Seen::Unexplored => UNEXPLORED_LIGHT,
    }
}

/// How a building shows to the person playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// As it is.
    Shown,
    /// As it was last seen.
    Remembered,
    Hidden,
}

/// What the person playing sees of the match, taken afresh each step.
#[derive(Resource, Default)]
pub struct Fog {
    /// Whether the cheat has lifted the fog from the screen.
    pub lifted: bool,
    /// How each tile stands, row-major from the south-west corner; empty
    /// while nothing's hidden.
    tiles: Vec<Seen>,
    side: usize,
    /// Whether each of the sim's units shows.
    units: Vec<bool>,
    /// How each of the sim's buildings shows.
    buildings: Vec<Look>,
    /// Which buildings the person's side has a picture of.
    known: Vec<bool>,
    /// Each building's health and most health when last seen, for those
    /// seen since the start.
    healths: Vec<Option<(f32, f32)>>,
    /// Each building's owner when last seen, for those the person has a
    /// picture of.
    owners: Vec<Option<u32>>,
    /// What each building was when last seen, as an upgrade changes it, for
    /// those the person has a picture of.
    templates: Vec<Option<Id>>,
    /// When, in game seconds, each building was last seen, for those seen
    /// since the start.
    seen_at: Vec<Option<f32>>,
    /// The ground each building covers, kept here as one that's gone has
    /// none while its picture still stands there.
    footprints: Vec<Option<map::Obstacle>>,
    /// The step and lifting it was taken for.
    taken: Option<(u64, bool)>,
    /// Whether it was taken afresh this frame.
    fresh: bool,
    shades: Shades,
}

/// How brightly the ground shows, which follows how its tiles stand
/// ([fog](../../../docs/spec/fog.toml#shade-fade)).
#[derive(Default)]
struct Shades {
    /// How the tiles stood when last followed; empty while nothing's hidden.
    tiles: Vec<Seen>,
    /// Where the points shaded are; none while nothing's hidden.
    grid: Option<FogGrid>,
    /// The share of its brightness each of the grid's points shows.
    shown: Vec<f32>,
    /// What each point showed when its patch's fade began.
    from: Vec<f32>,
    /// What each point is to show once its patch's fade ends.
    to: Vec<f32>,
    /// How long each patch's fade has run, for those fading.
    fades: HashMap<[usize; 2], f32>,
    /// Whether any changed this frame.
    changed: bool,
}

impl Shades {
    /// Moves the fades on by `seconds`, and starts those of the patches
    /// where `tiles`, `side` to a side, now stand differently. The patches
    /// are the map's `blocks`.
    fn follow(&mut self, tiles: &[Seen], side: usize, blocks: &Blocks, seconds: f32) {
        self.changed = false;
        if tiles.is_empty() {
            if self.grid.is_some() {
                *self = Shades {
                    changed: true,
                    ..default()
                };
            }
            return;
        }
        let grid = FogGrid::new(side as f32 * tgck::map::CELL_SIZE, blocks.size());
        // Tiles along a patch's side.
        let across = ((blocks.size() / tgck::map::CELL_SIZE) as usize).max(1);
        if self.grid != Some(grid) {
            let mut shown = vec![0.0; grid.side() * grid.side()];
            for patch in (0..grid.across()).flat_map(|y| (0..grid.across()).map(move |x| [x, y])) {
                soften(tiles, side, &grid, across, patch, &mut shown);
            }
            *self = Shades {
                tiles: tiles.to_vec(),
                grid: Some(grid),
                from: shown.clone(),
                to: shown.clone(),
                shown,
                fades: HashMap::new(),
                changed: true,
            };
            return;
        }
        let on_screen = |[x, y]: [usize; 2]| {
            let middle = [x, y].map(|b| (b as f32 + 0.5) * blocks.size());
            blocks.standing(world(middle[0], middle[1], 0.0)) == Standing::InView
        };
        let Shades {
            tiles: before,
            shown,
            from,
            to,
            fades,
            changed,
            ..
        } = self;
        fades.retain(|&patch, ran| {
            *ran += seconds;
            let share = match on_screen(patch) {
                true => (*ran / FADE_SECONDS).min(1.0),
                false => 1.0,
            };
            for (i, _) in grid.within(patch) {
                shown[i] = from[i].lerp(to[i], share);
            }
            *changed = true;
            share < 1.0
        });
        // A tile's softening reaches the patches it touches.
        let mut turned = HashSet::new();
        for (i, (before, &now)) in before.iter_mut().zip(tiles).enumerate() {
            if *before != now {
                *before = now;
                let touched = |t: usize| {
                    t.saturating_sub(1) / across..=((t + 1) / across).min(grid.across() - 1)
                };
                for y in touched(i / side) {
                    turned.extend(touched(i % side).map(|x| [x, y]));
                }
            }
        }
        for patch in turned {
            soften(tiles, side, &grid, across, patch, to);
            if on_screen(patch) {
                for (i, _) in grid.within(patch) {
                    from[i] = shown[i];
                }
                fades.insert(patch, 0.0);
            } else {
                for (i, _) in grid.within(patch) {
                    shown[i] = to[i];
                }
                fades.remove(&patch);
                *changed = true;
            }
        }
    }
}

/// Works out the shade of each point of the patch at `patch`, `across` of
/// `tiles` a side, into its place in `shades`.
fn soften(
    tiles: &[Seen],
    side: usize,
    grid: &FogGrid,
    across: usize,
    patch: [usize; 2],
    shades: &mut [f32],
) {
    for (i, share) in grid.within(patch) {
        let [x, y] = [0, 1].map(|a| (patch[a] as f32 + share[a]) * across as f32);
        shades[i] = softened(tiles, side, [x, y]);
    }
}

/// How brightly the ground shows at `at`, counted in tiles, with the edges
/// of darker tiles softened into it
/// ([fog](../../../docs/spec/fog.toml#shade-edges)).
fn softened(tiles: &[Seen], side: usize, at: [f32; 2]) -> f32 {
    let [x, y] = at.map(|v| v.floor() as isize);
    let [across, up] = at.map(f32::fract);
    let light = |x: isize, y: isize| {
        let on = |v: isize| (0..side as isize).contains(&v);
        // Beyond the map is as if never seen.
        match on(x) && on(y) {
            true => brightness(tiles[y as usize * side + x as usize]),
            false => UNEXPLORED_LIGHT,
        }
    };
    let mut shade = light(x, y);
    // In the order the spec has them take their share: `fog#shade-edges-order`.
    for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
        let darker = light(x + dx, y + dy);
        if darker >= shade {
            continue;
        }
        // To the middle of the side they share, or the corner.
        let [to_x, to_y] = [dx, dy].map(|d| (d + 1) as f32 / 2.0);
        let distance = (across - to_x).hypot(up - to_y);
        if distance < TOUCHING {
            shade = darker;
        } else if distance * distance < REACH_SQUARED {
            shade = (shade - (1.0 - distance) * (1.0 - darker)).max(darker);
        }
    }
    shade
}

impl Fog {
    /// The fog where every tile stands as `seen` and the first building
    /// shows as `look`.
    #[cfg(test)]
    pub(crate) fn of(seen: Seen, look: Look) -> Fog {
        Fog {
            tiles: vec![seen],
            side: 1,
            buildings: vec![look],
            ..default()
        }
    }

    /// How the tile under `at` stands, all visible while nothing's hidden.
    pub fn at(&self, at: [f32; 2]) -> Seen {
        if self.tiles.is_empty() {
            return Seen::Visible;
        }
        let index = map::Tile::at(at).index(self.side);
        index.map_or(Seen::Unexplored, |i| self.tiles[i])
    }

    pub fn shows_unit(&self, u: usize) -> bool {
        self.units.get(u).copied().unwrap_or(true)
    }

    /// Whether any member of an organization shows.
    pub fn shows_organization(&self, sim: &World, r: usize) -> bool {
        sim.organizations[r]
            .units
            .iter()
            .any(|&u| self.shows_unit(u))
    }

    pub fn building(&self, b: usize) -> Look {
        self.buildings.get(b).copied().unwrap_or(Look::Shown)
    }

    /// The health and most health the building at `b` had when last seen,
    /// if it's been seen and isn't now.
    pub fn remembered_health(&self, b: usize) -> Option<(f32, f32)> {
        match self.building(b) {
            Look::Shown => None,
            _ => self.healths.get(b).copied().flatten(),
        }
    }

    /// When, in game seconds, the building at `b` was last seen, if it's
    /// been seen since the start.
    pub fn last_seen(&self, b: usize) -> Option<f32> {
        self.seen_at.get(b).copied().flatten()
    }

    /// Who the person knows the building at `b` as owned by: its owner
    /// when last seen while it's out of sight, if it's been seen.
    pub fn owner(&self, sim: &World, b: usize) -> Option<u32> {
        match self.building(b) {
            Look::Remembered => self.owners.get(b).copied().flatten(),
            _ => Some(sim.buildings[b].owner),
        }
    }

    /// What the person knows the building at `b` to be: what it was when
    /// last seen while it's out of sight, if it's been seen.
    pub fn template<'a>(&'a self, sim: &'a World, b: usize) -> &'a Id {
        let seen = match self.building(b) {
            Look::Remembered => self.templates.get(b).and_then(Option::as_ref),
            _ => None,
        };
        seen.unwrap_or(&sim.buildings[b].template)
    }

    /// The building at `point` that shows only as it was last seen, if a
    /// click can land on it, whether or not it still stands
    /// ([selection#click-visible-or-remembered]).
    ///
    /// [selection#click-visible-or-remembered]: ../../../docs/spec/selection.toml
    pub fn remembered_at(&self, sim: &World, point: [f32; 2]) -> Option<usize> {
        (self.footprints.iter().enumerate())
            .filter(|(_, ground)| ground.as_ref().is_some_and(|g| g.distance(point) == 0.0))
            .map(|(b, _)| b)
            .find(|&b| self.remembers(sim, b))
    }

    /// Whether the building at `b` shows only as it was last seen, and a
    /// click can land on it.
    pub fn remembers(&self, sim: &World, b: usize) -> bool {
        self.building(b) == Look::Remembered && sim.buildings[b].fighter.targetable
    }

    /// How brightly the ground shows at each of the fog's points, 255 for
    /// as it is.
    fn light(&self) -> impl Iterator<Item = u8> + '_ {
        self.shades.shown.iter().map(|&s| (s * 255.0 + 0.5) as u8)
    }

    /// How brightly a thing standing at `at` shows, 255 for as it is: as
    /// the ground does at the point nearest it
    /// ([fog](../../../docs/spec/fog.toml#shade-points)).
    pub fn shade(&self, at: [f32; 2]) -> u8 {
        self.shades.grid.map_or(255, |grid| {
            (self.shades.shown[grid.nearest(at)] * 255.0 + 0.5) as u8
        })
    }

    /// How each tile stands, row-major from the south-west corner, and
    /// how many tiles a side; none while nothing's hidden.
    pub fn tiles(&self) -> (&[Seen], usize) {
        (&self.tiles, self.side)
    }

    /// Whether the person sees what `owner` has standing on `ground`,
    /// `player` being their side if they have one.
    pub fn shows_standing(
        &self,
        sim: &World,
        player: Option<u32>,
        owner: u32,
        ground: &map::Obstacle,
    ) -> bool {
        self.tiles.is_empty() || player.is_none_or(|p| sim.sees_standing(p, owner, ground))
    }

    /// Whether the view was taken afresh this frame.
    pub fn fresh(&self) -> bool {
        self.fresh
    }

    /// Whether what's shaded by it is to be shaded again this frame.
    fn reshaded(&self) -> bool {
        self.fresh || self.shades.changed
    }

    /// The fog at the start of a match, where only the Explored setting
    /// gives every side a picture of the `revealed` templates' buildings.
    fn new(sim: &sim::World, revealed: &HashSet<Id>) -> Fog {
        let explored = sim.fog.setting == data::FogSetting::Explored;
        let known: Vec<bool> = (sim.buildings.iter())
            .map(|b| explored && revealed.contains(&b.template))
            .collect();
        // What's known from the start is known as the map has it.
        let owners = (sim.buildings.iter().zip(&known))
            .map(|(b, &known)| known.then_some(b.owner))
            .collect();
        let templates = (sim.buildings.iter().zip(&known))
            .map(|(b, &known)| known.then(|| b.template.clone()))
            .collect();
        Fog {
            known,
            owners,
            templates,
            ..default()
        }
    }
}

/// Starts the fog for a match.
pub fn setup(mut commands: Commands, loaded: Res<Loaded>, sim: Res<Sim>) {
    commands.insert_resource(Fog::new(&sim.0, &loaded.game.revealed()));
}

/// Takes the person's view afresh once a step, and as the cheat lifts or
/// lays the fog.
pub fn look(mut fog: ResMut<Fog>, sim: Res<Sim>, local: Res<Local>) {
    let sim = &sim.0;
    fog.fresh = fog.taken != Some((sim.steps, fog.lifted));
    if !fog.fresh {
        return;
    }
    fog.taken = Some((sim.steps, fog.lifted));
    let fog = &mut *fog;
    fog.footprints.resize(sim.buildings.len(), None);
    for (kept, b) in fog.footprints.iter_mut().zip(&sim.buildings) {
        if kept.is_none() {
            kept.clone_from(&b.obstacle);
        }
    }
    let player = local.0.filter(|_| !fog.lifted);
    let hidden = player.filter(|_| sim.fog.setting != data::FogSetting::None);
    let Some(p) = hidden else {
        fog.tiles.clear();
        fog.units.clear();
        fog.buildings.clear();
        return;
    };
    fog.tiles = sim.view(p);
    fog.side = (fog.tiles.len() as f64).sqrt() as usize;
    fog.units = sim.sees_units(p);
    fog.known.resize(sim.buildings.len(), false);
    fog.healths.resize(sim.buildings.len(), None);
    fog.owners.resize(sim.buildings.len(), None);
    fog.templates.resize(sim.buildings.len(), None);
    fog.seen_at.resize(sim.buildings.len(), None);
    fog.buildings = (0..sim.buildings.len())
        .map(|b| {
            if sim.sees_building(p, b) {
                // No picture's kept of the dead or gone.
                let standing = !sim.buildings[b].gone();
                // An upgrade changes the ground it covers.
                let ground = &sim.buildings[b].obstacle;
                if ground.is_some() && fog.footprints[b] != *ground {
                    fog.footprints[b].clone_from(ground);
                }
                fog.known[b] = standing;
                let health = (sim.buildings[b].health, sim.building_max_health(b));
                fog.healths[b] = Some(health);
                fog.owners[b] = Some(sim.buildings[b].owner);
                fog.templates[b] = Some(sim.buildings[b].template.clone());
                fog.seen_at[b] = Some(sim.time);
                return Look::Shown;
            }
            // The side's own picture, such as a saved game gives back.
            if let Some(picture) = sim.buildings[b].pictured.get(&p) {
                fog.known[b] = true;
                fog.healths[b] = Some((picture.health, picture.max_health));
                fog.owners[b] = Some(picture.owner);
                fog.templates[b] = Some(picture.template.clone());
            }
            // A picture outlasts its building's remains, until it's seen gone.
            match fog.known[b] && sim.building_seen(p, b) != Seen::Unexplored {
                true => Look::Remembered,
                false => Look::Hidden,
            }
        })
        .collect();
}

/// Has the shades follow how the ground now stands, in real time whatever
/// the match's speed.
pub fn fade(mut fog: ResMut<Fog>, blocks: Option<Res<Blocks>>, time: Res<Time<Real>>) {
    let Some(blocks) = blocks else {
        return;
    };
    let fog = &mut *fog;
    (fog.shades).follow(&fog.tiles, fog.side, &blocks, time.delta_secs());
}

/// Draws the ground, and what's laid on it, darkened where the person's
/// side doesn't see.
pub fn shade_ground(
    fog: Res<Fog>,
    ground: Option<Res<GroundFog>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(ground) = ground.filter(|_| fog.reshaded()) else {
        return;
    };
    let Some(mut image) = images.get_mut(&ground.image) else {
        return;
    };
    let texels = image.size().element_product() as usize;
    let light = match fog.shades.shown.is_empty() {
        true => vec![255; texels],
        false => fog.light().collect(),
    };
    debug_assert_eq!(light.len(), texels, "one texel a point");
    image.data = Some(light);
}

/// What's drawn for the person rather than as something there, which the
/// fog never dims: flares, and previews of what's being placed.
#[derive(Component)]
pub struct Undimmed;

/// What [`dim_things`] dims.
type Dims = (
    Or<(With<MapObject>, With<crate::views::PackingView>)>,
    Without<Undimmed>,
    Without<render::objects::Marker>,
);

/// Dims each thing whole, as the ground is where it stands
/// ([fog](../../../docs/spec/fog.toml#dimmed-on-explored)).
pub fn dim_things(fog: Res<Fog>, mut things: Query<(Ref<Transform>, &mut Shade), Dims>) {
    for (place, mut shade) in &mut things {
        if fog.reshaded() || place.is_changed() {
            shade.set_if_neq(Shade(fog.shade(map_point(place.translation))));
        }
    }
}

/// Hides the buildings the person has no picture of.
pub fn hide_buildings(fog: Res<Fog>, mut views: Query<(&BuildingView, &mut Visibility)>) {
    for (view, mut visibility) in &mut views {
        if fog.building(view.building) == Look::Hidden {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Which map objects are the map's own scenery: those the sim has no
/// thing for.
pub type IsScenery = (
    Without<UnitView>,
    Without<BuildingView>,
    Without<crate::views::TrailerView>,
    // Placeholders stay hidden as they were spawned.
    Without<render::objects::Marker>,
    Without<crate::effects::ProjectileView>,
);

/// Hides the map's own scenery on ground never seen.
pub fn hide_scenery(
    fog: Res<Fog>,
    mut things: Query<
        (&MapObject, &mut Visibility),
        (IsScenery, Without<crate::wall_places::WallPlaceView>),
    >,
) {
    if !fog.fresh() {
        return;
    }
    for (object, mut visibility) in &mut things {
        let [x, y, _] = object.0.head.position;
        let shown = match fog.at([x, y]) {
            Seen::Unexplored => Visibility::Hidden,
            _ => Visibility::Inherited,
        };
        visibility.set_if_neq(shown);
    }
}

/// Lifts or lays the fog over the screen when asked, as the developer key
/// does, with `--dev` where cheats are allowed: script-commands#dev-only.
pub fn cheat(
    mut intents: MessageReader<crate::intent::Intent>,
    orders: Res<crate::Orders>,
    dev: Option<Res<crate::Dev>>,
    cheats: Option<Res<crate::cheats::Cheats>>,
    mut fog: ResMut<Fog>,
) {
    let asked = crate::intent::asked(&mut intents, "Fog");
    let dev = dev.is_some_and(|d| d.0);
    let allowed = cheats.is_some_and(|c| c.allowed);
    if asked && dev && allowed && !orders.multiplayer() {
        fog.lifted = !fog.lifted;
    }
}

#[cfg(test)]
mod tests {
    use sim::State;

    use super::*;

    /// How player 3, who sees nothing but has explored the whole map, sees
    /// player 1's HQ, which it has a picture of, destroyed `ago` ticks back
    /// with remains that rot a second and sink a second.
    fn hq_destroyed(ago: Option<f32>) -> Look {
        let mut rules = sim::Rules::default();
        rules.remains.insert("hq".into(), [1.0, 1.0]);
        let mut world = crate::orders::testing::with_hq_by(1, rules);
        world.set_fog(data::FogSetting::Explored);
        world.time = 100.0;
        if let Some(ago) = ago {
            world.buildings[0].state = State::Destroyed(world.time - ago);
        }
        let mut app = App::new();
        app.insert_resource(Sim(world))
            .insert_resource(Local(Some(3)))
            .insert_resource(Fog {
                known: vec![true],
                ..default()
            })
            .add_systems(Update, look);
        app.update();
        app.world().resource::<Fog>().building(0)
    }

    #[test]
    fn things_dim_whole_by_the_ground_under_their_middle() {
        let mut app = App::new();
        app.init_resource::<Time<Real>>()
            .insert_resource(blocks(4))
            .add_systems(Update, (fade, dim_things).chain());
        let thing = |app: &mut App, x| {
            let thing = crate::views::thing_at(
                &map::Ground::from_heights(vec![0.0; 25]),
                data::Footing::Ground,
                1,
                "tree",
                [x, 4.0],
                [0.0, 1.0],
            );
            let at = Transform::from_translation(render::space::world(x, 4.0, 0.0));
            app.world_mut().spawn((MapObject(thing), at)).id()
        };
        // Two tiles seen, then two only explored.
        let row = [Seen::Visible, Seen::Visible, Seen::Explored, Seen::Explored];
        let fog = |tiles: Vec<Seen>| Fog {
            side: 4,
            tiles,
            fresh: true,
            ..default()
        };
        app.insert_resource(fog(row.repeat(4)));
        let [seen, edge, recalled, flare] = [2.1, 2.7, 5.0, 5.0].map(|x| thing(&mut app, x));
        app.world_mut().entity_mut(flare).insert(Undimmed);
        app.update();
        let shade = |app: &App, e| app.world().get::<Shade>(e).unwrap().0;
        assert_eq!(
            [seen, edge, recalled, flare].map(|e| shade(&app, e)),
            [248, 184, 128, 255]
        );
        // Lifting the fog brightens them again.
        app.insert_resource(fog(Vec::new()));
        app.update();
        assert_eq!(shade(&app, recalled), 255);
    }

    #[test]
    fn shading_writes_over_the_one_fog_the_ground_and_its_pictures_share() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>()
            .init_resource::<Time<Real>>()
            .insert_resource(blocks(4))
            .add_systems(Update, (fade, shade_ground).chain());
        let grid = FogGrid::new(8.0, 8.0);
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let image = images.add(render::fog::fog_image(&grid));
        app.insert_resource(GroundFog::new(image.clone(), grid));
        let mut shaded = |tiles: Vec<Seen>| {
            app.insert_resource(Fog {
                side: 4,
                tiles,
                fresh: true,
                ..default()
            });
            app.update();
            let images = app.world().resource::<Assets<Image>>();
            images.get(&image).unwrap().data.clone().unwrap()
        };
        let light = shaded(vec![Seen::Explored; 16]);
        assert_eq!([light[0], light[7 * 16 + 7]], [0, 128]);
        // Lifting the fog keeps the size, which what's bound to it relies on.
        assert_eq!(shaded(Vec::new()), [255; 256]);
    }

    /// The blocks of a flat map of `side` tiles, all in view.
    fn blocks(side: usize) -> Blocks {
        let ground = map::Ground::from_heights(vec![0.0; (side + 1) * (side + 1)]);
        Blocks::new(&ground, 8.0, [-10.0, 14.0])
    }

    /// The shade at `at` in the middle tile of nine, visible but for those
    /// `others` tells of by how far they are from it.
    fn middle(others: &[([usize; 2], Seen)], [x, y]: [f32; 2]) -> f32 {
        let mut tiles = [Seen::Visible; 9];
        for &([x, y], seen) in others {
            tiles[y * 3 + x] = seen;
        }
        let shade = softened(&tiles, 3, [1.0 + x, 1.0 + y]);
        (shade * 100.0).round() / 100.0
    }

    #[test]
    fn edges_soften_within_the_brighter_tile() {
        // `fog#shade-edges`
        let west = [0, 1, 2].map(|y| ([0, y], Seen::Explored));
        assert_eq!(middle(&west, [0.25, 0.5]), 0.5);
        assert_eq!(middle(&west, [0.75, 0.5]), 0.78);
        assert_eq!(middle(&west, [0.99, 0.5]), 1.0);
        // The darker tile keeps its own shade right up to the edge.
        let mut tiles = [Seen::Visible; 9];
        tiles[4] = Seen::Explored;
        assert_eq!(softened(&tiles, 3, [1.0, 1.5]), 0.5);
        // The map's border is black, though it's seen.
        assert_eq!(softened(&[Seen::Visible; 9], 3, [0.0, 1.5]), 0.0);
        assert_eq!(softened(&[Seen::Visible; 9], 3, [3.0, 1.5]), 0.0);
    }

    #[test]
    fn darker_tiles_take_their_share_in_order() {
        // `fog#shade-edges-order`
        let sides = |low, high| [([0, 1], low), ([2, 1], high)];
        let (dim, black) = (Seen::Explored, Seen::Unexplored);
        assert_eq!(middle(&sides(dim, black), [0.5, 0.5]), 0.25);
        assert_eq!(middle(&sides(black, dim), [0.5, 0.5]), 0.5);
        assert_eq!(middle(&sides(black, dim), [0.25, 0.5]), 0.25);
        assert_eq!(middle(&sides(black, dim), [0.75, 0.5]), 0.5);
    }

    /// The point at `[x, y]` of 12 tiles' 3 patches a side, 16 points to a
    /// patch.
    fn point([x, y]: [usize; 2]) -> usize {
        y * 48 + x
    }

    #[test]
    fn shade_follows_sight_over_half_a_second_in_each_block_on_screen() {
        // `fog#shade-fade`
        let blocks = blocks(12);
        let mut tiles = vec![Seen::Visible; 144];
        let mut shades = Shades::default();
        shades.follow(&tiles, 12, &blocks, 0.1);
        // Points in the middle patch: in its south-west tile, and its
        // north-east one.
        let [low, high] = [[17, 17], [30, 30]].map(point);
        let shown = |s: &Shades, i: usize| s.shown[i];
        assert_eq!(shown(&shades, low), 1.0, "nothing to fade from");

        tiles[4 * 12 + 4] = Seen::Explored;
        shades.follow(&tiles, 12, &blocks, 0.1);
        assert_eq!(shown(&shades, low), 1.0);
        shades.follow(&tiles, 12, &blocks, 0.25);
        assert_eq!(shown(&shades, low), 0.75);

        // Another tile of the patch starts its half second again from there.
        tiles[7 * 12 + 7] = Seen::Explored;
        shades.follow(&tiles, 12, &blocks, 0.0);
        shades.follow(&tiles, 12, &blocks, 0.25);
        assert_eq!([low, high].map(|i| shown(&shades, i)), [0.625, 0.75]);
        shades.follow(&tiles, 12, &blocks, 0.25);
        assert_eq!([low, high].map(|i| shown(&shades, i)), [0.5, 0.5]);
        assert!(shades.changed);
        shades.follow(&tiles, 12, &blocks, 0.25);
        assert!(!shades.changed);
    }

    #[test]
    fn a_change_fades_the_patches_its_tile_touches() {
        // `fog#shade-fade`
        let blocks = blocks(12);
        let mut tiles = vec![Seen::Visible; 144];
        let mut shades = Shades::default();
        shades.follow(&tiles, 12, &blocks, 0.0);
        // The middle patch's south-west tile.
        tiles[4 * 12 + 4] = Seen::Explored;
        shades.follow(&tiles, 12, &blocks, 0.0);
        let mut fading: Vec<_> = shades.fades.keys().copied().collect();
        fading.sort();
        assert_eq!(fading, [[0, 0], [0, 1], [1, 0], [1, 1]]);
        // The patches either side of where they meet show it alike.
        shades.follow(&tiles, 12, &blocks, 0.25);
        let [west, east] = [[15, 17], [16, 17]].map(|p| shades.shown[point(p)]);
        assert_eq!([west, east], [0.75, 0.75]);
    }

    #[test]
    fn ground_off_screen_shows_its_new_shade_at_once() {
        // `fog#shade-fade`: a map of one block, with the rest of the tiles
        // beyond it, which count as off screen.
        let blocks = blocks(4);
        let mut tiles = vec![Seen::Explored; 144];
        let mut shades = Shades::default();
        shades.follow(&tiles, 12, &blocks, 0.0);
        tiles[2 * 12 + 2] = Seen::Unexplored;
        tiles[6 * 12 + 6] = Seen::Unexplored;
        shades.follow(&tiles, 12, &blocks, 0.1);
        let within = |at: [f32; 2]| shades.shown[shades.grid.unwrap().nearest(at)];
        assert_eq!(within([5.0, 5.0]), 0.5);
        assert_eq!(within([13.0, 13.0]), 0.0);
        assert!(shades.changed);
    }

    #[test]
    fn picture_outlasts_destroyed_buildings_remains() {
        assert_eq!(hq_destroyed(None), Look::Remembered);
        assert_eq!(hq_destroyed(Some(1.0)), Look::Remembered);
        assert_eq!(hq_destroyed(Some(3.0)), Look::Remembered);
    }

    #[test]
    fn only_explored_fog_starts_with_revealed_buildings_pictured() {
        let revealed = HashSet::from([Id::from("hq")]);
        let starts = |setting| {
            let mut world = crate::orders::testing::with_hq_by(1, sim::Rules::default());
            world.set_fog(setting);
            Fog::new(&world, &revealed).known
        };
        assert_eq!(starts(data::FogSetting::Explored), [true]);
        assert_eq!(starts(data::FogSetting::Full), [false]);
    }

    #[test]
    fn out_of_sight_things_keep_the_owner_and_template_last_seen() {
        let mut world = crate::orders::testing::with_hq_by(1, sim::Rules::default());
        world.set_fog(data::FogSetting::Explored);
        let mut app = App::new();
        app.insert_resource(Sim(world))
            .insert_resource(Local(Some(1)))
            .insert_resource(Fog {
                known: vec![true],
                owners: vec![Some(1)],
                ..default()
            })
            .add_systems(Update, look);
        app.update();
        let owner = |app: &App| {
            let sim = &app.world().resource::<Sim>().0;
            app.world().resource::<Fog>().owner(sim, 0)
        };
        assert_eq!(owner(&app), Some(1));

        // Seen by its owner, then handed on out of sight of the new player.
        app.insert_resource(Local(Some(3)));
        app.world_mut().resource_mut::<Sim>().0.buildings[0].owner = 2;
        app.world_mut().resource_mut::<Sim>().0.steps += 1;
        app.update();
        assert_eq!(app.world().resource::<Fog>().building(0), Look::Remembered);
        assert_eq!(owner(&app), Some(1));

        // Nor does an upgrade show until it's seen again.
        let was = app.world().resource::<Sim>().0.buildings[0]
            .template
            .clone();
        let template = |app: &App| {
            let sim = &app.world().resource::<Sim>().0;
            app.world().resource::<Fog>().template(sim, 0).clone()
        };
        app.world_mut().resource_mut::<Sim>().0.buildings[0].template = "castle".into();
        app.world_mut().resource_mut::<Sim>().0.steps += 1;
        app.update();
        assert_eq!(template(&app), was);
        app.insert_resource(Local(Some(2)));
        app.world_mut().resource_mut::<Sim>().0.steps += 1;
        app.update();
        assert_eq!(template(&app), "castle");
    }

    #[test]
    fn a_remembered_building_is_clicked_where_it_stood_though_its_gone() {
        // `team-commands#thing-clicked`
        let mut world = crate::orders::testing::with_hq_by(1, sim::Rules::default());
        world.set_fog(data::FogSetting::Explored);
        let at = world.buildings[0].position;
        world.buildings[0].fighter.targetable = true;
        world.buildings[0].obstacle = Some(map::Obstacle {
            position: at,
            facing: [0.0, 1.0],
            shape: data::Shape::Circle { radius: 3.0 },
            soft: data::Shape::Point,
        });
        let mut app = App::new();
        app.insert_resource(Sim(world))
            .insert_resource(Local(Some(1)))
            .insert_resource(Fog::default())
            .add_systems(Update, look);
        app.update();
        let on = |app: &App, x: f32| {
            let sim = &app.world().resource::<Sim>().0;
            let fog = app.world().resource::<Fog>();
            fog.remembered_at(sim, [at[0] + x, at[1]])
        };
        // In sight, it's pointed at as it is.
        assert_eq!(on(&app, 0.0), None);

        app.insert_resource(Local(Some(3)));
        let mut sim = app.world_mut().resource_mut::<Sim>();
        sim.0.steps += 1;
        sim.0.buildings[0].obstacle = None;
        sim.0.buildings[0].state = State::Destroyed(sim.0.time);
        app.update();
        assert_eq!(on(&app, 2.0), Some(0));
        assert_eq!(on(&app, 4.0), None);
        // What can't be targeted lets the click through.
        let mut sim = app.world_mut().resource_mut::<Sim>();
        sim.0.buildings[0].fighter.targetable = false;
        assert_eq!(on(&app, 2.0), None);
    }
}
