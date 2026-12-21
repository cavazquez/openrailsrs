import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};

struct WaterParams {
    rect:vec4<f32>, flow:vec4<f32>, weather:vec4<f32>,
    horizon:vec4<f32>, zenith:vec4<f32>, sun:vec4<f32>,
    moon:vec4<f32>, lamp:vec4<f32>
};
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> water: WaterParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var albedo:texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var albedo_sampler:sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var spectrum:texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var spectrum_sampler:sampler;

@fragment fn fragment(in:VertexOutput)->@location(0) vec4<f32> {
    // Route-space UVs survive floating-origin shifts. Wave normals leave the
    // authored geometry untouched, even where tiles meet at bridges.
    let uv=water.rect.xy+in.uv*water.rect.zw+water.flow.xy;
    let source=textureSample(albedo,albedo_sampler,uv).rgb;
    let toward_eye=view.world_position.xyz-in.world_position.xyz;
    let eye=normalize(toward_eye);
    let day=water.sun.w;
    let clear=1.0-water.weather.z;
    let body=mix(vec3(0.002,0.006,0.014),vec3(0.025,0.135,0.165),day)*(0.62+0.38*source);
    var slope=vec2(0.0);
    var foam=0.0;
    if water.flow.w>0.5 {
        let breeze=clamp(length(water.weather.xy)*0.08,0.08,1.0);
        let wind=water.weather.xy/max(length(water.weather.xy),0.1);
        let t=water.flow.z;
        let p=uv*64.0;
        let amplitude=(0.016+0.06*breeze)*(1.0-smoothstep(90.0,360.0,length(toward_eye)));
        let a=cos(dot(p,vec2(1.38,0.72)+wind*0.42)-t*2.0862138);
        let b=cos(dot(p,vec2(-0.6,2.27)+wind*0.32)-t*3.000466);
        slope=vec2(a-0.48*b,b+0.4*a)*amplitude;
        if water.flow.w>1.5 {
            let field=textureSampleLevel(spectrum,spectrum_sampler,uv,0.0).rgb;
            slope+=(field.xy-0.5)*amplitude*4.0;
            foam=smoothstep(0.42,0.98,field.z)*breeze*0.45;
        }
    }
    let normal=normalize(vec3(slope.x,1.0,slope.y));
    let ray=reflect(-eye,normal);
    let fresnel=0.035+0.91*pow(1.0-clamp(dot(eye,normal),0.0,1.0),5.0);
    let sky=mix(water.horizon.rgb,water.zenith.rgb,sqrt(max(ray.y,0.0)));
    var colour=mix(body,sky,fresnel);
    if water.flow.w>0.5 {
        let glint=pow(max(dot(ray,water.sun.xyz),0.0),125.0);
        colour+=vec3(1.0,0.81,0.57)*glint*clear*smoothstep(0.0,0.12,water.sun.y);
        let lunar=pow(max(dot(ray,water.moon.xyz),0.0),185.0);
        colour+=vec3(0.22,0.33,0.52)*lunar*water.moon.w;
        let relative=vec3((in.uv.x-0.5)*water.rect.z*64.0,0.0,(in.uv.y-0.5)*water.rect.w*64.0);
        let lamp=water.lamp.xyz-relative;
        let brightness=water.lamp.w*(1.0-day)*smoothstep(0.0,1.0,lamp.y)/(1.0+dot(lamp,lamp)*0.005);
        let sparkle=pow(max(dot(ray,lamp/max(length(lamp),0.001)),0.0),70.0);
        colour+=vec3(1.0,0.60,0.23)*brightness*sparkle;
    }
    colour=mix(colour,vec3(0.035+0.77*day),foam);
    let haze=1.0-exp(-length(toward_eye)*2.4/max(water.weather.w,10.0));
    return vec4(mix(colour,water.horizon.rgb,haze),0.77+0.19*fresnel);
}
