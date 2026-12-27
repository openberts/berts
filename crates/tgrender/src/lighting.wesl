// Lighting as the game gives it: the sun's light as a StandardMaterial takes
// it, and the ambient light reflected at `ambient` times the base colour,
// undamped (see lit.rs). Unlit materials show their base colour as it is.
// The fog of war dims the material's own colours, by the mesh's tag (see
// shade.rs).

import bevy_pbr::render::{
    mesh_functions::get_tag,
    mesh_view_bindings::{lights, view},
    pbr_functions::apply_pbr_lighting,
    pbr_types::{PbrInput, STANDARD_MATERIAL_FLAGS_UNLIT_BIT},
};

// `ambient` is Lit::ambient.
fn light(input: PbrInput, ambient: vec4<f32>, instance: u32) -> vec4<f32> {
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
    return vec4((c.rgb + reflected) * base_shade, c.a);
}
