//! Builds the ground and water meshes from a map's height map and tiles.

use std::collections::HashMap;

use bevy::image::CompressedImageFormats;
use bevy::prelude::*;
use data::{DepthColor, GameData, Id, TextureAnimation};
use map::Ground;
use tgck::map::{CELL_SIZE, Terrain};

use crate::blend::{self, Blend, GroundMaterial};
use crate::fog::{self, FogGrid};
use crate::light::MapSun;
use crate::space::world;
use crate::water::{Water, WaterMaterial};
use crate::{GroundFog, decals, meshes, textures};

/// Tile corners, counter-clockwise seen from above.
const CORNERS: [(usize, usize); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// How far the waterline sits below the height map's water level: maps
/// store every floating object (ships, lily pads, waves) exactly this far
/// down.
const SHORE_DROP: f32 = 0.5;

/// Whether to split a tile along its (1,0)-(0,1) diagonal rather than
/// (0,0)-(1,1): the flatter one, so a lone corner that differs gets a
/// triangle to itself and edges such as the shoreline cut across it.
fn flip(ground: &Ground, x: usize, y: usize) -> bool {
    let rising = (ground.at(x, y) - ground.at(x + 1, y + 1)).abs();
    let falling = (ground.at(x + 1, y) - ground.at(x, y + 1)).abs();
    falling < rising
}

fn normal(ground: &Ground, x: usize, y: usize) -> [f32; 3] {
    let last = ground.side - 1;
    // The slope between the vertices either side, or at the map's edge from
    // the one that's there.
    let slope = |(ax, ay): (usize, usize), (bx, by): (usize, usize)| {
        let run = ((bx - ax) + (by - ay)) as f32 * CELL_SIZE;
        match run > 0.0 {
            true => (ground.at(bx, by) - ground.at(ax, ay)) / run,
            false => 0.0,
        }
    };
    let dx = slope((x.saturating_sub(1), y), ((x + 1).min(last), y));
    let dy = slope((x, y.saturating_sub(1)), (x, (y + 1).min(last)));
    Vec3::new(-dx, 1.0, dy).normalize().to_array()
}

/// The ground, blended across terrain types, and the water surface.
pub(crate) struct Built {
    pub ground: Option<(Mesh, GroundMaterial)>,
    pub water: Option<(Mesh, WaterMaterial)>,
    /// The fog of war that dims both.
    pub fog: Option<GroundFog>,
}

/// What [`prepare`] makes: everything [`Built`] needs but its images'
/// handles.
pub struct Prepared {
    ground: Option<PreparedGround>,
    water: Option<PreparedWater>,
    /// The share of the sun's light a shadow takes away.
    pub(crate) shade: f32,
    pub(crate) sun: MapSun,
}

struct PreparedGround {
    mesh: Mesh,
    layers: blend::Layers,
    textures: Image,
    masks: Image,
    fog: Image,
    grid: FogGrid,
    tiles: Image,
}

struct PreparedWater {
    mesh: Mesh,
    animation: Vec4,
    frames: Image,
}

impl Prepared {
    /// Adds its images and builds the materials.
    pub(crate) fn finish(self, images: &mut Assets<Image>) -> Built {
        let grid = self.ground.as_ref().map(|g| g.grid);
        let ground = self.ground.map(|g| {
            let material = GroundMaterial {
                base: StandardMaterial {
                    perceptual_roughness: 1.0,
                    reflectance: 0.0,
                    ..default()
                },
                extension: Blend {
                    layers: g.layers,
                    textures: images.add(g.textures),
                    masks: images.add(g.masks),
                    fog: images.add(g.fog),
                    tiles: images.add(g.tiles),
                },
            };
            (g.mesh, material)
        });
        let fog = ground.as_ref().zip(grid).map(|((_, material), grid)| {
            let blend = &material.extension;
            GroundFog::new(blend.fog.clone(), grid)
        });
        let water = self.water.map(|w| {
            let material = WaterMaterial {
                // Lit without highlights, as the game draws it. Blend keeps
                // it out of the depth buffer, as in the game.
                base: StandardMaterial {
                    alpha_mode: AlphaMode::Blend,
                    perceptual_roughness: 1.0,
                    reflectance: 0.0,
                    depth_bias: decals::WATER_SORT,
                    ..default()
                },
                extension: Water::new(w.animation, images.add(w.frames), fog.as_ref()),
            };
            (w.mesh, material)
        });
        Built { ground, water, fog }
    }
}

/// Side of each terrain texture in the array.
const TEXTURE_SIZE: usize = 256;
/// Side of each water animation frame.
const FRAME_SIZE: usize = 128;
/// Side of each transition mask.
const MASK_SIZE: usize = 32;

/// Which terrain is drawn over which: its priority, then its place in the
/// map's table.
type Rank = (i32, u16);

/// A terrain type used by the map, as one layer of the texture array.
struct Kind {
    image: Image,
    repeat: [f32; 2],
    rank: Rank,
}

/// Builds a map's ground and water, `fade` fading its edge to black, all
/// but what needs a Bevy world, so it can be done on another thread.
pub fn prepare(game: &GameData, ground: &Ground, terrain: &Terrain, fade: f32) -> Prepared {
    let variations = game.terrain_variations();
    let side = terrain.side;

    // Terrain types in use, numbered as texture array layers.
    let mut layer_of: HashMap<u16, u32> = HashMap::new();
    let mut kinds = Vec::new();
    for tile in &terrain.tiles {
        if layer_of.contains_key(&tile.terrain) {
            continue;
        }
        if kinds.len() == blend::MAX_TERRAINS {
            warn!("more than {} terrain types", blend::MAX_TERRAINS);
            break;
        }
        let name = &terrain.names[tile.terrain as usize];
        let variation = variations.get(&Id::from(name.as_str()));
        let image = match variation {
            Some(v) => load_texture(game, &v.texture, TEXTURE_SIZE).unwrap_or_else(|| {
                warn!("{name}: texture {} missing", v.texture);
                solid(v.color, TEXTURE_SIZE)
            }),
            None => {
                warn!("{name}: no terrain definition");
                solid([1.0, 0.0, 1.0], TEXTURE_SIZE)
            }
        };
        layer_of.insert(tile.terrain, kinds.len() as u32);
        kinds.push(Kind {
            image,
            repeat: variation.map_or([8.0, 8.0], |v| v.repeat),
            rank: (variation.map_or(0, |v| v.priority), tile.terrain),
        });
    }
    // Tiles of types past the limit borrow the first type.
    let layer = |t: u16| layer_of.get(&t).copied().unwrap_or(0);

    let water: Vec<(usize, usize)> = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            CORNERS
                .iter()
                .any(|&(dx, dy)| ground.water[(y + dy) * ground.side + x + dx])
        })
        .collect();
    // One look for all the water: that of the terrain most of it lies on,
    // as some terrains beside water have colours of their own.
    let mut on_water: HashMap<u16, usize> = HashMap::new();
    for &(x, y) in &water {
        *on_water.entry(terrain.at(x, y).terrain).or_default() += 1;
    }
    let water_look = on_water
        .into_iter()
        .filter_map(|(t, n)| {
            let name = Id::from(terrain.names[t as usize].as_str());
            let v = (variations.get(&name))
                .filter(|v| v.water.as_ref().is_some_and(|w| !w.is_empty()))?;
            Some((n, t, v))
        })
        .max_by_key(|&(n, t, _)| (n, t))
        .map(|(_, _, v)| v);
    let water = (!water.is_empty()).then(|| {
        let colors = water_look.and_then(|v| v.water.clone()).unwrap_or_else(|| {
            vec![DepthColor {
                depth: 0.0,
                color: [0.12, 0.26, 0.33],
                alpha: 0.8,
            }]
        });
        let animation = water_look.and_then(|v| v.animation.as_ref());
        let mut frames = animation.map_or_else(Vec::new, |a| load_frames(game, a));
        if frames.is_empty() {
            frames.push(solid([1.0; 3], FRAME_SIZE));
        }
        let fps = animation.map_or(0.0, |a| a.fps);
        let count = frames.len() as f32;
        // Whatever the water terrain's `texture_width`.
        let repeat = game.terrain_block_size();
        PreparedWater {
            mesh: water_mesh(ground, &water, &colors, fade),
            animation: Vec4::new(repeat, repeat, fps, count),
            frames: textures::texture_array(frames),
        }
    });
    let land = (!kinds.is_empty()).then(|| {
        let sets = game.transition_sets(&terrain.biome);
        let order: Vec<(Rank, u32)> = (terrain.tiles.iter())
            .map(|t| {
                let layer = layer(t.terrain);
                (kinds[layer as usize].rank, layer)
            })
            .collect();
        let tiles = blended(side, &order, sets.len());
        let mut repeats = [Vec4::ONE; blend::MAX_TERRAINS];
        for (r, k) in repeats.iter_mut().zip(&kinds) {
            *r = Vec4::new(k.repeat[0], k.repeat[1], 0.0, 0.0);
        }
        let textures = textures::texture_array(kinds.into_iter().map(|k| k.image).collect());
        let grid = FogGrid::new(ground.size(), game.terrain_block_size());
        PreparedGround {
            mesh: ground_mesh(ground, side),
            layers: blend::Layers {
                repeats,
                edge: Vec4::new(ground.size(), fade, CELL_SIZE, 0.0),
                light: {
                    let [ambient, diffuse] = game.terrain_light();
                    Vec4::new(ambient, diffuse, 0.0, 0.0)
                },
                fog: grid.uniform(),
            },
            textures,
            masks: load_masks(game, &sets),
            tiles,
            fog: fog::fog_image(&grid),
            grid,
        }
    });
    Prepared {
        ground: land,
        water,
        shade: game.shadow_shade(),
        sun: MapSun::filling(ground),
    }
}

