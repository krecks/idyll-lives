//! The Planner and Build mode's screens as the session drives them.

use super::*;

/// The planner over the game: the player's household's residents who plan their days (no
/// babies), the household's routines, what is worn out at home.
pub(super) fn planner_view(
    b: &mut client_ui::kit::Build,
    planner: &mut Planner,
    session: &client_game::session::Session,
    clock24h: bool,
    missing: &mut Vec<String>,
    portrait: &dyn Fn(f64) -> Option<[f32; 4]>,
) {
    let g = &session.game;
    let content = session.content();
    let baby = |stage: &Option<Option<String>>| {
        let stage = stage.as_ref().and_then(|s| s.as_deref());
        content
            .life_stages
            .iter()
            .any(|st| Some(st.id.as_str()) == stage && st.baby == Some(true))
    };
    let sims: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| {
            g.people
                .households
                .get(s.household as usize)
                .is_some_and(|h| h.player)
                && !baby(&s.stage)
        })
        .map(|s| (**s).clone())
        .collect();
    let broken: Vec<_> = g
        .place
        .home_area
        .as_ref()
        .map(|home| {
            g.place
                .objects
                .iter()
                .filter(|o| {
                    o.wear.unwrap_or(0.0) >= 1.0
                        && o.x >= home.x
                        && o.z >= home.z
                        && o.x < home.x + home.w
                        && o.z < home.z + home.d
                })
                .map(|o| planner::Broken {
                    id: o.id,
                    def: o.def.clone(),
                    repair_cost: o.repair_cost,
                })
                .collect()
        })
        .unwrap_or_default();
    // (Its icons, asked for as they are first needed: the activities', the goals', the wishes'.)
    let plans = sims.iter().filter_map(|s| s.plan.as_ref());
    let icons = content
        .activities
        .iter()
        .map(|a| a.icon.clone())
        .chain(
            plans
                .clone()
                .flat_map(|p| p.goals.iter().chain(&p.suggestions))
                .map(|g| g.icon.clone()),
        )
        .chain(
            plans
                .clone()
                .flat_map(|p| &p.home_wishes)
                .map(|w| planner::describe_home_wish(content, w).icon),
        )
        .chain(plans.filter_map(|p| content.object(&p.purchase.as_ref()?.object)?.icon.clone()));
    missing.extend(icons.filter(|i| !i.is_empty() && b.ui.drawings.named(i).is_none()));
    planner.view(
        b,
        &planner::Data {
            content,
            sims: &sims,
            household: &g.people.household_routines,
            day: g.clock.day,
            clock24h,
            creative: g.place.creative,
            broken: &broken,
            portrait,
        },
    );
}

/// What the planner asked, done on the game.
pub(super) fn planner_do(session: &mut client_game::session::Session, cmd: planner::Cmd) {
    use client_game::state::{BuildTab, BuyFilter, GameControls};
    use planner::Cmd;
    match cmd {
        Cmd::SetRoutines(who, list) => session.set_routines(who, list),
        Cmd::SkipHousehold { sim, routine, skip } => {
            session.skip_household_routine(sim, routine, skip)
        }
        Cmd::AddGoal(sim, goal) => session.add_goal(sim, goal),
        Cmd::RemoveGoal(sim, at) => session.remove_goal(sim, at as f64),
        Cmd::MoveGoal(sim, from, to) => session.move_goal(sim, from as f64, to as f64),
        Cmd::AcceptSuggestion(sim, at) => session.accept_suggestion(sim, at as f64),
        Cmd::DismissSuggestion(sim, at) => session.dismiss_suggestion(sim, at as f64),
        Cmd::AcceptPurchase(sim) => session.accept_purchase(sim),
        Cmd::DeclinePurchase(sim) => session.decline_purchase(sim),
        Cmd::OpenCatalog {
            label,
            activity,
            defs,
        } => {
            let (activity, skill) = match activity {
                Some((activity, skill)) => (Some(activity), Some(skill)),
                None => (None, None),
            };
            session.open_catalog(BuyFilter {
                label,
                activity,
                skill,
                defs: (!defs.is_empty()).then(|| defs.into_iter().collect()),
            });
        }
        Cmd::Build => {
            session.game.live.planner_open = false;
            session.set_build_tab(BuildTab::Build);
        }
        Cmd::Repair(id) => session.repair(id),
        Cmd::Close => session.game.live.planner_open = false,
    }
}

/// The blueprints kept in this browser, as Build mode's screens list them.
pub(super) fn blueprints_of(prefs: &client_game::persist::Prefs) -> Vec<build_screens::Blueprint> {
    prefs
        .blueprints()
        .into_iter()
        .map(|b| build_screens::Blueprint {
            date: short_date(&b.date),
            id: b.id,
            name: b.name,
            w: b.w,
            d: b.d,
            walls: b.walls,
            things: b.things,
        })
        .collect()
}
