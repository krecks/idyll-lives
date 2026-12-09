//! What the end-to-end checks share (`voices`, `site`, `persist`, `land`): a line a check, a fail counted, pictures
//! to the output folder, the game's screens waited for.

use crate::browser::{self, Res, eval};
use chromiumoxide::page::Page;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The main menu up, the boot and loading screens gone.
pub const MENU: &str = "!!document.querySelector('.menu') && !!document.querySelector('.backdrop') && !document.querySelector('#boot') && !document.querySelector('.loading')";
/// The game up, its loading screen gone.
pub const IN_GAME: &str =
    "!!document.querySelector('.hud-root') && !document.querySelector('.loading')";

/// The main menu up and still: its card slides in, and the mirror's buttons (what a click is aimed by) follow it.
pub async fn menu(page: &Page) -> Res<()> {
    browser::wait(page, MENU, 180_000, 100).await?;
    browser::sleep(2000).await;
    Ok(())
}

/// The checks so far: each printed as it is made (`ok  ` or `FAIL`, what was got when it failed).
pub struct Checks {
    pub out: PathBuf,
    failed: usize,
}

impl Checks {
    pub fn new(out: &Path) -> Checks {
        Checks {
            out: out.to_path_buf(),
            failed: 0,
        }
    }

    pub fn check(&mut self, name: &str, ok: bool, got: impl std::fmt::Display) {
        if ok {
            println!("ok   {name}");
        } else {
            self.failed += 1;
            let got: String = got.to_string().chars().take(700).collect();
            println!("FAIL {name}: {got}");
        }
    }

    /// The page's picture as `<out>/<name>.png`.
    pub async fn shot(&self, page: &Page, name: &str) -> Res<()> {
        let file = self.out.join(format!("{name}.png"));
        browser::screenshot(page, &file).await?;
        println!("     {}", file.display());
        Ok(())
    }

    /// Ok when every check passed, else how many failed.
    pub fn end(self) -> Res<()> {
        match self.failed {
            0 => {
                println!("all passed");
                Ok(())
            }
            n => Err(format!("{n} failed")),
        }
    }
}

/// A hook's answer (`window.<name>(...args)`, a JS expression list), null when it throws or is missing.
pub async fn hook(page: &Page, call: &str) -> Value {
    eval(page, &format!("(async () => {{ try {{ return (await window.{call}) ?? null; }} catch {{ return null; }} }})()"))
        .await
        .unwrap_or(Value::Null)
}

/// `__gameStats().session`, or null.
pub async fn session(page: &Page) -> Value {
    hook(page, "__gameStats()").await["session"].clone()
}
