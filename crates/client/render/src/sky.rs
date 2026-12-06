//! The sky round the dome (RUST-PLAN.md 8.3 R-16; render-plan/inventory/world.md 10, lighting.md 6): the clouds' band
//! (`wgsl/sky.wgsl` `clouds`, its picture made here: `clouds_rgba`), the clouds' shadows on the land (a small tiling
//! map, `cloud_cover`, read in the sun term: `lit.wgsl` `cloud_shade`), and the frame block's outdoor clocks (the band's
//! turn, the shadows' drift, the water's clock). The dome itself is H-07's (`lot.rs` draws it); the curtain is
//! `haze.rs`'s, drawn here after the band.
//!
//! Everything that moves here goes by the shown clock (`Frame::shown_ms`: it runs only on drawn scene frames), so a held
//! view holds still and a fixed-step playback that sets the clock back sets the clouds back (today's `restart`).

use crate::device::{Gpu, wgpu};
use crate::units::FrameBlock;
use client_base::noise::{fbm, smoothstep};
use client_scene::environment::Lighting;
use client_scene::nature::WIND;

/// Today's `CLOUDS` (pc/cloudShadows.ts): the metres the map covers before it repeats, the noise's cells across it,
/// the noise's values over which a cloud thickens from none to whole, the share of the sun a cloud's middle takes, the
/// drift (m/s) and where the clouds are as a game opens (m, x and z).
pub const SPAN: f64 = 380.0;
const CELLS: f64 = 12.0;
const COVER: [f64; 2] = [0.55, 0.68];
pub const STRENGTH: f64 = 0.35;
const SPEED: f64 = 1.3;
const AT: [f64; 2] = [85.0, 20.0];
/// Texels a side of the clouds' shadows' map.
pub const COVER_SIZE: usize = 256;
/// The band's turn a shown millisecond (today's `Sky.drift`).
const SPIN: f64 = 0.000004;
/// The water's speed with Reduce motion (pc/nature.ts `WATER_CALM`).
const WATER_CALM: f64 = 0.25;
/// The band's picture (today's `textures/sky/clouds.png`, which `cargo assets` leaves out: made here instead).
pub const CLOUDS_W: usize = 1024;
pub const CLOUDS_H: usize = 256;

/// How much of a cloud is over each texel of the shadows' map (a byte, tiling; today's `cloudCover`).
pub fn cloud_cover(size: usize) -> Vec<u8> {
    let at = |k: usize| (k as f64 + 0.5) / size as f64 * CELLS;
    let mut out = vec![0u8; size * size];
    for j in 0..size {
        for i in 0..size {
            // (Three octaves sum to 0.875 at most: scaled to 0..1.)
            let n = fbm(at(i), at(j), 733.0, 3, CELLS) / 0.875;
            out[j * size + i] =
                client_base::js::round(255.0 * smoothstep(COVER[0], COVER[1], n)) as u8;
        }
    }
    out
}

/// The clouds' shadows' map on the GPU (R8, `COVER_SIZE`², read at its one level by the scene's sampler, which tiles).
pub fn cloud_map(gpu: &Gpu) -> wgpu::TextureView {
    // (Made once a session: every lot built takes it.)
    static COVER: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let side = COVER_SIZE as u32;
    let texels = COVER.get_or_init(|| cloud_cover(COVER_SIZE));
    texture(
        gpu,
        "cloud shadows",
        wgpu::TextureFormat::R8Unorm,
        (side, side),
        texels,
        1,
    )
}

/// A texture of `texels` (`format`: R8 or RGBA8) with `levels` mips, each the box-filtered half of the one before
/// (made on the CPU: these are small and made once).
pub(crate) fn texture(
    gpu: &Gpu,
    label: &str,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
    texels: &[u8],
    levels: u32,
) -> wgpu::TextureView {
    let bpp = if format == wgpu::TextureFormat::R8Unorm {
        1
    } else {
        4
    };
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut data, mut w, mut h) = (texels.to_vec(), width, height);
    for level in 0..levels {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * bpp),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < levels {
            (data, w, h) = (half(&data, w, h, bpp), (w / 2).max(1), (h / 2).max(1));
        }
    }
    t.create_view(&Default::default())
}

