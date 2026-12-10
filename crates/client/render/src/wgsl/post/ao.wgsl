// Contact shading (pass 10): SSAO (Filament's scalable ambient obscurance) and a depth-aware blur (9 taps across, then
// 9 down), as one compute pass of two dispatches at half the scene's size. `ao` reads the depth pre-pass (1×,
// reversed-Z) and writes the raw occlusion with its pixel's linear depth; `blur` loads a tile of it with a 4-pixel
// apron into workgroup memory and does both blur directions there, writing the map the lit core reads (`lit.wgsl`
// `contact_at`): the shade in r, its pixel's depth in g and b (`depth_code`), for the lit core to read it only from
// texels at its own depth. Both store 8 bits between steps.
//@ compute ao entry=ao layout=auto
//@ compute ao_blur entry=blur layout=auto

struct Ao {
    // xy: 1 / the map's size; z: its width / height; w: the spiral's turns.
    a: vec4f,
    // x: samples, y: 1 / samples, zw: the cosine and sine of the step between taps.
    b: vec4f,
    // x: 1 / radius², y: sin² of the least horizon angle, z: the bias, w: the peak².
    c: vec4f,
    // x: the strength, y: the power, z: half the map's height × the radius, w: free.
    d: vec4f,
    // x, y: the camera's near and far planes (m), for the reversed-Z depth's linear depth.
    e: vec4f,
}

@group(0) @binding(0) var<uniform> sao: Ao;
@group(0) @binding(1) var depth_map: texture_depth_2d;
@group(0) @binding(2) var raw_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var raw_in: texture_2d<f32>;
@group(0) @binding(4) var shade_out: texture_storage_2d<rgba8unorm, write>;

/// The depth map at `uv`, read at its texel: reversed-Z, 0 where the pre-pass drew nothing.
fn depth_at(uv: vec2f) -> f32 {
    let size = vec2i(textureDimensions(depth_map));
    let t = clamp(vec2i(uv * vec2f(size)), vec2i(0), size - 1);
    return textureLoad(depth_map, t, 0);
}

/// The view depth (m, positive) of the depth map's `d`.
fn linear_of(d: f32) -> f32 {
    return sao.e.x * sao.e.y / (sao.e.x + d * (sao.e.y - sao.e.x));
}

fn linear_depth(uv: vec2f) -> f32 {
    return linear_of(depth_at(uv));
}

fn view_position(uv: vec2f, depth: f32) -> vec3f {
    return vec3f((0.5 - uv) * vec2f(sao.a.z, 1.0) * depth, depth);
}

fn snapped(uv: vec2f) -> vec2f {
    let size = vec2f(textureDimensions(depth_map));
    return (floor(uv * size) + 0.5) / size;
}

fn random(w: vec2f) -> f32 {
    let m = vec3f(0.06711056, 0.00583715, 52.9829189);
    return fract(m.z * fract(dot(w, m.xy)));
}

const PI: f32 = 3.14159;

/// 8 bits, as kept between the steps.
fn byte(v: f32) -> f32 {
    return round(clamp(v, 0.0, 1.0) * 255.0) / 255.0;
}

