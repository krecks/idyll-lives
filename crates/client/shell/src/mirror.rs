//! The ARIA mirror (RUST-PLAN.md 4.2, U-01): what screen readers and Playwright get of an interface that is drawn
//! on the canvas. One transparent element a widget, placed over it: a `<button>`, a real `<input>` for a text field
//! (`textfield.rs`) or a range, a live region for a status, a named group. The client says what changed
//! (`ToShell::Mirror`, from `client_ui::a11y`); what happens on the elements goes back (`ToClient::Mirror`).
//!
//! Ops, client to shell, an array each:
//! - `[SET, id, role, name, value, x, y, width, height, a, b, c, d, e]`: the node made or changed (CSS pixels).
//!   `value` null: a form element keeps the value it holds (what was typed since may be newer).
//!   Roles: `BUTTON`; `TEXT` (a size, b weight, c colour 0xRRGGBB, d left padding, e live); `RANGE` (a min, b max,
//!   c step); `STATUS` (the name is its text); `GROUP`.
//! - `[REMOVE, id]`.
//! - `[FONT, url, family]`: the interface's face, for the text field (`@font-face` on the same file).
//!
//! Events, shell to client, `[kind, id, value]`: `ACTIVATE` (a keyboard or assistive click on a button), `VALUE`
//! (a form element's value after an `input` event, a string), `FOCUS` and `COMPOSING` (a text field's, a flag).
//!
//! A pointer on a button or a range is not the browser's: it goes to the client by its coordinates like one on the
//! canvas (the press keeps the pointer, so a drag goes on), and the client's own hit test acts on it. On a text
//! field it is the browser's (caret, selection). Keys on a range are the browser's: the arrows move it and the
//! value comes back.

use crate::events::{on, pointer};
use crate::textfield;
use client_web::events::PointerKind;
use client_web::worker::{self, Link, ToClient};
use js_sys::Array;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlElement, HtmlInputElement, MouseEvent, PointerEvent};

pub const SET: u32 = 0;
pub const REMOVE: u32 = 1;
pub const FONT: u32 = 2;

pub const BUTTON: u32 = 0;
pub const TEXT: u32 = 1;
pub const RANGE: u32 = 2;
pub const STATUS: u32 = 3;
pub const GROUP: u32 = 4;

pub const ACTIVATE: u32 = 0;
pub const VALUE: u32 = 1;
pub const FOCUS: u32 = 2;
pub const COMPOSING: u32 = 3;

/// The attribute an element keeps its node's id in.
const NODE: &str = "data-node";
/// Every element's CSS before its place.
const BASE: &str = "position:absolute;margin:0;padding:0;border:0;box-sizing:border-box;background:transparent;\
                    color:transparent;";

/// A number as the browser writes it (Rust's own float printing is 10 KB of the shell).
pub fn number(value: f64) -> String {
    js_sys::Number::from(value)
        .to_string_with_radix(10)
        .map_or_else(|_| String::new(), String::from)
}

/// A length in CSS pixels.
pub fn px(value: f64) -> String {
    number(value) + "px"
}

/// An event of node `id` told to the client.
pub fn tell(link: &Link, kind: u32, id: u32, value: &JsValue) {
    link.to_client(&ToClient::Mirror(Array::of3(
        &kind.into(),
        &id.into(),
        value,
    )));
}

/// The mirror's elements by node id, with their roles.
pub struct Mirror {
    document: Document,
    root: HtmlElement,
    link: Link,
    nodes: RefCell<BTreeMap<u32, (u32, HtmlElement)>>,
    family: RefCell<String>,
    /// The first ops came: the interface is there, the loading bar goes.
    shown: Cell<bool>,
}

impl Mirror {
    /// The mirror's root over the canvas (it takes no pointer itself; its elements do), and its listeners.
    pub fn new(document: &Document, link: &Link) -> Result<Rc<Mirror>, JsValue> {
        let root: HtmlElement = document.create_element("div")?.unchecked_into();
        root.set_id("mirror");
        root.style()
            .set_css_text("position:fixed;inset:0;overflow:hidden;pointer-events:none");
        document.body().ok_or("no body")?.append_child(&root)?;
        let mirror = Rc::new(Mirror {
            document: document.clone(),
            root: root.clone(),
            link: link.clone(),
            nodes: RefCell::new(BTreeMap::new()),
            family: RefCell::new(String::new()),
            shown: Cell::new(false),
        });
        let origin = worker::time_origin();
        // (As on the canvas: the raw move where the browser has it.)
        let raw = js_sys::Reflect::has(&js_sys::global(), &"onpointerrawupdate".into());
        let moved = if raw.unwrap_or(false) {
            "pointerrawupdate"
        } else {
            "pointermove"
        };
        for (name, kind) in [
            ("pointerdown", PointerKind::Down),
            (moved, PointerKind::Move),
            ("pointerup", PointerKind::Up),
            ("pointercancel", PointerKind::Cancel),
        ] {
            let mirror = mirror.clone();
            on(&root, name, false, move |e: MouseEvent| {
                let Some((_, role, element)) = mirror.target(&e) else {
                    return;
                };
                if role == TEXT {
                    return;
                }
                if kind == PointerKind::Down {
                    if let Some(pointer) = e.dyn_ref::<PointerEvent>() {
                        let _ = element.set_pointer_capture(pointer.pointer_id());
                    }
                    if role == RANGE {
                        // (The client moves the range under the pointer; the browser would move it too, by its
                        // own thumb. Without the default the press does not focus it either.)
                        e.prevent_default();
                        let _ = element.focus();
                    }
                }
                mirror.link.input(&pointer(kind, &e, origin));
            })?;
        }
        {
            let mirror = mirror.clone();
            on(&root, "click", false, move |e: MouseEvent| {
                // (A click with no pointer behind it: Enter or Space on the button, or assistive technology. A
                // pointer's click was acted on by the client already.)
                if let Some((id, BUTTON, _)) = mirror.target(&e)
                    && e.detail() == 0
                {
                    tell(&mirror.link, ACTIVATE, id, &JsValue::NULL);
                }
            })?;
        }
        Ok(mirror)
    }

