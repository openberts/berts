//! The ground's material, and how terrains blend where they meet
//! ([terrain-blending]).
//!
//! [terrain-blending]: ../../../docs/spec/terrain-blending.toml

use std::sync::LazyLock;

use bevy::image::ImageSampler;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType, TextureFormat};
use bevy::shader::ShaderRef;

use crate::textures;

pub type GroundMaterial = ExtendedMaterial<StandardMaterial, Blend>;

/// The most terrains a map's ground can have; matches `blend.wesl`.
pub(crate) const MAX_TERRAINS: usize = 256;

/// The masks a transition set has, by the parts of a tile each covers
/// ([terrain-blending#mask-files]). Every other pattern is one of these
/// turned or flipped.
///
/// [terrain-blending#mask-files]: ../../../docs/spec/terrain-blending.toml
pub(crate) const MASKS: [&str; 33] = [
    "5",
    "15",
    "25",
    "125",
    "1235",
    "245",
    "1245",
    "345",
    "2345",
    "12345",
    "456",
    "1456",
    "2456",
    "12456",
    "123456",
    "357",
    "2357",
    "23457",
    "123457",
    "2567",
    "23567",
    "14567",
    "24567",
    "124567",
    "34567",
    "234567",
    "1234567",
    "24568",
    "124568",
    "1234568",
    "2345678",
    "12345678",
    "123456789",
];

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct Blend {
    #[uniform(100)]
    pub layers: Layers,
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub textures: Handle<Image>,
    /// The alpha of each of [`MASKS`], a transition set after another.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    pub masks: Handle<Image>,
    /// How brightly each tile shows through the fog of war, one texel a
    /// tile, row-major from the south-west corner.
    #[texture(105)]
    #[sampler(106)]
    pub fog: Handle<Image>,
    /// What each tile shows, as [`tile_image`] makes it.
    #[texture(107, dimension = "2d_array", sample_type = "u_int")]
    pub tiles: Handle<Image>,
}

#[derive(ShaderType, Debug, Clone)]
pub struct Layers {
    /// Size of one repeat of each terrain's texture (xy), in world units.
    pub repeats: [Vec4; MAX_TERRAINS],
    /// The map's size (x), how far in from its edge it fades to black (y),
    /// no fade if 0, and a tile's size (z), in world units.
    pub edge: Vec4,
    /// How much of the sun's ambient (x) and diffuse (y) light the ground
    /// reflects.
    pub light: Vec4,
}

impl MaterialExtension for Blend {
    fn fragment_shader() -> ShaderRef {
        "embedded://tgrender/blend.wesl".into()
    }
}

/// A set of a tile's nine parts, numbered as on a number pad with north at
/// the top: part 1 is the lowest bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Parts(u16);

impl Parts {
    const MIDDLE: u8 = 5;
    /// Each edge with the corners at its ends.
    const EDGES: [(u8, [u8; 2]); 4] = [(2, [1, 3]), (4, [1, 7]), (6, [3, 9]), (8, [7, 9])];

    fn has(self, part: u8) -> bool {
        self.0 >> (part - 1) & 1 == 1
    }

    fn with(self, part: u8) -> Self {
        Parts(self.0 | 1 << (part - 1))
    }

    /// From digits, as in the name of a mask's file.
    fn named(digits: &str) -> Self {
        digits
            .bytes()
            .fold(Self::default(), |p, d| p.with(d - b'0'))
    }

    /// Where these parts end up when each moves from `(east, north)` of the
    /// middle to where `to` says.
    fn moved(self, to: impl Fn(i8, i8) -> (i8, i8)) -> Self {
        (1..=9)
            .filter(|&p| self.has(p))
            .fold(Self::default(), |moved, p| {
                let (east, north) = offset(p);
                let (east, north) = to(east, north);
                moved.with((5 + east + 3 * north) as u8)
            })
    }
}

/// How far east and north of the middle a part is.
fn offset(part: u8) -> (i8, i8) {
    let i = part as i8 - 1;
    (i % 3 - 1, i / 3 - 1)
}

/// One of [`MASKS`], and how it's laid on a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mask {
    /// Its place in [`MASKS`].
    file: u8,
    /// North and south are swapped, before it's turned.
    flipped: bool,
    /// Quarter turns clockwise.
    turns: u8,
}

