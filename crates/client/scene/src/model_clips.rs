//! Model clip poses: a port of web/src/render/shared/modelClips.ts (W0-070).
//!
//! A model's clips as the game plays them (not the engines' animation systems): each moving part's
//! pose sampled `CLIP_RATE` times a second when the file is read, and blended here between samples.
//! The poses are 16-float matrices in game space, in the row-vector layout of `math`: a vertex times the pose.

use client_base::noise::clamp;

/// One part's track of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipTrack {
    pub part: f64,
    pub poses: Vec<f32>,
    pub depth: f64,
}

/// A clip: `duration` in seconds.
///
/// Per part it moves (or carries: a part inside one it moves), `tracks` hold its pose in model space,
/// sampled `CLIP_RATE` times a second (16 floats each), and `depth`, how deep in the file's nodes the
/// outermost node it moves of that part's is (0: the root's children), so a part posed by several
/// clips at once takes the inner ones' poses first (`part_pose`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelClip {
    /// Seconds.
    pub duration: f64,
    pub tracks: Vec<ClipTrack>,
}

/// Samples per second of a clip's poses: twice the 30 a second the clips are keyed at (artkit), so a part turning
/// fast (a door swung open, 21° a key) shrinks at most 0.4 % between two samples blended (`clip_pose`), where it
/// shrank 1.7 % at 30.
pub const CLIP_RATE: f64 = 60.0;

/// Where `clip` puts `part` at `seconds` (clamped to the clip) into `out`, relative to rest: its
/// vertices at rest times `out` are where they are then. False (and `out` untouched) if the clip
/// doesn't move that part.
pub fn clip_pose(
    clip: &ModelClip,
    part: f64,
    seconds: f64,
    out: &mut [f32],
    offset: usize,
) -> bool {
    let Some(track) = clip.tracks.iter().find(|t| t.part == part) else {
        return false;
    };
    let last = (track.poses.len() / 16) as f64 - 1.0;
    let at = clamp(seconds * CLIP_RATE, 0.0, last);
    let i = at.floor().min((last - 1.0).max(0.0));
    let f = if last > 0.0 { at - i } else { 0.0 };
    let a = (i as usize) * 16;
    let b = ((i + 1.0).min(last) as usize) * 16;
    // Samples are close together: blending the matrices is as good as turning between them.
    for k in 0..16 {
        out[offset + k] =
            (track.poses[a + k] as f64 * (1.0 - f) + track.poses[b + k] as f64 * f) as f32;
    }
    true
}

/// A clip playing: at `time` seconds, of `kind` (`growth` for a crop's growth clip).
pub struct Playing<'a> {
    pub clip: &'a ModelClip,
    pub time: f64,
    pub kind: Option<&'a str>,
}

