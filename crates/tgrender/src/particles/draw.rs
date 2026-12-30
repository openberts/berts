//! Particles' squares drawn: every system's on the map in one mesh, after
//! everything else that blends, and each of a model's in a view of its own
//! in a mesh of its own, sorted in with the shapes that blend there
//! ([models](../../../../docs/spec/models.toml#models-in-a-view-of-their-own)).

use crate::cache::cached;
use crate::loader::TextureSource;
use crate::shade::{self, Shade};
use crate::sorting::Slices;
use crate::textures;
use bevy::asset::{AssetMut, RenderAssetUsages, uuid_handle};
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::math::Affine3A;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use std::collections::HashMap;
use std::ops::Range;

use super::play::Particle;
use super::{Blend, ParticleMesh, Particles};

/// The 3D cameras, which aren't particle meshes.
type Cameras = (With<Camera3d>, Without<ParticleMesh>);

/// Every particle texture, as a layer of one array, so one material draws
/// every system and all their squares go in one mesh, in the order they're
/// drawn in.
pub(crate) const TEXTURES: Handle<Image> = uuid_handle!("6b0c3f0e-8d0a-4e57-9a8f-2f3c1d6e9b41");

/// The side of each layer of [`TEXTURES`], which every particle texture is
/// resampled to: the largest they come in.
const SIDE: usize = 128;

/// Which layer of [`TEXTURES`] each particle texture a set of models has
/// loaded went in.
#[derive(Default)]
pub(crate) struct Layers {
    /// By where each was loaded from: none if it couldn't be.
    by_source: HashMap<TextureSource, Option<u32>>,
    /// Whether these models' textures are in [`TEXTURES`] yet, rather than
    /// those of models before them.
    claimed: bool,
}

impl Layers {
    /// The layer of the texture from `source`, loaded by `load` the first
    /// time and added to `array`: none if it can't be.
    pub fn layer(
        &mut self,
        source: &TextureSource,
        array: &mut TextureArray,
        load: impl FnOnce() -> Option<Image>,
    ) -> Option<u32> {
        cached(&mut self.by_source, source, || {
            let data = load().and_then(resampled)?.data?;
            if !std::mem::replace(&mut self.claimed, true) {
                *array = TextureArray::default();
            }
            Some(array.push(data))
        })
    }
}

/// The layers of [`TEXTURES`]: white first, for systems with none.
/// [`draw`] puts them up as the array once a frame, if they've changed:
/// Bevy can't add a layer to a texture in place.
#[derive(Resource)]
pub struct TextureArray {
    /// Every layer's pixels and mipmaps, one after another, as the array
    /// takes them.
    data: Vec<u8>,
    count: u32,
    mips: u32,
    /// Whether [`TEXTURES`] lacks some of them.
    changed: bool,
}

impl Default for TextureArray {
    fn default() -> Self {
        let white = white();
        TextureArray {
            mips: white.texture_descriptor.mip_level_count,
            data: white.data.unwrap_or_default(),
            count: 1,
            changed: true,
        }
    }
}

impl TextureArray {
    /// Adds a layer from its pixels and mipmaps, returning its index.
    fn push(&mut self, data: Vec<u8>) -> u32 {
        self.data.extend(data);
        self.count += 1;
        self.changed = true;
        self.count - 1
    }

    /// Every layer so far, as an array texture, if it's changed since last
    /// time.
    fn changed(&mut self) -> Option<Image> {
        std::mem::take(&mut self.changed).then(|| {
            let size = UVec2::splat(SIDE as u32);
            let format = textures::rgba8_format(false);
            textures::array_image(self.data.clone(), size, self.mips, format, self.count)
        })
    }
}

/// A layer of plain white.
fn white() -> Image {
    textures::layer_image(vec![255; SIDE * SIDE * 4], SIDE)
}

