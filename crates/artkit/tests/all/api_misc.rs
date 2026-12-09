//! The calls by name that no other test makes.

use artkit::materials::Mat;
use artkit::math::Axis;
use artkit::motion::{self, Path};
use artkit::scene::{self, Obj};
use artkit::{cube, join, rock, settle, squash, stages, wobble};

const BODY: Mat = Mat::new("body", "#F3F3F1", "gloss");

#[test]
fn the_calls_by_name_are_the_functions_with_their_options() {
    // join! and settle!
    scene::reset();
    let lid = [cube!(
        "lid",
        (0.4, 0.3, 0.02),
        at = (0, 0, 0.5),
        material = BODY,
        bevel = 0
    )];
    let base = [cube!(
        "base",
        (0.4, 0.3, 0.5),
        at = (0, 0, 0.25),
        material = BODY,
        bevel = 0
    )];
    let lid = join!(&lid, "lid", origin = (0, 0.15, 0.5));
    let base = join!(&base, "base");
    assert_eq!(lid.location().array(), [0.0, 0.15, 0.5]);
    let all = settle!(centre = false);
    assert_eq!(all, [lid, base]);
    let some = settle!(&[lid], centre = false, floor = false);
    assert_eq!(some, [lid]);
    assert_eq!(lid.location().z, 0.5);
    // the clips: each call by name keys what the function keys (stages: the three scales and the height)
    squash!(
        base,
        "sink",
        (1, 1, 0.7),
        seconds = 0.5,
        back = true,
        split = 0.3
    );
    rock!(lid, "rock", 4, seconds = 2.0, axis = Axis::Y);
    wobble!(lid, "wobble", 6, seconds = 1.0, swings = 2, delay = 0.2);
    stages!(
        base,
        "grow",
        picked = 1,
        growing = 0.6,
        planted = (1, 1, 0.25),
        sink = (0.0, 0.1, 0.2)
    );
    motion::peak(lid, "rock", motion::last_frame(1.5));
    let clips = |o: Obj| -> Vec<(String, usize)> {
        o.read(|p| {
            p.tracks
                .iter()
                .map(|t| (t.name.clone(), t.channels.len()))
                .collect()
        })
    };
    assert_eq!(
        clips(base),
        [("sink".to_string(), 1), ("grow".to_string(), 4)]
    );
    assert_eq!(
        clips(lid),
        [("rock".to_string(), 1), ("wobble".to_string(), 1)]
    );
    lid.read(|p| {
        assert_eq!(p.tracks[0].peak, Some(46));
        assert_eq!(p.tracks[0].channels[0].path, Path::Rotation);
    });
}