/// The mask for a pattern ([terrain-blending#mask-choice]).
///
/// [terrain-blending#mask-choice]: ../../../docs/spec/terrain-blending.toml
fn mask(pattern: Parts) -> Option<Mask> {
    static BY_PATTERN: LazyLock<[Option<Mask>; 512]> = LazyLock::new(|| {
        let mut found = [None; 512];
        for (file, digits) in (0..).zip(MASKS) {
            for flipped in [false, true] {
                let mut parts = Parts::named(digits);
                if flipped {
                    parts = parts.moved(|east, north| (east, -north));
                }
                for turns in 0..4 {
                    found[parts.0 as usize].get_or_insert(Mask {
                        file,
                        flipped,
                        turns,
                    });
                    parts = parts.moved(|east, north| (north, -east));
                }
            }
        }
        found
    });
    BY_PATTERN[pattern.0 as usize]
}

/// A terrain a tile shows, and the mask it's drawn through; none for the
/// lowest, which covers the tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layer<T> {
    pub terrain: T,
    pub mask: Option<Mask>,
}

/// What a tile shows, lowest first ([terrain-blending#layers]), `T`
/// ordering terrains by priority and `tile` giving the terrain of the tile
/// so far east and north of it, itself included, if it's on the map.
///
/// [terrain-blending#layers]: ../../../docs/spec/terrain-blending.toml
pub(crate) fn layers<T: Ord + Copy>(tile: impl Fn(i8, i8) -> Option<T>) -> Vec<Layer<T>> {
    let parts: [T; 9] = std::array::from_fn(|i| {
        let (east, north) = offset(i as u8 + 1);
        // The four tiles round a corner; two of them, twice, for an edge.
        let round = [0, east].into_iter().flat_map(|e| [(e, 0), (e, north)]);
        let lowest = round.filter_map(|(e, n)| tile(e, n)).min();
        lowest.expect("the tile itself is on the map")
    });
    let mut terrains = parts.to_vec();
    terrains.sort_unstable();
    terrains.dedup();
    let masked = |terrain: T| {
        let corners_and_edges = (1..=9)
            .filter(|&p| parts[p as usize - 1] == terrain)
            .fold(Parts::default(), Parts::with);
        let pattern = Parts::EDGES
            .into_iter()
            .filter(|(_, ends)| ends.iter().all(|&c| corners_and_edges.has(c)))
            .fold(corners_and_edges.with(Parts::MIDDLE), |p, (edge, _)| {
                p.with(edge)
            });
        mask(pattern)
    };
    (terrains.iter().enumerate())
        .map(|(i, &terrain)| Layer {
            terrain,
            mask: (i > 0).then(|| masked(terrain)).flatten(),
        })
        .collect()
}

/// Which of a biome's `sets` transition sets the tile with row-major index
/// `k` takes its masks from ([terrain-blending#mask-set]).
///
/// [terrain-blending#mask-set]: ../../../docs/spec/terrain-blending.toml
pub(crate) fn mask_set(k: usize, sets: usize) -> usize {
    tgmap::tile_roll(k) as usize % sets
}

/// What every tile shows, for the shader: a texel a tile, row-major from
/// the south-west corner, and an array layer for each terrain drawn, lowest
/// first. A texel holds the terrain, its mask's layer in [`Blend::masks`],
/// how that's laid (quarter turns, plus 4 if flipped), and whether there's
/// anything to draw. `tiles` gives each tile's transition set and layers.
pub(crate) fn tile_image(side: usize, tiles: &[(usize, Vec<Layer<u32>>)]) -> Image {
    let depth = tiles.iter().map(|(_, l)| l.len()).max().unwrap_or(1);
    let texels = (0..depth).flat_map(|d| {
        tiles.iter().flat_map(move |(set, layers)| {
            let Some(layer) = layers.get(d) else {
                return [0; 4];
            };
            let (mask, laid) = layer.mask.map_or((0, 0), |m| {
                let file = set * MASKS.len() + m.file as usize;
                (file as u16, m.turns as u16 + 4 * m.flipped as u16)
            });
            [layer.terrain as u16, mask, laid, 1]
        })
    });
    textures::array_image(
        texels.flat_map(u16::to_ne_bytes).collect(),
        UVec2::splat(side as u32),
        1,
        TextureFormat::Rgba16Uint,
        depth as u32,
    )
}