/// `image` as a layer of [`TEXTURES`]: bilinearly resampled, as it would be
/// sampled at its own size, and mipmapped.
fn resampled(image: Image) -> Option<Image> {
    let image = textures::rgba8(image)?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut src = image.data?;
    if (w, h) == (SIDE, SIDE) {
        src.truncate(SIDE * SIDE * 4);
        return Some(textures::layer_image(src, SIDE));
    }
    let texel = |x: isize, y: isize, c: usize| {
        let (x, y) = (
            x.rem_euclid(w as isize) as usize,
            y.rem_euclid(h as isize) as usize,
        );
        src[(y * w + x) * 4 + c] as f32
    };
    let mut data = Vec::with_capacity(SIDE * SIDE * 4);
    for i in 0..SIDE * SIDE {
        // Where this texel's centre falls among the source's, which repeat.
        let u = ((i % SIDE) as f32 + 0.5) * w as f32 / SIDE as f32 - 0.5;
        let v = ((i / SIDE) as f32 + 0.5) * h as f32 / SIDE as f32 - 0.5;
        let (x, y) = (u.floor() as isize, v.floor() as isize);
        let (fx, fy) = (u - u.floor(), v - v.floor());
        for c in 0..4 {
            let top = texel(x, y, c) * (1.0 - fx) + texel(x + 1, y, c) * fx;
            let bottom = texel(x, y + 1, c) * (1.0 - fx) + texel(x + 1, y + 1, c) * fx;
            data.push((top * (1.0 - fy) + bottom * fy).round() as u8);
        }
    }
    Some(textures::layer_image(data, SIDE))
}

/// Draws every system's squares, whatever its texture and blending, with
/// [`TEXTURES`].
pub type ParticleMaterial = ExtendedMaterial<StandardMaterial, ParticleTextures>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct ParticleTextures {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    textures: Handle<Image>,
}

impl MaterialExtension for ParticleTextures {
    fn vertex_shader() -> ShaderRef {
        "embedded://tgrender/particles.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://tgrender/particles.wesl".into()
    }
}

/// The meshes the systems' squares are drawn in: one for all those on the
/// map, as a mesh for each, refilled every frame, cost more to upload and
/// draw than everything else the systems do; and one for each system in a
/// view of its own.
#[derive(Resource, Default)]
pub struct Draws {
    material: Option<Handle<ParticleMaterial>>,
    draws: Vec<Draw>,
    /// Kept between frames for their room.
    squares: Vec<Square>,
    systems: Vec<Drawn>,
    /// Where each system came in the order they were last drawn in.
    order: EntityHashMap<usize>,
}

/// A mesh drawing systems in one layer, as its camera sees them.
struct Draw {
    layers: Option<RenderLayers>,
    /// The one system it draws, for one in a view of its own.
    system: Option<Entity>,
    entity: Entity,
    mesh: Handle<Mesh>,
    /// Spawned this frame, so its entity isn't there to place yet.
    new: bool,
    /// Its mesh holds squares, so it has to be emptied once it has none.
    filled: bool,
    view: Option<Eye>,
    /// Where it's placed, which it's sorted among blended models by: at the
    /// camera, so after every other, or the middle of its one system.
    at: Vec3,
    /// Its systems' squares this frame, in the order they're drawn.
    runs: Vec<Range<usize>>,
}

/// Where a camera is, which way it looks and how deep it sees.
#[derive(Clone, Copy)]
struct Eye {
    slices: Option<Slices>,
    at: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

/// A system's squares this frame.
struct Drawn {
    entity: Entity,
    draw: usize,
    /// How far in front of the camera it's sorted at.
    depth: f32,
    squares: Range<usize>,
}

/// A particle's square, in the world.
#[derive(Clone, Copy)]
struct Square {
    at: Vec3,
    half: f32,
    colour: [f32; 4],
    uvs: [[f32; 2]; 4],
    /// Its system's look, as the shader takes it: its texture layer and how
    /// it blends and is lit, and its emissive colour and alpha cutoff.
    look: [f32; 2],
    extra: [f32; 4],
    /// The colour it reflects ambient light in, in place of a normal: the
    /// shader knows it faces the camera.
    ambient: [f32; 3],
}

/// What [`draw`] needs of a system.
type SystemLook = (
    Entity,
    &'static Particles,
    &'static GlobalTransform,
    &'static InheritedVisibility,
    Option<&'static RenderLayers>,
);

/// The assets [`draw`] makes and changes.
#[derive(SystemParam)]
pub struct DrawStores<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    materials: ResMut<'w, Assets<ParticleMaterial>>,
    array: ResMut<'w, TextureArray>,
}

