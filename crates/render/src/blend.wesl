// Ground shader: draws each tile's terrains over one another through
// transition masks, then lights the result like a StandardMaterial. blend.rs
// says what the textures hold.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct Layers {
    repeats: array<vec4<f32>, 256>,
    // The map's size (x), its fade (y) and a tile's size (z).
    edge: vec4<f32>,
    // Share of the sun's ambient (x) and diffuse (y) light reflected.
    light: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> layers: Layers;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var textures_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var masks: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var masks_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var fog: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var fog_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var tiles: texture_2d_array<u32>;

// `across` and `up` are how `ground` changes from pixel to pixel, taken
// where every pixel does, as sampling in a loop can't work them out.
fn terrain(kind: u32, ground: vec2<f32>, across: vec2<f32>, up: vec2<f32>) -> vec3<f32> {
    let scale = vec2(1.0, -1.0) / layers.repeats[kind].xy;
    return textureSampleGrad(
        textures, textures_sampler, ground * scale, kind, across * scale, up * scale,
    ).rgb;
}

// A mask's alpha `at` so far east and north of the tile's middle, from
// -0.5 to 0.5, undoing how it's laid: its turns, then its flip.
fn mask(index: u32, laid: u32, at: vec2<f32>) -> f32 {
    var p = at;
    for (var i = 0u; i < laid % 4u; i++) {
        p = vec2(-p.y, p.x);
    }
    if laid >= 4u {
        p.y = -p.y;
    }
    return textureSampleLevel(masks, masks_sampler, vec2(0.5 + p.x, 0.5 - p.y), index, 0.0).a;
}

// The terrains of the tile at `ground`, each over those before it.
fn blended(ground: vec2<f32>) -> vec3<f32> {
    let across = dpdx(ground);
    let up = dpdy(ground);
    let last = vec2<f32>(textureDimensions(tiles)) - 1.0;
    let tile = clamp(floor(ground / layers.edge.z), vec2(0.0), last);
    let at = ground / layers.edge.z - tile - 0.5;

    var color = vec3(0.0);
    for (var i = 0u; i < textureNumLayers(tiles); i++) {
        let layer = textureLoad(tiles, vec2<u32>(tile), i, 0);
        if layer.w == 0u {
            break;
        }
        let over = terrain(layer.x, ground, across, up);
        if i == 0u {
            color = over;
        } else {
            color = mix(color, over, mask(layer.y, layer.z, at));
        }
    }
    return color;
}

// 1 inside the map, falling to 0 at its edge; matches terrain.rs.
fn edge_light(world: vec2<f32>) -> f32 {
    let size = layers.edge.x;
    let fade = layers.edge.y;
    if fade <= 0.0 {
        return 1.0;
    }
    let d = min(min(world.x, world.y), min(size - world.x, size - world.y));
    return smoothstep(0.0, fade, d);
}

// How brightly the fog of war lets the ground show, from one texel a tile.
fn fog_light(world: vec2<f32>) -> f32 {
    return textureSample(fog, fog_sampler, world / layers.edge.x).r;
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Game space: x east, y north.
    let ground = vec2(in.world_position.x, -in.world_position.z);
    let c = blended(ground);
    // ambient × a + diffuse × d is d × (ambient × a / d + diffuse).
    pbr_input.material.base_color = vec4(c * layers.light.y, 1.0);
    pbr_input.diffuse_occlusion = vec3(layers.light.x / max(layers.light.y, 1e-4));

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = vec4(out.color.rgb * edge_light(ground) * fog_light(ground), out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