/// Stacks mask images for [`Blend::masks`].
pub(crate) fn mask_image(masks: Vec<Image>) -> Image {
    let mut image = textures::texture_array(masks);
    // A mask covers exactly one tile, so its edges don't wrap.
    image.sampler = ImageSampler::linear();
    image
}

/// A fog of `side` texels a side, blended between tiles, from how brightly
/// each tile shows, row-major from the south-west corner: 255 for as it
/// is.
pub fn fog_image(side: usize, light: Vec<u8>) -> Image {
    let size = UVec2::splat(side.max(1) as u32);
    let mut image = textures::image_2d(size, 1, light, TextureFormat::R8Unorm);
    // Clamped at the edges, as Bevy's default address mode is, so the
    // map's borders don't take the far side's fog.
    image.sampler = ImageSampler::linear();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &str = include_str!("../../../docs/spec/terrain-blending.toml");

    #[test]
    fn masks_are_chosen_as_the_table_says() {
        // `terrain-blending#mask-table`
        let rows = SPEC
            .lines()
            .filter(|l| l.starts_with("| ") && l.as_bytes()[2].is_ascii_digit());
        let mut patterns = 0;
        for (file, row) in (0..).zip(rows) {
            let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
            assert_eq!(cells[0], MASKS[file as usize]);
            for (i, cell) in (0..).zip(&cells).filter(|(_, c)| !c.is_empty()) {
                let expected = Mask {
                    file,
                    flipped: i >= 4,
                    turns: i % 4,
                };
                assert_eq!(mask(Parts::named(cell)), Some(expected), "{cell}");
                patterns += 1;
            }
        }
        assert_eq!(patterns, 161);
        assert_eq!((0..512).filter_map(|p| mask(Parts(p))).count(), 161);
    }

    /// The layers of the middle of three rows of tiles, north first.
    fn shown(rows: [&str; 3]) -> String {
        let at = |east: i8, north: i8| {
            let tile = rows[(1 - north) as usize].as_bytes()[(1 + east) as usize];
            (tile != b'.').then_some(tile as char)
        };
        let layers = layers(at);
        let name = |l: &Layer<char>| match l.mask {
            Some(m) => {
                let flipped = if m.flipped { " flipped" } else { "" };
                let file = MASKS[m.file as usize];
                format!("{} {file}{flipped} {}", l.terrain, m.turns as u32 * 90)
            }
            None => l.terrain.to_string(),
        };
        layers.iter().map(name).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn tiles_show_the_terrains_that_meet_there() {
        // `terrain-blending#worked-tiles`
        for (tiles, expected) in [
            (["aaa", "aba", "aaa"], "a, b 5 0"),
            (["aba", "aab", "aaa"], "a"),
            (["abb", "abb", "abb"], "a, b 123456 270"),
            (["abb", "bbb", "bbb"], "a, b 12345678 270"),
            (["bba", "bbb", "abb"], "a, b 2345678 0"),
            (["bcc", "bcc", "aaa"], "a, b 125 90, c 1245 180"),
            (["cca", "ccc", "bcb"], "a, b 1235 0, c 124568 90"),
            (["...", ".ba", ".aa"], "a, b 1245 90"),
        ] {
            assert_eq!(shown(tiles), expected, "{tiles:?}");
        }
    }

    #[test]
    fn every_terrain_that_meets_is_drawn() {
        // `terrain-blending#layers`
        assert_eq!(shown(["aeb", "fif", "cgd"]).split(", ").count(), 8);
    }

    #[test]
    fn every_pattern_of_neighbours_has_a_mask() {
        // Three terrains below the tile's own, or its own, all round.
        for i in 0..4_usize.pow(8) {
            let at = |east: i8, north: i8| {
                let part = (4 + east + 3 * north) as u32;
                if part == 4 {
                    return Some(3);
                }
                let n = part - (part > 4) as u32;
                Some(i / 4_usize.pow(n) % 4)
            };
            let layers = layers(at);
            assert!(layers[1..].iter().all(|l| l.mask.is_some()), "{i}");
        }
    }

    #[test]
    fn tiles_vary_which_transition_set_they_use() {
        // `terrain-blending#mask-set`
        assert_eq!(mask_set(0, 2), 1);
        assert_eq!(mask_set(1, 2), 1);
        assert_eq!(mask_set(3 * 256 + 7, 2), 0);
        assert_eq!(mask_set(3 * 256 + 7, 1), 0);
    }
}
