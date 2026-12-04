//! The DOM's events, forwarded to the client (RUST-PLAN.md 1.1, 1.2): pointer, wheel and click on the canvas, keys,
//! focus, visibility, the canvas' size and pixel ratio, and the main thread's own state as it changes (`storage`
//! events, reduced motion, the first gesture, `pagehide`, dropped files). What must be decided before a handler
//! returns is decided here by `rules.rs` (1.2a). The shell does nothing per frame: every handler posts and returns.

use crate::channel;
use crate::rules::{self, Rules};
use client_web::events::{ALT, CTRL, Input, META, PointerKind, PointerType, SHIFT};
use client_web::worker::{self, CANVAS_ID, Link, ToClient};
use js_sys::Array;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Document, EventTarget, HtmlCanvasElement, KeyboardEvent, MouseEvent, PointerEvent, Window,
    Worker,
};

/// The page's canvas, made under the loading screen: the whole window, no browser gestures on it.
pub fn canvas(document: &Document) -> Result<HtmlCanvasElement, JsValue> {
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.unchecked_into();
    canvas.set_id(CANVAS_ID);
    canvas.style().set_css_text(
        "position:fixed;inset:0;width:100%;height:100%;display:block;touch-action:none;outline:none",
    );
    let body = document.body().ok_or("no body")?;
    body.insert_before(&canvas, body.first_child().as_ref())?;
    Ok(canvas)
}

/// `handler` on `target` for good (the shell lives as long as the page). Never passive: a handler may prevent the
/// default (the browser takes window-level wheel listeners as passive unless told).
pub(crate) fn on<E: FromWasmAbi + 'static>(
    target: &EventTarget,
    kind: &str,
    capture: bool,
    handler: impl FnMut(E) + 'static,
) -> Result<(), JsValue> {
    let handler = Closure::<dyn FnMut(E)>::new(handler);
    let options = web_sys::AddEventListenerOptions::new();
    options.set_capture(capture);
    options.set_passive(false);
    target.add_event_listener_with_callback_and_add_event_listener_options(
        kind,
        handler.as_ref().unchecked_ref(),
        &options,
    )?;
    handler.forget();
    Ok(())
}

fn mods(shift: bool, ctrl: bool, alt: bool, meta: bool) -> u8 {
    (if shift { SHIFT } else { 0 })
        | (if ctrl { CTRL } else { 0 })
        | (if alt { ALT } else { 0 })
        | (if meta { META } else { 0 })
}

fn mouse_mods(e: &MouseEvent) -> u8 {
    mods(e.shift_key(), e.ctrl_key(), e.alt_key(), e.meta_key())
}

/// What kind of form field an event's target is.
#[derive(PartialEq)]
enum Field {
    None,
    /// A control that takes keys but no text (a range, a checkbox, a select).
    Control,
    /// Text is edited there.
    Text,
}

fn field(target: Option<EventTarget>) -> Field {
    let Some(element) = target.and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return Field::None;
    };
    if element.is_content_editable() {
        return Field::Text;
    }
    match element.tag_name().as_str() {
        "TEXTAREA" => Field::Text,
        "SELECT" => Field::Control,
        "INPUT" => {
            let input: web_sys::HtmlInputElement = element.unchecked_into();
            if rules::text_input(&input.type_()) {
                Field::Text
            } else {
                Field::Control
            }
        }
        _ => Field::None,
    }
}

/// Whether an event's target is an element of the interface's mirror (`mirror.rs`).
fn on_widget(target: Option<EventTarget>) -> bool {
    target
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|e| e.has_attribute("data-node"))
}

/// A pointer event as the client gets it. (The canvas is the window: client coordinates are the canvas' own. Read
/// as numbers: web-sys types them as integers, a pen's and a touch's are not.)
pub(crate) fn pointer(kind: PointerKind, e: &MouseEvent, origin: f64) -> Input {
    let pointer = e.dyn_ref::<PointerEvent>();
    Input::Pointer {
        kind,
        x: worker::get(e, "clientX").as_f64().unwrap_or(0.0),
        y: worker::get(e, "clientY").as_f64().unwrap_or(0.0),
        button: e.button() as i8,
        buttons: e.buttons() as u8,
        mods: mouse_mods(e),
        // (Safari's `click` is a plain mouse event.)
        id: pointer.map_or(0, |p| p.pointer_id()),
        pointer_type: match pointer.map(|p| p.pointer_type()).as_deref() {
            Some("pen") => PointerType::Pen,
            Some("touch") => PointerType::Touch,
            _ => PointerType::Mouse,
        },
        clicks: e.detail().clamp(0, 255) as u8,
        time: origin + e.time_stamp(),
    }
}

