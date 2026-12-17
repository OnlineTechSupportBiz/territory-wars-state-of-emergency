// Copyright 2026 Online Tech Support LLC
struct Camera {
    scale: vec2<f32>,
    offset: vec2<f32>,
    size: vec2<f32>,
    pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> cam: Camera;

struct QuadIn {
    @location(0) uv: vec2<f32>,
};
struct QuadOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_quad(in: QuadIn) -> QuadOut {
    var out: QuadOut;
    let p = in.uv * cam.size;
    out.position = vec4<f32>(p * cam.scale + cam.offset, 0.0, 1.0);
    out.uv = in.uv;
    return out;
}

@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

@fragment
fn fs_quad(in: QuadOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv);
}
