// Three orbiting specimens. All distances are in panel millimeters.
struct Camera { eye_time: vec4f, panel: vec4f }
@group(0) @binding(0) var<uniform> cam: Camera;

@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3));
    return vec4f(p[i],0,1);
}
fn rotation(a: f32, b: f32) -> mat3x3f {
    let s = sin(a); let c = cos(a);
    let t = sin(b); let u = cos(b);
    return mat3x3f(vec3f(c,s*t,s*u),vec3f(0,u,-t),vec3f(-s,c*t,c*u));
}

@fragment fn fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let time = cam.eye_time.w;
    let origin = cam.eye_time.xyz;
    let screen = (pixel.xy/cam.panel.zw-0.5)*cam.panel.xy*vec2f(1,-1);
    let ray = normalize(vec3f(screen,0)-origin);
    let backdrop = origin.xy + ray.xy*((-64.0-origin.z)/ray.z);
    let lines = abs(fract(backdrop/10+0.5)-0.5)*10;
    let grid = 1.0-smoothstep(0.025,0.13,min(lines.x,lines.y));
    let glow = exp(-dot(screen,screen)/3200.0);
    var rgb = vec3f(0.023,0.041,0.091)+vec3f(0.027,0.086,0.16)*glow+vec3f(0.036,0.069,0.085)*grid;
    // A rectangular inlay and fine ticks mark zero disparity at the screen.
    let rim = abs(screen)-cam.panel.xy*0.46;
    let border = max(rim.x,rim.y);
    let tick = select(0.0,0.28,abs(fract(screen.y/10+0.5)-0.5)<0.012 && abs(rim.x)<1.1);
    let ink = select(0.32,0.92,min(rim.x,rim.y)>-5.0);
    rgb += vec3f(0.71,0.91,1.0)*(tick+ink*(1.0-smoothstep(0.05,0.16,abs(border))));
    let centers = array(
        vec3f(-6.0,35.0+2.0*sin(time),35.0),
        vec3f(8.0,1.0-2.0*sin(time*0.7),0.0),
        vec3f(-6.0,-38.0+2.0*cos(time),-42.0)
    );
    let colors = array(vec3f(1.0,0.40,0.095),vec3f(0.19,0.91,0.74),vec3f(0.36,0.53,1.0));
    var nearest = 1e6;
    for (var i=0; i<3; i++) {
        let f = f32(i);
        let rot = rotation(0.41+f*1.7+time*(0.37+0.09*f),0.43+0.28*sin(time*0.61+f));
        let o = rot*(origin-centers[i]);
        let d = rot*ray;
        let half_size = 9.5+1.2*f;
        let inv = sign(d+vec3f(1e-12))/max(abs(d),vec3f(1e-7));
        let middle = -o*inv;
        let extent = abs(inv)*half_size;
        let a = middle-extent;
        let b = middle+extent;
        let hit = max(a.x,max(a.y,a.z));
        if hit <= 0 || hit >= nearest || hit > min(b.x,min(b.y,b.z)) {continue;}
        nearest = hit;
        let p = o+d*hit;
        let edge = abs(p)-half_size+0.72;
        let normal = transpose(rot)*normalize(sign(p)*max(edge,vec3f(0)));
        let light = normalize(vec3f(-0.4,0.85,0.65));
        let gloss = pow(max(dot(normal,normalize(light-ray)),0.0),36.0);
        let fresnel = pow(1.0-abs(dot(normal,ray)),3.0);
        let face = abs(p)/half_size;
        let side = max(min(face.x,face.y),min(max(face.x,face.y),face.z));
        let stripe = 1.0-smoothstep(0.005,0.02,abs(side-0.82));
        rgb = colors[i]*(0.46+0.57*max(0.0,dot(normal,light))+0.08*normal.y);
        rgb += vec3f(0.65,0.87,1.0)*(0.52*gloss+0.30*fresnel+0.25*stripe);
    }
    return vec4f(rgb,1);
}
