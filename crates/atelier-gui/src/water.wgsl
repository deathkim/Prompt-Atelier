// 흰 모래바닥이 비치는 바닷물과 빛무늬. 상태 없이 시간만으로 그린다.
struct Water {
    // 그리는 자리의 크기(논리 화소)
    area: vec2<f32>,
    time: f32,
    // 물결 크기, 빛무늬 세기(1.0 = 100%)
    size: f32,
    light: f32,
    // 다크 모드면 1
    dim: f32,
    // 0 얕은 바다, 1 에메랄드, 2 은은하게
    tone: f32,
    opacity: f32,
}

@group(0) @binding(0) var<uniform> water: Water;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn hash2(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(hash(p), hash(p + 19.19));
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), f.x),
        mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), f.x),
        f.y,
    );
}

fn fbm(at: vec2<f32>) -> f32 {
    var p = at;
    var sum = 0.0;
    var a = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += a * noise(p);
        p = p * 2.03 + 7.1;
        a *= 0.5;
    }
    return sum;
}

// 움직이는 세포 무늬의 경계가 수면이 모은 빛줄기가 된다
fn web(p: vec2<f32>, t: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    var a = 8.0;
    var b = 8.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2<f32>(f32(x), f32(y));
            let o = 0.5 + 0.42 * sin(t + 6.2831 * hash2(i + g));
            let d = length(g + o - f);
            if d < a {
                b = a;
                a = d;
            } else if d < b {
                b = d;
            }
        }
    }
    return b - a;
}

fn caustic(p: vec2<f32>, t: f32) -> f32 {
    let w = vec2<f32>(fbm(p * 0.9 + t * 0.12), fbm(p * 0.9 - t * 0.10 + 4.0)) - 0.5;
    let one = 1.0 - smoothstep(0.0, 0.34, web(p + w * 1.3, t));
    let two = 1.0 - smoothstep(0.0, 0.40, web(p * 1.37 + w * 1.7 + 3.1, t * 1.21));
    return pow(one, 3.0) * 0.75 + pow(two, 3.0) * 0.45 + one * two * 0.5;
}

@fragment
fn present(in: Out) -> @location(0) vec4<f32> {
    // 시안과 같이 아래가 0인 좌표로 그린다(위쪽이 깊다)
    let at = vec2<f32>(in.uv.x, 1.0 - in.uv.y) * water.area;
    let uv = at / water.area.y;
    let t = water.time;
    let p = uv * 4.2 / water.size;
    // 수면에서 꺾여 바닥이 살짝 흔들려 보인다
    let bend = vec2<f32>(
        fbm(p * 0.8 + vec2<f32>(t * 0.21, 0.0)),
        fbm(p * 0.8 + vec2<f32>(3.0, -t * 0.19)),
    ) - 0.5;
    let q = uv + bend * 0.035;

    // 흰 모래: 완만한 물결 자국과 알갱이
    let ripple = sin((q.x * 0.35 + q.y) * 48.0 + fbm(q * 3.0) * 9.0);
    let grain = hash(floor(q * water.area.y * 0.7)) - 0.5;
    let sand = vec3<f32>(0.96, 0.93, 0.84) + ripple * 0.055 + (fbm(q * 7.0) - 0.5) * 0.16
        + grain * 0.07;

    // 깊이: 위쪽과 얼룩진 곳이 더 깊다
    let deep = clamp(uv.y * 0.75 + (fbm(uv * 1.4 + t * 0.02) - 0.5) * 0.9 + 0.08, 0.0, 1.0);
    var shallow = vec3<f32>(0.62, 0.90, 0.91);
    var far = vec3<f32>(0.10, 0.50, 0.72);
    var calm = 1.0;
    if water.tone > 1.5 {
        shallow = vec3<f32>(0.84, 0.93, 0.94);
        far = vec3<f32>(0.55, 0.74, 0.82);
        calm = 0.5;
    } else if water.tone > 0.5 {
        shallow = vec3<f32>(0.66, 0.93, 0.84);
        far = vec3<f32>(0.03, 0.55, 0.58);
    }
    let body = mix(shallow, far, deep);
    var col = mix(sand * mix(vec3<f32>(1.0), body * 1.05, 0.45 + 0.5 * deep), body, deep * deep * 0.75);

    let lines = caustic(p + bend * 0.6, t);
    let strength = water.light * calm * (1.0 - deep * 0.55);
    col += vec3<f32>(0.80, 0.97, 1.0) * lines * 0.30 * strength;

    // 드문 반짝임
    let glint = noise(p * 7.0 + t * vec2<f32>(1.3, 0.9)) * noise(p * 7.3 - t * vec2<f32>(0.8, 1.4));
    col += pow(max(glint, 0.0), 9.0) * strength * 2.2;

    col = mix(col, col * vec3<f32>(0.30, 0.38, 0.46), water.dim);
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)) * water.opacity, water.opacity);
}
