//! The things residents carry and cook with: the models of content `items` (`item.*`: a bag of shopping, a
//! prep bowl, a pot of stew, plates of food, dirty plates and pans, the food bought in town), the props drawn on a
//! station's top while a resident cooks there (`tool.*`: the chopping board, food on the grill) and the props
//! in a resident's hands while they use a thing (`tool.*`: a book, a cup, cutlery, a phone, a cue;
//! `characters::actions::PROPS`). Notes: NOTES.md.
//!
//! Each is drawn as the old part was (`characters::props` `write_carried`, `write_tool`; scene `items`): its origin at
//! the middle of its base, front +Z in the game, lifted onto the palms, the top it stands on or the station.
//! So each is built where the game places it, in the game's axes (`F`), and stood on the floor
//! without moving it sideways (`done`); the few that stand off their middle (the grill food, the bag)
//! take their measured `centre`.
//!
//! Small and seen several at once: one draw call each (every finish a plain one), two for the wooden boards
//! (the chopping board, the tasting board, the pizza's board: `wood`); at most 750 triangles (half the
//! budget of a thing under 35 cm; a plate, its rim rolled round, up to about 1,050), 2,000 for the few 35-40 cm
//! across (the pot, the boards, trays and platters). Turned things are `lathe`s (fluted, lobed or bent where the thing is); crusts, rims, handles,
//! straws and piped icing are sweeps; boards, leaves, cutlery and smears are outlines extruded.

use artkit::family::{Build, Family, Model};

#[macro_use]
pub(crate) mod common;
mod dishes;
mod hand;
mod plates;
mod quick;
mod tools;
mod town;

use common::M;

/// One of the family's models (`item.<id>`): carried or held, never on the floor (`ground` off). A tiny one takes
/// a `tolerance` of its own: a thing a centimetre across measures to the millimetre, not the 2 %.
fn i(id: &'static str, build: Build, size: (f64, f64, f64)) -> Model {
    Model::new(id, build, size).ground(false)
}

/// A prop the game draws by code (`tool.<id>`): in a resident's hands or on a station.
macro_rules! tool {
    ($id:literal, $build:expr, $size:expr) => {
        i($id, $build, $size).key(concat!("tool.", $id)).code()
    };
}

