//! `__threads()` and a debug report's `threads` (`web/src/debug/threads.ts` `threadStats`): what each thread is doing.
//! The TS's `main` (the page's thread, which drew the game) is the client's thread here, which draws and runs the
//! interface; the page's own thread (the shell) does only events and is not measured.

use serde_json::{Value, json};

/// What the client's thread knows of itself.
pub struct Client {
    pub cores: f64,
    pub isolated: bool,
    /// The renderer's CPU time a frame (ms) and frames a second.
    pub cpu_ms: f64,
    pub fps: f64,
    /// Frames over 50 ms in the last ten seconds (the bench build's long tasks; None: not counted) and the longest.
    pub long_tasks: Option<(usize, f64)>,
    /// The client's wasm memory (bytes).
    pub memory: f64,
}

/// `ThreadStats`: `overall` (cores, the work across the threads in cores, memory, isolation), `main` (the client's
/// thread), `sim` (its worker's report, null until the first), `voice` and `llm` (their workers, null before the
/// services are made).
pub fn json(c: &Client, sim: Option<Value>, voice: Value, llm: Value) -> Value {
    let frame_work = (c.cpu_ms * c.fps / 1000.0).clamp(0.0, 1.0);
    let busy = |v: &Value| v["busy"].as_f64().unwrap_or(0.0);
    let sim = sim.unwrap_or(Value::Null);
    json!({
        "overall": {
            "cores": c.cores,
            "busyCores": frame_work + busy(&sim) + busy(&voice) + busy(&llm),
            "memoryBytes": c.memory + sim["memoryBytes"].as_f64().unwrap_or(0.0),
            "isolated": c.isolated,
        },
        "main": {
            "thread": "client",
            "busy": frame_work,
            "frameWork": frame_work,
            "longTasks": c.long_tasks.map(|l| l.0),
            "longestTaskMs": c.long_tasks.map_or(0.0, |l| l.1),
            "heapBytes": c.memory,
        },
        "sim": sim, "voice": voice, "llm": llm,
    })
}

/// This thread's wasm memory (bytes).
pub fn memory() -> f64 {
    use wasm_bindgen::JsCast;
    wasm_bindgen::memory()
        .dyn_into::<js_sys::WebAssembly::Memory>()
        .map(|m| {
            f64::from(
                m.buffer()
                    .unchecked_into::<js_sys::ArrayBuffer>()
                    .byte_length(),
            )
        })
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_cores_add_the_threads_and_memory_the_sims() {
        let c = Client {
            cores: 10.0,
            isolated: true,
            cpu_ms: 5.0,
            fps: 60.0,
            long_tasks: Some((2, 70.0)),
            memory: 1e6,
        };
        let t = json(
            &c,
            Some(json!({ "busy": 0.25, "memoryBytes": 2e6 })),
            json!({ "busy": 0.5 }),
            Value::Null,
        );
        assert_eq!(t["main"]["frameWork"], 0.3);
        assert_eq!(t["overall"]["busyCores"], 0.3 + 0.25 + 0.5);
        assert_eq!(t["overall"]["memoryBytes"], 3e6);
        assert_eq!(t["main"]["longTasks"], 2);
        assert!(t["llm"].is_null());
        let idle = json(
            &Client {
                long_tasks: None,
                ..c
            },
            None,
            Value::Null,
            Value::Null,
        );
        assert!(idle["sim"].is_null() && idle["main"]["longTasks"].is_null());
    }
}