    /// The node an event happened on: its id, role and element.
    fn target(&self, e: &MouseEvent) -> Option<(u32, u32, HtmlElement)> {
        let element: HtmlElement = e.target()?.dyn_into().ok()?;
        let id = element.get_attribute(NODE)?.parse().ok()?;
        let role = self.nodes.borrow().get(&id)?.0;
        Some((id, role, element))
    }

    /// The client's ops applied.
    pub fn apply(&self, ops: &Array) {
        if !self.shown.replace(true)
            && let Some(track) = self
                .document
                .get_element_by_id("bar")
                .and_then(|bar| bar.parent_element())
        {
            let _ = track.set_attribute("hidden", "");
        }
        for op in ops.iter() {
            let op: Array = op.unchecked_into();
            let number = |at: u32| op.get(at).as_f64().unwrap_or(0.0);
            let string = |at: u32| op.get(at).as_string().unwrap_or_default();
            let done = match number(0) as u32 {
                SET => self.set(&op),
                REMOVE => {
                    if let Some((_, element)) = self.nodes.borrow_mut().remove(&(number(1) as u32))
                    {
                        element.remove();
                    }
                    Ok(())
                }
                FONT => self.font(&string(1), &string(2)),
                _ => Ok(()),
            };
            if let Err(err) = done {
                web_sys::console::warn_2(&"[shell] mirror".into(), &err);
            }
        }
    }

    /// The face for the text field: the file the interface's glyphs come from.
    fn font(&self, url: &str, family: &str) -> Result<(), JsValue> {
        *self.family.borrow_mut() = family.to_string();
        let style = self.document.create_element("style")?;
        style.set_text_content(Some(&format!(
            "@font-face{{font-family:'{family}';src:url('{url}') format('truetype');font-weight:100 900;\
             font-display:block}}"
        )));
        self.document
            .head()
            .ok_or("no head")?
            .append_child(&style)?;
        Ok(())
    }

    /// An element for node `id` in `role`, under the root.
    fn make(&self, id: u32, role: u32) -> Result<HtmlElement, JsValue> {
        let create = |tag: &str| self.document.create_element(tag);
        let element: HtmlElement = match role {
            BUTTON => {
                let button = create("button")?;
                button.set_attribute("type", "button")?;
                button.unchecked_into()
            }
            TEXT => textfield::make(&self.document, &self.link, id)?.into(),
            RANGE => {
                let input: HtmlInputElement = create("input")?.unchecked_into();
                input.set_type("range");
                let (link, range) = (self.link.clone(), input.clone());
                on(&input, "input", false, move |_: web_sys::Event| {
                    tell(&link, VALUE, id, &range.value().into());
                })?;
                input.into()
            }
            _ => {
                let region = create("div")?;
                region.set_attribute("role", if role == STATUS { "status" } else { "group" })?;
                region.unchecked_into()
            }
        };
        element.set_attribute(NODE, &id.to_string())?;
        self.root.append_child(&element)?;
        Ok(element)
    }

    fn set(&self, op: &Array) -> Result<(), JsValue> {
        let number = |at: u32| op.get(at).as_f64().unwrap_or(0.0);
        let (id, role) = (number(1) as u32, number(2) as u32);
        let (name, value) = (
            op.get(3).as_string().unwrap_or_default(),
            op.get(4).as_string(),
        );
        let kept = self.nodes.borrow().get(&id).cloned();
        let element = match kept {
            Some((was, element)) if was == role => element,
            other => {
                if let Some((_, old)) = other {
                    old.remove();
                }
                let element = self.make(id, role)?;
                self.nodes.borrow_mut().insert(id, (role, element.clone()));
                element
            }
        };
        let look = match role {
            BUTTON => "pointer-events:auto;outline-offset:2px".to_string(),
            TEXT => textfield::style(
                &self.family.borrow(),
                number(9),
                number(10),
                number(11) as u32,
                number(12),
                op.get(13).as_bool() == Some(true),
            ),
            RANGE => "pointer-events:auto;opacity:0".to_string(),
            _ => "pointer-events:none;overflow:hidden;white-space:nowrap".to_string(),
        };
        element.style().set_css_text(&format!(
            "{BASE}left:{};top:{};width:{};height:{};{look}",
            px(number(5)),
            px(number(6)),
            px(number(7)),
            px(number(8)),
        ));
        if role == STATUS {
            // (Only when it changed: a live region is read again when its text is set.)
            if element.text_content().as_deref() != Some(&name) {
                element.set_text_content(Some(&name));
            }
            return Ok(());
        }
        element.set_attribute("aria-label", &name)?;
        if let Some(input) = element.dyn_ref::<HtmlInputElement>() {
            if role == RANGE {
                input.set_min(&self::number(number(9)));
                input.set_max(&self::number(number(10)));
                input.set_step(&self::number(number(11)));
            }
            // (Only when it differs: setting a focused field's value moves its caret.)
            if let Some(value) = value.filter(|v| input.value() != *v) {
                input.set_value(&value);
            }
        }
        Ok(())
    }
}
