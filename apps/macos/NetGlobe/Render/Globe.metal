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
struct LineVertex { float4 position [[position]]; half4 color [[flat]]; half2 directions [[flat]]; float t; };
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
Surface shadeSky(SkyVertex in, constant Uniforms &u, texture2d<float> land) {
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
fragment Surface skyFragment(SkyVertex in [[stage_in]], constant Uniforms &u [[buffer(0)]],
                             texture2d<float> land [[texture(0)]]) {
    return shadeSky(in,u,land);
}
struct SkyLayer { float4 color [[color(0)]]; float depth [[color(1)]]; };
fragment SkyLayer storeSky(SkyVertex in [[stage_in]], constant Uniforms &u [[buffer(0)]],
                           texture2d<float> land [[texture(0)]]) {
    Surface result = shadeSky(in,u,land);
    return {result.color,result.depth};
}
fragment Surface loadSky(SkyVertex in [[stage_in]], constant Uniforms &u [[buffer(0)]],
                         texture2d<half,access::read> color [[texture(0)]],
                         texture2d<float,access::read> depth [[texture(1)]]) {
    uint2 xy = uint2(in.position.xy);
    return {float4(color.read(xy)), u.lens.w == 1 ? 1.0f : depth.read(xy).r};
}


struct GlobeCurve { float4 start, tangent, endRadius; };
struct ProjectedArcPoint { float4 position; float2 normal; };
float4 globeClip(GlobeCurve r, float t, constant Uniforms &u) {
    float angle = r.tangent.w;
    float3 v = cos(t*angle)*r.start.xyz + sin(t*angle)*r.tangent.xyz;
    float height = mix(r.start.w, r.endRadius.x, t);
    v *= height + (.035 + .19*angle/M_PI_F)*sin(t*M_PI_F);
    return clip(rotate(v, u.rotation), u);
}
float2 ribbonNormal(float4 a, float4 b, constant Uniforms &u) {
    float2 tangent = (b.xy/b.w - a.xy/a.w)*u.screen.xy;
    return float2(-tangent.y,tangent.x)/max(length(tangent),.001);
}
fragment Surface clearColorLoadGlobeDepth(SkyVertex in [[stage_in]],
                                         texture2d<float,access::read> depth [[texture(1)]]) {
    return {float4(0), depth.read(uint2(in.position.xy)).r};
}
fragment half4 shadeReverseBackground(SkyVertex in [[stage_in]], constant Uniforms &u [[buffer(0)]],
                                      texture2d<float> land [[texture(0)]]) {
    return half4(shadeSky(in,u,land).color);
}
fragment half4 readGlobeBackground(SkyVertex in [[stage_in]],
                                  texture2d<half,access::read> color [[texture(0)]]) {
    return half4(color.read(uint2(in.position.xy)).rgb,1.0h);
}

kernel void projectGlobeArcs(constant Uniforms &u [[buffer(0)]],
                             const device GlobeCurve *curves [[buffer(1)]],
                             device ProjectedArcPoint *projected [[buffer(2)]],
                             constant uint &count [[buffer(3)]],
                             uint id [[thread_position_in_grid]]) {
    if (id >= count) return;
    uint stride = uint(u.options.x) + 1;
    GlobeCurve curve = curves[id / stride];
    float t = float(id % stride) / u.options.x;
    projected[id] = {globeClip(curve,t,u),
                     ribbonNormal(globeClip(curve,max(0.0,t-.01),u),
                                  globeClip(curve,min(1.0,t+.01),u),u)};
}
inline float4 ribbonPosition(float4 p, float2 normal, uint side, float width, constant Uniforms &u) {
    p.xy += normal * (side == 0 ? -1.0 : 1.0) * max(width, 2.0*u.options.y) * u.screen.z/u.screen.xy * p.w;
    return p;
}
LineVertex ribbon(RouteGPU r, uint side, float t, float4 p, float2 normal,
                  float fade, constant Uniforms &u) {
    p = ribbonPosition(p, normal, side, r.start.w, u);
    return {p,half4(float4(r.color.rgb,fade*r.color.a)),half2(step(float2(.001),r.rates.xy)),t};
}
inline LineVertex globeRouteAt(uint vertexID, uint instance, constant Uniforms &u,
    const device RouteGPU *routes, const device ProjectedArcPoint *projected) {
    RouteGPU r = routes[instance];
    uint step = vertexID / 2;
    ProjectedArcPoint point = projected[uint(r.rates.z) * (uint(u.options.x) + 1) + step];
    float t = float(step)/u.options.x;
    float fade = u.options.z > .5 ? 1.0-u.lens.w : 1.0-smoothstep(0.0,.5,u.lens.w);
    return ribbon(r,vertexID%2,t,point.position,point.normal,fade,u);
}
vertex LineVertex routeVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Uniforms &u [[buffer(0)]], const device RouteGPU *routes [[buffer(1)]],
    const device ProjectedArcPoint *projected [[buffer(2)]]) {
    if (u.options.w > .5f) return globeRouteAt(vertexID & 255u, vertexID >> 8, u, routes, projected);
    return globeRouteAt(vertexID,instance,u,routes,projected);
}
vertex LineVertex reverseRouteVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Uniforms &u [[buffer(0)]], const device RouteGPU *routes [[buffer(1)]],
    const device ProjectedArcPoint *projected [[buffer(2)]], constant uint &count [[buffer(3)]]) {
    if (u.options.w > .5f) return globeRouteAt(vertexID & 255u, vertexID >> 8, u, routes, projected);
    // Reverse the instance and the entire strip, including triangle order at ribbon folds.
    uint lastVertex = 2u * uint(u.options.x) + 1u;
    return globeRouteAt(lastVertex - vertexID,count - 1u - instance,u,routes,projected);
}
inline LineVertex starLinkAt(uint vertexID, uint instance, constant Uniforms &u,
                             const device RouteGPU *routes) {
    RouteGPU r = routes[instance];
    float3 a = r.start.xyz-u.starView.xyz, b = r.end.xyz-u.starView.xyz;
    if (u.options.z <= .5) {
        a = mix(rotate(r.anchorStart.xyz,u.rotation),a,u.lens.w);
        b = mix(rotate(r.anchorEnd.xyz,u.rotation),b,u.lens.w);
    }
    float t = float(vertexID/2);
    float fade = u.options.z > .5 ? u.lens.w : smoothstep(.5,1.0,u.lens.w);
    // A star link is a straight ribbon in both coordinate systems. Its screen normal
    // is constant, and perspective interpolation supplies t for the animated pulses.
    float2 normal = ribbonNormal(clip(mix(a,b,max(0.0,t-.01)),u),clip(mix(a,b,min(1.0,t+.01)),u),u);
    return ribbon(r,vertexID%2,t,clip(mix(a,b,t),u),normal,fade,u);
}
vertex LineVertex starLinkVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Uniforms &u [[buffer(0)]], const device RouteGPU *routes [[buffer(1)]]) {
    return starLinkAt(vertexID,instance,u,routes);
}
vertex LineVertex reverseStarLinkVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Uniforms &u [[buffer(0)]], const device RouteGPU *routes [[buffer(1)]],
    constant uint &end [[buffer(3)]]) {
    return starLinkAt(3u-vertexID,end-1u-instance,u,routes);
}
// Upload and download pulses are periodic in the route parameter t. Evaluate them once per
// table column when many globe routes share the same colour and pair of direction flags.
inline float2 routePulses(float t, float time) {
    float2 wave = max(float2(0), cos(2*M_PI_F*float2(3*t-time*.65, 4*t+time*.52+.43)));
    float2 p2 = wave*wave, p4 = p2*p2, p8 = p4*p4;
    float2 p18 = p8*p8*p2;
    return float2(p18.x, p18.y*p4.y);
}
inline half4 routeColor(half4 color, float2 pulses, half2 directions) {
    half pulse = half(max(pulses.x * float(directions.x), pulses.y * float(directions.y)));
    half3 c = mix(color.rgb, half3(1.55h,1.82h,2.0h), pulse*.86h);
    half alpha = color.a*(.66h+.34h*pulse);
    return half4(c*alpha,alpha);
}
[[early_fragment_tests]] fragment half4 routeFragment(LineVertex in [[stage_in]],
                                                       constant Uniforms &u [[buffer(0)]]) {
    return routeColor(in.color, routePulses(in.t, u.screen.w), in.directions);
}

