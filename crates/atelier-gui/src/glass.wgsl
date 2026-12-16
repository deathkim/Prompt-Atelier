struct U {
    rect: vec4f,    // 유리 왼쪽 위, 크기 (물리 픽셀)
    region: vec4f,  // 복사해 온 영역 왼쪽 위, 크기
    shape: vec4f,   // 곡률, 띠 너비, 두께, 색 분산
    tint: vec4f,
    extra: vec4f,   // 테두리 빛, 표면(0 스퀘어클, 1 원), 흐림 섞기, 불투명도
    tab: vec4f,     // 붙는 조각의 왼쪽 위, 오른쪽 아래 (물리 픽셀)
    join: vec4f,    // 오목한 곡선 반지름(0이면 조각 없음), 조각 모서리, 광택(1)
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var sharp: texture_2d<f32>;
@group(0) @binding(2) var soft: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

fn sdf(p: vec2f, half: vec2f, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
// 판과 조각을 한 모양으로 합친다. 만나는 안쪽 모서리는 원호가 된다
fn shape(p: vec2f, half: vec2f, r: f32) -> f32 {
    let a = sdf(p, half, r);
    let k = u.join.x;
    if k <= 0.0 { return a; }
    let th = (u.tab.zw - u.tab.xy) * 0.5;
    let b = sdf(p - (u.tab.xy + th - u.rect.xy - half), th, min(u.join.y, min(th.x, th.y)));
    return max(k, min(a, b)) - length(max(vec2f(k - a, k - b), vec2f(0.0)));
}
fn height(x: f32) -> f32 {
    let a = 1.0 - x;
    if u.extra.y < 0.5 { return pow(max(1.0 - a * a * a * a, 0.0), 0.25); }
    return sqrt(max(1.0 - a * a, 0.0));
}
fn sample_at(px: vec2f) -> vec3f {
    let uv = clamp((px - u.region.xy) / u.region.zw, vec2f(0.0), vec2f(1.0));
    let a = textureSampleLevel(sharp, samp, uv, 0.0).rgb;
    let b = textureSampleLevel(soft, samp, uv, 0.0).rgb;
    return mix(a, b, u.extra.z);
}

// 평평한 색 유리의 광택: 속은 아래로 갈수록 살짝 밝고, 위 가장자리 안쪽에 옅은 반사광이 흐른다.
// 두께나 그늘은 더하지 않아 다른 유리 판보다 튀어나와 보이지 않는다
fn gloss(c: vec3f, p: vec2f, half: vec2f, depth: f32, n: vec2f) -> vec3f {
    let v = clamp(p.y / half.y * 0.5 + 0.5, 0.0, 1.0);
    let lit = mix(c, vec3f(0.72, 0.92, 1.0), smoothstep(0.45, 1.0, v) * 0.16);
    let band = min(half.y * 0.5, 20.0);
    let top = (1.0 - smoothstep(band * 0.25, band, depth)) * smoothstep(0.3, 1.0, -n.y);
    // 왼쪽 위에서 비스듬히 지나가는 넓고 옅은 빛
    let slant = (p.x + half.x) / (half.x * 2.0) + v * 0.22;
    let sweep = smoothstep(0.08, 0.24, slant) * (1.0 - smoothstep(0.24, 0.5, slant)) * (1.0 - v);
    return mix(lit, vec3f(1.0), top * 0.3 + sweep * 0.2);
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let half = u.rect.zw * 0.5;
    let p = pos.xy - u.rect.xy - half;
    let r = min(u.shape.x, min(half.x, half.y));
    let d = shape(p, half, r);
    let alpha = clamp(0.5 - d, 0.0, 1.0);
    if alpha <= 0.0 { discard; }
    let e = vec2f(1.0, 0.0);
    let n = normalize(vec2f(shape(p + e.xy, half, r) - shape(p - e.xy, half, r), shape(p + e.yx, half, r) - shape(p - e.yx, half, r)) + vec2f(1e-5));
    let bezel = max(min(u.shape.y, min(half.x, half.y)), 1.0);
    let x = clamp(-d / bezel, 0.02, 1.0);
    let slope = (height(min(x + 0.001, 1.0)) - height(x - 0.001)) / 0.002 * u.shape.z / bezel;
    // 바깥으로 기운 법선: 볼록한 가장자리는 빛을 안쪽으로 꺾는다
    let normal = normalize(vec3f(n * slope, 1.0));
    let t = refract(vec3f(0.0, 0.0, -1.0), normal, 1.0 / 1.5);
    let offset = t.xy / max(-t.z, 0.1) * height(x) * u.shape.z;
    let s = u.shape.w;
    var c = vec3f(sample_at(pos.xy + offset * (1.0 - s)).r, sample_at(pos.xy + offset).g, sample_at(pos.xy + offset * (1.0 + s)).b);
    c = mix(c, u.tint.rgb, u.tint.a);
    if u.join.z > 0.5 {
        c = gloss(c, p, half, -d, n);
    }
    let edge = 1.0 - smoothstep(0.0, 3.0, -d);
    let facing = pow(abs(dot(n, normalize(vec2f(-0.6, -0.8)))), 3.0);
    c += vec3f(u.extra.x * edge * (0.25 + facing));
    let a = alpha * u.extra.w;
    return vec4f(c * a, a);
}
