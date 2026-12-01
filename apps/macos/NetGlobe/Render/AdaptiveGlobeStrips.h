// Screen-space error is measured in drawable pixels across both edges of a nine-point ribbon.
constant float adaptiveError = 0.40f;
struct EdgeKnot {
    float2 center, offset;
    float w, z;
};
EdgeKnot edgeKnot(ProjectedArcPoint p, constant Uniforms &u) {
    return {p.position.xy / p.position.w * u.screen.xy * .5f, p.normal * (4.5f * u.screen.z),
            p.position.w, p.position.z / p.position.w};
}
EdgeKnot atKnot(EdgeKnot a, EdgeKnot b, float t) {
    float w = mix(a.w, b.w, t), s = t * b.w / w;
    return {mix(a.center, b.center, s), mix(a.offset, b.offset, s), w, mix(a.z, b.z, s)};
}
bool inside(float2 centerDelta, float2 edgeDelta) {
    float2 p = centerDelta + edgeDelta, q = centerDelta - edgeDelta;
    return max(dot(p, p), dot(q, q)) <= adaptiveError * adaptiveError;
}
float adaptiveSkyZ(float pixels, constant Uniforms &u) {
    float norm = 2 * u.lens.z * pixels / u.screen.y;
    float rayZ = -rsqrt(1 + norm * norm), b = rayZ * u.lens.y;
    float earth = u.options.z > .5f ? 1.f : mix(1.f, .85f, smoothstep(0.f, .6f, u.lens.w));
    float det = b * b - u.lens.y * u.lens.y + earth * earth;
    return det >= 0.f ? (20 - 1 / ((-b - sqrt(det)) * (-rayZ))) / 19.95f : 1.f;
}
bool compactSpan(thread const EdgeKnot *k, uint n, constant Uniforms &u) {
    EdgeKnot a = k[0], b = k[n];
    float2 chord = b.center - a.center;
    float c2 = dot(chord, chord);
    if (c2 < .0025f)
        return false;
    EdgeKnot o0 = a, c0 = a;
    for (uint j = 1; j <= n; j++) {
        EdgeKnot o1 = k[j], c1 = j == n ? b : atKnot(a, b, float(j) / float(n));
        float2 d = o1.center - o0.center;
        if (dot(d, chord) <= 1e-5f * c2 || !inside(o1.center - c1.center, o1.offset - c1.offset))
            return false;
        // The three Bernstein coefficients bound every projected point at the same original t.
        // Endpoints are checked above, and both signs cover all route widths through 9 pt.
        float alpha = o0.w * c1.w, beta = o1.w * c0.w, wb = beta / (alpha + beta);
        if (!inside(mix(o0.center - c1.center, o1.center - c0.center, wb),
                    mix(o0.offset - c1.offset, o1.offset - c0.offset, wb)))
            return false;
        if (u.lens.w <= .001f) {
            float l = clamp(-dot(o0.center, d) / max(1e-12f, dot(d, d)), 0.f, 1.f);
            float slack = 4.5f * u.screen.z + adaptiveError + 1.f;
            float lo = adaptiveSkyZ(max(0.f, length(o0.center + l * d) - slack), u);
            float hi = adaptiveSkyZ(max(length(o0.center), length(o1.center)) + slack, u);
            float nearZ = min(min(o0.z, o1.z), min(c0.z, c1.z)),
                  farZ = max(max(o0.z, o1.z), max(c0.z, c1.z));
            if (!(farZ < lo - 1e-6f || nearZ > hi + 1e-6f))
                return false;
        }
        o0 = o1;
        c0 = c1;
    }
    return true;
}
kernel void classifyAdaptive(constant Uniforms &u [[buffer(0)]],
                             const device ProjectedArcPoint *points [[buffer(1)]],
                             device uint *maps [[buffer(2)]], constant uint &groups [[buffer(3)]],
                             uint id [[thread_position_in_grid]]) {
    if (id >= groups)
        return;
    uint curve = (id / 16) * 65, first = curve + (id % 16) * 4;
    maps[id] = 15;
    // Verify the actual GPU projection for each route origin, independently of the camera angles.
    float4 home = points[curve].position;
    if (!(home.w > .05f && home.w < u.lens.y))
        return;
    float2 homePixels = (home.xy / home.w) * (.5f * u.screen.xy);
    if (!(dot(homePixels, homePixels) <= 1.f / 65536.f))
        return;
    EdgeKnot k[5];
    for (uint j = 0; j < 5; j++) {
        ProjectedArcPoint point = points[first + j];
        if (!(point.position.w > .05f && point.position.w < 20.f))
            return;
        k[j] = edgeKnot(point, u);
    }
    // Keep every original knot if a ribbon, including its four sample positions, can touch
    // the projected limb. This also handles a fold whose closest point is between two knots.
    float fade = u.options.z > .5f ? u.lens.w : smoothstep(0.f, .6f, u.lens.w);
    float earth = u.options.z > .5f ? 1.f : mix(1.f, .85f, fade);
    float limb = (.5f * u.screen.y / u.lens.z) * earth * rsqrt(u.lens.y * u.lens.y - earth * earth);
    float margin = 4.5f * u.screen.z + adaptiveError + 1.f;
    for (uint j = 0; j < 4; j++) {
        float2 a = k[j].center, b = k[j + 1].center, d = b - a;
        float t = clamp(-dot(a, d) / max(1e-12f, dot(d, d)), 0.f, 1.f);
        if (length(a + t * d) - margin <= limb && max(length(a), length(b)) + margin >= limb)
            return;
    }
    maps[id] = compactSpan(k, 4, u)
                   ? 8u
                   : ((compactSpan(k, 2, u) ? 2u : 3u) | (compactSpan(k + 2, 2, u) ? 8u : 12u));
}
kernel void countAdaptive(const device RouteGPU *routes [[buffer(0)]],
                          const device uint *maps [[buffer(1)]], device uint *local [[buffer(2)]],
                          device uint *blocks [[buffer(3)]], constant uint &n [[buffer(4)]],
                          uint lane [[thread_index_in_threadgroup]],
                          uint gid [[threadgroup_position_in_grid]]) {
    uint id = gid * 64 + lane, count = 0;
    if (id < n) {
        uint first = uint(routes[id].rates.z) * 16;
        count = 4;
        for (uint i = 0; i < 16; i++)
            count += 2 * popcount(maps[first + i]);
    }
    threadgroup uint scan[64];
    scan[lane] = count;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint offset = 1; offset < 64; offset *= 2) {
        uint add = lane >= offset ? scan[lane - offset] : 0;
        threadgroup_barrier(mem_flags::mem_threadgroup);
        scan[lane] += add;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    if (id < n)
        local[id] = scan[lane] - count;
    if (lane == 63)
        blocks[gid] = scan[lane];
}
kernel void sumAdaptive(device uint *blocks [[buffer(0)]], device uint *args [[buffer(1)]],
                        constant uint &n [[buffer(2)]]) {
    uint total = 0;
    for (uint i = 0; i < n; i++) {
        uint value = blocks[i];
        blocks[i] = total;
        total += value;
    }
    args[0] = total;
    args[1] = 1;
    args[2] = 0;
    args[3] = 0;
    args[4] = 0;
}
kernel void
emitAdaptive(const device RouteGPU *routes [[buffer(0)]], const device uint *maps [[buffer(1)]],
             const device uint *local [[buffer(2)]], const device uint *blocks [[buffer(3)]],
             device uint *indices [[buffer(4)]], constant uint &n [[buffer(5)]],
             const device uint *args [[buffer(6)]], constant uint &reverse [[buffer(7)]],
             uint id [[thread_position_in_grid]]) {
    if (id >= n)
        return;
    uint total = args[0], first = uint(routes[id].rates.z) * 16;
    uint at = blocks[id / 64] + local[id];
    for (uint group = 0; group <= 16; group++) {
        uint bits = group == 0 ? 1 : maps[first + group - 1];
        while (bits != 0) {
            uint selected = ctz(bits);
            bits &= bits - 1;
            uint step = group == 0 ? 0 : (group - 1) * 4 + selected + 1;
            uint left = (id << 8) + 2 * step;
            if (!reverse) {
                indices[at] = left;
                indices[at + 1] = left + 1;
            } else {
                indices[total - 1 - at] = left;
                indices[total - 2 - at] = left + 1;
            }
            at += 2;
        }
    }
    // The repeated end of this strip and start of the next produce only degenerates.
    uint end = (id << 8) + 129, next = id + 1 < n ? (id + 1) << 8 : end;
    if (!reverse) {
        indices[at] = end;
        indices[at + 1] = next;
    } else {
        indices[total - 1 - at] = end;
        indices[total - 2 - at] = next;
    }
}
