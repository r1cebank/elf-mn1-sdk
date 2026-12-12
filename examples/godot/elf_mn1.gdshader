shader_type canvas_item;
render_mode unshaded, blend_disabled;

uniform sampler2D left_eye : filter_linear, repeat_disable;
uniform sampler2D right_eye : filter_linear, repeat_disable;
uniform vec4 viewer_gap;
uniform vec4 material_params;
uniform vec4 lattice;

void fragment() {
    vec2 p = FRAGCOORD.xy - vec2(1920.0, 1080.0);
    COLOR = vec4(0.,0.,0.,1.);
    if (abs(p.x) < 540.0 && abs(p.y) < 1080.0) {
        vec2 uv = p/vec2(1080.,2160.) + 0.5;
        vec3 emit = vec3(3.0*p.x) + vec3(1.,0.,-1.);
        vec2 pitch = material_params.xy;
        float n2 = material_params.z;
        float skew = material_params.w;
        vec3 dx = emit*pitch.x - viewer_gap.x;
        float dy = p.y*pitch.y + viewer_gap.y;
        vec3 travel = viewer_gap.w*inversesqrt(vec3(n2*viewer_gap.z*viewer_gap.z)+(n2-1.0)*(dx*dx+dy*dy));
        vec3 hit = emit-p.y*skew-travel*(dx/pitch.x-dy*skew/pitch.y);
        vec3 phase = hit*lattice.x-lattice.y;
        vec3 left_weight = clamp(0.5+(0.25-abs(phase-round(phase)))/(2.0*lattice.z),0.0,1.0);
        COLOR.rgb = mix(texture(right_eye,uv).rgb,texture(left_eye,uv).rgb,left_weight);
    }
}
