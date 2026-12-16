// 불꽃의 빛 번짐. 불티를 작은 화면 밖 그림에 더해 그리고, 줄여 가며 흐린 뒤 다시 겹쳐 올린다.

struct Uniform {
    // 그리는 칸(점): 왼쪽 위와 크기
    origin: vec2<f32>,
    size: vec2<f32>,
    // 번짐 세기, 어두운 테마면 1
    strength: f32,
    dark: f32,
    // 그림의 칸(점): 왼쪽 위와 오른쪽 아래. 안으로 들어온 번짐은 옅게 한다
    inner_min: vec2<f32>,
    inner_max: vec2<f32>,
}

@group(0) @binding(0) var<uniform> u: Uniform;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var source: texture_2d<f32>;

// ── 불티 그리기 ──

struct Spark {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs_sparks(@location(0) at: vec2<f32>, @location(1) color: vec4<f32>) -> Spark {
    let uv = (at - u.origin) / u.size;
    var out: Spark;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn sparks(in: Spark) -> @location(0) vec4<f32> {
    return in.color;
}

// ── 화면 가득 삼각형 ──

struct Full {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) index: u32) -> Full {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Full;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn at(uv: vec2<f32>, x: f32, y: f32) -> vec3<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(source));
    return textureSampleLevel(source, linear_sampler, uv + vec2<f32>(x, y) * texel, 0.0).rgb;
}

// 반으로 줄이며 흐린다
@fragment
fn down(in: Full) -> @location(0) vec4<f32> {
    let c = at(in.uv, 0.0, 0.0) * 4.0
        + at(in.uv, -1.0, -1.0)
        + at(in.uv, 1.0, -1.0)
        + at(in.uv, -1.0, 1.0)
        + at(in.uv, 1.0, 1.0);
    return vec4<f32>(c / 8.0, 1.0);
}

// 두 배로 키우며 흐린다. 결과는 위 단계에 더해진다
@fragment
fn up(in: Full) -> @location(0) vec4<f32> {
    let c = at(in.uv, -2.0, 0.0) + at(in.uv, 2.0, 0.0) + at(in.uv, 0.0, -2.0) + at(in.uv, 0.0, 2.0)
        + (at(in.uv, -1.0, -1.0) + at(in.uv, 1.0, -1.0) + at(in.uv, -1.0, 1.0) + at(in.uv, 1.0, 1.0)) * 2.0;
    return vec4<f32>(c / 12.0, 1.0);
}

// 창에 올리기. 어두운 바탕에는 빛을 더하고, 밝은 바탕에서는 주황을 덮어야 보인다
@fragment
fn present(in: Full) -> @location(0) vec4<f32> {
    let p = u.origin + in.uv * u.size;
    let from_edge = min(p - u.inner_min, u.inner_max - p);
    let inside = smoothstep(0.0, 22.0, min(from_edge.x, from_edge.y));
    let glow = at(in.uv, 0.0, 0.0) * u.strength * mix(1.0, 0.08, inside);
    let power = max(glow.r, max(glow.g, glow.b));
    let soft = 1.0 - exp(-power);
    if (u.dark > 0.5) {
        let color = vec3<f32>(1.0) - exp(-glow);
        return vec4<f32>(color, 0.0);
    }
    let hue = mix(vec3<f32>(0.93, 0.36, 0.0), vec3<f32>(1.0, 0.66, 0.12), soft);
    let alpha = soft * 0.7;
    return vec4<f32>(hue * alpha, alpha);
}
