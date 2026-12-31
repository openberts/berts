// Decal shader: lit as a StandardMaterial is, then dimmed by the fog of war
// as the ground beneath is.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct Fogged {
    // Fog texture widths per world unit (x).
    scale: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> fogged: Fogged;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var fog: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var fog_sampler: sampler;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );
    var c = pbr_input.material.base_color;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        c = apply_pbr_lighting(pbr_input);
    }

    // Game space: x east, y north.
    let ground = vec2(in.world_position.x, -in.world_position.z);
    let light = textureSample(fog, fog_sampler, ground * fogged.scale.x).r;
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4(c.rgb * light, c.a));
    return out;
}
