//! Draws a game's maps with Bevy: the ground and water, placed
//! objects with the game's models, and an RTS camera to look at them with.

pub mod blend;
mod cache;
pub mod camera;
mod compiling;
pub mod decals;
mod glow;
mod highlight;
pub mod light;
pub mod lines;
mod lit;
mod loader;
pub mod log;
mod measures;
mod meshes;
pub mod models;
pub mod objects;
pub mod overlay;
mod particles;
pub mod portrait;
mod rig;
pub mod screen;
pub mod shade;
pub mod shot;
mod sorting;
pub mod space;
pub mod stored;
mod team;
pub mod terrain;
pub mod textures;
pub mod warm;
pub mod water;

pub use highlight::SpecularColour;
pub use rig::Playing;

use std::collections::HashSet;
use std::sync::Arc;

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::core_pipeline::fullscreen_material::FullscreenMaterialPlugin;
use bevy::ecs::system::SystemParam;
use bevy::image::CompressedImageFormatSupport;
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use tgck::map::{Sun, Thing};
use tgdata::GameData;
use tgmap::Map;

use blend::GroundMaterial;
use glow::GlowMaterial;
use lit::LitMaterial;
use models::{MaterialStores, ModelAssets, Models};
use team::TeamMaterial;
use water::WaterMaterial;

pub use team::Tint;

/// What drawing a map needs: the ground material, model animation, what lies
/// beyond the map and the camera's controls.
pub struct MapRenderPlugin {
    pub edge: Edge,
    /// Whether the ground and models can be clicked on with Bevy's mesh
    /// picking, which reads meshes that otherwise live only on the GPU.
    pub pickable: bool,
}

/// [`MapRenderPlugin::pickable`].
#[derive(Resource, Clone, Copy)]
struct MeshPicking(bool);

/// How the map meets what lies beyond it.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    /// A sharp edge against sky blue, to show exactly where the map ends.
    Hard,
    /// Fading into black over the last tiles, as the game draws it.
    Fade,
}

impl Edge {
    /// Distance in from the map's edge that the fade to black takes.
    pub fn fade(self) -> f32 {
        match self {
            Edge::Hard => 0.0,
            Edge::Fade => 2.0 * tgck::map::CELL_SIZE,
        }
    }
}

/// Plays models' animations on by a frame. What starts or stops one goes
/// before it, so that it does so on the same frame each time.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Animate;