/// The mips a `width` × `height` texture has down to one texel.
pub(crate) fn chain(width: u32, height: u32) -> u32 {
    width.max(height).ilog2() + 1
}

/// The mip under `data` (`w` × `h`, `bpp` bytes a texel): each texel the rounded mean of the four over it.
fn half(data: &[u8], w: u32, h: u32, bpp: u32) -> Vec<u8> {
    let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (hw * hh * bpp) as usize];
    for y in 0..hh {
        for x in 0..hw {
            for k in 0..bpp {
                let mut s = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    s += u32::from(data[((sy * w + sx) * bpp + k) as usize]);
                }
                out[((y * hw + x) * bpp + k) as usize] = ((s + 2) / 4) as u8;
            }
        }
    }
    out
}

/// The band's picture, RGBA8, `CLOUDS_W` × `CLOUDS_H` (rows from the top): the committed `clouds.png`'s pixels, made as
/// `crates/tools` `tex clouds` makes them (`clouds.py`: six octaves of value noise wrapping round, faded out at the top
/// and the foot; grey shade, alpha the cloud's density).
pub fn clouds_rgba() -> Vec<u8> {
    let mut rng = Pcg64::new(7);
    let mut n = vec![0.0f64; CLOUDS_W * CLOUDS_H];
    for o in 0..6 {
        let t = tile_noise(&mut rng, 6 << o, 2 << o);
        let w = 0.5f64.powi(o);
        for (acc, v) in n.iter_mut().zip(&t) {
            *acc += v * w;
        }
    }
    for v in &mut n {
        *v /= 1.97;
    }
    let vs = linspace(1.0, CLOUDS_H, true);
    let mut rgba = vec![0u8; CLOUDS_W * CLOUDS_H * 4];
    for (r, &v) in vs.iter().enumerate() {
        let fade = (v / 0.25).clamp(0.0, 1.0) * ((1.0 - v) / 0.35).clamp(0.0, 1.0);
        for c in 0..CLOUDS_W {
            let nv = n[r * CLOUDS_W + c];
            let dens = ((nv - 0.5) / 0.22).clamp(0.0, 1.0).powf(1.4) * fade;
            let shade = 0.82 + 0.18 * (nv * 1.4 - 0.2).clamp(0.0, 1.0);
            let s = (shade * 255.0) as u8;
            rgba[(r * CLOUDS_W + c) * 4..][..4].copy_from_slice(&[s, s, s, (dens * 255.0) as u8]);
        }
    }
    rgba
}

/// `np.linspace(0, stop, num, endpoint)`.
fn linspace(stop: f64, num: usize, endpoint: bool) -> Vec<f64> {
    let div = if endpoint { num - 1 } else { num };
    let step = stop / div as f64;
    let mut y: Vec<f64> = (0..num).map(|i| i as f64 * step + 0.0).collect();
    if endpoint && num > 1 {
        y[num - 1] = stop;
    }
    y
}

/// Value noise that wraps across, smoothly interpolated to the picture's size (row-major).
fn tile_noise(rng: &mut Pcg64, cells_x: usize, cells_y: usize) -> Vec<f64> {
    let gw = cells_x + 1;
    let mut g = vec![0.0f64; (cells_y + 1) * gw];
    for y in 0..=cells_y {
        for x in 0..cells_x {
            g[y * gw + x] = rng.random();
        }
        g[y * gw + cells_x] = g[y * gw];
    }
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let split = |cells: usize, num: usize| -> Vec<(usize, f64)> {
        linspace(cells as f64, num, false)
            .into_iter()
            .map(|v| (v as usize, smooth(v - (v as usize) as f64)))
            .collect()
    };
    let (xs, ys) = (split(cells_x, CLOUDS_W), split(cells_y, CLOUDS_H));
    let mut out = vec![0.0f64; CLOUDS_W * CLOUDS_H];
    for (r, &(yi, fy)) in ys.iter().enumerate() {
        for (c, &(xi, fx)) in xs.iter().enumerate() {
            let a = g[yi * gw + xi];
            let b = g[yi * gw + xi + 1];
            let cc = g[(yi + 1) * gw + xi];
            let d = g[(yi + 1) * gw + xi + 1];
            let top = a + (b - a) * fx;
            let bot = cc + (d - cc) * fx;
            out[r * CLOUDS_W + c] = top + (bot - top) * fy;
        }
    }
    out
}

