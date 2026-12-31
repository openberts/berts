// Team-coloured models: the texture's alpha says how much of its own colour
// shows, the rest is the owner's; the result is opaque and lit as
// lighting.wesl lights it.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
};
import package::lighting::{Highlight, light, shine, texel};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> team_colour: vec4<f32>;
// Lit::ambient.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> ambient: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> highlight: Highlight;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let base = pbr_input.material.base_color;
    let painted = vec4(mix(team_colour.rgb, base.rgb, base.a), 1.0);
    pbr_input.material.base_color = painted;
    let seen = mix(team_colour.rgb, texel(base.rgb, in), base.a);

    var out: FragmentOutput;
    var c = light(pbr_input, ambient, seen, in.instance_index);
    c = vec4(c.rgb + shine(pbr_input, highlight, in.instance_index), c.a);
    out.color = main_pass_post_lighting_processing(pbr_input, c);
    return out;
}
