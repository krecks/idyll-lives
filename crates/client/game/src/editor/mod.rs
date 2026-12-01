//! The town editor's logic (RUST-PLAN.md 8.3, G-13): step 2's and step 3's session, tools and Problems list
//! (`ui/townedit/*.ts`), New game's flow (`ui/newGame.ts`), Choose Home's homes (`ui/homes.ts`) and the report of New
//! game's state. No screen in it: the tools get the pointer as the town stage gives it and show what they mean through
//! the `TownEditor` they are given.

pub mod cards;
pub mod chosen;
pub mod ghosts;
mod glob;
pub mod idea_toasts;
pub mod layout_api;
pub mod lot_choice;
pub mod lot_tool;
pub mod pick;
pub mod problems;
pub mod remove_tool;
pub mod select_tool;
pub mod session;
pub mod state;
pub mod street_live;
pub mod street_tool;
pub mod tools;
pub mod village_tool;
pub mod words;
pub mod zone_tool;

#[cfg(test)]
mod tests;
