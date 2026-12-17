// Copyright 2026 Online Tech Support LLC
struct Camera {
    scale: vec2<f32>,
    offset: vec2<f32>,
    size: vec2<f32>,
    pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> cam: Camera;

struct FillIn {
    @location(0) pos: vec2<f32>,
    @location(1) cell: u32,
};
struct FillOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) cell: u32,
};

@vertex
fn vs_fill(in: FillIn) -> FillOut {
    var out: FillOut;
    out.position = vec4<f32>(in.pos * cam.scale + cam.offset, 0.0, 1.0);
    out.cell = in.cell;
    return out;
}

@group(1) @binding(0) var owners: texture_2d<u32>;
@group(1) @binding(1) var<uniform> colors: array<vec4<f32>, 64>;

@fragment
fn fs_fill(in: FillOut) -> @location(0) vec4<f32> {
    let idx = textureLoad(owners, vec2<i32>(i32(in.cell), 0), 0).r;
    if (idx == 0u) {
        discard;
    }
    let c = colors[idx - 1u];
    return vec4<f32>(c.rgb, 1.0);
}
