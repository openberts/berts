//! Models that blend by adding to what's behind them, such as ripples and
//! glows, drawn the way the game adds them, or by multiplying it, as
//! shadows do.

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use nif::BlendFactor;

use crate::highlight::Highlight;

pub type GlowMaterial = ExtendedMaterial<StandardMaterial, Glow>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct Glow {
    #[uniform(100)]
    params: GlowParams,
    #[uniform(101)]
    pub highlight: Highlight,
}

#[derive(ShaderType, Debug, Clone)]
struct GlowParams {
    /// As [`crate::lit::Lit::ambient`].
    ambient: Vec4,
    /// What scales the colour it adds (x), as the shader numbers it.
    source: Vec4,
}

impl Glow {
    /// `None` for a source factor the shader doesn't draw.
    pub fn new(ambient: Vec4, source: BlendFactor) -> Option<Self> {
        let source = match source {
            BlendFactor::One => 0.0,
            BlendFactor::Color => 1.0,
            BlendFactor::Alpha => 2.0,
            BlendFactor::Other(_) => return None,
        };
        Some(Glow {
            params: GlowParams {
                ambient,
                source: Vec4::X * source,
            },
            highlight: Highlight::default(),
        })
    }

    pub(crate) fn shining(self, highlight: Highlight) -> Self {
        Glow { highlight, ..self }
    }
}

impl MaterialExtension for Glow {
    fn fragment_shader() -> ShaderRef {
        "embedded://tgrender/glow.wesl".into()
    }
}
