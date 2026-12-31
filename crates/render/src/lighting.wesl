// Lighting as the game gives it: the sun's light as a StandardMaterial takes
// it, and the ambient light reflected at `ambient` times the base colour,
// undamped (see lit.rs), all capped at 1 before the texture multiplies it
// (docs/spec/lighting.toml#light-cap). Unlit materials show their base
// colour as it is. The fog of war dims the material's own colours, by the
// mesh's tag (see shade.rs).

import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_functions::get_tag,
    mesh_view_bindings::{lights, view},
    pbr_bindings::material,
    pbr_functions::apply_pbr_lighting,
    pbr_types::{PbrInput, STANDARD_MATERIAL_FLAGS_UNLIT_BIT},
};

// The texture's own colour in `base`, the base colour at a fragment. White
// in a channel the material has none of, which only its glow lights, and
// that's never past 1.
fn texel(base: vec3<f32>, in: VertexOutput) -> vec3<f32> {
    var plain = material.base_color.rgb;
    @if(VERTEX_COLORS) {
        plain *= in.color.rgb;
    }
    let least = vec3(1e-8);
    return select(vec3(1.0), base / max(plain, least), plain > least);
}

// highlight.rs's.
struct Highlight {
    material: vec4<f32>,
    light: vec4<f32>,
    towards: vec4<f32>,
}

// The light a shape shines with, which its texture doesn't tint
// (docs/spec/lighting.toml#highlight-brightness).
fn shine(input: PbrInput, highlight: Highlight, instance: u32) -> vec3<f32> {
    let towards = highlight.towards.xyz;
    let halfway = towards + normalize(view.world_position - input.world_position.xyz);
    let facing = dot(input.N, normalize(halfway));
    if all(highlight.material.rgb * highlight.light.rgb == vec3(0.0))
        || dot(input.N, towards) <= 0.0 || facing <= 0.0 {
        return vec3(0.0);
    }
    let shade = 1.0 - f32(get_tag(instance)) / 255.0;
    let colour = highlight.material.rgb * shade * highlight.light.rgb;
    return saturate(colour * pow(facing, highlight.material.w));
}

// `ambient` is Lit::ambient, `texel` what the light is seen in.
fn light(input: PbrInput, ambient: vec4<f32>, texel: vec3<f32>, instance: u32) -> vec4<f32> {
    let base = input.material.base_color;
    let shade = 1.0 - f32(get_tag(instance)) / 255.0;
    let kept = ambient.w != 0.0;
    let base_shade = select(shade, 1.0, kept);
    if (input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        return vec4(base.rgb * base_shade, base.a);
    }
    // Bevy's own ambient term goes, for ours.
    var pbr_input = input;
    pbr_input.diffuse_occlusion = vec3(0.0);
    if kept {
        pbr_input.material.emissive = vec4(
            input.material.emissive.rgb * shade,
            input.material.emissive.a,
        );
    }
    let c = apply_pbr_lighting(pbr_input);
    let reflected = base.rgb * ambient.rgb * lights.ambient_color.rgb * view.exposure;
    return vec4(min((c.rgb + reflected) * base_shade, texel), c.a);
}