/// numpy's `default_rng(seed)` (PCG64 seeded through `SeedSequence`), only `random()`: the numbers `clouds.py` drew.
/// shortcut: a copy of the part of `crates/tools/src/pcg64.rs` the clouds need (client-render takes no tools
/// dependency); one shared crate if a third user comes.
struct Pcg64 {
    state: u128,
    inc: u128,
}

impl Pcg64 {
    const MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

    fn new(seed: u32) -> Pcg64 {
        let s = seed_sequence(seed);
        let word = |i: usize| (u64::from(s[2 * i]) | u64::from(s[2 * i + 1]) << 32) as u128;
        let mut rng = Pcg64 {
            state: 0,
            inc: (word(2) << 64 | word(3)) << 1 | 1,
        };
        rng.step();
        rng.state = rng.state.wrapping_add(word(0) << 64 | word(1));
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(Self::MULT).wrapping_add(self.inc);
    }

    fn random(&mut self) -> f64 {
        self.step();
        let v = ((self.state >> 64) as u64 ^ self.state as u64)
            .rotate_right((self.state >> 122) as u32);
        (v >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }
}

/// `SeedSequence(seed).generate_state(8, uint32)` (a pool of 4, one entropy word).
fn seed_sequence(seed: u32) -> [u32; 8] {
    const INIT_A: u32 = 0x43b0_d7e5;
    const MULT_A: u32 = 0x931e_8875;
    const INIT_B: u32 = 0x8b51_f9dd;
    const MULT_B: u32 = 0x58f3_8ded;
    const MIX_L: u32 = 0xca01_f9dd;
    const MIX_R: u32 = 0x4973_f715;
    let mut hash = INIT_A;
    let mut hashmix = |v: u32| {
        let mut v = v ^ hash;
        hash = hash.wrapping_mul(MULT_A);
        v = v.wrapping_mul(hash);
        v ^ v >> 16
    };
    let mix = |x: u32, y: u32| {
        let r = MIX_L.wrapping_mul(x).wrapping_sub(MIX_R.wrapping_mul(y));
        r ^ r >> 16
    };
    let mut pool = [0u32; 4];
    for (i, p) in pool.iter_mut().enumerate() {
        *p = hashmix(if i == 0 { seed } else { 0 });
    }
    for src in 0..4 {
        for dst in 0..4 {
            if src != dst {
                let h = hashmix(pool[src]);
                pool[dst] = mix(pool[dst], h);
            }
        }
    }
    let mut hash = INIT_B;
    std::array::from_fn(|i| {
        let mut v = pool[i % 4] ^ hash;
        hash = hash.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hash);
        v ^ v >> 16
    })
}

/// The clouds' shadows' place and strength for the frame block's `cloud` at `shown_ms` (today's `CloudShadows.drift`,
/// `place`, `light`): x, y the map's offset (PlayCanvas's x and z, the game's z mirrored), z 1 / its span, w the share
/// of the sun a cloud takes, by the light of day (none at night); 0 without (`on` false: Low, `?diag=noclouds`).
pub fn cloud_block(shown_ms: f64, lit: &Lighting, on: bool) -> [f32; 4] {
    let d = SPEED * shown_ms / 1000.0;
    // (Kept within one span: the map tiles.)
    let x = (AT[0] + WIND.dir[0] * d) % SPAN;
    let z = (AT[1] + WIND.dir[1] * d) % SPAN;
    let day = ((1.0 - lit.night) * smoothstep(0.25, 0.6, lit.sun_up)).clamp(0.0, 1.0);
    let strength = if on { STRENGTH * day } else { 0.0 };
    [
        (-x / SPAN) as f32,
        (z / SPAN) as f32,
        (1.0 / SPAN) as f32,
        strength as f32,
    ]
}

