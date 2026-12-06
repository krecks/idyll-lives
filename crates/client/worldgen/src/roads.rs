//! `roads.ts` as one module: the four slices (`roads_basics`, `roads_shapes`, `roads_index`, `roads_query`) under the
//! TS's single name, so a user of the TS's `roads` writes `roads::x`.

pub use crate::roads_basics::*;
pub use crate::roads_index::*;
pub use crate::roads_query::*;
pub use crate::roads_shapes::*;

#[cfg(test)]
mod tests {
    #[test]
    fn facade_names_the_slices() {
        assert_eq!(super::MAIN_WIDTH, crate::roads_basics::MAIN_WIDTH);
    }
}
