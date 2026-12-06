//! What the interface asks of a running game: `ui/services.ts`'s `GameControls` as a trait (RUST-PLAN.md 4.3,
//! G-10). The session implements it (`client_game::session`); a screen is handed `&mut dyn GameControls` beside
//! the state it reads (`game_state::Game`).
//!
//! What the TS answered with a Promise is asked here and answered in the state: a debug report and the game's
//! state as text land in `Debug::answer`, a chat's reply in `Live::talk_reply`, a saved blueprint in a toast.

use crate::game_state::{BuildTab, BuildTool, BuyFilter, GameMode, PorchMode};
use client_base::household_types::HouseholdDraft;
use client_base::protocol_build::{EdgeEdit, FacePaint, PartColors};
use client_base::protocol_command::ItemAction;
use client_base::protocol_ui::{GoalIn, Lifespan, RoutineIn, SocialEvent};
use client_base::render_types::WallMode;

pub trait GameControls {
    fn set_speed(&mut self, speed: f64);
    fn toggle_pause(&mut self);
    /// Picks who acts on orders (a member of the player's household).
    fn select_sim(&mut self, id: f64);
    /// Opens a resident's panel (anyone; None closes it).
    fn inspect(&mut self, id: Option<f64>);
    /// The camera follows a resident, also to other lots (None: it stays where it is).
    fn follow(&mut self, id: Option<f64>);
    /// Walk mode: walk as resident `id` (of the player's household), seen from their eyes.
    fn enter_walk(&mut self, id: f64);
    fn exit_walk(&mut self);
    /// Walk mode's chat with resident `id` (None closes it).
    fn open_talk(&mut self, id: Option<f64>);
    /// Asks what the resident in the chat answers to `words` (`before`: the talk so far).
    fn answer(&mut self, words: &str, before: &str);
    /// Frames the whole house.
    fn frame_house(&mut self);
    /// Opens or closes the journal (the story so far).
    fn toggle_journal(&mut self);
    /// How fast residents age in this game.
    fn set_lifespan(&mut self, lifespan: Lifespan);
    /// Adopts a baby (or a child) into the player's household.
    fn adopt(&mut self, child: bool);
    /// Whether the player's residents move in with partners and out of home on their own.
    fn set_player_moves(&mut self, enabled: bool);
    /// Shows the people of a story event, if they're at home.
    fn show_event(&mut self, event: &SocialEvent);
    /// Opens the planner: None on the one looked at, `Some(None)` on the household's template, else on a resident.
    fn open_planner(&mut self, who: Option<Option<f64>>);
    /// A resident's own routine (None: the household's template).
    fn set_routines(&mut self, sim: Option<f64>, routines: Vec<RoutineIn>);
    fn skip_household_routine(&mut self, sim: f64, routine: f64, skip: bool);
    fn add_goal(&mut self, sim: f64, goal: GoalIn);
    fn remove_goal(&mut self, sim: f64, index: f64);
    /// Moves a goal to place `to` on the list (higher up steers more).
    fn move_goal(&mut self, sim: f64, index: f64, to: f64);
    fn accept_suggestion(&mut self, sim: f64, index: f64);
    fn dismiss_suggestion(&mut self, sim: f64, index: f64);
    /// Yes to what the resident asked to buy: it's bought and placed at home.
    fn accept_purchase(&mut self, sim: f64);
    fn decline_purchase(&mut self, sim: f64);
    /// Build mode's catalog with only items that fit (a wish, a goal).
    fn open_catalog(&mut self, filter: BuyFilter);
    /// Take level `level` (grade) of career `career` (catalog index).
    fn join_career(&mut self, career: f64, level: f64);
    fn quit_career(&mut self);
    /// Send the selected Sim to another plot.
    fn visit(&mut self, plot: f64);
    fn go_home(&mut self);
    /// The camera goes to look at a world point (the town map's "look here").
    fn look_at(&mut self, x: f64, z: f64);
    /// Shows another household's lot (or a public one) open until the camera settles elsewhere; None closes it up.
    fn look_inside(&mut self, plot: Option<f64>);
    /// The selected Sim starts social interaction `social` with `target`.
    fn socialize(&mut self, target: f64, social: f64);
    /// The selected Sim uses their phone: `action` (content `phone.actions` index), with `contact` or on their own.
    fn phone(&mut self, action: f64, contact: Option<f64>);
    fn use_object(&mut self, object_id: f64, interaction: f64);
    /// The selected Sim eats a serving of food (an item) or clears it away to the sink.
    fn use_item(&mut self, item_id: f64, action: ItemAction);
    /// Resident `sim` walks to a spot on the floor or the ground (the floor's "Walk here").
    fn walk_to(&mut self, sim: f64, x: f64, z: f64);
    /// Switches a lamp on if it's off, off if it's on (at once: nobody walks over).
    fn switch_lamp(&mut self, object_id: f64);
    /// Draws curtains shut if they're open, opens them if they're drawn.
    fn draw_curtains(&mut self, object_id: f64);
    fn cancel_action(&mut self, index: f64);
    fn set_wall_mode(&mut self, mode: WallMode);
    fn close_menu(&mut self);
    fn open_pause_menu(&mut self);
    /// Live, Build or Create (only while nobody lives in the home); Build and Create pause the game.
    fn set_mode(&mut self, mode: GameMode);
    /// Build mode on a tab: Furnish (the catalog), Build (the last tool), Home or Land.
    fn set_build_tab(&mut self, tab: BuildTab);
    /// Build mode: start placing a new object from the catalog.
    fn start_placing(&mut self, def: &str);
    /// Build mode: pick up an owned object to move it.
    fn start_moving(&mut self, object_id: f64);
    /// Build mode: gives a resized object back its kind's size and height.
    fn reset_size(&mut self, object_id: f64);
    /// Turns what's in hand (or picked) by a quarter; `fine`: by 15°, for things that turn freely.
    fn rotate_placing(&mut self, fine: bool);
    fn cancel_placing(&mut self);
    fn sell(&mut self, object_id: f64);
    /// Pays for a quick fix of something worn or broken at home (free in Creative).
    fn repair(&mut self, object_id: f64);
    /// Build mode: takes back the last edit (Ctrl/⌘+Z).
    fn undo(&mut self);
    /// Build mode: makes the last undone edit again (Ctrl/⌘+Shift+Z, Ctrl+Y).
    fn redo(&mut self);
    /// Build mode's Land tab: the land put back as it was before it was shaped here.
    fn land_reset(&mut self);
    /// Gives something at home its parts' colours, all at once (None: as made).
    fn recolor(&mut self, object_id: f64, colors: Option<&PartColors>);
    /// Gives the new purchase in hand its parts' colours (None: as made).
    fn color_placing(&mut self, colors: Option<PartColors>);
    fn upgrade(&mut self, object_id: f64);
    /// Build mode: arms (or disarms) the eyedropper: the next click picks up a look (E).
    fn toggle_eyedropper(&mut self);
    /// Which storey is in view (0: the ground, -1: the basement).
    fn set_storey(&mut self, storey: f64);
    /// Build mode's Garage tool: a garage at the end of the home's driveway (where one fits).
    fn build_garage_at_drive(&mut self);
    fn sell_garage(&mut self);
    /// Build mode's Porch tool: takes down the porch or the piece under the pointer (Delete).
    fn remove_porch_here(&mut self);
    /// Build mode's Porch tool: what a click builds, and a piece's size (tiles across and deep).
    fn set_porch_mode(&mut self, mode: PorchMode, size: Option<[f64; 2]>);
    /// Build mode: the roof over the home (a roof style and colour).
    fn set_roof(&mut self, style: f64, color: f64);
    /// Build mode: keeps the home as a blueprint (in this browser) under `name`.
    fn save_blueprint(&mut self, name: &str);
    /// Build mode: builds a saved blueprint on the home's empty lot.
    fn build_blueprint(&mut self, id: &str);
    /// Build mode: pick a tool; switches to Build mode's Build tab.
    fn set_build_tool(&mut self, tool: BuildTool);
    /// Build mode's Stairs tool: which staircase it builds, swapping the one in hand.
    fn pick_stair(&mut self, index: f64);
    fn build(&mut self, edits: Vec<EdgeEdit>);
    /// Build mode: cover wall faces (paint, wallpaper, brick...).
    fn paint(&mut self, faces: Vec<FacePaint>);
    /// Create mode: a family moves into the home; Live mode shows them arrive.
    fn move_in(&mut self, household: &HouseholdDraft);
    /// Saves a debug report (screenshot, game state, log).
    fn debug_report(&mut self, note: &str);
    /// Asks for the simulation's whole state now (its save data).
    fn current_state(&mut self);
}