/// What of the out of doors a lot draws besides the dome, and how: the clouds' band (its pipeline; drawn once the
/// outdoor group binds its picture), the clouds' shadows (`shadows`: the preset's `cloudShadows`, not `noclouds`), the
/// water flowing (`flowing`: not `noflow`) and the curtain closing the landscape's cut edge (`haze.rs`).
pub struct Outdoor {
    band: Option<wgpu::RenderPipeline>,
    pub shadows: bool,
    /// The clouds' shadows hold still where they start (the menus' town, whose picture is held while nothing in it
    /// moves: `lotContents.frame`'s `held`).
    pub held: bool,
    /// Reduce motion (`lotContents.setReducedMotion`): the band and the clouds' shadows hold still, the water runs at
    /// `WATER_CALM` of its speed with its second layer still.
    pub calm: bool,
    /// The shown time last framed, the clouds' clock and the water's (ms): None before the first frame.
    clocks: std::cell::Cell<Option<[f64; 3]>>,
    pub flowing: bool,
    /// The curtain's pipeline, vertices, indices and index count (`haze::LandHaze::upload`), and whether it is drawn.
    pub(crate) curtain: Option<(wgpu::RenderPipeline, wgpu::Buffer, wgpu::Buffer, u32)>,
    pub curtain_on: bool,
}

impl Outdoor {
    pub fn new(band: Option<wgpu::RenderPipeline>) -> Outdoor {
        Outdoor {
            band,
            shadows: true,
            held: false,
            calm: false,
            clocks: std::cell::Cell::new(None),
            flowing: true,
            curtain: None,
            curtain_on: false,
        }
    }

    /// The frame block's outdoor clocks at `shown_ms`: the band's turn (shown where its picture is bound: `band`), the
    /// clouds' shadows, the water's clock (s; standing with `noflow`). None of it on the dev pages' stage (`page`).
    pub fn frame(&self, b: &mut FrameBlock, shown_ms: f64, lit: &Lighting, page: bool, band: bool) {
        // The clouds' and the water's own clocks run on from where they are (the TS's `sky.drift(dt)` skipped while
        // calm, the water's `dt * waterRate`): switching Reduce motion holds or frees them without a jump.
        let [last, sky, water] = self.clocks.get().unwrap_or([shown_ms, shown_ms, shown_ms]);
        let dt = (shown_ms - last).max(0.0);
        let sky = if self.calm { sky } else { sky + dt };
        let water = water + dt * if self.calm { WATER_CALM } else { 1.0 };
        self.clocks.set(Some([shown_ms, sky, water]));
        b.outdoor
            .set_clouds(band && self.band.is_some() && !page, (sky * SPIN) as f32);
        b.cloud = cloud_block(
            if self.held { 0.0 } else { sky },
            lit,
            self.shadows && !page,
        );
        b.outdoor.water_clock[0] = if self.flowing {
            (water / 1000.0) as f32
        } else {
            0.0
        };
        b.outdoor.water_clock[1] = if self.calm { 0.0 } else { 1.0 };
    }