/// What [`draw`] needs of a camera.
type CameraLook = (
    &'static Camera,
    &'static Projection,
    &'static GlobalTransform,
    Option<&'static RenderLayers>,
);

/// Redraws every system's squares to face the camera that sees them. Runs
/// once visibility is propagated, so hidden systems are left out, and
/// before what each camera sees is worked out, so a new mesh is drawn at
/// once.
pub fn draw(
    mut commands: Commands,
    mut draws: ResMut<Draws>,
    systems: Query<SystemLook, Without<ParticleMesh>>,
    cameras: Query<CameraLook, Cameras>,
    (shades, parents): (Query<&Shade>, Query<&ChildOf>),
    mut placed: Query<(&mut Transform, &mut GlobalTransform), With<ParticleMesh>>,
    mut stores: DrawStores,
) {
    let DrawStores {
        meshes,
        images,
        materials,
        array,
    } = &mut stores;
    let rebuilt = array.changed().map(|image| images.insert(&TEXTURES, image));
    let Draws {
        material,
        draws,
        squares,
        systems: drawn,
        order,
    } = &mut *draws;
    let material = material.get_or_insert_with(|| {
        materials.add(ParticleMaterial {
            base: StandardMaterial {
                alpha_mode: AlphaMode::Premultiplied,
                double_sided: true,
                cull_mode: None,
                // Without highlights, as the game draws them.
                perceptual_roughness: 1.0,
                reflectance: 0.0,
                ..default()
            },
            extension: ParticleTextures { textures: TEXTURES },
        })
    });
    // A new array is a new texture, which the material binds only once it's
    // changed itself.
    if rebuilt.is_some() {
        materials.get_mut(&*material).map(AssetMut::into_inner);
    }
    let eye = |layers: Option<&RenderLayers>| {
        let layers = layers.unwrap_or(&RenderLayers::layer(0)).clone();
        let (_, projection, camera, _) = cameras.iter().find(|(c, _, _, seen)| {
            c.is_active && seen.unwrap_or(&RenderLayers::layer(0)).intersects(&layers)
        })?;
        Some(Eye {
            slices: Slices::of(projection),
            at: camera.translation(),
            forward: camera.forward().as_vec3(),
            right: camera.right().as_vec3(),
            up: camera.up().as_vec3(),
        })
    };
    for draw in draws.iter_mut() {
        draw.view = eye(draw.layers.as_ref());
        draw.at = draw.view.map_or(Vec3::ZERO, |v| v.at);
    }
    draws.retain(|draw| {
        let gone = draw.system.is_some_and(|s| !systems.contains(s));
        if gone {
            commands.entity(draw.entity).try_despawn();
        }
        !gone
    });
    // The mesh drawing `layers`, or the one `system` in them, and the
    // camera that sees it.
    let mut draw_for = |layers: Option<&RenderLayers>, system: Option<(Entity, Vec3)>| {
        let (system, middle) = system.unzip();
        let same = |d: &Draw| d.layers.as_ref() == layers && d.system == system;
        let i = match draws.iter().position(same) {
            Some(i) => i,
            None => {
                let mut draw = spawn_draw(&mut commands, meshes, material, layers);
                draw.system = system;
                draw.view = eye(layers);
                draw.at = draw.view.map_or(Vec3::ZERO, |v| v.at);
                draws.push(draw);
                draws.len() - 1
            }
        };
        if let Some(middle) = middle {
            draws[i].at = middle;
        }
        (i, draws[i].view)
    };
    // Made at once, so its pipeline is ready for the first square.
    draw_for(None, None);
    drawn.clear();
    squares.clear();
    for (entity, particles, own, shown, layers) in &systems {
        let (system, state) = (&particles.system, &particles.state);
        // Mesh particles draw as copies of their meshes instead.
        if !system.copies.is_empty() || !shown.get() || state.particles.is_empty() {
            continue;
        }
        let own = own.affine();
        let to_world = match system.world_space {
            true => Affine3A::IDENTITY,
            false => own,
        };
        let alone = (layers.is_some_and(|l| !l.intersects(&RenderLayers::layer(0))))
            .then(|| (entity, to_world.transform_point3(middle(&state.particles))));
        let (draw, Some(view)) = draw_for(layers, alone) else {
            continue;
        };
        let scale = own.matrix3.x_axis.length();
        let look = &system.look;
        let mode = match look.blend {
            Blend::Over => 0,
            Blend::Add => 1,
            Blend::Opaque => 2,
        };
        let flags = mode + if look.lit { 4 } else { 0 };
        let shade = shade::over(particles.root, &shades, &parents).factor();
        let [er, eg, eb] = look.emissive.map(|c| c * shade);
        let [r, g, b, a] = look.colour;
        let (alpha, moved) = particles.painted();
        let a = alpha.filter(|_| look.fades).unwrap_or(a);
        let uvs = moved.map_or(UVS, |m| {
            UVS.map(|uv| m.transform_point2(uv.into()).to_array())
        });
        let dimmed = if look.own { shade } else { 1.0 };
        let colour = [r * dimmed, g * dimmed, b * dimmed, a];
        let ambient = look.ambient.map(|c| c * dimmed);
        let start = squares.len();
        squares.extend(state.particles.iter().map(|p| Square {
            at: to_world.transform_point3(p.position),
            half: p.radius * p.size * scale,
            colour: match look.tinted {
                true => std::array::from_fn(|i| p.colour[i] * colour[i]),
                false => colour,
            },
            uvs,
            look: [look.layer as f32, flags as f32],
            extra: [er, eg, eb, look.cutoff],
            ambient: match look.tinted {
                true => std::array::from_fn(|i| p.colour[i] * ambient[i]),
                false => ambient,
            },
        }));
        drawn.push(Drawn {
            entity,
            draw,
            depth: depth(to_world.translation.into(), &view),
            squares: start..squares.len(),
        });
    }
    far_to_near(drawn, order);
    for system in drawn.iter() {
        draws[system.draw].runs.push(system.squares.clone());
    }
    draws.retain_mut(|draw| {
        let new = std::mem::take(&mut draw.new);
        let runs = std::mem::take(&mut draw.runs);
        let Some(view) = draw.view.filter(|_| !runs.is_empty() || draw.filled) else {
            return true;
        };
        let at = Transform::from_translation(draw.at);
        match placed.get_mut(draw.entity) {
            // Propagation has run, so its place this frame is set here.
            Ok((mut t, mut g)) => (*t, *g) = (at, at.into()),
            Err(_) if new => {
                commands
                    .entity(draw.entity)
                    .insert((at, GlobalTransform::from(at)));
            }
            // Something despawned it, so another is made when needed.
            Err(_) => return false,
        }
        let mut ordered = runs.iter().flat_map(|r| &squares[r.clone()]);
        if let Some(mut mesh) = meshes.get_mut(&draw.mesh) {
            fill(&mut mesh, &mut ordered, &view, draw.at);
        }
        draw.filled = !runs.is_empty();
        // Kept for its room.
        draw.runs = runs;
        draw.runs.clear();
        true
    });
}

