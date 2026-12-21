// Preserve Bevy's standard material alpha, lighting and fog; cover upward surfaces.
import package::shaders::snow_surface::{snow_surface, snow_track_cover, SnowTrackData};
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
};
@if(PREPASS_PIPELINE)
import bevy_pbr::{prepass::io::{VertexOutput, FragmentOutput}, deferred::functions::deferred_output};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> snow_cover: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> snow_tracks: SnowTrackData;


@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER) {
    bevy_pbr::render::pbr_functions::visibility_range_dither(in.position, in.visibility_range_dither);
}
    var input = pbr_input_from_standard_material(in, is_front);
    input.material.base_color = alpha_discard(input.material.flags, input.material.alpha_cutoff, input.material.base_color);
    let snow = snow_surface(in.uv, in.world_normal, snow_cover.x);
    let cover = snow.x * snow_track_cover(in.world_position.xyz, snow_tracks);
    input.material.base_color = vec4(mix(input.material.base_color.rgb,
        vec3(0.78, 0.84, 0.89) * snow.y, cover * 0.86), input.material.base_color.a);
    input.material.perceptual_roughness = mix(input.material.perceptual_roughness, 0.85, cover);
@if(PREPASS_PIPELINE) {
    return deferred_output(in, input);
}
@else {
    var out: FragmentOutput;
    if (input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        out.color = apply_pbr_lighting(input);
    } else {
        out.color = input.material.base_color;
    }
    out.color = main_pass_post_lighting_processing(input, out.color);
    return out;
}
}
