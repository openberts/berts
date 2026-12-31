// Additive and multiplying models: lit as lighting.wesl lights them, then
// scaled by their source factor.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
};
import package::lighting::{Highlight, light, shine, texel};

struct Glow {
    // Lit::ambient.
    ambient: vec4<f32>,
    // Source factor (x): 0 one, 1 the colour, 2 alpha.
    source: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> glow: Glow;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> highlight: Highlight;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(in, is_front);
    let base = pbr_input.material.base_color;
    let lit = light(pbr_input, glow.ambient, texel(base.rgb, in), in.instance_index).rgb;
    let c = saturate(lit + shine(pbr_input, highlight, in.instance_index));
    var added = c;
    if glow.source.x == 1.0 {
        added = c * c;
    } else if glow.source.x == 2.0 {
        added = c * base.a;
    }

    var out: FragmentOutput;
    // Alpha 1 so the blend's premultiply leaves the colour be.
    out.color = main_pass_post_lighting_processing(pbr_input, vec4(added, 1.0));
    return out;
}