impl Plugin for MapRenderPlugin {
    fn build(&self, app: &mut App) {
        // The shader has to be registered before the material that loads it.
        // A module the shaders import is loaded and kept, as importing it
        // doesn't load it.
        bevy::shader::load_shader_library!(app, "lighting.wesl");
        embedded_asset!(app, "blend.wesl");
        embedded_asset!(app, "decals.wesl");
        embedded_asset!(app, "water.wesl");
        embedded_asset!(app, "glow.wesl");
        embedded_asset!(app, "lit.wesl");
        embedded_asset!(app, "team.wesl");
        embedded_asset!(app, "particles.wesl");
        embedded_asset!(app, "stored.wesl");
        let beyond = match self.edge {
            Edge::Hard => stored::rgb([0.55, 0.7, 0.85]),
            Edge::Fade => Color::BLACK,
        };
        app.add_plugins(MaterialPlugin::<GroundMaterial>::default())
            .add_plugins(MaterialPlugin::<WaterMaterial>::default())
            .add_plugins(MaterialPlugin::<GlowMaterial>::default())
            .add_plugins(MaterialPlugin::<LitMaterial>::default())
            .add_plugins(MaterialPlugin::<TeamMaterial>::default())
            .add_plugins(MaterialPlugin::<decals::DecalMaterial>::default())
            .add_plugins(MaterialPlugin::<particles::ParticleMaterial>::default())
            .add_plugins(FullscreenMaterialPlugin::<stored::StoredColours>::default())
            .add_plugins((warm::WarmPlugin, sorting::plugin))
            .insert_resource(ClearColor(beyond))
            .insert_resource(self.edge)
            .insert_resource(MeshPicking(self.pickable))
            .init_resource::<particles::Draws>()
            .init_resource::<particles::TextureArray>()
            .add_message::<portrait::Greeted>()
            .add_systems(
                PostUpdate,
                (
                    portrait::layer
                        .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
                    // Once lights have marked what casts shadows in view as seen too.
                    models::paint
                        .after(bevy::camera::visibility::VisibilitySystems::CheckVisibility)
                        .after(bevy::light::SimulationLightSystems::CheckLightVisibility),
                    (
                        highlight::shine::<LitMaterial>,
                        highlight::shine::<GlowMaterial>,
                        highlight::shine::<TeamMaterial>,
                    )
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(portrait::layer),
                    rig::face_camera.before(bevy::transform::TransformSystems::Propagate),
                    rig::turn_to_camera.before(bevy::transform::TransformSystems::Propagate),
                    rig::carry_skins
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(rig::catch_up),
                    light::fit_shadows.before(
                        bevy::light::SimulationLightSystems::UpdateDirectionalLightCascades,
                    ),
                    screen::judge_on_screen
                        .after(bevy::camera::visibility::VisibilitySystems::UpdateFrusta),
                    rig::catch_up
                        .after(screen::judge_on_screen)
                        .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
                    particles::play
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(screen::judge_on_screen)
                        .after(rig::catch_up),
                    particles::place_copies
                        .after(particles::play)
                        .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                        .before(bevy::camera::visibility::VisibilitySystems::CalculateBounds),
                    shade::spread
                        .in_set(shade::Spread)
                        .after(particles::place_copies),
                    particles::draw
                        .after(shade::Spread)
                        .after(portrait::layer)
                        .after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                        .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
                ),
            )
            .add_systems(
                Update,
                (
                    models::pace,
                    (models::animate, rig::play)
                        .after(models::pace)
                        .in_set(Animate),
                    portrait::fidget.before(rig::play),
                    camera::update.in_set(camera::Controls),
                    (
                        team::tint::<StandardMaterial>,
                        team::tint::<LitMaterial>,
                        team::tint::<TeamMaterial>,
                    ),
                ),
            );
    }
}

/// The fog of war over a map, which the game draws and the ground,
/// what's laid on it and the water are dimmed by.
#[derive(Resource, Clone)]
pub struct GroundFog {
    /// As [`blend::fog_image`] makes it. Many materials share it, so it's
    /// written over rather than replaced, at the size it is.
    pub image: Handle<Image>,
    /// The map's size, in world units.
    pub(crate) size: f32,
}

impl GroundFog {
    pub fn new(image: Handle<Image>, size: f32) -> GroundFog {
        GroundFog { image, size }
    }

    /// Widths of its picture per world unit.
    pub(crate) fn scale(&self) -> f32 {
        match self.size > 0.0 {
            true => 1.0 / self.size,
            false => 0.0,
        }
    }
}

/// The map record an object was spawned from, on its root entity.
#[derive(Component)]
#[require(shade::Shade)]
pub struct MapObject(pub Thing);

/// The assets [`spawn_map`] adds to.
#[derive(SystemParam)]
pub struct MapAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: MaterialStores<'w>,
    ground_materials: ResMut<'w, Assets<GroundMaterial>>,
    decal_materials: ResMut<'w, Assets<decals::DecalMaterial>>,
    water_materials: ResMut<'w, Assets<WaterMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    skins: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    particles: ResMut<'w, particles::TextureArray>,
    formats: Res<'w, CompressedImageFormatSupport>,
    edge: Res<'w, Edge>,
    picking: Res<'w, MeshPicking>,
    fog: Option<Res<'w, GroundFog>>,
}

