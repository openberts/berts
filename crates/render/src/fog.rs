//! The fog of war over a map, as what it dims is given it
//! ([fog](../../../docs/spec/fog.toml#shade-points)).

use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use crate::textures;

/// Points the shade is worked out at for each world unit of a patch's side.
const POINTS_PER_UNIT: f32 = 2.0;

/// The points a map's shade is worked out at: each square patch of ground
/// has its own, the outermost on its sides, so patches side by side both
/// have points where they meet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogGrid {
    /// World units across a patch.
    patch: f32,
    /// Patches along each side of the map.
    across: usize,
    /// Points along each side of a patch.
    points: usize,
}

impl FogGrid {
    /// For a map `size` world units across, in patches of `patch`.
    pub fn new(size: f32, patch: f32) -> FogGrid {
        FogGrid {
            patch,
            across: ((size / patch).ceil() as usize).max(1),
            points: ((patch * POINTS_PER_UNIT) as usize).max(2),
        }
    }

    /// Points along each side of the map, and texels along the picture's.
    pub fn side(&self) -> usize {
        self.across * self.points
    }

    /// Patches along each side of the map.
    pub fn across(&self) -> usize {
        self.across
    }

    /// Each point of the patch at `[x, y]`, counted in patches: its place in
    /// the picture, row-major from the south-west corner, and how far it is
    /// across the patch and up it, from 0 to 1.
    pub fn within(&self, [x, y]: [usize; 2]) -> impl Iterator<Item = (usize, [f32; 2])> + use<> {
        let (points, side) = (self.points, self.side());
        let share = move |p: usize| p as f32 / (points - 1) as f32;
        (0..points * points).map(move |i| {
            let [px, py] = [i % points, i / points];
            let place = (y * points + py) * side + x * points + px;
            (place, [share(px), share(py)])
        })
    }

    /// The place in the picture of the point nearest `at`, of those of the
    /// patch it's in.
    pub fn nearest(&self, at: [f32; 2]) -> usize {
        let [x, y] = at.map(|v| {
            let v = v / self.patch;
            let patch = v.floor().clamp(0.0, (self.across - 1) as f32);
            let along = (v - patch).clamp(0.0, 1.0) * (self.points - 1) as f32;
            patch as usize * self.points + along.round() as usize
        });
        y * self.side() + x
    }

    /// As `fog.wesl` takes it: patches per world unit (x), and points along
    /// a patch's side (y).
    pub(crate) fn uniform(&self) -> Vec4 {
        Vec4::new(1.0 / self.patch, self.points as f32, 0.0, 0.0)
    }
}

/// The fog of war over a map, which the game draws and the ground,
/// what's laid on it and the water are dimmed by.
#[derive(Resource, Clone)]
pub struct GroundFog {
    /// As [`fog_image`] makes it. Many materials share it, so it's
    /// written over rather than replaced, at the size it is.
    pub image: Handle<Image>,
    grid: FogGrid,
}

impl GroundFog {
    pub fn new(image: Handle<Image>, grid: FogGrid) -> GroundFog {
        GroundFog { image, grid }
    }

    /// [`FogGrid::uniform`] of a fog's grid, or what reads the same texel
    /// everywhere without one.
    pub(crate) fn uniform(fog: Option<&GroundFog>) -> Vec4 {
        fog.map_or(Vec4::Y, |f| f.grid.uniform())
    }
}

/// A picture of how brightly the ground shows at each of a grid's points,
/// 255 for as it is, which it does everywhere until written over.
pub fn fog_image(grid: &FogGrid) -> Image {
    let side = grid.side();
    let light = vec![255; side * side];
    let size = UVec2::splat(side as u32);
    let mut image = textures::image_2d(size, 1, light, TextureFormat::R8Unorm);
    image.sampler = ImageSampler::linear();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_side_by_side_both_have_points_where_they_meet() {
        // `fog#shade-points`: two patches of 8 units a side.
        let grid = FogGrid::new(16.0, 8.0);
        assert_eq!((grid.across(), grid.side()), (2, 32));
        let row: Vec<_> = grid.within([1, 0]).take(16).collect();
        assert_eq!(row[0], (16, [0.0, 0.0]));
        assert_eq!(row[15], (31, [1.0, 0.0]));
        assert!((row[1].1[0] * 4.0 - 4.0 / 15.0).abs() < 1e-6);
        assert_eq!(grid.within([0, 1]).next(), Some((16 * 32, [0.0, 0.0])));
    }

    #[test]
    fn the_nearest_point_is_one_of_the_patch_its_in() {
        // `fog#shade-points`: points are 8/15 of a unit apart.
        let grid = FogGrid::new(16.0, 8.0);
        let nearest = |x| grid.nearest([x, 0.0]);
        assert_eq!([0.0, 0.26, 0.27].map(nearest), [0, 0, 1]);
        assert_eq!([7.9, 8.0, 16.0].map(nearest), [15, 16, 31]);
        assert_eq!([-5.0, 20.0].map(nearest), [0, 31], "off the map");
        assert_eq!(grid.nearest([0.0, 8.0]), 16 * 32);
    }

    #[test]
    fn what_no_fog_dims_reads_one_texel() {
        let fog = GroundFog::new(Handle::default(), FogGrid::new(256.0, 8.0));
        let uniform = GroundFog::uniform(Some(&fog));
        assert_eq!([uniform.x, uniform.y], [0.125, 16.0]);
        assert_eq!(GroundFog::uniform(None).x, 0.0);
    }
}