/// A gesture happened (a press, a key): the first one tells the client that sound may start.
fn gesture(activated: &Cell<bool>, link: &Link) {
    // (The `AudioContext` is made and resumed here, inside the handler, also after Safari's `interrupted`.)
    crate::sound::gesture();
    if !activated.replace(true) {
        link.to_client(&ToClient::Activated);
    }
}

/// The canvas' size as last sent, and how it is measured.
struct Sizer {
    window: Window,
    canvas: HtmlCanvasElement,
    link: Link,
    /// The canvas in device pixels as the resize observer last gave it (exact; the product of the CSS size and
    /// the ratio is not, at a zoom).
    device: Cell<Option<(u32, u32)>>,
    sent: RefCell<Option<Input>>,
}

impl Sizer {
    /// A change of the pixel ratio listened for (once: the query names the ratio it leaves), then measured.
    fn watch_ratio(self: &Rc<Self>) {
        // (The number written by the browser: Rust's own float printing is 10 KB of the shell.)
        let ratio = js_sys::Number::from(self.window.device_pixel_ratio()).to_string_with_radix(10);
        let query = format!(
            "(resolution: {}dppx)",
            String::from(ratio.unwrap_or_default())
        );
        let Ok(Some(query)) = self.window.match_media(&query) else {
            return;
        };
        let sizer = self.clone();
        let changed = Closure::once_into_js(move || {
            sizer.measure();
            sizer.watch_ratio();
        });
        let options = web_sys::AddEventListenerOptions::new();
        options.set_once(true);
        let _ = query.add_event_listener_with_callback_and_add_event_listener_options(
            "change",
            changed.unchecked_ref(),
            &options,
        );
    }

    fn measure(&self) {
        let rect = self.canvas.get_bounding_client_rect();
        let pixel_ratio = self.window.device_pixel_ratio();
        // The observer's size is taken when it is within a pixel of CSS size × ratio, as a true one is. It is not
        // right after the ratio changed, and never under Chromium's device emulation (there it is the CSS size).
        let exact = |css: f64, observed: Option<u32>| {
            let worked_out = css * pixel_ratio;
            observed
                .filter(|&o| (f64::from(o) - worked_out).abs() <= 1.0)
                .unwrap_or(worked_out.round() as u32)
        };
        let device = self.device.get();
        let device_width = exact(rect.width(), device.map(|d| d.0));
        let device_height = exact(rect.height(), device.map(|d| d.1));
        let size = Input::Resize {
            width: rect.width(),
            height: rect.height(),
            device_width,
            device_height,
            pixel_ratio,
        };
        if self.sent.borrow().as_ref() != Some(&size) {
            self.link.input(&size);
            *self.sent.borrow_mut() = Some(size);
        }
    }
}

