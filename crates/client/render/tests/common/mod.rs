//! What the GPU picture tests share: the vector and matrix maths of their cameras, the sky's harmonics and bind
//! groups by position.
#![allow(dead_code)] // (each test uses its own part)

use client_render::device::{Gpu, wgpu};
use client_render::units::Mat4;

pub type V3 = [f32; 3];

/// The sky file's harmonics (`web/public/assets/env/belfast_open_field.pcenv`, its header's `sh`).
pub const SKY_SH: [f32; 27] = [
    0.652261, 0.6652939, 0.6840204, -0.0002548, 0.00024, -0.0068002, 0.5658714, 0.6226198,
    0.7432353, -0.1016733, -0.1066037, -0.1130404, 0.0417731, 0.0410094, 0.0479896, -0.0790211,
    -0.0749315, -0.0720723, 0.0290797, 0.0206776, 0.0115093, -0.0270804, -0.0291205, -0.0356221,
    -0.0578669, -0.0628883, -0.0764026,
];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

/// a · b (column-major).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

/// The game's left-handed view: x right, y up, z forward.
pub fn look_at(eye: V3, target: V3) -> Mat4 {
    let f = unit(sub(target, eye));
    let r = unit(cross([0.0, 1.0, 0.0], f));
    let u = cross(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(f, eye), 1.0],
    ]
}

/// Reversed-Z: 1 at `near`, 0 at `far`.
pub fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

/// Reversed-Z, `hx` × `hy` m either side of the middle.
pub fn ortho(hx: f32, hy: f32, near: f32, far: f32) -> Mat4 {
    [
        [1.0 / hx, 0.0, 0.0, 0.0],
        [0.0, 1.0 / hy, 0.0, 0.0],
        [0.0, 0.0, -1.0 / (far - near), 0.0],
        [0.0, 0.0, far / (far - near), 1.0],
    ]
}

/// A bind group of `resources`, bound in order.
pub fn group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

/// Where `p` lands in a `w` × `h` picture (pixels).
pub fn pixel(view_proj: &Mat4, p: V3, w: u32, h: u32) -> (u32, u32) {
    let c: Vec<f32> = (0..4)
        .map(|r| {
            view_proj[0][r] * p[0]
                + view_proj[1][r] * p[1]
                + view_proj[2][r] * p[2]
                + view_proj[3][r]
        })
        .collect();
    (
        ((c[0] / c[3] * 0.5 + 0.5) * w as f32) as u32,
        ((0.5 - c[1] / c[3] * 0.5) * h as f32) as u32,
    )
}
