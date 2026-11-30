#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float4 rotation; // cos/sin longitude, cos/sin latitude
    float4 lens;     // aspect ratio, camera radius, tan(vertical FOV / 2), star blend
    float4 screen;   // drawable width, height, backing scale, animation clock
    float4 options;  // arc segments, increased contrast, reduced motion, reserved
    float4 starView; // pan in the plane facing the camera
};
struct RouteGPU { float4 start, end, color, rates, anchorStart, anchorEnd; };
struct NodeGPU { float4 position, color, style, anchor; };
struct SkyVertex { float4 position [[position]]; float2 ndc; };
struct Surface { float4 color [[color(0)]]; float depth [[depth(any)]]; };
struct LineVertex { float4 position [[position]]; float4 color; float4 effects; float t; };
struct PointVertex { float4 position [[position]]; float size [[point_size]]; float4 color; float kind; };

float3 rotate(float3 p, float4 r) {
    float z = r.y * p.x + r.x * p.z;
    return float3(r.x * p.x - r.y * p.z, r.z * p.y - r.w * z, r.w * p.y + r.z * z);
}
float3 unrotate(float3 p, float4 r) {
    float z = -r.w * p.y + r.z * p.z;
    return float3(r.x * p.x + r.y * z, r.z * p.y + r.w * p.z, -r.y * p.x + r.x * z);
}
float4 clip(float3 p, constant Uniforms &u) {
    float w = u.lens.y - p.z;
    return float4(p.x / (u.lens.x * u.lens.z), p.y / u.lens.z, (20.0 * w - 1.0) / 19.95, w);
}
vertex SkyVertex skyVertex(uint id [[vertex_id]]) {
    float2 p = float2((id << 1) & 2, id & 2) * 2.0 - 1.0;
    return {float4(p, 0, 1), p};
}
float noise2(float2 p) {
    float3 p3 = fract(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
fragment Surface skyFragment(SkyVertex in [[stage_in]], constant Uniforms &u [[buffer(0)]],
                             texture2d<float> land [[texture(0)]]) {
    float2 uv = in.ndc;
    float2 coord = in.position.xy / u.screen.z;
    float spark = step(0.992, noise2(floor(coord / 8.0)))
        * (1.0-smoothstep(0.0, 1.3, length(fmod(coord, 8.0) - 4.0)));
    float3 space = mix(float3(.002, .006, .017), float3(.012, .033, .066),
                       exp(-dot(uv - float2(-.3, .18), uv - float2(-.3, .18)) * 1.6));
    space += spark * .16;
    float3 eye = float3(0, 0, u.lens.y);
    float3 ray = normalize(float3(uv.x * u.lens.x * u.lens.z, uv.y * u.lens.z, -1));
    float b = dot(ray, eye);
    float fade = u.options.z > .5 ? u.lens.w : smoothstep(0.0,.6,u.lens.w);
    float radius = u.options.z > .5 ? 1.0 : mix(1.0,.85,fade);
    float det = b*b - dot(eye, eye) + radius*radius;
    if (det < 0 || u.lens.w >= .999) {
        float halo = exp(-max(-det, 0.0) * 20.0) * (1.0 - u.lens.w);
        return {float4(space + float3(.012,.062,.10)*halo, 1), 1};
    }
    float3 hit = eye + (-b - sqrt(det)) * ray;
    float3 globe = unrotate(hit/radius, u.rotation);
    float lon = atan2(globe.x, globe.z), lat = asin(clamp(globe.y, -1.0, 1.0));
    float2 map = float2(.5 + lon / (2*M_PI_F), .5 - lat/M_PI_F);
    constexpr sampler s(coord::normalized, s_address::repeat, t_address::clamp_to_edge, filter::linear);
    float value = land.sample(s, map).r;
    float continent = smoothstep(.06, .63, value);
    float border = smoothstep(.75, .99, value);
    float2 gridCell = float2(lon, lat) * (12.0 / M_PI_F);
    float2 grid = abs(fract(gridCell + .5) - .5) / max(fwidth(gridCell), .00005);
    float graticule = 1.0 - smoothstep(.2, 1.0, min(grid.x, grid.y));
    float sun = .53 + .47 * max(0.0, dot(hit, normalize(float3(-.6, .7, 1))));
    float3 surface = mix(float3(.009, .034, .065), float3(.039, .115, .152), continent);
    surface = mix(surface, float3(.09, .22, .25), border * .72);
    surface = (surface + float3(.011, .021, .027)*graticule) * sun;
    if (u.options.y < .5 && u.options.x > 16) surface += pow(1.0 - max(0.0, dot(hit, -ray)), 3.8) * float3(.023,.16,.22);
    float4 cp = clip(hit,u);
    return {float4(mix(surface, space, fade), 1), (u.lens.w > .001 ? 1.0 : cp.z/cp.w)};
}

float3 curve(RouteGPU r, float t) {
    if (r.rates.w > .5) return mix(r.start.xyz, r.end.xyz, t);
    float3 a = normalize(r.start.xyz), b = normalize(r.end.xyz);
    float d = clamp(dot(a, b), -1.0, 1.0), angle = acos(d);
    float3 perp = b - d*a;
    if (dot(perp,perp) < 1e-9) {
        perp = cross(abs(a.y) < .9 ? float3(0,1,0) : float3(1,0,0), a);
    }
    float3 v = cos(t*angle)*a + sin(t*angle)*normalize(perp);
    float height = mix(length(r.start.xyz), length(r.end.xyz), t);
    return v * (height + (.035 + .19*angle/M_PI_F)*sin(t*M_PI_F));
}
float4 pathClip(RouteGPU r, float t, constant Uniforms &u) {
    float3 v = curve(r,t);
    if (r.rates.w > .5) {
        float3 target = v-u.starView.xyz;
        float3 anchor = rotate(mix(r.anchorStart.xyz,r.anchorEnd.xyz,t),u.rotation);
        v = u.options.z > .5 ? target : mix(anchor,target,u.lens.w);
    } else { v = rotate(v,u.rotation); }
    return clip(v,u);
}
vertex LineVertex routeVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Uniforms &u [[buffer(0)]], const device RouteGPU *routes [[buffer(1)]]) {
    RouteGPU r = routes[instance];
    float t = float(vertexID/2)/u.options.x;
    float4 p = pathClip(r,t,u), a = pathClip(r,max(0.0,t-.01),u), b = pathClip(r,min(1.0,t+.01),u);
    float2 tangent = (b.xy/b.w - a.xy/a.w)*u.screen.xy;
    float2 normal = float2(-tangent.y,tangent.x)/max(length(tangent),.001);
    p.xy += normal * (vertexID%2 == 0 ? -1.0 : 1.0) * max(r.start.w,2.0*u.options.y) * u.screen.z/u.screen.xy * p.w;
    float fade = r.rates.w > .5 ? smoothstep(.5,1.0,u.lens.w) : 1.0-smoothstep(0.0,.5,u.lens.w);
    if (u.options.z > .5) fade = r.rates.w > .5 ? u.lens.w : 1.0-u.lens.w;
    float opacity = fade*r.color.a;
    return {p,float4(r.color.rgb,opacity),float4(r.rates.xy,u.screen.w,r.end.w),t};
}
fragment float4 routeFragment(LineVertex in [[stage_in]]) {
    float t = in.t, time = in.effects.z;
    float up = pow(max(0.0, cos(2*M_PI_F*(3*t-time*.65))),18.0) * step(.001,in.effects.x);
    float down = pow(max(0.0, cos(2*M_PI_F*(4*t+time*.52+.43))),22.0) * step(.001,in.effects.y);
    float3 c = mix(in.color.rgb, float3(1.55,1.82,2.0), max(up,down)*.86);
    float alpha = in.color.a*(.66+.34*max(up,down));
    return float4(c*alpha,alpha);
}
vertex PointVertex nodeVertex(uint id [[vertex_id]], constant Uniforms &u [[buffer(0)]],
                              const device NodeGPU *nodes [[buffer(1)]]) {
    NodeGPU n = nodes[id];
    bool star = n.style.y > .5;
    float weight = u.options.z > .5 ? u.lens.w : smoothstep(0.0,.3,u.lens.w);
    float opacity = n.color.a*(star ? weight : 1.0-weight);
    float3 position = rotate(n.position.xyz,u.rotation);
    if (star) {
        float3 target = n.position.xyz-u.starView.xyz;
        position = u.options.z > .5 ? target : mix(rotate(n.anchor.xyz,u.rotation),target,u.lens.w);
    }
    float4 p = clip(position,u);
    p.z -= .0001*p.w;
    float pulse = n.style.z >= 2.0 && u.options.z < .5 ? (1+.15*sin(4*u.screen.w + float(id))) : 1.0;
    return {p, n.position.w*u.screen.z*pulse, float4(n.color.rgb,opacity), n.style.x};
}
fragment float4 nodeFragment(PointVertex in [[stage_in]], float2 coord [[point_coord]]) {
    float dist = length(coord*2.0-1.0);
    if (dist > 1.0 || in.color.a < .005) discard_fragment();
    float fill = (in.kind == 1 || in.kind == 5) ? smoothstep(.40,.65,dist) : 1.0;
    float alpha = (1.0 - smoothstep(.8,1.0,dist)) * fill * in.color.a;
    return float4(mix(in.color.rgb,float3(1.8),.38*(1.0-dist))*alpha,alpha);
}

kernel void extractHighlights(texture2d<float,access::sample> scene [[texture(0)]],
                              texture2d<float,access::write> dst [[texture(1)]],
                              uint2 pixel [[thread_position_in_grid]]) {
    if (pixel.x >= dst.get_width() || pixel.y >= dst.get_height()) return;
    constexpr sampler linearFilter(coord::normalized,address::clamp_to_edge,filter::linear);
    float2 uv = (float2(pixel)+.5)/float2(dst.get_width(),dst.get_height());
    float3 c = scene.sample(linearFilter,uv,level(0)).rgb;
    float l = max(c.r,max(c.g,c.b));
    float knee = clamp(l-.5,0.0,1.0);
    float weight = max(l-1.0,.5*knee*knee)/max(l,.0001);
    dst.write(float4(c*weight,1),pixel);
}
fragment float4 compositeGlobe(SkyVertex in [[stage_in]], texture2d<float> scene [[texture(0)]],
                               texture2d<float> narrow [[texture(1)]],texture2d<float> wide [[texture(2)]],
                               constant uint &count [[buffer(0)]]) {
    constexpr sampler linearFilter(coord::normalized,address::clamp_to_edge,filter::linear);
    float2 uv = in.position.xy/float2(scene.get_width(),scene.get_height());
    float3 c = scene.sample(linearFilter,uv).rgb;
    if (count > 0) c += (count == 1 ? .6 : .36)*narrow.sample(linearFilter,uv).rgb;
    if (count > 1) c += .24*wide.sample(linearFilter,uv).rgb;
    float3 mapped = clamp(c*(2.51*c+.03)/(c*(2.43*c+.59)+.14),0.0,1.0);
    return float4(mapped,1);
}

struct TextQuad { float4 bounds, atlas; };
struct LabelVertex { float4 position [[position]]; float2 uv; };

vertex LabelVertex labelVertex(uint vertexID [[vertex_id]], uint instanceID [[instance_id]],
                              constant TextQuad *labels [[buffer(0)]]) {
    float2 corner = float2(vertexID & 1u, vertexID >> 1u);
    TextQuad quad = labels[instanceID];
    float2 xy = quad.bounds.xy + corner * quad.bounds.zw;
    float2 uv = quad.atlas.xy + float2(corner.x, 1.0 - corner.y) * quad.atlas.zw;
    return {float4(xy * 2.0 - 1.0, 0.0, 1.0), uv};
}

fragment float4 labelFragment(LabelVertex in [[stage_in]], texture2d<float> atlas [[texture(0)]]) {
    constexpr sampler glyphSampler(coord::normalized, address::clamp_to_edge, filter::linear);
    float2 coverage = atlas.sample(glyphSampler, in.uv).rg;
    float ink = coverage.r * .94;
    float outline = coverage.g * .8 * (1.0 - ink);
    return float4(float3(.88,.92,.96) * ink + float3(.002,.003,.006) * outline, ink + outline);
}