/// Where the clips playing (`playing`, each at its seconds) put `part` together, into `out` (as
/// `clip_pose`): one clip's pose as it is; several multiply, the clips that move the part itself
/// before those that move a part it is inside (a record spinning on an arm that swings up: the spin
/// and then the swing), so each clip of a nested part plays as if the others did too. On one node, a
/// crop's growth clip (`kind` `growth`) comes first and the others play on top of it, about the part's
/// rest origin: a veggie bed's plants sway as they stand at their stage, seedlings by their own small
/// height. False (`out` untouched) if none moves it.
pub fn part_pose(playing: &[Playing], part: f64, out: &mut [f32], offset: usize) -> bool {
    let mut found = 0;
    let mut first: Option<&Playing> = None;
    for p in playing {
        if !p.clip.tracks.iter().any(|t| t.part == part) {
            continue;
        }
        if found == 0 {
            first = Some(p);
        }
        found += 1;
    }
    if found <= 1 {
        return found == 1 && {
            let f = first.unwrap();
            clip_pose(f.clip, part, f.time, out, offset)
        };
    }
    // (depth, growth, pose)
    let mut posed: Vec<(f64, f64, [f32; 16])> = Vec::new();
    for p in playing {
        let Some(track) = p.clip.tracks.iter().find(|t| t.part == part) else {
            continue;
        };
        let mut pose = [0.0f32; 16];
        clip_pose(p.clip, part, p.time, &mut pose, 0);
        posed.push((
            track.depth,
            if p.kind == Some("growth") { 1.0 } else { 0.0 },
            pose,
        ));
    }
    // Deepest first, and on one node the growth stage first (row vectors: a vertex times the first, then the next).
    posed.sort_by(|a, b| {
        let d = (b.0 - a.0)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal);
        d.then(
            (b.1 - a.1)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let mut acc = posed[0].2;
    let mut tmp = [0.0f32; 16];
    for n in posed.iter().skip(1) {
        let m = &n.2;
        for i in 0..4 {
            for j in 0..4 {
                tmp[i * 4 + j] = (acc[i * 4] as f64 * m[j] as f64
                    + acc[i * 4 + 1] as f64 * m[4 + j] as f64
                    + acc[i * 4 + 2] as f64 * m[8 + j] as f64
                    + acc[i * 4 + 3] as f64 * m[12 + j] as f64)
                    as f32;
            }
        }
        acc = tmp;
    }
    out[offset..offset + 16].copy_from_slice(&acc);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident() -> Vec<f32> {
        let mut m = vec![0.0; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        m
    }
    fn moved(x: f32) -> Vec<f32> {
        let mut m = ident();
        m[12] = x;
        m
    }
    fn clip(part: f64, depth: f64, a: Vec<f32>, b: Vec<f32>) -> ModelClip {
        ModelClip {
            duration: 1.0,
            tracks: vec![ClipTrack {
                part,
                poses: [a, b].concat(),
                depth,
            }],
        }
    }

    #[test]
    fn blends_and_clamps() {
        let c = clip(3.0, 0.0, moved(0.0), moved(2.0));
        let mut out = [0.0f32; 16];
        assert!(clip_pose(&c, 3.0, 0.5 / CLIP_RATE, &mut out, 0));
        assert!((out[12] - 1.0).abs() < 1e-6);
        assert!(clip_pose(&c, 3.0, 9.0, &mut out, 0));
        assert_eq!(out[12], 2.0);
        assert!(!clip_pose(&c, 4.0, 0.0, &mut out, 0));
    }

    #[test]
    fn several_clips_multiply_deepest_first() {
        let deep = clip(1.0, 2.0, moved(1.0), moved(1.0));
        let shallow = clip(1.0, 0.0, moved(10.0), moved(10.0));
        let playing = [
            Playing {
                clip: &shallow,
                time: 0.0,
                kind: None,
            },
            Playing {
                clip: &deep,
                time: 0.0,
                kind: None,
            },
        ];
        let mut out = [0.0f32; 16];
        assert!(part_pose(&playing, 1.0, &mut out, 0));
        assert_eq!(out[12], 11.0);
        assert!(!part_pose(&playing, 2.0, &mut out, 0));
    }

    /// Bun goldens (`modelClips.ts` on the same samples): sin(k * 0.37 + s) * (1 + k % 5).
    const GOLDEN: &str = r#"{"a3@0":[0.8414709568023682,1.9598160982131958,2.957157611846924,3.43247127532959,3.071871280670166,0.2874779999256134,-0.15665405988693237,-1.3005926609039307,-2.9202334880828857,-4.638879299163818,-0.9999232292175293,-1.8734714984893799,-2.2402961254119873,-1.8228956460952759,-0.5150114893913269,0.263660192489624],"a3@0.01":[1.050153374671936,2.305166482925415,3.5378499031066895,4.326634883880615,1.741507887840271,0.8457710146903992,0.4430382251739502,-0.7245224714279175,-2.4870786666870117,-2.2963707447052,-1.516325831413269,-2.549360752105713,-3.138507127761841,-2.955805540084839,-0.4757930636405945,-0.010001739487051964],"a3@0.025":[0.9999788999557495,2.467905282974243,4.084380626678467,2.952639579772949,1.4106318950653076,1.8855435848236084,1.6285439729690552,0.5157563090324402,-1.1451077461242676,-0.8131214380264282,-2.0392537117004395,-3.3655271530151367,-4.368655204772949,-2.3214783668518066,-0.9624553322792053,-0.7615467309951782],"a3@0.04":[0.343311607837677,1.993811011314392,2.7884857654571533,1.2713935375213623,2.3605356216430664,3.1031856536865234,3.143437147140503,1.0624395608901978,0.15912646055221558,-0.6533552408218384,-2.0537269115448,-3.726412534713745,-3.374081611633301,-1.3591009378433228,-2.0004191398620605,-1.9712114334106445],"a3@1":[-0.35774505138397217,1.3839119672775269,0.605539858341217,1.7046806812286377,2.9513416290283203,3.9282827377319336,4.237210750579834,0.5981163382530212,0.5356764197349548,-0.29607152938842773,-1.8074477910995483,-3.7193799018859863,-0.9352099299430847,-1.9999351501464844,-2.7881529331207275,-2.9320528507232666],"a5":[0.9092974066734314,1.3945554494857788,1.172654390335083,0.12634959816932678,-1.659925937652588,-0.6506251096725464,-1.7624120712280273,-2.9775593280792236,-3.878002882003784,-4.076321125030518,-0.5506855249404907,-0.42314833402633667,0.46851834654808044,2.011129856109619,3.906714677810669,0.9541522860527039],"part":[8.163844108581543,-27.287654876708984,-48.81767654418945,-27.61199951171875,-23.118247985839844,-41.49131774902344,-52.795345306396484,-40.5294075012207,-48.58574295043945,-13.611011505126953,11.424291610717773,-9.45986557006836,32.07843780517578,13.19295597076416,2.024003505706787,9.311944961547852]}"#;

    fn poses(n: usize, s: f64) -> Vec<f32> {
        (0..n * 16)
            .map(|k| (libm::sin(k as f64 * 0.37 + s) * (1 + k % 5) as f64) as f32)
            .collect()
    }

    #[test]
    fn the_same_poses_as_the_ts() {
        let g: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
        let want = |key: &str| -> Vec<f32> {
            g[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap() as f32)
                .collect()
        };
        let track = |part, poses, depth| ClipTrack { part, poses, depth };
        let a = ModelClip {
            duration: 1.0,
            tracks: vec![
                track(3.0, poses(4, 1.0), 0.0),
                track(5.0, poses(1, 2.0), 1.0),
            ],
        };
        let b = ModelClip {
            duration: 1.0,
            tracks: vec![track(3.0, poses(3, 3.0), 2.0)],
        };
        let c = ModelClip {
            duration: 1.0,
            tracks: vec![track(3.0, poses(2, 4.0), 0.0)],
        };
        let mut out = [0.0f32; 16];
        for (t, key) in [
            (0.0, "a3@0"),
            (0.01, "a3@0.01"),
            (0.025, "a3@0.025"),
            (0.04, "a3@0.04"),
            (1.0, "a3@1"),
        ] {
            assert!(clip_pose(&a, 3.0, t, &mut out, 0));
            assert_eq!(out.to_vec(), want(key), "{key}");
        }
        assert!(clip_pose(&a, 5.0, 0.3, &mut out, 0));
        assert_eq!(out.to_vec(), want("a5"));
        let playing = [
            Playing {
                clip: &a,
                time: 0.02,
                kind: None,
            },
            Playing {
                clip: &b,
                time: 0.013,
                kind: None,
            },
            Playing {
                clip: &c,
                time: 0.007,
                kind: Some("growth"),
            },
        ];
        assert!(part_pose(&playing, 3.0, &mut out, 0));
        assert_eq!(out.to_vec(), want("part"));
    }
}