/// The middle of the box around where `particles` are
/// ([particles](../../../../docs/spec/particles.toml#system-centre)).
fn middle(particles: &[Particle]) -> Vec3 {
    let (low, high) = (particles.iter()).fold((Vec3::MAX, Vec3::MIN), |(l, h), p| {
        (l.min(p.position), h.max(p.position))
    });
    (low + high) / 2.0
}

/// How far in front of `view` a system whose own origin is `origin` is
/// sorted at
/// ([particles](../../../../docs/spec/particles.toml#system-sorting)).
fn depth(origin: Vec3, view: &Eye) -> f32 {
    let depth = (origin - view.at).dot(view.forward);
    view.slices.map_or(depth, |s| s.sorted_at(depth))
}

/// Puts systems in the order they're drawn: far to near, as blended squares
/// cover what's drawn before them. Those level with each other keep the
/// `order` they were last drawn in, which this updates, new ones last.
fn far_to_near(systems: &mut [Drawn], order: &mut EntityHashMap<usize>) {
    let last = |s: &Drawn| order.get(&s.entity).copied().unwrap_or(usize::MAX);
    systems.sort_by(|a, b| (b.depth.total_cmp(&a.depth)).then_with(|| last(a).cmp(&last(b))));
    order.clear();
    order.extend(systems.iter().enumerate().map(|(i, s)| (s.entity, i)));
}

