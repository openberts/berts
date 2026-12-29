// Lit models, lit as lighting.wesl lights them at the material's own
// ambient colour. Shapes that blend while writing depth use it too.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
};
import package::lighting::light;

struct Lit {
    // Lit::ambient.
    ambient: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> lit: Lit;
// Lit::capped.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> capped: vec4<f32>;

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
    var out: FragmentOutput;
    var c = light(pbr_input, lit.ambient, in.instance_index);
    if capped.w != 0.0 {
        // A channel with no colour of its own has only its glow, which is
        // never past 1.
        let texel = pbr_input.material.base_color.rgb / max(capped.rgb, vec3(1e-4));
        c = vec4(select(c.rgb, min(c.rgb, texel), capped.rgb > vec3(0.0)), c.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, c);
    return out;
}
