// Water shader: the vertex colour (depth tint and edge fade), lit like a
// StandardMaterial, times the current frame of the water's animation, tiled
// in world space and carried along by the wind, then dimmed by the fog of war
// as the ground is.

import bevy_pbr::render::{
    mesh_view_bindings::globals,
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
import package::fog::fog_light;

struct Animation {
    // Texture repeat in world units (xy), frames per second (z) and the
    // number of frames (w).
    params: vec4<f32>,
    // How far the wind has carried the texture, in repeats (xy).
    drift: vec4<f32>,
    // The fog's grid, as fog.wesl takes it.
    fog_grid: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> animation: Animation;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var frames: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var frames_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var fog: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var fog_sampler: sampler;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Game space: x east, y north; unlike the ground's, v runs north.
    let place = vec2(in.world_position.x, -in.world_position.z);
    let uv = place / animation.params.xy + animation.drift.xy;
    let count = u32(animation.params.w);
    let frame = u32(globals.time * animation.params.z) % count;
    let t = textureSample(frames, frames_sampler, uv, frame);

    // The depth colour is lit on its own and capped, and only then takes
    // the texture's colour, which darkens it a good deal.
    let lit = apply_pbr_lighting(pbr_input);
    let light = fog_light(fog, fog_sampler, animation.fog_grid, place);
    var out: FragmentOutput;
    out.color = vec4(saturate(lit.rgb) * t.rgb * light, lit.a * t.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
