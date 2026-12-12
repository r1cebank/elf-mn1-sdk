// A ray travels from a color emitter through a refracting sheet to the viewer.
// Project its sheet crossing onto the normal to the tilted lens rows.
struct Lens {
    viewer_gap: vec4f,
    material: vec4f,
    lattice: vec4f,
    row_phase: array<vec4f,3>,
}
@group(0) @binding(0) var<uniform> lens: Lens;
@group(0) @binding(1) var left_eye: texture_2d<f32>;
@group(0) @binding(2) var right_eye: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;

@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3));
    return vec4f(p[i],0,1);
}

fn row_offset(i: u32) -> f32 {
    return lens.row_phase[i/4u][i%4u];
}

// Solve the two meridional sections independently, then resolve the
// coordinates onto the slant-normal lattice. The origin is an emitter.
fn refract_axis(d: vec3f) -> vec3f {
    let n2 = lens.material.z;
    let z = lens.viewer_gap.z;
    let optical = vec3f(n2*z*z) + (n2-1.0)*d*d;
    return lens.viewer_gap.w*d*inverseSqrt(optical);
}
fn boundaries(p: vec2f) -> vec3f {
    let head = lens.viewer_gap.xy;
    let pitch = lens.material.xy;
    let emit = vec3f(3.0*p.x)+vec3f(2,1,0);
    let across = emit-refract_axis(emit*pitch.x-head.x)/pitch.x;
    let down = p.y-refract_axis(vec3f(p.y*pitch.y+head.y)).x/pitch.y;
    let sample_y = clamp((p.y+1080.0)/216.0-0.5,0.0,9.0);
    let i = u32(sample_y);
    let offset = lens.lattice.y+mix(row_offset(i),row_offset(i+1u),fract(sample_y));
    let phase = (across-down*lens.material.w)*lens.lattice.x-offset;
    let dist = abs(phase-round(phase));
    return vec3f(0.25)-dist;
}

@fragment fn fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let p = pixel.xy - vec2f(1920,1080);
    let uv = p/vec2f(1080,2160)+0.5;
    if any(abs(p)>=vec2f(540,1080)) { return vec4f(0,0,0,1); }
    let l = textureSampleLevel(left_eye,linear_clamp,uv,0.0).rgb;
    let r = textureSampleLevel(right_eye,linear_clamp,uv,0.0).rgb;
    let leak = (l-r)*lens.lattice.w;
    let left = clamp(l+leak,vec3f(0),vec3f(1));
    let right = clamp(r-leak,vec3f(0),vec3f(1));
    let d = boundaries(floor(p));
    let weight = clamp(vec3f(0.5)+d/(2.0*lens.lattice.z),vec3f(0),vec3f(1));
    let base = mix(right,left,weight);
    let width = lens.row_phase[2].z;
    if width > 0.0 {
        let gate = smoothstep(vec3f(0.25*width),vec3f(1.5*width),abs(d));
        return vec4f(mix(min(left,right),base,gate),1);
    }
    return vec4f(base,1);
}
