//! Models lit as the game lights them: the sun's light as Bevy's PBR gives
//! it, and ambient light reflected at the material's own ambient colour, the
//! lot [capped](../../../docs/spec/lighting.toml#light-cap).
//!
//! Bevy damps ambient light by a view-dependent factor that at full
//! roughness reflects only about half of it, which the game never does
//! ([lighting](../../../docs/spec/lighting.toml#unskinned-model-light)).

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

use crate::highlight::Highlight;

pub type LitMaterial = ExtendedMaterial<StandardMaterial, Lit>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(LitKey)]
pub struct Lit {
    /// The [`ambient_factor`] (rgb), and 1 where the base colour isn't the
    /// material's own, so the fog of war doesn't dim it (w).
    #[uniform(100)]
    pub ambient: Vec4,
    #[uniform(101)]
    pub highlight: Highlight,
    /// Whether it writes depth even though it blends with what's behind
    /// it, so it still hides its own farther parts.
    pub writes_depth: bool,
}

impl Lit {
    pub fn new(ambient: Vec4) -> Self {
        Lit {
            ambient,
            highlight: Highlight::default(),
            writes_depth: false,
        }
    }

    /// As [`Lit::new`], writing depth however it blends.
    pub fn writing_depth(ambient: Vec4) -> Self {
        Lit {
            writes_depth: true,
            ..Lit::new(ambient)
        }
    }
}

/// What tells [`Lit`]'s pipelines apart.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LitKey {
    writes_depth: bool,
}

impl From<&Lit> for LitKey {
    fn from(lit: &Lit) -> Self {
        LitKey {
            writes_depth: lit.writes_depth,
        }
    }
}

impl Default for Lit {
    fn default() -> Self {
        Lit::new(Vec3::ONE.extend(0.0))
    }
}

impl MaterialExtension for Lit {
    fn fragment_shader() -> ShaderRef {
        "embedded://tgrender/lit.wesl".into()
    }

    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if key.bind_group_data.writes_depth
            && let Some(depth) = &mut descriptor.depth_stencil
        {
            depth.depth_write_enabled = Some(true);
        }
        Ok(())
    }
}

/// How much ambient light a shape reflects, as a factor of its base colour,
/// given its material's `(ambient, diffuse)` colours and whether it has
/// vertex colours standing for both.
///
/// The base colour is the diffuse colour's [`lit_base`], so the factor is
/// ambient over that, channel by channel. Vertex colours standing for both
/// reflect ambient light as they do the sun's, as does a shape with no
/// material.
pub fn ambient_factor(colours: Option<([f32; 3], [f32; 3])>, vertex_coloured: bool) -> Vec3 {
    let Some((ambient, diffuse)) = colours.filter(|_| !vertex_coloured) else {
        return Vec3::ONE;
    };
    Vec3::from(ambient) / Vec3::from(lit_base(diffuse))
}

/// The base colour of a lit material of this `diffuse` colour: that, but
/// never quite black, so there's always something for [`ambient_factor`] to
/// scale, as K2's lake reflects ambient light alone.
pub fn lit_base(diffuse: [f32; 3]) -> [f32; 3] {
    diffuse.map(|d| d.max(1e-3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_is_reflected_in_proportion_to_the_diffuse_colour() {
        let (ambient, diffuse) = ([0.588, 0.3, 0.5], [0.588, 0.6, 0.0]);
        let factor = ambient_factor(Some((ambient, diffuse)), false);
        assert_eq!((factor.x, factor.y), (1.0, 0.5));
        // All of it, even where there's no diffuse colour.
        let reflected = factor * Vec3::from(lit_base(diffuse));
        assert!(reflected.distance(ambient.into()) < 1e-6);
    }

    #[test]
    fn vertex_colours_or_no_material_reflect_ambient_as_the_sun() {
        let colours = ([0.3; 3], [0.6; 3]);
        assert_eq!(ambient_factor(Some(colours), true), Vec3::ONE);
        assert_eq!(ambient_factor(None, false), Vec3::ONE);
    }
}
