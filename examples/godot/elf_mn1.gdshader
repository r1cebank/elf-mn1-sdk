shader_type canvas_item;
render_mode unshaded, blend_disabled;

uniform sampler2D left_eye : filter_linear, repeat_disable;
uniform sampler2D right_eye : filter_linear, repeat_disable;
uniform vec4 viewer_gap;
uniform vec4 material_params;
uniform vec4 lattice;
uniform vec4 map_a;
uniform vec4 map_b;
uniform vec4 map_c;

float row_phase(int i) {
    if (i < 4) { return map_a[i]; }
    if (i < 8) { return map_b[i-4]; }
    return map_c[i-8];
}

void fragment() {
    vec2 p = FRAGCOORD.xy - vec2(1920.0, 1080.0);
    COLOR = vec4(0.,0.,0.,1.);
    if (abs(p.x) < 540.0 && abs(p.y) < 1080.0) {
        vec2 uv = p/vec2(1080.,2160.) + 0.5;
        p = floor(p);
        vec3 emit = vec3(3.0*p.x) + vec3(2.,1.,0.);
        vec2 pitch = material_params.xy;
        float n2 = material_params.z;
        float skew = material_params.w;
        vec3 dx = emit*pitch.x - viewer_gap.x;
        float dy = p.y*pitch.y + viewer_gap.y;
        float focal = n2*viewer_gap.z*viewer_gap.z;
        vec3 across = emit-viewer_gap.w*dx*inversesqrt(vec3(focal)+(n2-1.0)*dx*dx)/pitch.x;
        float down = p.y-viewer_gap.w*dy*inversesqrt(focal+(n2-1.0)*dy*dy)/pitch.y;
        float sample_y = clamp((p.y+1080.)/216.-0.5,0.,9.);
        int i = int(sample_y);
        float offset = lattice.y+mix(row_phase(i),row_phase(i+1),fract(sample_y));
        vec3 phase = (across-down*skew)*lattice.x-offset;
        vec3 d = 0.25-abs(phase-round(phase));
        vec3 left_weight = clamp(0.5+d/(2.0*lattice.z),0.0,1.0);
        vec3 l = texture(left_eye,uv).rgb;
        vec3 r = texture(right_eye,uv).rgb;
        vec3 leak = (l-r)*lattice.w;
        l = clamp(l+leak,0.,1.);
        r = clamp(r-leak,0.,1.);
        COLOR.rgb = mix(r,l,left_weight);
        if (map_c.z > 0.0) {
            vec3 gate = smoothstep(vec3(0.25*map_c.z),vec3(1.5*map_c.z),abs(d));
            COLOR.rgb = mix(min(l,r),COLOR.rgb,gate);
        }
    }
}
