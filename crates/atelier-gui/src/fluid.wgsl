// 흐르는 바탕의 유체 계산(Stam의 stable fluids)과 화면에 펴는 단계.
struct Sim {
    // 속도 격자 한 칸(uv), 걸린 시간(초), 소용돌이 세기
    texel: vec2<f32>,
    dt: f32,
    swirl: f32,
    // 물감을 넣는 자리: xy = uv, zw = 그 자리의 힘
    splat: array<vec4<f32>, 4>,
    // 물감 색, a = 번지는 반지름(uv)
    color: array<vec4<f32>, 4>,
    // 마우스: xy = uv, zw = 움직이는 빠르기. 그 자리에 남길 색과 a = 섞는 세기
    mouse: vec4<f32>,
    trail: vec4<f32>,
}

@group(0) @binding(0) var<uniform> sim: Sim;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var first: texture_2d<f32>;
@group(0) @binding(3) var second: texture_2d<f32>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

fn at(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp, uv, 0.0);
}

// 물감 자리에서 멀어질수록 줄어드는 몫. 창의 가로가 긴 만큼 둥글게 보정한다
fn near(uv: vec2<f32>, i: i32) -> f32 {
    let d = (uv - sim.splat[i].xy) * vec2<f32>(sim.texel.y / sim.texel.x, 1.0);
    let r = sim.color[i].a;
    return exp(-dot(d, d) / (r * r));
}

// 마우스 둘레의 몫
fn touched(uv: vec2<f32>) -> f32 {
    let d = (uv - sim.mouse.xy) * vec2<f32>(sim.texel.y / sim.texel.x, 1.0);
    return exp(-dot(d, d) / 0.005);
}

// first = 속도. 흐름을 따라 옮기고 물감 자리에서 밀어 준다
@fragment
fn advect_velocity(in: Out) -> @location(0) vec4<f32> {
    let v = at(first, in.uv).xy;
    var moved = at(first, in.uv - v * sim.dt).xy * (1.0 - 0.12 * sim.dt);
    for (var i = 0; i < 4; i++) {
        moved += sim.splat[i].zw * near(in.uv, i) * sim.dt;
    }
    // 커서가 지나가는 빠르기를 따라가게 한다
    moved = mix(moved, sim.mouse.zw, touched(in.uv) * min(length(sim.mouse.zw) * 4.0, 0.6));
    return vec4<f32>(moved, 0.0, 1.0);
}

fn curl_at(uv: vec2<f32>) -> f32 {
    let x = vec2<f32>(sim.texel.x, 0.0);
    let y = vec2<f32>(0.0, sim.texel.y);
    return at(first, uv + x).y - at(first, uv - x).y - at(first, uv + y).x + at(first, uv - y).x;
}

// 옮기며 뭉개지는 작은 소용돌이를 되살린다
@fragment
fn vorticity(in: Out) -> @location(0) vec4<f32> {
    let x = vec2<f32>(sim.texel.x, 0.0);
    let y = vec2<f32>(0.0, sim.texel.y);
    var push = vec2<f32>(
        abs(curl_at(in.uv + y)) - abs(curl_at(in.uv - y)),
        abs(curl_at(in.uv - x)) - abs(curl_at(in.uv + x)),
    );
    push = push / (length(push) + 0.0001);
    let v = at(first, in.uv).xy + push * curl_at(in.uv) * sim.swirl * sim.dt;
    return vec4<f32>(clamp(v, vec2<f32>(-1.0), vec2<f32>(1.0)), 0.0, 1.0);
}

@fragment
fn divergence(in: Out) -> @location(0) vec4<f32> {
    let x = vec2<f32>(sim.texel.x, 0.0);
    let y = vec2<f32>(0.0, sim.texel.y);
    let d = 0.5 * (at(first, in.uv + x).x - at(first, in.uv - x).x
        + at(first, in.uv + y).y - at(first, in.uv - y).y);
    return vec4<f32>(d, 0.0, 0.0, 1.0);
}

// first = 압력, second = 발산
@fragment
fn pressure(in: Out) -> @location(0) vec4<f32> {
    let x = vec2<f32>(sim.texel.x, 0.0);
    let y = vec2<f32>(0.0, sim.texel.y);
    let p = at(first, in.uv + x).x + at(first, in.uv - x).x
        + at(first, in.uv + y).x + at(first, in.uv - y).x;
    return vec4<f32>((p - at(second, in.uv).x) * 0.25, 0.0, 0.0, 1.0);
}

// first = 압력, second = 속도
@fragment
fn gradient(in: Out) -> @location(0) vec4<f32> {
    let x = vec2<f32>(sim.texel.x, 0.0);
    let y = vec2<f32>(0.0, sim.texel.y);
    let g = 0.5 * vec2<f32>(
        at(first, in.uv + x).x - at(first, in.uv - x).x,
        at(first, in.uv + y).x - at(first, in.uv - y).x,
    );
    return vec4<f32>(at(second, in.uv).xy - g, 0.0, 1.0);
}

// first = 속도, second = 물감(rgb = 색 × 양, a = 양)
@fragment
fn advect_dye(in: Out) -> @location(0) vec4<f32> {
    let v = at(first, in.uv).xy;
    var dye = at(second, in.uv - v * sim.dt);
    for (var i = 0; i < 4; i++) {
        let k = min(near(in.uv, i) * sim.dt * 0.9, 1.0);
        dye = mix(dye, vec4<f32>(sim.color[i].rgb, 1.0), k);
    }
    let k = min(touched(in.uv) * sim.trail.a * sim.dt * 4.0, 1.0);
    return mix(dye, vec4<f32>(sim.trail.rgb, 1.0), k);
}

struct Show {
    // 바탕 그라데이션의 위·아래
    top: vec4<f32>,
    bottom: vec4<f32>,
    // 흐림 반지름(uv), 불투명도, 가장자리 어둡힘
    blur: vec2<f32>,
    opacity: f32,
    edge: f32,
}

@group(0) @binding(0) var<uniform> show: Show;

@fragment
fn present(in: Out) -> @location(0) vec4<f32> {
    var dye = vec4<f32>(0.0);
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            dye += at(first, in.uv + vec2<f32>(f32(x), f32(y)) * show.blur * 0.5);
        }
    }
    dye /= 25.0;
    let base = mix(show.top.rgb, show.bottom.rgb, in.uv.y);
    var col = mix(base, dye.rgb / max(dye.a, 0.0001), clamp(dye.a * 1.4, 0.0, 1.0));
    let r = length(in.uv * 2.0 - 1.0) / 1.414;
    col *= 1.0 - show.edge * clamp((r - 0.4) / 0.6, 0.0, 1.0);
    // 옅은 그라데이션의 띠를 지우는 점 흩뿌리기
    let grain = fract(sin(dot(in.pos.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    col += (grain - 0.5) / 255.0;
    return vec4<f32>(col * show.opacity, show.opacity);
}
