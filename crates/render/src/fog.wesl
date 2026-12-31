// The fog of war's shade, read from the picture fog.rs makes.

// How brightly the fog lets what's at `ground` show, blended between the
// points of the patch it's in and none of its neighbours'. `grid` is
// patches per world unit (x) and points along a patch's side (y).
fn fog_light(
    fog: texture_2d<f32>, fog_sampler: sampler, grid: vec4<f32>, ground: vec2<f32>,
) -> f32 {
    let size = vec2<f32>(textureDimensions(fog));
    let at = ground * grid.x;
    let patch_at = clamp(floor(at), vec2(0.0), size / grid.y - 1.0);
    let along = clamp(at - patch_at, vec2(0.0), vec2(1.0));
    let texel = patch_at * grid.y + along * (grid.y - 1.0) + 0.5;
    return textureSampleLevel(fog, fog_sampler, texel / size, 0.0).r;
}
