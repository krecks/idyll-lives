//! `cargo webbench <what> [options]`: the browser benches, in Chromium on the real GPU over the DevTools protocol,
//! through a bench build's hooks (`cargo client-loader --dev --bench`; `crates/client/app/src/bench`). Each
//! subcommand's options are at the top of its module and in tools/bench/README.md.

mod browser;
mod check;
mod e2e;
mod gameplay;
mod land;
mod loading;
mod persist;
mod profile;
mod render;
mod site;
mod voices;

use browser::Args;

const USAGE: &str = "usage: cargo webbench <render|gameplay|loading|profile|check|voices|site|persist|land> [options] (tools/bench/README.md)";

#[tokio::main]
async fn main() {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let what = argv.remove(0);
    // Ctrl-C or SIGTERM: the browsers and servers stopped whatever the bench waits for, then out.
    tokio::spawn(async {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut int), Ok(mut term)) = (
            signal(SignalKind::interrupt()),
            signal(SignalKind::terminate()),
        ) else {
            return;
        };
        let code = tokio::select! {
            _ = int.recv() => 130,
            _ = term.recv() => 143,
        };
        eprintln!("webbench: stopped; closing the browser and the server");
        browser::stop_all();
        std::process::exit(code);
    });
    let args = Args(argv);
    let done = match what.as_str() {
        "render" => render::main(args).await,
        "gameplay" => gameplay::main(args).await,
        "loading" => loading::main(args).await,
        "profile" => profile::main(args).await,
        "check" => check::main(args).await,
        "voices" => voices::main(args).await,
        "site" => site::main(args).await,
        "persist" => persist::main(args).await,
        "land" => land::main(args).await,
        _ => Err(USAGE.to_string()),
    };
    if let Err(why) = done {
        eprintln!("webbench {what}: {why}");
        std::process::exit(1);
    }
}
