//! `parts::numbered`: the packs' scripts' `_name`, one count a thread.

use artkit::parts::{numbered, numbered_from};
use artkit::scene;

#[test]
fn parts_are_numbered_in_one_count() {
    assert_eq!(
        [numbered("pot"), numbered("leaf"), numbered("pot")],
        ["pot1", "leaf2", "pot3"]
    );
    // the scene is not what counts
    scene::reset();
    assert_eq!(numbered("pot"), "pot4");
    // a model whose count ran on from the models before it in the script
    numbered_from(23);
    assert_eq!(numbered("door"), "door24");
    // each thread its own count: a model is built on one
    let other = std::thread::spawn(|| numbered("pot")).join().unwrap();
    assert_eq!(other, "pot1");
}