/// What every tile shows, by its place in `order`, which ranks the map's
/// terrains and gives each one's layer of the texture array. `sets`
/// transition sets have masks; without any, each tile shows only its own
/// terrain.
fn blended(side: usize, order: &[(Rank, u32)], sets: usize) -> Image {
    let tiles: Vec<_> = (order.iter().enumerate())
        .map(|(k, &own)| {
            if sets == 0 {
                let alone = blend::Layer {
                    terrain: own.1,
                    mask: None,
                };
                return (0, vec![alone]);
            }
            let layers = blend::layers(|east, north| {
                let x = (k % side).checked_add_signed(east as isize)?;
                let y = (k / side).checked_add_signed(north as isize)?;
                (x < side && y < side).then(|| order[y * side + x])
            });
            let layers = (layers.into_iter())
                .map(|l| blend::Layer {
                    terrain: l.terrain.1,
                    mask: l.mask,
                })
                .collect();
            (blend::mask_set(k, sets), layers)
        })
        .collect();
    blend::tile_image(side, &tiles)
}

/// Every mask of each transition set, `prefixes` starting their files'
/// paths.
fn load_masks(game: &GameData, prefixes: &[String]) -> Image {
    let mut masks: Vec<Image> = (prefixes.iter())
        .flat_map(|prefix| blend::MASKS.map(|parts| format!("{prefix}{parts}.tga")))
        .map(|path| {
            load_texture(game, &path, MASK_SIZE).unwrap_or_else(|| {
                warn!("transition mask {path} missing");
                solid([1.0; 3], MASK_SIZE)
            })
        })
        .collect();
    if masks.is_empty() {
        warn!("no terrain transition masks");
        masks.push(solid([1.0; 3], MASK_SIZE));
    }
    blend::mask_image(masks)
}