impl MapAssets<'_> {
    /// The stores [`Models`] add to.
    pub fn models(&mut self) -> ModelAssets<'_> {
        ModelAssets {
            meshes: &mut self.meshes,
            materials: self.materials.parts(),
            images: &mut self.images,
            skins: &mut self.skins,
            particles: &mut self.particles,
        }
    }
}

/// Spawns a map's ground, water, objects and lights, but no camera, with
/// placeholder markers for objects that can't be drawn shown if `markers`.
/// Objects `leave_out` picks are left for the caller to spawn, with the
/// [`Models`] returned.
pub fn spawn_map(
    commands: &mut Commands,
    assets: &mut MapAssets,
    game: &Arc<GameData>,
    map: &Map,
    markers: bool,
    leave_out: impl Fn(&Thing) -> bool,
) -> Models {
    let fade = assets.edge.fade();
    let prepared = terrain::prepare(game, &map.ground, &map.terrain, fade);
    if let Some(fog) = spawn_land(commands, assets, prepared, &map.sun, ()) {
        commands.insert_resource(fog);
    }
    spawn_objects(commands, assets, game, map, markers, |t| !leave_out(t), ())
}

/// Spawns the map's objects that `which` picks, each root with its
/// [`MapObject`] and `tag`, and placeholder markers for those that can't be
/// drawn, shown if `markers`.
pub fn spawn_objects(
    commands: &mut Commands,
    assets: &mut MapAssets,
    game: &Arc<GameData>,
    map: &Map,
    markers: bool,
    which: impl Fn(&Thing) -> bool,
    tag: impl Bundle + Clone,
) -> Models {
    let pickable = assets.picking.0;
    let biome = &map.terrain.biome;
    let mut models = Models::new(
        game.clone(),
        assets.formats.0,
        &map.players,
        pickable,
        biome,
    );
    let holding: HashSet<u32> = (map.roles())
        .filter(|(_, role)| *role == tgmap::Role::HoldsBuilding)
        .map(|(t, _)| t.head.id)
        .collect();
    let (mut spawned, rest) = models.spawn(
        commands,
        &mut assets.models(),
        map.things.iter().filter(|t| which(t)),
        &holding,
    );
    let (meshes, materials) = (&mut assets.meshes, &mut assets.materials.standard);
    spawned.extend(objects::spawn(
        commands,
        meshes,
        materials,
        &map.ground,
        &models,
        &rest,
        markers,
    ));
    for e in spawned {
        commands.entity(e).insert(tag.clone());
    }
    models
}

/// Spawns the ground and water [`terrain::prepare`]d for a map, and its
/// sun's light, each with `tag`, returning the ground's fog
/// of war.
pub fn spawn_land(
    commands: &mut Commands,
    assets: &mut MapAssets,
    prepared: terrain::Prepared,
    sun: &Sun,
    tag: impl Bundle + Clone,
) -> Option<GroundFog> {
    let (shade, map_sun) = (prepared.shade, prepared.sun);
    let built = prepared.finish(&mut assets.images);
    if let Some((mut mesh, material)) = built.ground {
        if assets.picking.0 {
            mesh.asset_usage = RenderAssetUsages::default();
        }
        commands.spawn((
            Name::new("ground"),
            Mesh3d(assets.meshes.add(mesh)),
            MeshMaterial3d(assets.ground_materials.add(material)),
            NotShadowCaster,
            tag.clone(),
        ));
    }
    if let Some((mesh, material)) = built.water {
        commands.spawn((
            Name::new("water"),
            Mesh3d(assets.meshes.add(mesh)),
            MeshMaterial3d(assets.water_materials.add(material)),
            NotShadowCaster,
            // Clicks go through to what's under the water.
            Pickable::IGNORE,
            tag.clone(),
        ));
    }
    for light in light::spawn(commands, sun, map_sun, shade)
        .into_iter()
        .flatten()
    {
        commands.entity(light).insert(tag.clone());
    }
    built.fog
}