/// Spawns the entity drawing the squares in `layers`.
fn spawn_draw(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: &Handle<ParticleMaterial>,
    layers: Option<&RenderLayers>,
) -> Draw {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, Vec::<[f32; 3]>::new())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, Vec::<[f32; 2]>::new())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, Vec::<[f32; 2]>::new())
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, Vec::<[f32; 4]>::new())
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, Vec::<[f32; 4]>::new())
    .with_inserted_indices(Indices::U32(Vec::new()));
    let nowhere = Eye {
        slices: None,
        at: Vec3::ZERO,
        forward: Vec3::NEG_Z,
        right: Vec3::X,
        up: Vec3::Y,
    };
    fill(&mut mesh, &mut std::iter::empty(), &nowhere, Vec3::ZERO);
    let mesh = meshes.add(mesh);
    let mut entity = commands.spawn((
        Name::new("particles"),
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material.clone()),
        // Visibility has been propagated this frame, and it's drawn from
        // its first.
        Visibility::Visible,
        InheritedVisibility::VISIBLE,
        ParticleMesh,
        // Its bounds change every frame.
        NoFrustumCulling,
        NotShadowCaster,
    ));
    if let Some(layers) = layers {
        entity.insert(layers.clone());
    }
    Draw {
        layers: layers.cloned(),
        system: None,
        entity: entity.id(),
        mesh,
        new: true,
        filled: false,
        view: None,
        at: Vec3::ZERO,
        runs: Vec::new(),
    }
}