@compute @workgroup_size(8, 8)
fn ao(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(raw_out);
    if (any(id.xy >= size)) {
        return;
    }
    let pixel = vec2f(id.xy) + 0.5;
    let uv = snapped(pixel * sao.a.xy);
    let d = depth_at(uv);
    let lin = linear_of(d);
    // Nothing in the pre-pass here (the land, the lawn, the plants and the sky are not in it: most of a picture out
    // of doors): unshaded, as the taps find it, without their 18 reads. (A tap on the far plane lies in the plane
    // this pixel's normal stands on: under the least horizon angle. A tap on a thing is further off than the radius,
    // its weight 0, unless the thing stands within the radius of the far plane.)
    if (d == 0.0) {
        textureStore(raw_out, id.xy, vec4f(1.0, lin, 0.0, 1.0));
        return;
    }
    let origin = view_position(uv, -lin);
    // Pick the shallower depth step on each axis so normals never twist sideways across silhouette edges
    // (pipes, shelves, faucets, tiles, or corners).
    let step_uv = 1.0 / vec2f(textureDimensions(depth_map));
    let uvr = snapped(uv + vec2f(step_uv.x, 0.0));
    let uvl = snapped(uv - vec2f(step_uv.x, 0.0));
    let uvd = snapped(uv + vec2f(0.0, step_uv.y));
    let uvu = snapped(uv - vec2f(0.0, step_uv.y));
    let lr = linear_depth(uvr);
    let ll = linear_depth(uvl);
    let ld = linear_depth(uvd);
    let lu = linear_depth(uvu);
    let dx = select(
        origin - view_position(uvl, -ll),
        view_position(uvr, -lr) - origin,
        abs(lr - lin) < abs(lin - ll),
    );
    let dy = select(
        origin - view_position(uvu, -lu),
        view_position(uvd, -ld) - origin,
        abs(ld - lin) < abs(lin - lu),
    );
    let cross_n = cross(dx, dy);
    let normal = select(vec3f(0.0, 0.0, 1.0), normalize(cross_n), dot(cross_n, cross_n) > 1e-12);
    var occlusion = 0.0;
    if (sao.d.x > 0.0) {
        let noise = random(pixel);
        let start = (2.0 * PI) * 2.4 * noise;
        var tap = vec2f(cos(start), sin(start));
        let turn = mat2x2f(vec2f(sao.b.z, sao.b.w), vec2f(-sao.b.w, sao.b.z));
        let disk = -(sao.d.z / origin.z);
        for (var i = 0; i < i32(sao.b.x); i++) {
            let radius = (f32(i) + noise + 0.5) * sao.b.y;
            let reach = max(1.0, radius * radius * disk);
            let at = snapped(uv + (reach * tap) * sao.a.xy);
            let p = view_position(at, -linear_depth(at));
            let v = p - origin;
            let vv = dot(v, v);
            let vn = dot(v, normal);
            var w = max(0.0, 1.0 - vv * sao.c.x);
            w = w * w * step(vv * sao.c.y, vn * vn);
            occlusion += w * max(0.0, vn + origin.z * sao.c.z) / (vv + sao.c.w);
            tap = turn * tap;
        }
    }
    let shade = pow(max(0.0, 1.0 - occlusion * sao.d.x), sao.d.y);
    textureStore(raw_out, id.xy, vec4f(byte(shade), lin, 0.0, 1.0));
}

// The blur's tile: 16 × 16 outputs and 4 pixels round them.
const TILE: u32 = 24u;
var<workgroup> tile: array<vec2f, 576>;
var<workgroup> across: array<f32, 384>;

// How far apart in depth two pixels stop sharing their shade, as a share of the depth (`lit.wgsl` `CONTACT_EDGE`
// the same): 10 cm at the play camera's 7 m. (At 1 m flat, a soap bottle or a tap standing in front of the crease
// where a worktop meets the wall took the crease's shade and greyed.)
const EDGE: f32 = 0.015;

/// A linear depth (m) as 16 bits in two 8-bit channels: 1 / (1 + depth), fine near the eye (1 mm at 7 m).
fn depth_code(depth: f32) -> vec2f {
    let v = clamp(1.0 / (1.0 + depth), 0.0, 1.0) * 255.0;
    return vec2f(floor(v) / 255.0, fract(v));
}

fn bilateral(depth: f32, other: f32) -> f32 {
    let diff = (other - depth) / (EDGE * depth);
    return max(0.0, 1.0 - diff * diff);
}

@compute @workgroup_size(16, 16)
fn blur(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
        @builtin(local_invocation_index) index: u32) {
    let size = vec2i(textureDimensions(raw_in));
    let corner = vec2i(group.xy * 16u) - 4;
    // (Read at the edge pixel past the picture's edge, as a clamping read does.)
    for (var k = index; k < TILE * TILE; k += 256u) {
        let p = clamp(corner + vec2i(i32(k % TILE), i32(k / TILE)), vec2i(0), size - 1);
        tile[k] = textureLoad(raw_in, p, 0).rg;
    }
    workgroupBarrier();
    // Across: every row of the tile, the 16 middle columns.
    for (var k = index; k < TILE * 16u; k += 256u) {
        let row = k / 16u;
        let mid = row * TILE + k % 16u + 4u;
        let depth = tile[mid].y;
        var sum = tile[mid].x;
        var total = 1.0;
        for (var i = 0u; i < 9u; i++) {
            let t = tile[mid - 4u + i];
            let w = bilateral(depth, t.y);
            sum += t.x * w;
            total += w;
        }
        across[k] = byte(sum / total);
    }
    workgroupBarrier();
    let out = vec2i(group.xy * 16u + local.xy);
    if (any(out >= size)) {
        return;
    }
    let depth = tile[(local.y + 4u) * TILE + local.x + 4u].y;
    var sum = across[(local.y + 4u) * 16u + local.x];
    var total = 1.0;
    for (var i = 0u; i < 9u; i++) {
        let w = bilateral(depth, tile[(local.y + i) * TILE + local.x + 4u].y);
        sum += across[(local.y + i) * 16u + local.x] * w;
        total += w;
    }
    textureStore(shade_out, out, vec4f(sum / total, depth_code(depth), 1.0));
}
