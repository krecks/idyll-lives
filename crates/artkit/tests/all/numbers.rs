//! The kernel's random numbers: a NaN seeds nothing.

use artkit::rand::Random;

#[test]
#[should_panic(expected = "hash(nan)")]
fn a_nan_seeds_nothing() {
    Random::from_float(f64::NAN);
}