/// Quads for every tile. The shader finds what each shows by where it is.
fn ground_mesh(ground: &Ground, side: usize) -> Mesh {
    let corners =
        || (0..side * side).flat_map(|k| CORNERS.map(|(dx, dy)| (k % side + dx, k / side + dy)));
    let positions: Vec<_> = corners()
        .map(|(x, y)| {
            let (east, north) = (x as f32 * CELL_SIZE, y as f32 * CELL_SIZE);
            world(east, north, ground.at(x, y)).to_array()
        })
        .collect();
    let normals = corners().map(|(x, y)| normal(ground, x, y)).collect();
    let uvs = vec![[0.0, 0.0]; positions.len()];
    let flips: Vec<bool> = (0..side * side)
        .map(|k| flip(ground, k % side, k / side))
        .collect();
    quads(positions, normals, uvs, &flips)
}

/// The water surface over every tile that touches water, coloured by the
/// depth of the bed below each vertex as the game does: clear at the shore,
/// so it fades in where the bank cuts it off. Within `fade` of the map's
/// edge it darkens to opaque black, as the ground does.
fn water_mesh(ground: &Ground, tiles: &[(usize, usize)], colors: &[DepthColor], fade: f32) -> Mesh {
    let mut positions = Vec::with_capacity(tiles.len() * 4);
    let mut vertex_colors = Vec::with_capacity(tiles.len() * 4);
    for &(x, y) in tiles {
        for (cx, cy) in CORNERS.map(|(dx, dy)| (x + dx, y + dy)) {
            let (wx, wy) = (cx as f32 * CELL_SIZE, cy as f32 * CELL_SIZE);
            let surface = ground.surface[cy * ground.side + cx] - SHORE_DROP;
            positions.push(world(wx, wy, surface).to_array());
            let ([r, g, b], a) = at_depth(colors, surface - ground.at(cx, cy));
            let lit = edge_light(ground.size(), fade, [wx, wy]);
            vertex_colors.push([r * lit, g * lit, b * lit, a + (1.0 - a) * (1.0 - lit)]);
        }
    }
    let normals = meshes::up(positions.len());
    let uvs = vec![[0.0, 0.0]; positions.len()];
    let flips: Vec<bool> = tiles.iter().map(|&(x, y)| flip(ground, x, y)).collect();
    quads(positions, normals, uvs, &flips)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vertex_colors)
}

