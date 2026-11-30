//! The town editor's logic (RUST-PLAN.md 8.3, G-13): step 2's and step 3's session, tools and Problems list
//! (`ui/townedit/*.ts`), New game's flow (`ui/newGame.ts`), Choose Home's homes (`ui/homes.ts`) and the report of New
//! game's state. No screen in it: the tools get the pointer as the town stage gives it and show what they mean through
//! the `TownEditor` they are given.

pub mod ghosts;
mod glob;
pub mod layout_api;
pub mod pick;
pub mod problems;
pub mod session;
pub mod street_live;
pub mod street_tool;
pub mod tools;
pub mod words;

#[cfg(test)]
mod tests;