/// Every listener of the page. `sim` is the sim worker (told to save when the page goes).
pub fn listen(
    window: &Window,
    document: &Document,
    canvas: &HtmlCanvasElement,
    link: &Link,
    rules: &Rc<RefCell<Rules>>,
    sim: &Worker,
) -> Result<(), JsValue> {
    let origin = worker::time_origin();
    // (A page that has had a gesture already, a reload's: sound may start at once.)
    let activated = Rc::new(Cell::new(false));
    if worker::activated(window) {
        gesture(&activated, link);
    }

    // (A press anywhere is a gesture: on the canvas, or on a widget's mirror element over it.)
    {
        let (link, activated) = (link.clone(), activated.clone());
        on(window, "pointerdown", true, move |_: web_sys::Event| {
            gesture(&activated, &link);
        })?;
    }

    // ---- The pointer, on the canvas ----
    {
        let (link, canvas, activated) = (link.clone(), canvas.clone(), activated.clone());
        on(
            &canvas.clone(),
            "pointerdown",
            false,
            move |e: PointerEvent| {
                // (Every press over the canvas keeps its pointer: a drag goes on outside the window. A pointer that
                // is gone already cannot be captured.)
                let _ = canvas.set_pointer_capture(e.pointer_id());
                if rules::prevent_pointer_down(e.button()) {
                    e.prevent_default();
                }
                gesture(&activated, &link);
                link.input(&pointer(PointerKind::Down, &e, origin));
            },
        )?;
    }
    // A move is forwarded as the browser gets it where it says so (`pointerrawupdate`, Chromium), not held back
    // to the page's next frame as `pointermove` is: the client's frame is another one, and would come a frame late.
    let raw = js_sys::Reflect::has(window, &"onpointerrawupdate".into()).unwrap_or(false);
    for (name, kind) in [
        (
            if raw {
                "pointerrawupdate"
            } else {
                "pointermove"
            },
            PointerKind::Move,
        ),
        ("pointerup", PointerKind::Up),
        ("pointercancel", PointerKind::Cancel),
        ("pointerleave", PointerKind::Leave),
        ("click", PointerKind::Click),
        ("auxclick", PointerKind::Click),
    ] {
        let link = link.clone();
        on(canvas, name, false, move |e: MouseEvent| {
            link.input(&pointer(kind, &e, origin));
        })?;
    }

    // ---- Wheel and the browser's menu, on the window before anything else ----
    {
        let (link, canvas) = (link.clone(), EventTarget::from(canvas.clone()));
        on(window, "wheel", true, move |e: web_sys::WheelEvent| {
            // (Over the canvas, or over an element of the interface's mirror, which lies on it.)
            let over = e
                .target()
                .is_some_and(|t| t == canvas || on_widget(Some(t)));
            if rules::prevent_wheel(e.ctrl_key(), over) {
                e.prevent_default();
            }
            if over {
                link.input(&Input::Wheel {
                    x: worker::get(&e, "clientX").as_f64().unwrap_or(0.0),
                    y: worker::get(&e, "clientY").as_f64().unwrap_or(0.0),
                    dx: e.delta_x(),
                    dy: e.delta_y(),
                    delta_mode: e.delta_mode() as u8,
                    mods: mouse_mods(&e),
                    time: origin + e.time_stamp(),
                });
            }
        })?;
    }
    on(window, "contextmenu", true, |e: MouseEvent| {
        if rules::prevent_context_menu(field(e.target()) == Field::Text) {
            e.prevent_default();
        }
    })?;

    // ---- Keys ----
    for (name, down) in [("keydown", true), ("keyup", false)] {
        let (link, rules, activated) = (link.clone(), rules.clone(), activated.clone());
        on(window, name, false, move |e: KeyboardEvent| {
            let typing = field(e.target()) != Field::None;
            let mods = mods(e.shift_key(), e.ctrl_key(), e.alt_key(), e.meta_key());
            let key = e.key();
            // (Tab is the game's on the scene only: from a widget of the interface it moves the focus on.)
            let walks = key == "Tab" && on_widget(e.target());
            if !walks && rules.borrow().prevent_key(&key, mods, typing) {
                e.prevent_default();
            }
            if down {
                gesture(&activated, &link);
                // (F8 on the crash screen: the client is gone, the screen keeps its report.)
                if key == "F8" && !e.repeat() && crate::crash::shown() {
                    crate::crash::report();
                }
            }
            link.input(&Input::Key {
                down,
                key,
                code: e.code(),
                repeat: e.repeat(),
                mods,
                editable: typing,
                time: origin + e.time_stamp(),
            });
        })?;
    }

    // ---- Focus and visibility ----
    for (name, focused) in [("focus", true), ("blur", false)] {
        let link = link.clone();
        on(window, name, false, move |_: web_sys::Event| {
            link.input(&Input::Focus(focused));
        })?;
    }
    link.input(&Input::Focus(document.has_focus()?));
    {
        let (link, document) = (link.clone(), document.clone());
        on(
            &document.clone(),
            "visibilitychange",
            false,
            move |_: web_sys::Event| {
                link.input(&Input::Visible(!document.hidden()));
                crate::sound::visibility(document.hidden());
            },
        )?;
    }
    link.input(&Input::Visible(!document.hidden()));

    // ---- The canvas' size and the pixel ratio ----
    // The observer says the size in device pixels; the window's `resize` catches a zoom that changes the CSS size
    // and the ratio but not the device pixels; the ratio's own query catches a change neither tells of.
    let sizer = Rc::new(Sizer {
        window: window.clone(),
        canvas: canvas.clone(),
        link: link.clone(),
        device: Cell::new(None),
        sent: RefCell::new(None),
    });
    {
        let sizer = sizer.clone();
        let observed = Closure::<dyn FnMut(Array)>::new(move |entries: Array| {
            let entry: web_sys::ResizeObserverEntry = entries.get(0).unchecked_into();
            // (Without a device-pixel box the size is worked out from the ratio.)
            let boxes = worker::get(&entry, "devicePixelContentBoxSize");
            // (Safari's entry has none: `Array.from(undefined)` throws there.)
            if let Some(size) = (!boxes.is_undefined())
                .then(|| Array::from(&boxes).get(0))
                .and_then(|b| b.dyn_into::<web_sys::ResizeObserverSize>().ok())
            {
                sizer
                    .device
                    .set(Some((size.inline_size() as u32, size.block_size() as u32)));
            }
            sizer.measure();
        });
        let observer = web_sys::ResizeObserver::new(observed.as_ref().unchecked_ref())?;
        observed.forget();
        // (Safari has no device-pixel box, and asking for it would throw.)
        let entry = worker::get(&js_sys::global(), "ResizeObserverEntry");
        let device_box = js_sys::Reflect::has(
            &worker::get(&entry, "prototype"),
            &"devicePixelContentBoxSize".into(),
        );
        if device_box.unwrap_or(false) {
            let options = web_sys::ResizeObserverOptions::new();
            options.set_box(web_sys::ResizeObserverBoxOptions::DevicePixelContentBox);
            observer.observe_with_options(canvas, &options);
        } else {
            observer.observe(canvas);
        }
    }
    {
        let sizer = sizer.clone();
        on(window, "resize", false, move |_: web_sys::Event| {
            sizer.measure()
        })?;
    }
    sizer.watch_ratio();

    // ---- The main thread's state ----
    {
        let (link, window) = (link.clone(), window.clone());
        on(
            &window.clone(),
            "storage",
            false,
            move |e: web_sys::StorageEvent| {
                // (`sessionStorage` has events too; the game keeps nothing there.)
                if e.storage_area() == window.local_storage().ok().flatten() {
                    link.to_client(&ToClient::Storage {
                        key: e.key(),
                        value: e.new_value(),
                    });
                }
            },
        )?;
    }
    if let Some(query) = worker::reduced_motion(window) {
        let link = link.clone();
        on(
            &query,
            "change",
            false,
            move |e: web_sys::MediaQueryListEvent| {
                link.to_client(&ToClient::ReducedMotion(e.matches()));
            },
        )?;
    }
    {
        let (link, sim) = (link.clone(), sim.clone());
        on(window, "pagehide", false, move |_: web_sys::Event| {
            channel::save_now(&sim, "pagehide", None);
            link.to_client(&ToClient::PageHide);
        })?;
    }

    // ---- Files dropped on the page: read here, their bytes posted ----
    // (Without these the browser would leave the game for the file.)
    on(window, "dragover", false, |e: web_sys::DragEvent| {
        e.prevent_default()
    })?;
    {
        let link = link.clone();
        on(window, "drop", false, move |e: web_sys::DragEvent| {
            e.prevent_default();
            let Some(files) = e.data_transfer().and_then(|d| d.files()) else {
                return;
            };
            for index in 0..files.length() {
                if let Some(file) = files.get(index) {
                    wasm_bindgen_futures::spawn_local(post_file(link.clone(), 0, file));
                }
            }
        })?;
    }
    Ok(())
}

/// `file` read and its bytes posted to the client (for the picker's request `id`; 0: dropped).
pub async fn post_file(link: Link, id: u32, file: web_sys::File) {
    match JsFuture::from(file.array_buffer()).await {
        Ok(bytes) => link.to_client(&ToClient::File {
            id,
            name: file.name(),
            bytes: bytes.unchecked_into(),
        }),
        Err(err) => web_sys::console::warn_2(&"[shell] a file could not be read".into(), &err),
    }
}