struct GlobeMaterialStroke { float width; uint curve, row; };
struct GlobeMaterial { float4 color; uint directions; };
struct MaterialVertex { float4 position [[position]]; float t; float row [[flat]]; };

kernel void shadeGlobeMaterials(const device GlobeMaterial *materials [[buffer(0)]],
                                constant float &time [[buffer(1)]],
                                texture2d<half, access::write> table [[texture(0)]],
                                uint x [[thread_position_in_grid]]) {
    if (x >= table.get_width()) return;
    float2 pulses = routePulses(float(x) / float(table.get_width()), time);
    // Only the globe endpoint uses the table, so its per-route fade is exactly one.
    for (uint row = 0; row < table.get_height(); ++row) {
        GlobeMaterial material = materials[row];
        half2 directions = half2(material.directions & 1u, (material.directions >> 1u) & 1u);
        table.write(routeColor(half4(material.color), pulses, directions), uint2(x, row));
    }
}
inline MaterialVertex materialVertexAt(uint vertexID, uint instance, constant Uniforms &u,
                                       const device GlobeMaterialStroke *strokes,
                                       const device ProjectedArcPoint *points) {
    GlobeMaterialStroke stroke = strokes[instance];
    uint step = vertexID / 2;
    ProjectedArcPoint knot = points[stroke.curve * (uint(u.options.x) + 1) + step];
    float4 p = ribbonPosition(knot.position, knot.normal, vertexID & 1u, stroke.width, u);
    return {p, float(step) / u.options.x, float(stroke.row)};
}
vertex MaterialVertex globeMaterialVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
                                          constant Uniforms &u [[buffer(0)]],
                                          const device GlobeMaterialStroke *strokes [[buffer(1)]],
                                          const device ProjectedArcPoint *points [[buffer(2)]]) {
    if (u.options.w > .5f) return materialVertexAt(vertexID & 255u, vertexID >> 8, u, strokes, points);
    return materialVertexAt(vertexID, instance, u, strokes, points);
}
vertex MaterialVertex reverseGlobeMaterialVertex(uint vertexID [[vertex_id]], uint instance [[instance_id]],
                                                 constant Uniforms &u [[buffer(0)]],
                                                 const device GlobeMaterialStroke *strokes [[buffer(1)]],
                                                 const device ProjectedArcPoint *points [[buffer(2)]],
                                                 constant uint &count [[buffer(3)]]) {
    if (u.options.w > .5f) return materialVertexAt(vertexID & 255u, vertexID >> 8, u, strokes, points);
    uint lastVertex = 2u * uint(u.options.x) + 1u;
    return materialVertexAt(lastVertex - vertexID, count - 1u - instance, u, strokes, points);
}
[[early_fragment_tests]] fragment half4 globeMaterialColor(MaterialVertex in [[stage_in]],
                                                           texture2d<half> table [[texture(2)]]) {
    constexpr sampler linearPhase(coord::normalized, s_address::repeat, t_address::clamp_to_edge,
                                  filter::linear);
    float2 uv = float2(in.t + 0.5f / float(table.get_width()), (in.row + 0.5f) / float(table.get_height()));
    return table.sample(linearPhase, uv, level(0));
}
[[early_fragment_tests]] fragment half4 globeTailColor(constant float4 &premultiplied [[buffer(4)]]) {
    return half4(premultiplied);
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

float3 bloomHighlight(texture2d<float, access::sample> scene, float2 uv) {
    constexpr sampler linearFilter(coord::normalized, address::clamp_to_edge, filter::linear);
    float3 color = scene.sample(linearFilter, uv, level(0)).rgb;
    float brightness = max(color.r, max(color.g, color.b));
    float knee = clamp(brightness - .5f, 0.f, 1.f);
    float weight = max(brightness - 1.f, .5f * knee * knee) / max(brightness, .0001f);
    return color * weight;
}

kernel void extractHighlights(texture2d<float, access::sample> scene [[texture(0)]],
                              texture2d<float, access::write> dst [[texture(1)]],
                              uint2 pixel [[thread_position_in_grid]]) {
    if (pixel.x >= dst.get_width() || pixel.y >= dst.get_height()) return;
    float2 uv = (float2(pixel) + .5f) / float2(dst.get_width(), dst.get_height());
    dst.write(float4(bloomHighlight(scene, uv), 1), pixel);
}

// Apply the nonlinear brightness threshold on the original grid before averaging. The four
// quadrants select the original sample centers even when a reduced dimension rounds down.
float3 reducedBloomHighlight(texture2d<float, access::sample> scene, uint2 pixel,
                             uint2 reducedSize, uint2 originalSize) {
    float2 center = (float2(pixel) + .5f) / float2(reducedSize);
    float2 offset = .25f / float2(reducedSize);
    float3 sum = 0;
    for (uint y = 0; y < 2; y++) {
        for (uint x = 0; x < 2; x++) {
            float2 uv = center + offset * (float2(x, y) * 2.f - 1.f);
            uint2 sourcePixel = min(uint2(uv * float2(originalSize)), originalSize - 1);
            float2 sourceCenter = (float2(sourcePixel) + .5f) / float2(originalSize);
            sum += bloomHighlight(scene, sourceCenter);
        }
    }
    return sum * .25f;
}

kernel void extractBloomPyramid(texture2d<float, access::sample> scene [[texture(0)]],
                                texture2d<float, access::write> narrow [[texture(1)]],
                                texture2d<float, access::write> wide [[texture(2)]],
                                uint2 cell [[thread_position_in_grid]]) {
    uint2 sceneSize(scene.get_width(), scene.get_height());
    uint2 narrowSize(narrow.get_width(), narrow.get_height());
    uint2 wideSize(wide.get_width(), wide.get_height());
    uint2 originalNarrow = max(sceneSize / 2, 1u);
    uint2 originalWide = max(sceneSize / 4, 1u);
    uint2 origin = 2 * cell;
    if (all(cell < wideSize)) {
        float3 c = reducedBloomHighlight(scene, cell, wideSize, originalWide);
        wide.write(float4(c, 1), cell);
    }
    if (any(origin >= narrowSize)) return;
    for (uint y = 0; y < 2; y++) {
        for (uint x = 0; x < 2; x++) {
            uint2 pixel = origin + uint2(x, y);
            if (all(pixel < narrowSize)) {
                float3 c = reducedBloomHighlight(scene, pixel, narrowSize, originalNarrow);
                narrow.write(float4(c, 1), pixel);
            }
        }
    }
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

#include "AdaptiveGlobeStrips.h"
