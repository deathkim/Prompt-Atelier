@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct V { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return V(vec4f(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), p);
}
fn at(uv: vec2f) -> vec4f { return textureSampleLevel(src, samp, uv, 0.0); }
// dual Kawase
@fragment
fn down(v: V) -> @location(0) vec4f {
    let h = 1.0 / vec2f(textureDimensions(src));
    return (at(v.uv) * 4.0 + at(v.uv - h) + at(v.uv + h) + at(v.uv + vec2f(h.x, -h.y)) + at(v.uv - vec2f(h.x, -h.y))) / 8.0;
}
@fragment
fn up(v: V) -> @location(0) vec4f {
    let h = 0.5 / vec2f(textureDimensions(src));
    var c = at(v.uv + vec2f(-h.x * 2.0, 0.0)) + at(v.uv + vec2f(h.x * 2.0, 0.0)) + at(v.uv + vec2f(0.0, h.y * 2.0)) + at(v.uv + vec2f(0.0, -h.y * 2.0));
    c += (at(v.uv + vec2f(-h.x, h.y)) + at(v.uv + h) + at(v.uv + vec2f(h.x, -h.y)) + at(v.uv - h)) * 2.0;
    return c / 12.0;
}
