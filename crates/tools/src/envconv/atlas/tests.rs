use super::*;

fn close(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

/// A cube of one colour.
fn plain(size: usize, c: [f32; 3]) -> Cube {
    Cube {
        size,
        faces: std::array::from_fn(|_| vec![c; size * size]),
    }
}

/// A lighting source of one colour at every level.
fn plain_source(c: [f32; 3]) -> Source {
    let mut levels = Vec::new();
    let mut n = SOURCE;
    while n >= 1 {
        levels.push(plain(n, c));
        n /= 2;
    }
    Source { levels }
}

// Goldens: PlayCanvas 2.23.3's own code, npm `playcanvas` (the functions cut out of its reproject-texture.js as they are):
//   const { random } = await import(process.cwd() + '/node_modules/playcanvas/build/playcanvas.dbg/src/core/math/random.js');
//   const { Vec3 } = await import(process.cwd() + '/node_modules/playcanvas/build/playcanvas.dbg/src/core/math/vec3.js');
//   const src = await Bun.file('node_modules/playcanvas/build/playcanvas.dbg/src/scene/graphics/reproject-texture.js').text();
//   const grab = (n) => { const i = src.indexOf(`const ${n} =`); return src.slice(i, src.indexOf('\n};\n', i) + 3); };
//   const f = new Function('random', 'Vec3', ['hemisphereSampleGGX', 'D_GGX', 'requiredSamplesGGX',
//     'getRequiredSamplesGGX', 'generateGGXSamples'].map(grab).join('\n') + '\nreturn generateGGXSamples;')(random, Vec3);
//   console.log([0,1,2,3,5,7,1000,123456].map((i) => random.radicalInverse(i)));
//   for (const [n, p] of [[1024, 512], [1024, 2], [1024, 1]]) { const s = f(n, p, 98304);
//     console.log(n, p, s.slice(0, 8), s.slice(400, 404), s.slice(4000, 4004)); }
#[test]
fn radical_inverse_matches_the_goldens() {
    let want = [
        (0, 0.0),
        (1, 0.5),
        (2, 0.25),
        (3, 0.75),
        (5, 0.625),
        (7, 0.875),
        (1000, 0.0927734375),
        (123456, 0.00890350341796875),
    ];
    for (i, v) in want {
        assert_eq!(radical_inverse(i), v, "{i}");
    }
}

#[test]
fn ggx_samples_match_the_goldens() {
    type Row = (u32, [[f64; 4]; 4]);
    let want: [Row; 3] = [
        (
            512,
            [
                [0.0, 0.0, 1.0, 0.19935617176868417],
                [
                    -0.002066113497451392,
                    2.530259281328991e-19,
                    0.99999786558523,
                    0.20076280716990577,
                ],
                [
                    0.012948204132719425,
                    0.01745863223293583,
                    0.9997637421762666,
                    0.34728212196335206,
                ],
                [
                    0.3344789000548965,
                    0.2205351116101399,
                    0.9162358484392377,
                    5.480066397547913,
                ],
            ],
        ),
        (
            2,
            [
                [0.0, 0.0, 1.0, 4.837057360687904],
                [
                    -0.0398273917484852,
                    4.877448782317011e-18,
                    0.9992065746713803,
                    4.837320696467501,
                ],
                [
                    0.2346027000646977,
                    0.3163251227197856,
                    0.9191844155873543,
                    4.863629671157212,
                ],
                [
                    0.8345414073187201,
                    0.5502460166429348,
                    0.02774816460729146,
                    5.1274827757319335,
                ],
            ],
        ),
        (
            1,
            [
                [0.0, 0.0, 1.0, 5.109221077434904],
                [
                    -0.062469474967654204,
                    7.650304256355342e-18,
                    0.998046875,
                    5.109221077434904,
                ],
                [
                    0.35366584294852405,
                    0.47686318674779243,
                    0.8046875,
                    5.109221077434904,
                ],
                // (Past its 513 samples that reflect above the surface: padding.)
                [0.0, 0.0, 0.0, 0.0],
            ],
        ),
    ];
    for (power, rows) in want {
        let s = ggx_samples(1024, power, 6 * SOURCE * SOURCE);
        assert_eq!(s.len(), 1024);
        for (row, at) in rows.iter().zip([0, 1, 100, 1000]) {
            let (l, mip) = s[at];
            // (As the GPU reads the packed table: within its 8-bit packing.)
            for c in 0..3 {
                assert!(
                    close(l[c], row[c], 1e-7),
                    "power {power} sample {at}: {l:?} {mip} vs {row:?}"
                );
            }
            assert!(
                close(mip, row[3], 1e-6),
                "power {power} sample {at}: mip {mip} vs {}",
                row[3]
            );
        }
    }
    let valid = ggx_samples(1024, 1, 6 * SOURCE * SOURCE)
        .iter()
        .filter(|(_, mip)| *mip > 0.0)
        .count();
    assert_eq!(valid, 513);
}

#[test]
fn rgbp_codec() {
    for c in [
        [0.0, 0.0, 0.0],
        [0.2, 0.5, 0.9],
        [3.0, 1.0, 0.1],
        [40.0, 20.0, 60.0],
    ] {
        let back = from_rgbp(to_rgbp(c));
        // (8 bits of the square root over the stored range; and `encodeRGBP` rounds its range up by up to 1/255 of
        // 7, so the largest channel above 1 loses up to that much, clipped, as the reference atlas does.)
        let max = c.iter().fold(1.0f64, |m, v| m.max(v.sqrt()));
        for i in 0..3 {
            assert!(
                close(
                    back[i].sqrt(),
                    c[i].sqrt(),
                    max * (0.5 + 7.0) / 255.0 + 1e-9
                ),
                "{c:?} -> {back:?}"
            );
        }
    }
    // Over 64 (8²): clamped, as the 8-bit target clamps.
    assert!(from_rgbp(to_rgbp([100.0, 0.0, 0.0]))[0] <= 64.0 + 1e-9);
    assert_eq!(to_rgbp([1.0, 1.0, 1.0]), [255, 255, 255, 255]);
}

#[test]
fn rectangles_are_the_reference_atlas_layout() {
    let (shiny, rough) = rects();
    let r = |x, y, w, h| Rect { x, y, w, h };
    assert_eq!(
        shiny,
        [
            r(0, 0, 512, 256),
            r(256, 256, 256, 128),
            r(384, 384, 128, 64),
            r(448, 448, 64, 32),
            r(480, 480, 32, 16),
            r(496, 496, 16, 8)
        ]
    );
    assert_eq!(
        rough,
        [
            r(0, 256, 256, 128),
            r(0, 384, 128, 64),
            r(0, 448, 64, 32),
            r(0, 480, 32, 16),
            r(0, 496, 16, 8),
            r(0, 504, 8, 4)
        ]
    );
    assert_eq!(
        (1..7).map(rough_power).collect::<Vec<_>>(),
        [512, 128, 32, 8, 2, 1]
    );
    // `envAtlasPS`'s `mapUv`: uv 0 and 1 are a texel inside the rectangle's edges.
    let a = r(0, 256, 256, 128);
    assert_eq!(a.uv(1, 257), (0.5 / 254.0, 0.5 / 126.0));
    assert_eq!(a.uv(254, 382), (253.5 / 254.0, 125.5 / 126.0));
}

#[test]
fn a_plain_sky_stays_plain() {
    let c = [0.3f32, 0.6, 1.2];
    let faces = plain(SOURCE, c);
    // The source's footprint mean.
    let t = source_texel(&faces, 2, 5, 77, SOURCE_GRID as f64);
    assert_eq!(t, c);
    let source = plain_source(c);
    let (shiny, rough) = rects();
    let samples = ggx_samples(1024, 8, 6 * SOURCE * SOURCE);
    for (rect, s) in [
        (shiny[0], None),
        (shiny[3], None),
        (rough[0], Some(&samples[..])),
        (rough[5], Some(&samples[..])),
    ] {
        for (px, py) in [
            (rect.x, rect.y),
            (rect.x + rect.w / 2, rect.y + rect.h / 3),
            (rect.x + rect.w - 1, rect.y + rect.h - 1),
        ] {
            let got = from_rgbp(texel(&source, rect, px, py, s));
            for i in 0..3 {
                // (The largest channel over 1 clipped by up to 7/255 of its root: `rgbp_codec`.)
                assert!(
                    close(got[i], c[i] as f64, 0.04),
                    "{rect:?} ({px}, {py}): {got:?}"
                );
            }
        }
    }
}

/// The atlas is in game space: the `.pcenv`'s cube direction `e` is game direction `(-e.x, e.y, -e.z)`.
#[test]
fn the_atlas_is_in_game_space() {
    // The cube's +x face bright: game -x.
    let mut faces = plain(SOURCE, [0.1, 0.1, 0.1]);
    faces.faces[0] = vec![[4.0, 2.0, 1.0]; SOURCE * SOURCE];
    let mut levels = vec![faces];
    while levels.last().map_or(0, |c| c.size) > 1 {
        let n = levels.last().unwrap().size / 2;
        let mut f = plain(n, [0.1, 0.1, 0.1]);
        f.faces[0] = vec![[4.0, 2.0, 1.0]; n * n];
        levels.push(f);
    }
    let source = Source { levels };
    let (shiny, rough) = rects();
    let samples = ggx_samples(1024, 512, 6 * SOURCE * SOURCE);
    // uv of game direction (-1, 0, 0): u 0.25 (`toSphericalUv`: atan2(x, z)), v 0.5; (1, 0, 0) at u 0.75.
    for (rect, s) in [
        (shiny[0], None),
        (shiny[1], None),
        (rough[0], Some(&samples[..])),
    ] {
        let px = |u: f64| rect.x + 1 + (u * (rect.w - 2) as f64) as usize;
        let py = rect.y + rect.h / 2;
        let west = from_rgbp(texel(&source, rect, px(0.25), py, s));
        let east = from_rgbp(texel(&source, rect, px(0.75), py, s));
        assert!(
            west[0] > 3.0 && east[0] < 0.2,
            "{rect:?}: west {west:?}, east {east:?}"
        );
    }
    assert!(close(uv_dir(0.25, 0.5)[0], -1.0, 1e-12));
    assert!(close(uv_dir(0.5, 0.0)[1], 1.0, 1e-12));
}

/// The committed sky file is the committed `.pcenv`'s atlas: its harmonics the same, and texels taken at random
/// across every level made again equal (the whole bake is `cargo envconv --atlas`).
#[test]
fn committed_sky_file_is_the_pcenv() {
    let pcenv = std::fs::read(super::super::pcenv_path()).expect("the .pcenv");
    let env = read_pcenv(&pcenv).unwrap();
    let (texels, sh) =
        read_sky(&std::fs::read(sky_path()).expect("the .sky (cargo envconv --atlas)")).unwrap();
    let want: Vec<f64> = env
        .sh
        .iter()
        .flatten()
        .map(|v| (v * 1e7).round() / 1e7)
        .collect();
    assert_eq!(sh, want);
    let source = lighting_source(&env.cube);
    let (shiny, rough) = rects();
    let tables: Vec<_> = (1..7)
        .map(|i| ggx_samples(REFLECTION_SAMPLES, rough_power(i), 6 * SOURCE * SOURCE))
        .collect();
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for (i, rect) in shiny.iter().chain(rough.iter()).enumerate() {
        let table = i.checked_sub(SHINY_LEVELS).map(|t| tables[t].as_slice());
        for _ in 0..6 {
            let (px, py) = (rect.x + next(rect.w), rect.y + next(rect.h));
            assert_eq!(
                texels[py * ATLAS + px],
                texel(&source, *rect, px, py, table),
                "{rect:?} ({px}, {py})"
            );
        }
    }
}

/// The atlas matches PlayCanvas 2.23.3's (goldens: texels of the atlas it made of the committed `.pcenv`
/// on the GPU, `tests/fixtures/envconv/pc-atlas-samples.txt`). The rough levels and the larger shiny ones agree
/// within a few per cent; the two smallest shiny levels (32 × 16 and 16 × 8, read only by far or tightly curved
/// mirror-like surfaces) take the source's mipmap by a footprint worked out on the CPU, not the GPU's own.
#[test]
fn the_atlas_matches_the_gpu_goldens() {
    let pcenv = std::fs::read(super::super::pcenv_path()).expect("the .pcenv");
    let env = read_pcenv(&pcenv).unwrap();
    let source = lighting_source(&env.cube);
    let (shiny, rough) = rects();
    let all: Vec<Rect> = shiny.into_iter().chain(rough).collect();
    let tables: Vec<_> = (1..7)
        .map(|i| ggx_samples(REFLECTION_SAMPLES, rough_power(i), 6 * SOURCE * SOURCE))
        .collect();
    let fixture = std::fs::read_to_string(
        crate::repo_root().join("crates/tools/tests/fixtures/envconv/pc-atlas-samples.txt"),
    )
    .expect("the fixture");
    let mut per_level = vec![(0.0f64, 0usize); all.len()];
    for line in fixture.lines().filter(|l| !l.starts_with('#')) {
        let v: Vec<usize> = line.split(' ').map(|x| x.parse().unwrap()).collect();
        let (i, px, py) = (v[0], v[1], v[2]);
        let pc = from_rgbp([v[3] as u8, v[4] as u8, v[5] as u8, v[6] as u8]);
        let table = i.checked_sub(SHINY_LEVELS).map(|t| tables[t].as_slice());
        let ours = from_rgbp(texel(&source, all[i], px, py, table));
        let rel =
            (0..3).map(|c| (ours[c] - pc[c]).abs()).sum::<f64>() / pc.iter().sum::<f64>().max(1e-3);
        per_level[i].0 += rel;
        per_level[i].1 += 1;
    }
    for (i, (sum, n)) in per_level.iter().enumerate() {
        let mean = sum / *n as f64;
        let line = if i == 4 {
            0.04
        } else if i == 5 {
            0.25
        } else {
            0.015
        };
        assert!(
            mean < line,
            "level {i} ({:?}): mean relative difference {mean:.4} (at most {line})",
            all[i]
        );
    }
}
