//! The water surface's material: its depth colours over an animated texture.

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

use crate::GroundFog;

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, Water>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[uniform(100, WaterUniform)]
pub struct Water {
    /// Texture repeat in world units (xy), frames per second (z) and the
    /// number of frames (w).
    pub animation: Vec4,
    /// How far the wind has carried the texture, in repeats.
    pub drift: Vec2,
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub frames: Handle<Image>,
    /// The [`GroundFog`] that dims it, if any does.
    #[texture(103)]
    #[sampler(104)]
    pub(crate) fog: Option<Handle<Image>>,
    /// [`GroundFog::scale`] of that fog.
    pub(crate) fog_scale: f32,
}

impl Water {
    /// Playing `frames` as `animation` says, not yet carried anywhere by
    /// the wind, and dimmed by `fog`.
    pub(crate) fn new(animation: Vec4, frames: Handle<Image>, fog: Option<&GroundFog>) -> Water {
        Water {
            animation,
            drift: Vec2::ZERO,
            frames,
            fog: fog.map(|f| f.image.clone()),
            fog_scale: fog.map_or(0.0, GroundFog::scale),
        }
    }
}

/// [`Water`]'s uniform as the shader reads it.
#[derive(ShaderType)]
pub struct WaterUniform {
    params: Vec4,
    drift: Vec4,
    fog_scale: Vec4,
}

impl From<&Water> for WaterUniform {
    fn from(w: &Water) -> WaterUniform {
        WaterUniform {
            params: w.animation,
            drift: w.drift.extend(0.0).extend(0.0),
            fog_scale: Vec4::new(w.fog_scale, 0.0, 0.0, 0.0),
        }
    }
}

impl MaterialExtension for Water {
    fn fragment_shader() -> ShaderRef {
        "embedded://tgrender/water.wesl".into()
    }

    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // The bias is only for sorting: the surface's depth stays as it is.
        if let Some(depth) = &mut descriptor.depth_stencil {
            depth.bias.constant = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_is_stretched_over_the_whole_map() {
        let fog = GroundFog::new(Handle::default(), 256.0);
        let water = |fog| Water::new(Vec4::ONE, Handle::default(), fog);
        assert_eq!(water(Some(&fog)).fog.as_ref(), Some(&fog.image));
        let scale = |fog| WaterUniform::from(&water(fog)).fog_scale.x;
        assert_eq!(scale(Some(&fog)) * 256.0, 1.0);
        assert_eq!(scale(None), 0.0);
    }
}