/// The family.
pub fn family() -> Family {
    use dishes::*;
    use hand::*;
    use plates::*;
    use quick::*;
    use tools::*;
    use town::*;
    Family::new(
        "held",
        M.palette(),
        vec![
            i("ingredients", ingredients, (0.2, 0.336, 0.14)),
            i("prepBowl", prep_bowl, (0.324, 0.138, 0.319)),
            i("mealPot", meal_pot, (0.39, 0.154, 0.266)),
            i("potDirty", pot_dirty, (0.39, 0.15, 0.266)),
            i("tastingBoard", tasting_board, (0.4, 0.075, 0.24)),
            i("grillPlatter", grill_platter, (0.4, 0.057, 0.28)),
            i("platterDirty", platter_dirty, (0.4, 0.034, 0.28)),
            i("pizza", pizza, (0.4, 0.052, 0.4)),
            i("bakingTray", baking_tray, (0.38, 0.025, 0.28)),
            i("trayDirty", tray_dirty, (0.38, 0.025, 0.28)),
            i("pieDish", pie_dish, (0.26, 0.064, 0.26)),
            i("mealPlate", meal_plate, (0.288, 0.061, 0.288)),
            i("pizzaSlice", pizza_slice, (0.288, 0.031, 0.288)),
            i("treatPlate", treat_plate, (0.288, 0.073, 0.288)),
            i("pieSlice", pie_slice, (0.288, 0.059, 0.288)),
            i("cakeSlice", cake_slice, (0.288, 0.114, 0.285)),
            i("sandwich", sandwich, (0.288, 0.064, 0.288)),
            i("plateDirty", plate_dirty, (0.288, 0.017, 0.288)),
            i("bbqPlate", bbq_plate, (0.288, 0.052, 0.288)),
            i("tastingPlate", tasting_plate, (0.288, 0.045, 0.288)),
            i("freshPlate", fresh_plate, (0.288, 0.051, 0.288)),
            // (Two or more dirty plates carried at once: content `plateDirty` `stackAs`.)
            i("plateStackDirty", plate_stack_dirty, (0.299, 0.036, 0.304)).centre(0.0015, -0.0039),
            i("iceCream", ice_cream, (0.123, 0.091, 0.123)),
            i("bowlDirty", bowl_dirty, (0.156, 0.085, 0.123)).centre(0.0164, 0.0),
            i("toast", toast, (0.288, 0.027, 0.288)),
            i("smoothie", smoothie, (0.08, 0.196, 0.08)),
            i("noodles", noodles, (0.1, 0.159, 0.1)),
            i("takeout", takeout, (0.192, 0.177, 0.19)).centre(0.001, -0.025),
            i("boardDirty", board_dirty, (0.4, 0.04, 0.24)),
            i("pizzaBoardDirty", pizza_board_dirty, (0.4, 0.038, 0.4)),
            i("pieDishDirty", pie_dish_dirty, (0.26, 0.047, 0.26)),
            i("cakeStandDirty", cake_stand_dirty, (0.28, 0.114, 0.28)),
            i("board", board, (0.34, 0.055, 0.24)).key("tool.board"),
            i("grillFood", grill_food, (0.285, 0.031, 0.106)).key("tool.grillFood").centre(-0.0125, -0.0041),
            tool!("mixingBowl", mixing_bowl, (0.26, 0.157, 0.349)).centre(0.0, 0.0447),
            // props in hand (`characters::actions::PROPS`)
            tool!("mug", mug, (0.11, 0.095, 0.081)).centre(0.0142, 0.0),
            tool!("glass", glass, (0.071, 0.111, 0.07)),
            tool!("wineGlass", wine_glass, (0.083, 0.19, 0.082)),
            tool!("can", can, (0.066, 0.12, 0.065)),
            tool!("fork", fork, (0.026, 0.003, 0.2)).centre(0.0, 0.023).tolerance(0.1),
            tool!("spoon", spoon, (0.032, 0.011, 0.167)).centre(0.0, 0.0235),
            tool!("paddle", paddle, (0.015, 0.0018, 0.095)).centre(0.0, 0.0175).tolerance(0.1),
            tool!("chopsticks", chopsticks, (0.026, 0.007, 0.23)).centre(0.0, 0.055),
            tool!("phone", phone, (0.072, 0.0099, 0.148)),
            tool!("book", book, (0.304, 0.032, 0.224)),
            tool!("coin", fountain_coin, (0.023, 0.0022, 0.023)),
            tool!("seedBag", seed_bag, (0.084, 0.119, 0.056)),
            tool!("dart", dart, (0.024, 0.028, 0.154)).centre(-0.0038, -0.013),
            tool!("cue", cue, (0.028, 0.028, 1.472)).centre(0.0, 0.736),
            tool!("bat", bat, (0.15, 0.029, 0.249)).centre(0.0, 0.0765),
            tool!("shaker", shaker, (0.084, 0.22, 0.084)),
            tool!("wateringCan", watering_can, (0.152, 0.273, 0.351)).centre(0.0, 0.1012),
            tool!("iron", steam_iron, (0.11, 0.153, 0.259)).centre(0.0, 0.0293),
            tool!("secateurs", secateurs, (0.048, 0.016, 0.175)).centre(0.0, 0.0105),
            tool!("paintbrush", paintbrush, (0.0096, 0.0096, 0.254)).centre(0.0, -0.043),
            tool!("chalk", chalk, (0.01, 0.01, 0.084)),
            tool!("babyBottle", baby_bottle, (0.059, 0.171, 0.058)),
            tool!("postcard", postcard, (0.148, 0.0012, 0.105)).centre(0.0, 0.0525),
            tool!("receiver", receiver, (0.052, 0.066, 0.212)),
            tool!("pen", pen, (0.009, 0.010, 0.14)).centre(0.0, -0.0349).tolerance(0.1),
            tool!("pencil", pencil, (0.008, 0.007, 0.17)).centre(0.0, -0.05).tolerance(0.1),
            tool!("marker", marker, (0.019, 0.018, 0.155)).centre(0.0, -0.0425).tolerance(0.1),
            tool!("basketball", basketball, (0.252, 0.251, 0.252)),
            // bites eaten by hand at the table (`characters::actions::BITES`)
            tool!("biteSandwich", bite_sandwich, (0.126, 0.055, 0.113)).centre(0.019, 0.0468).tolerance(0.05),
            tool!("biteToast", bite_toast, (0.11, 0.018, 0.1)).centre(0.0183, 0.0467).tolerance(0.05),
            tool!("bitePizza", bite_pizza, (0.109, 0.022, 0.151)).centre(0.0, 0.0443).tolerance(0.05),
            tool!("biteCookie", bite_cookie, (0.076, 0.017, 0.073)).centre(0.0, 0.03).tolerance(0.05),
            tool!("biteBurger", bite_burger, (0.102, 0.077, 0.104)).centre(-0.0013, 0.0353).tolerance(0.05),
            tool!("biteHotDog", bite_hot_dog, (0.061, 0.045, 0.19)).centre(0.0, 0.065).tolerance(0.05),
            tool!("biteCracker", bite_cracker, (0.047, 0.012, 0.047)).centre(0.0, 0.02).tolerance(0.05),
            tool!("biteCroissant", bite_croissant, (0.1, 0.03, 0.06)).centre(0.0, 0.0394).tolerance(0.05),
            tool!("biteCrisps", bite_crisps, (0.048, 0.018, 0.044)).centre(0.0011, 0.0249).tolerance(0.05),
            // cooking in hand (`characters::actions::ACTIONS` `chop`, `stir`, `flip`, `mix`)
            tool!("knife", knife, (0.044, 0.017, 0.282)).centre(-0.01, 0.091).tolerance(0.05),
            tool!("woodenSpoon", wooden_spoon, (0.038, 0.015, 0.313)).centre(0.0, 0.0565).tolerance(0.05),
            tool!("spatula", spatula, (0.08, 0.035, 0.275)).centre(0.0, 0.0675).tolerance(0.05),
            tool!("whisk", whisk, (0.061, 0.061, 0.331)).centre(0.0, 0.0955).tolerance(0.05),
            // the food from town (review M-held-03)
            i("iceCreamCup", ice_cream_cup, (0.093, 0.111, 0.092)),
            i("hotDog", hot_dog, (0.2, 0.05, 0.09)),
            i("crisps", crisps, (0.132, 0.049, 0.223)).centre(0.0, 0.0093),
            i("apple", apple, (0.074, 0.081, 0.073)),
            i("pastryBag", pastry_bag, (0.128, 0.198, 0.072)),
            i("cutFlowers", cut_flowers, (0.134, 0.370, 0.070)).centre(0.0, 0.0387),
            i("daisyChain", daisy_chain, (0.159, 0.014, 0.159)),
            // a parcel to carry in and set up (sim-core setup.rs)
            i("parcel", parcel, (0.42, 0.302, 0.343)),
        ],
        "The things residents carry and cook with (crates/art/things/src/held, built by cargo art): the models of \
         content `items`, the props drawn on a station while cooking and those in the hands while a thing is used. \
         Listed in the base manifest's packs. The materials map onto the game's finishes, so each costs one draw \
         call (the wooden boards two).",
    )
    .prefix("item")
}