/// How lit a world position is, from 1 down to 0 at the edge of a map of
/// `size` over the last `fade` of it; matches `edge_light` in the shader.
fn edge_light(size: f32, fade: f32, [x, y]: [f32; 2]) -> f32 {
    if fade <= 0.0 {
        return 1.0;
    }
    let d = x.min(y).min(size - x).min(size - y);
    let t = (d / fade).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Interpolates the colour and alpha for a depth, holding the end values
/// beyond the first and last.
fn at_depth(colors: &[DepthColor], depth: f32) -> ([f32; 3], f32) {
    let next = colors.partition_point(|c| c.depth <= depth);
    let (a, b) = match next {
        0 => (colors[0], colors[0]),
        n if n == colors.len() => (colors[n - 1], colors[n - 1]),
        n => (colors[n - 1], colors[n]),
    };
    let t = if b.depth > a.depth {
        (depth - a.depth) / (b.depth - a.depth)
    } else {
        0.0
    };
    let mix = |x: f32, y: f32| x + (y - x) * t;
    (
        [0, 1, 2].map(|i| mix(a.color[i], b.color[i])),
        mix(a.alpha, b.alpha),
    )
}

/// Quads of four `CORNERS` each, split along the diagonal [`flip`]
/// picks for their tile.
fn quads(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    flips: &[bool],
) -> Mesh {
    let indices = flips
        .iter()
        .zip((0..).step_by(4))
        .flat_map(|(&flip, i)| match flip {
            false => [i, i + 1, i + 2, i, i + 2, i + 3],
            true => [i, i + 1, i + 3, i + 1, i + 2, i + 3],
        })
        .collect();
    meshes::triangles(positions, normals, uvs, indices)
}

/// Every frame of a water animation, as array layers.
fn load_frames(game: &GameData, animation: &TextureAnimation) -> Vec<Image> {
    let mut frames = Vec::new();
    loop {
        let name = animation.frame(frames.len());
        // A path with no number in it names one frame, however often.
        if !frames.is_empty() && name == animation.frame(0) {
            break;
        }
        let Some(frame) = load_texture(game, &name, FRAME_SIZE) else {
            break;
        };
        frames.push(frame);
    }
    if frames.is_empty() {
        warn!("water has no frames to show in {}", animation.frames);
    }
    frames
}

/// Decodes a texture into a square, mipmapped array layer of side `n`.
fn load_texture(game: &GameData, name: &str, n: usize) -> Option<Image> {
    let image = textures::read(game, name, CompressedImageFormats::BC, false)?;
    let image = textures::rgba8(image)?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let src = image.data?;
    // Nearest-neighbour resampling: the textures are 128 or 256 square.
    let data = (0..n * n)
        .flat_map(|i| {
            let (x, y) = (i % n * w / n, i / n * h / n);
            let p = (y * w + x) * 4;
            [src[p], src[p + 1], src[p + 2], src[p + 3]]
        })
        .collect();
    Some(textures::layer_image(data, n))
}

/// A single-colour array layer of side `n`, for a missing texture.
fn solid(color: [f32; 3], n: usize) -> Image {
    let [r, g, b] = color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    textures::layer_image([r, g, b, 255].repeat(n * n), n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normals_lean_the_same_at_the_edge_of_a_slope() {
        // Rising a unit per vertex eastwards, all the way across.
        let side = 5;
        let ground = Ground::from_heights((0..side * side).map(|i| (i % side) as f32).collect());
        let inside = normal(&ground, 2, 2);
        assert!(inside[0] < 0.0 && inside[2] == 0.0);
        for (x, y) in [(0, 2), (4, 2), (2, 0), (2, 4), (0, 0), (4, 4)] {
            assert_eq!(normal(&ground, x, y), inside, "{x},{y}");
        }
    }
}
