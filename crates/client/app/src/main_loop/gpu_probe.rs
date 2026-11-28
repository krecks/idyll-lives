//! `?probe=gpu&set=<url>` in a bench build: the GPU-driven core measured on a real mesh set (RUST-PLAN.md R-02;
//! `client_render::gpu::measure`, `tools/bench/rs-gpu.mjs`). The scene is drawn every refresh in the mode the URL
//! gives (`merged`, `tris`, `min`, `pulled`, `region`, `camera`, `drawn`, `round`, `first`, `gputime`), and after
//! each drawn frame the page's title says what the frame issued and what the GPU took. Keys: Z starts the averages
//! again, K checks the cull's lists against the CPU's.

use super::{Loop, wake};
use client_render::frame::{Frame, Renderer};
use client_render::gpu::measure::{Checked, Measure, MeshSet, Mode, VIEWS};
use client_web::events::Input;
use client_web::worker::{Link, ToShell};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Probe {
    measure: Option<Measure>,
    failed: Option<String>,
    /// Since the averages were started: frames, each pass' GPU time summed, the client thread's time.
    frames: u32,
    passes: Vec<(&'static str, f64)>,
    cpu: f64,
    checked: Option<Checked>,
}

thread_local! {
    static PROBE: RefCell<Probe> = RefCell::new(Probe::default());
}

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query
        .split(['&', '#'])
        .filter_map(|p| p.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}

pub fn asked(url: &str) -> bool {
    param(url, "probe") == Some("gpu")
}

/// GPU times are taken (`gputime=0`: not, a frame as a player has it, for the glue calls' count).
pub fn timed(url: &str) -> bool {
    asked(url) && param(url, "gputime") != Some("0")
}

fn mode(url: &str) -> Mode {
    let num = |key: &str, fallback: f64| {
        param(url, key)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(fallback)
    };
    let d = Mode::default();
    Mode {
        merged: num("merged", 1.0) != 0.0,
        cluster_tris: num("tris", 0.0) as u32,
        min_tris: num("min", 0.0) as u32,
        pulled: num("pulled", 0.0) as u32,
        region: num("region", f64::from(d.region)) as f32,
        camera: num("camera", 0.0) as usize,
        drawn: num("drawn", f64::from(d.drawn)) as u32,
        first_instance: (num("first", 1.0) == 0.0).then_some(false),
        round_s: num("round", f64::from(d.round_s)) as f32,
    }
}

/// Fetches the mesh set and puts it through the core.
pub async fn load(looped: Rc<Loop>, url: String) {
    let set = match param(&url, "set").map(js_sys::decode_uri_component) {
        Some(Ok(set)) => String::from(set),
        _ => return PROBE.with_borrow_mut(|p| p.failed = Some("no set= in the URL".into())),
    };
    let made = match client_web::fetch::fetch_bytes(&set).await {
        Ok(bytes) => MeshSet::parse(&bytes),
        Err(e) => Err(format!("{set}: {e:?}")),
    };
    let mut client = looped.client.borrow_mut();
    let Some(renderer) = &mut client.renderer else {
        return;
    };
    PROBE.with_borrow_mut(|p| match made {
        Ok(set) => p.measure = Some(Measure::new(&renderer.gpu, &set, mode(&url))),
        Err(why) => p.failed = Some(why),
    });
    renderer.gate.scene_changed();
    drop(client);
    wake(&looped);
}

/// The measure's frame, once the scene is there.
pub fn draw(frame: &mut Frame) -> bool {
    PROBE.with_borrow_mut(|p| match &mut p.measure {
        Some(measure) => {
            measure.draw(frame);
            true
        }
        None => false,
    })
}

pub fn event(renderer: &mut Renderer, event: &Input) {
    let Input::Key {
        down: true,
        repeat: false,
        code,
        ..
    } = event
    else {
        return;
    };
    PROBE.with_borrow_mut(|p| match code.as_str() {
        "KeyZ" => {
            p.frames = 0;
            p.cpu = 0.0;
            p.passes.clear();
        }
        "KeyK" => {
            p.checked = None;
            if let Some(measure) = &mut p.measure {
                measure.check(&renderer.gpu);
            }
        }
        _ => {}
    });
}

/// The report after a drawn frame; the scene moves on while there is one.
pub fn report(link: &Link, renderer: &mut Renderer) -> bool {
    PROBE.with_borrow_mut(|p| {
        let Some(measure) = &mut p.measure else {
            let report = json!({ "ready": false, "failed": p.failed });
            link.to_shell(&ToShell::Title(report.to_string()));
            return false;
        };
        if let Some(checked) = measure.checked() {
            p.checked = Some(checked);
        }
        p.frames += 1;
        p.cpu += renderer.stats.cpu_ms;
        for (name, ms) in renderer.timing.passes() {
            match p.passes.iter_mut().find(|(n, _)| n == name) {
                Some(sum) => sum.1 += ms,
                None => p.passes.push((name, *ms)),
            }
        }
        let frames = f64::from(p.frames);
        let b = measure.built;
        let last = renderer.stats.last;
        let report = json!({
            "ready": true,
            "frames": p.frames,
            "mode": format!("{:?}", measure.mode),
            "features": format!("{:?}", renderer.gpu.features),
            "firstInstance": measure.core.first_instance,
            "built": { "meshes": b.meshes, "instances": b.instances, "regions": b.regions, "batches": b.batches,
                "slots": b.slots, "clusters": b.clusters, "pipelines": b.pipelines, "geometry": b.geometry,
                "other": b.other },
            "views": VIEWS.iter().zip(&measure.issued).map(|(name, i)| json!({
                "name": name, "draws": i.draws, "bundles": i.bundles,
                "ms": p.passes.iter().find(|(n, _)| n == name).map(|(_, ms)| ms / frames),
            })).collect::<Vec<_>>(),
            "computeMs": p.passes.iter().find(|(n, _)| *n == "compute").map(|(_, ms)| ms / frames),
            "gpuMs": renderer.timing.recent_ms(),
            "coarse": renderer.timing.coarse(),
            "timing": format!("{:?}", renderer.timing.mode),
            "cpuMs": p.cpu / frames,
            "frameMs": renderer.stats.frame_ms,
            "last": { "draws": last.draws, "passes": last.passes, "writes": last.writes,
                "bundles": last.bundles },
            "rerecorded": measure.core.draws.rerecorded,
            "checked": p.checked.as_ref().map(|c| json!({
                "equal": c.equal.is_ok(), "turned": c.equal.as_ref().ok(), "differs": c.equal.as_ref().err(),
                "unsure": c.unsure,
                "views": c.views.iter().map(|s| json!({ "live": s.live, "instances": s.instances,
                    "pairs": s.pairs, "triangles": s.triangles, "vertexRuns": s.vertex_runs }))
                    .collect::<Vec<_>>(),
            })),
        });
        link.to_shell(&ToShell::Title(report.to_string()));
        renderer.gate.scene_changed();
        true
    })
}