    /// The band and the curtain into the main pass, after the dome (`lines`: the frame block in the lines layout, the
    /// dome's; `scene`: the scene's groups 0 to 2; `outdoor`: the band's picture). The draws made.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass,
        lines: &wgpu::BindGroup,
        scene: [&wgpu::BindGroup; 3],
        outdoor: Option<&wgpu::BindGroup>,
    ) -> u32 {
        let mut draws = 0;
        if let (Some(p), Some(o)) = (&self.band, outdoor) {
            pass.set_pipeline(p);
            for (i, g) in scene.into_iter().enumerate() {
                pass.set_bind_group(i as u32, g, &[]);
            }
            pass.set_bind_group(3, o, &[]);
            pass.draw(0..crate::units::CLOUD_VERTICES, 0..1);
            draws += 1;
        }
        if let (true, Some((p, vertices, indices, n))) = (self.curtain_on, &self.curtain) {
            pass.set_pipeline(p);
            pass.set_bind_group(0, lines, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*n, 0, 0..1);
            draws += 1;
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_scene::environment::lighting_at;
    use client_scene::look::LOOK;

    /// Goldens from the TS (`cd web && bun -e`, pc/cloudShadows.ts `cloudCover()`): the sum of its bytes, how many are
    /// over 0, and five texels that are.
    #[test]
    fn cloud_cover_is_todays() {
        let c = cloud_cover(COVER_SIZE);
        let sum: u64 = c.iter().map(|&v| u64::from(v)).sum();
        let some = c.iter().filter(|&&v| v > 0).count();
        assert_eq!((sum, some), (4_002_974, 26_186));
        for (k, v) in [
            (15838, 180),
            (23757, 5),
            (31676, 100),
            (47514, 183),
            (55433, 255),
        ] {
            assert_eq!(c[k], v, "texel {k}");
        }
    }

    /// The band's picture is the committed `clouds.png`'s, byte for byte.
    #[test]
    fn clouds_are_the_committed_picture() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/textures/sky/clouds.png"
        );
        let png = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
        let mut reader = png.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(
            (info.width as usize, info.height as usize),
            (CLOUDS_W, CLOUDS_H)
        );
        assert_eq!(info.color_type, png::ColorType::Rgba);
        let made = clouds_rgba();
        let off = made.iter().zip(&pixels).filter(|(a, b)| a != b).count();
        assert_eq!(off, 0, "bytes differing from the committed picture");
    }

    /// The shadows drift with the wind on the shown clock, tile within their span, fade out at night and are none
    /// without.
    #[test]
    fn cloud_block_drifts_and_fades() {
        let mut lit = Lighting::default();
        lighting_at(12.0 * 60.0, &LOOK, &mut lit);
        let a = cloud_block(0.0, &lit, true);
        assert_eq!(
            a[..3],
            [
                (-85.0 / SPAN) as f32,
                (20.0 / SPAN) as f32,
                (1.0 / SPAN) as f32
            ]
        );
        assert!(
            (f64::from(a[3]) - STRENGTH).abs() < 1e-6,
            "noon: whole {}",
            a[3]
        );
        let b = cloud_block(10_000.0, &lit, true);
        assert!((f64::from(b[0]) + (85.0 + 0.8 * 13.0) / SPAN).abs() < 1e-6);
        assert!((f64::from(b[1]) - (20.0 + 0.6 * 13.0) / SPAN).abs() < 1e-6);
        let far = cloud_block(1000.0 * 1000.0, &lit, true);
        assert!(far[0] > -1.0 && far[1] < 1.0, "kept within a span: {far:?}");
        assert_eq!(cloud_block(0.0, &lit, false)[3], 0.0);
        lighting_at(0.0, &LOOK, &mut lit);
        assert_eq!(cloud_block(0.0, &lit, true)[3], 0.0, "midnight");
    }

    /// Reduce motion: the band and the clouds' shadows stand, the water runs at a quarter, its second layer still.
    #[test]
    fn calm_holds_the_clouds_and_slows_the_water() {
        let mut lit = Lighting::default();
        lighting_at(12.0 * 60.0, &LOOK, &mut lit);
        let mut o = Outdoor::new(None);
        let mut b = FrameBlock::default();
        o.frame(&mut b, 1000.0, &lit, false, false);
        assert_eq!(b.cloud, cloud_block(1000.0, &lit, true));
        // Calm from here: the clouds hold where they were (no jump), the water runs on at a quarter.
        o.calm = true;
        o.frame(&mut b, 9000.0, &lit, false, false);
        assert_eq!(b.cloud, cloud_block(1000.0, &lit, true));
        assert_eq!(b.outdoor.water_clock[..2], [3.0, 0.0]);
        // Freed again: they go on from there.
        o.calm = false;
        o.frame(&mut b, 10000.0, &lit, false, false);
        assert_eq!(b.cloud, cloud_block(2000.0, &lit, true));
        assert_eq!(b.outdoor.water_clock[..2], [4.0, 1.0]);
    }
}
