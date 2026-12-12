// A ray travels from a color emitter through a refracting sheet to the viewer.
// Project its sheet crossing onto the normal to the tilted lens rows.
struct Lens {
    viewer_gap: vec4f,
    material: vec4f,
    lattice: vec4f,
}
@group(0) @binding(0) var<uniform> lens: Lens;
@group(0) @binding(1) var left_eye: texture_2d<f32>;
@group(0) @binding(2) var right_eye: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;

@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3));
    return vec4f(p[i],0,1);
}

fn separation(p: vec2f) -> vec3f {
    let head = lens.viewer_gap.xyz;
    let pitch = lens.material.xy;
    let n2 = lens.material.z;
    let skew = lens.material.w;
    let emit = vec3f(3.0*p.x) + vec3f(1,0,-1);
    let dx = emit*pitch.x - head.x;
    let dy = p.y*pitch.y + head.y;
    let path = vec3f(n2*head.z*head.z) + (n2-1.0)*(dx*dx+dy*dy);
    let travel = lens.viewer_gap.w*inverseSqrt(path);
    let hit = emit - p.y*skew - travel*(dx/pitch.x - dy*skew/pitch.y);
    let phase = hit*lens.lattice.x - lens.lattice.y;
    let dist = abs(phase-round(phase));
    return clamp(vec3f(0.5)+(vec3f(0.25)-dist)/(2.0*lens.lattice.z),vec3f(0),vec3f(1));
}

@fragment fn fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let p = pixel.xy - vec2f(1920,1080);
    let uv = p/vec2f(1080,2160)+0.5;
    if any(abs(p)>=vec2f(540,1080)) { return vec4f(0,0,0,1); }
    let l = textureSampleLevel(left_eye,linear_clamp,uv,0.0).rgb;
    let r = textureSampleLevel(right_eye,linear_clamp,uv,0.0).rgb;
    return vec4f(mix(r,l,separation(p)),1);
}
