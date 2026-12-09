//! The voices without a page (a native build checks and tests the client): nothing speaks.
// The page build's shape kept whole for its callers, so fields and methods only the page reads go unread here.
#![allow(dead_code)]

use super::residents::Life;
use client_audio::feed::Frame;
use client_base::content_index::Content;
use client_base::protocol_worker::SimThreadStats;
use client_game::bridge::World;
use client_game::session::Session;
use client_scene::camera::PlayCamera;
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct Site {
    pub worker: String,
    pub module: String,
    pub reports: Option<String>,
}

pub fn set_site(_: Site) {}

pub struct Voices {
    pub hidden: bool,
    pub stall: f64,
    #[cfg(feature = "bench")]
    pub asked: Vec<(f64, String)>,
}

impl Voices {
    pub fn new(_: Rc<Content>, _: &str, _: Rc<dyn Fn()>) -> Voices {
        Voices {
            hidden: false,
            stall: 0.0,
            #[cfg(feature = "bench")]
            asked: Vec::new(),
        }
    }

    pub fn conversation(&mut self, _: f64, _: f64, _: f64) {}

    pub fn answer(&mut self, _: f64, _: f64, _: String, _: String) {}

    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        _: f64,
        _: &Frame,
        _: &mut Session,
        _: Option<&mut Life>,
        _: &PlayCamera,
        _: (f64, f64),
        _: Option<&World>,
        _: &Content,
        _: Option<SimThreadStats>,
        _: bool,
    ) -> bool {
        false
    }

    pub fn take_said(&mut self) -> Vec<(f64, String, f64)> {
        Vec::new()
    }

    pub fn json(&self, _: &Session, _: Option<&Life>) -> serde_json::Value {
        serde_json::Value::Null
    }
}

/// Settings > Voices without a page: no model.
pub fn tryout(_: &mut client_web::storage::Local, _: f64) -> client_ui::screens::shell::VoiceTry {
    client_ui::screens::shell::VoiceTry::default()
}

pub fn hear_sample(_: &client_base::settings::Settings, _: Rc<dyn Fn()>) {}

pub fn speed_test(_: &client_base::settings::Settings, _: Rc<dyn Fn()>) {}

pub fn say(
    _: &client_base::settings::Settings,
    _: String,
    _: client_base::voices::VoiceParams,
    _: Rc<dyn Fn()>,
) {
}

pub fn saying() -> (bool, &'static str, f64, String) {
    (false, "", 0.0, String::new())
}

pub fn download_mb() -> f64 {
    0.0
}

pub fn thread_stats(_: f64) -> (serde_json::Value, serde_json::Value) {
    (serde_json::Value::Null, serde_json::Value::Null)
}

/// Settings > Voices' language model without a page: no model, no test.
pub fn llm_tryout(_: &client_base::settings::Settings) -> client_ui::screens::shell::LlmTry {
    client_ui::screens::shell::LlmTry::default()
}

pub fn llm_follow(
    _: &mut client_base::settings::Settings,
    _: &str,
    _: &client_web::worker::Link,
    _: &Rc<dyn Fn()>,
) -> Option<(String, u32)> {
    None
}

pub fn test_devices(
    _: &client_base::settings::Settings,
    _: bool,
    _: &str,
    _: client_web::worker::Link,
    _: Rc<dyn Fn()>,
) {
}

pub fn stop_device_test() {}

pub fn write_sample(_: &client_base::settings::Settings, _: &str, _: Rc<dyn Fn()>) {}