/// A square's corners, across and up the screen, in drawing order.
const CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
const UVS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// Refills a mesh placed at `home` in place: a square for each of
/// `squares`, facing `view`. With no squares it holds one empty
/// triangle, as Bevy can't upload a mesh without vertices.
fn fill<'a>(
    mesh: &mut Mesh,
    squares: &mut (impl Iterator<Item = &'a Square> + Clone),
    view: &Eye,
    home: Vec3,
) {
    use bevy::mesh::VertexAttributeValues as V;
    let n = squares.clone().count();
    // Each square's value at each of its corners, or a value for each
    // corner of the empty triangle, then for each of the two vertices that
    // centre the mesh's box.
    fn corners<'a, T: Copy>(
        v: &mut Vec<T>,
        squares: &(impl Iterator<Item = &'a Square> + Clone),
        f: impl Fn(&Square) -> [T; 4],
        none: T,
    ) {
        v.clear();
        v.extend(squares.clone().flat_map(&f));
        if v.is_empty() {
            v.extend([none; 3]);
        }
        v.extend([none; 2]);
    }
    let (right, up) = (view.right, view.up);
    if let Some(V::Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        corners(
            v,
            squares,
            |s| {
                let at = s.at - home;
                CORNERS.map(|(x, y)| (at + (right * x + up * y) * s.half).to_array())
            },
            [0.0; 3],
        );
        // Bevy sorts a blended mesh by the middle of its box, not where it's
        // placed, so two vertices no square uses put that middle where
        // it's placed.
        let reach = v
            .iter()
            .fold(Vec3::ZERO, |r, &p| r.max(Vec3::from(p).abs()));
        let last = v.len() - 1;
        v[last - 1] = (-reach).to_array();
        v[last] = reach.to_array();
    }
    if let Some(V::Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL) {
        corners(v, squares, |s| [s.ambient; 4], [0.0; 3]);
    }
    if let Some(V::Float32x2(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        corners(v, squares, |s| s.uvs, [0.0; 2]);
    }
    if let Some(V::Float32x2(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_1) {
        corners(v, squares, |s| [s.look; 4], [0.0; 2]);
    }
    if let Some(V::Float32x4(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT) {
        corners(v, squares, |s| [s.extra; 4], [0.0; 4]);
    }
    if let Some(V::Float32x4(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR) {
        corners(v, squares, |s| [s.colour; 4], [0.0; 4]);
    }
    if let Some(Indices::U32(v)) = mesh.indices_mut() {
        v.clear();
        match n {
            0 => v.extend([0, 1, 2]),
            n => v.extend((0..n as u32).flat_map(|q| {
                let b = q * 4;
                [b, b + 1, b + 2, b, b + 2, b + 3]
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_set_of_models_starts_the_array_again_after_white() {
        let source = |path: &str| TextureSource::File(path.into());
        let plain = textures::rgba8_format(false);
        let texture = || Some(textures::image_2d(UVec2::splat(4), 1, vec![0; 64], plain));
        let mut array = TextureArray::default();
        assert!(array.changed().is_some());
        assert!(array.changed().is_none());

        let mut first = Layers::default();
        assert_eq!(first.layer(&source("a"), &mut array, texture), Some(1));
        assert_eq!(first.layer(&source("b"), &mut array, texture), Some(2));
        assert_eq!(first.layer(&source("a"), &mut array, || None), Some(1));
        assert_eq!(first.layer(&source("c"), &mut array, || None), None);
        let image = array.changed().unwrap();
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 3);
        assert!(array.changed().is_none());

        let mut next = Layers::default();
        assert_eq!(next.layer(&source("b"), &mut array, texture), Some(1));
        let image = array.changed().unwrap();
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 2);
        assert_eq!(image.data.unwrap()[..4], [255; 4]);
    }

    #[test]
    fn systems_draw_far_to_near_by_their_own_origins() {
        let slices = Slices::of(&Projection::Perspective(PerspectiveProjection {
            near: 1.0,
            far: 513.0,
            ..default()
        }));
        let view = Eye {
            slices,
            at: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            right: Vec3::X,
            up: Vec3::Y,
        };
        let mut world = World::new();
        let [a, b, c] = std::array::from_fn(|_| world.spawn_empty().id());
        let mut order = EntityHashMap::default();
        let mut drawn = |origins: &[(Entity, f32)]| -> Vec<Entity> {
            let mut systems: Vec<Drawn> = (origins.iter())
                .map(|&(entity, z)| Drawn {
                    entity,
                    draw: 0,
                    depth: depth(Vec3::new(0.0, 0.0, -z), &view),
                    squares: 0..1,
                })
                .collect();
            far_to_near(&mut systems, &mut order);
            systems.iter().map(|s| s.entity).collect()
        };
        assert_eq!(drawn(&[(a, 2.0), (b, 5.1), (c, 3.0)]), [b, c, a]);
        // In one slice, they keep the order they had.
        assert_eq!(drawn(&[(a, 5.3), (b, 5.1), (c, 5.2)]), [b, c, a]);
    }

    /// A world [`draw`] can run in, with a camera at `at` seeing `layer`.
    fn world_seen(layer: usize, at: Vec3) -> World {
        let mut world = World::new();
        world.init_resource::<Draws>();
        world.init_resource::<TextureArray>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<Image>>();
        world.init_resource::<Assets<ParticleMaterial>>();
        let camera = Transform::from_translation(at);
        world.spawn((
            Camera3d::default(),
            Projection::default(),
            camera,
            GlobalTransform::from(camera),
            RenderLayers::layer(layer),
        ));
        world
    }

    /// Where each mesh that draws squares in `layer` is placed.
    fn drawn_at(world: &World, layer: usize) -> Vec<Vec3> {
        let draws = &world.resource::<Draws>().draws;
        let layer = RenderLayers::layer(layer);
        (draws.iter())
            .filter(|d| d.filled && d.layers.as_ref().unwrap_or_default() == &layer)
            .map(|d| world.get::<Transform>(d.entity).unwrap().translation)
            .collect()
    }

    #[test]
    fn systems_in_a_view_of_their_own_are_each_sorted_by_their_middle() {
        use bevy::ecs::system::RunSystemOnce;
        let eye = Vec3::new(0.0, 0.0, 10.0);
        let spots = [
            vec![Vec3::ZERO, Vec3::new(4.0, 0.0, -2.0)],
            vec![Vec3::NEG_Z],
        ];
        let mut world = world_seen(4, eye);
        let systems: Vec<Entity> = (spots.iter())
            .map(|spots| {
                let playing = (Particles::at(spots), RenderLayers::layer(4));
                let seen = (GlobalTransform::IDENTITY, InheritedVisibility::VISIBLE);
                world.spawn((playing, seen)).id()
            })
            .collect();
        world.run_system_once(draw).unwrap();
        assert_eq!(
            drawn_at(&world, 4),
            [Vec3::new(2.0, 0.0, -1.0), Vec3::NEG_Z]
        );

        // Its mesh goes with it.
        world.despawn(systems[0]);
        world.run_system_once(draw).unwrap();
        assert_eq!(drawn_at(&world, 4), [Vec3::NEG_Z]);

        // On the map they share one, at the camera.
        let mut world = world_seen(0, eye);
        for spots in &spots {
            let seen = (GlobalTransform::IDENTITY, InheritedVisibility::VISIBLE);
            world.spawn((Particles::at(spots), seen));
        }
        world.run_system_once(draw).unwrap();
        assert_eq!(drawn_at(&world, 0), [eye]);
    }

    #[test]
    fn textures_are_resampled_as_they_would_be_sampled() {
        // Black and white columns, two texels wide.
        let data = [[0, 0, 0, 255], [255; 4]].repeat(2).concat();
        let format = bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb;
        let image = textures::image_2d(UVec2::splat(2), 1, data, format);
        let layer = resampled(image).unwrap();
        assert_eq!((layer.width(), layer.height()), (SIDE as u32, SIDE as u32));
        let red = |x: usize| layer.data.as_ref().unwrap()[x * 4];
        // Each column's centre keeps its colour, blending towards the other
        // between them and, as the texture repeats, across its edges.
        assert!(red(SIDE / 4) < 5 && red(SIDE * 3 / 4) > 250);
        assert!((100..156).contains(&red(SIDE / 2)));
        assert!((100..156).contains(&red(0)));
    }

    #[test]
    fn mesh_box_centres_on_camera() {
        let view = Eye {
            slices: None,
            at: Vec3::new(10.0, 50.0, 10.0),
            forward: Vec3::NEG_Y,
            right: Vec3::X,
            up: Vec3::NEG_Z,
        };
        let square = |at| Square {
            at,
            half: 1.0,
            colour: [1.0; 4],
            uvs: UVS,
            look: [0.0; 2],
            extra: [0.0; 4],
            ambient: [0.0; 3],
        };
        let squares = [
            square(Vec3::new(30.0, 0.0, 5.0)),
            square(Vec3::new(12.0, 2.0, 40.0)),
        ];
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, Vec::<[f32; 4]>::new())
        .with_inserted_indices(Indices::U32(Vec::new()));
        fill(&mut mesh, &mut squares.iter(), &view, view.at);
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        let (low, high) = positions.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), &p| {
            (l.min(p.into()), h.max(p.into()))
        });
        assert_eq!((low + high) / 2.0, Vec3::ZERO);
        let colours = mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap().len();
        assert_eq!(colours, positions.len());
        // The padding isn't drawn.
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!()
        };
        assert!(indices.iter().all(|&i| (i as usize) < squares.len() * 4));

        // With no squares, every attribute still matches the positions.
        fill(&mut mesh, &mut [].iter(), &view, view.at);
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().len();
        assert_eq!(
            mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap().len(),
            positions
        );
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!()
        };
        assert_eq!(indices, &[0, 1, 2]);
    }
}
