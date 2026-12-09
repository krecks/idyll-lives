//! The ARIA mirror (RUST-PLAN.md 4.2, U-01, U-02): what screen readers and Playwright get of an interface that is
//! drawn on the canvas. One transparent element a widget, placed over it and nested as the widgets are: a
//! `<button>`, a real `<input>` for a text field (`textfield.rs`) or a range, a real `<select>`, a `<div>` for a
//! group, a dialog or a live region. The client says what changed (`ToShell::Aria`, from `client_ui::a11y`); what
//! happens on the elements goes back (`ToClient::Aria`).
//!
//! Ops, client to shell, an array each:
//! - `[SET, id, parent, kind, name, value, x, y, width, height, a, b, c, d, e, attrs]`: the node made or changed
//!   (CSS pixels from the window's corner; `parent` 0: the mirror's root). `name`: a button's or a box's text, a
//!   form element's `aria-label`. `value` null: a form element keeps the value it holds (what was typed since
//!   may be newer). `attrs`: names and values in turn, set as attributes (`role`, `aria-*`, `class`, `data-*`,
//!   `disabled`, `inert`, `tabindex`, `type`, `placeholder`, `maxlength`); one left out since the last time is
//!   removed. `options` is not an attribute: a select's options, a line each.
//!   Kinds: `BUTTON`; `TEXT` (a size, b weight, c colour 0xRRGGBB, d left padding, e live); `RANGE` (a min, b max,
//!   c step); `BOX`; `SELECT` (its value is the chosen option's index); `IMAGE`; `PATH` (`name`: one path's data
//!   in an `<svg class="ghost">`, drawn by the interface, not here); `CHECK` (a button with `role="checkbox"`: an
//!   `<input type="checkbox">`, checked as its `aria-checked` says; the browser's own flip undone, the client flips it).
//! - `[REMOVE, id]`.
//! - `[FONT, url, family]`: the interface's face, for the text field (`@font-face` on the same file).
//! - `[ORDER, parent, ids]`: the parent's children in their order (the order Tab walks them in).
//! - `[FOCUS, id]`: the focus goes to the node (0: to none).
//!
//! Events, shell to client, `[kind, id, value]`: `ACTIVATE` (a keyboard or assistive click on a button), `VALUE`
//! (a form element's value after an `input` event, a string), `FOCUS` (the node took the focus or lost it, a
//! flag) and `COMPOSING` (a text field's, a flag).
//!
//! A pointer on a button, a range or a select is not the browser's: it goes to the client by its coordinates like
//! one on the canvas (the press keeps the pointer, so a drag goes on), and the client's own hit test acts on it.
//! On a text field it is the browser's (caret, selection). Keys on a range are the browser's: the arrows move it
//! and the value comes back. A select's list is the interface's own: Enter and Space on it are an `ACTIVATE`,
//! the arrows are left to the client, and only a tool's `selectOption` sets the element (its value comes back).
//! The focus is the browser's: Tab walks the elements in their order.

use crate::events::{on, pointer};
use crate::textfield;
use client_web::events::PointerKind;
use client_web::worker::{self, Link, ToClient};
use js_sys::Array;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, HtmlElement, HtmlInputElement, MouseEvent, PointerEvent};

pub const SET: u32 = 0;
pub const REMOVE: u32 = 1;
pub const FONT: u32 = 2;
pub const ORDER: u32 = 3;
pub const FOCUS_ON: u32 = 4;

pub const BUTTON: u32 = 0;
pub const TEXT: u32 = 1;
pub const RANGE: u32 = 2;
pub const BOX: u32 = 3;
pub const SELECT: u32 = 4;
/// A box that is an image (`role="img"`): an `<img>`, as the tools look for one.
pub const IMAGE: u32 = 5;
/// A `<div>` of an `<svg class="ghost">` of one unpainted `<path>` (its `d` the node's name), as the tools look for one.
pub const PATH: u32 = 6;
/// A button that is a checkbox (`role="checkbox"`): an `<input type="checkbox">` checked as its `aria-checked` says.
pub const CHECK: u32 = 7;

pub const ACTIVATE: u32 = 0;
pub const VALUE: u32 = 1;
pub const FOCUS: u32 = 2;
pub const COMPOSING: u32 = 3;

/// The attribute an element keeps its node's id in.
const NODE: &str = "data-node";
/// Every element's CSS before its place. (Fixed: a node's place is the window's, wherever it is nested.)
const BASE: &str = "position:fixed;margin:0;padding:0;border:0;box-sizing:border-box;background:transparent;\
                    color:transparent;overflow:hidden;white-space:nowrap;outline:none;";
/// The mirror's own rules: a field's placeholder in the field's ink (transparent until the field is live), and
/// none of the browser's own parts on a search or a number field.
const RULES: &str = "#mirror input::placeholder{color:inherit;opacity:.62}\
                     #mirror input,#mirror select{appearance:none;-webkit-appearance:none}\
                     #mirror input::-webkit-search-cancel-button,#mirror input::-webkit-inner-spin-button{display:none}";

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
    link.to_client(&ToClient::Aria(Array::of3(&kind.into(), &id.into(), value)));
}

/// A node's element, its kind, and what was last set on it.
#[derive(Clone)]
struct Entry {
    kind: u32,
    element: HtmlElement,
    attrs: Vec<String>,
    /// A select's options; a path's data.
    options: String,
}

/// The mirror's elements by node id.
pub struct Mirror {
    document: Document,
    root: HtmlElement,
    link: Link,
    nodes: RefCell<BTreeMap<u32, Entry>>,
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
        let rules = document.create_element("style")?;
        rules.set_text_content(Some(RULES));
        document.head().ok_or("no head")?.append_child(&rules)?;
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
            ("click", PointerKind::Click),
            ("auxclick", PointerKind::Click),
        ] {
            let mirror = mirror.clone();
            on(&root, name, false, move |e: MouseEvent| {
                let Some((id, role, element)) = mirror.target(&e) else {
                    return;
                };
                if role == TEXT {
                    return;
                }
                if kind == PointerKind::Click && role == CHECK {
                    // (The client flips it: the browser's own flip is undone, the next `SET` checks it.)
                    e.prevent_default();
                }
                if kind == PointerKind::Click && e.detail() == 0 {
                    // (A click with no pointer behind it: Enter or Space on the button, or assistive technology.
                    // A pointer's click was acted on by the client already.)
                    if role == BUTTON || role == CHECK {
                        tell(&mirror.link, ACTIVATE, id, &JsValue::NULL);
                    }
                    return;
                }
                if kind == PointerKind::Down {
                    if let Some(pointer) = e.dyn_ref::<PointerEvent>() {
                        let _ = element.set_pointer_capture(pointer.pointer_id());
                    }
                    if role == RANGE || role == SELECT {
                        // (The client moves the range under the pointer and opens the select's list; the browser
                        // would move its own thumb and open its own list. Without the default the press does not
                        // focus the element either.)
                        e.prevent_default();
                        let _ = element.focus();
                    }
                }
                mirror.link.input(&pointer(kind, &e, origin));
            })?;
        }
        {
            // A select's list is the interface's own: the keys that would open the browser's (on a Mac the arrows
            // too) are kept from it. Enter and Space open the list as a click does; the arrows reach the client
            // as keys and step the choice there.
            let mirror = mirror.clone();
            on(&root, "keydown", false, move |e: web_sys::KeyboardEvent| {
                let target: Option<HtmlElement> = e.target().and_then(|t| t.dyn_into().ok());
                let Some(id) = target.and_then(|t| t.get_attribute(NODE)?.parse::<u32>().ok())
                else {
                    return;
                };
                if mirror
                    .nodes
                    .borrow()
                    .get(&id)
                    .is_none_or(|n| n.kind != SELECT)
                {
                    return;
                }
                let key = e.key();
                let opens = key == "Enter" || key == " ";
                if opens || key.starts_with("Arrow") || key == "Home" || key == "End" {
                    e.prevent_default();
                }
                if opens {
                    tell(&mirror.link, ACTIVATE, id, &JsValue::NULL);
                }
            })?;
        }
        for (name, focused) in [("focusin", true), ("focusout", false)] {
            let mirror = mirror.clone();
            on(&root, name, false, move |e: web_sys::Event| {
                let id = e
                    .target()
                    .and_then(|t| t.dyn_into::<Element>().ok())
                    .and_then(|t| t.get_attribute(NODE)?.parse::<u32>().ok());
                if let Some(id) = id {
                    tell(&mirror.link, FOCUS, id, &focused.into());
                }
            })?;
        }
        Ok(mirror)
    }

    /// The node an event happened on: its id, kind and element.
    fn target(&self, e: &MouseEvent) -> Option<(u32, u32, HtmlElement)> {
        let element: HtmlElement = e.target()?.dyn_into().ok()?;
        let id = element.get_attribute(NODE)?.parse().ok()?;
        let kind = self.nodes.borrow().get(&id)?.kind;
        Some((id, kind, element))
    }

    /// The element of node `id` (0: the root).
    fn element(&self, id: u32) -> Option<HtmlElement> {
        if id == 0 {
            return Some(self.root.clone());
        }
        self.nodes.borrow().get(&id).map(|e| e.element.clone())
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
                    if let Some(entry) = self.nodes.borrow_mut().remove(&(number(1) as u32)) {
                        entry.element.remove();
                    }
                    Ok(())
                }
                FONT => self.font(&string(1), &string(2)),
                ORDER => self.order(number(1) as u32, &op.get(2).unchecked_into()),
                FOCUS_ON => self.focus(number(1) as u32),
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

    /// The focus on node `id`'s element, or off the mirror.
    fn focus(&self, id: u32) -> Result<(), JsValue> {
        if let Some(element) = self.element(id).filter(|_| id != 0) {
            return element.focus();
        }
        match self.document.active_element() {
            Some(active) if self.root.contains(Some(&active)) => {
                active.unchecked_into::<HtmlElement>().blur()
            }
            _ => Ok(()),
        }
    }

    /// The elements of `ids` in this order under their parent. An element that is in its place is not touched
    /// (moving one takes the focus off it).
    fn order(&self, parent: u32, ids: &Array) -> Result<(), JsValue> {
        let parent = self.element(parent).ok_or("no parent")?;
        let focused = self.document.active_element();
        let mut cursor = parent.first_element_child();
        for id in ids.iter() {
            let Some(element) = self.element(id.as_f64().unwrap_or(0.0) as u32) else {
                continue;
            };
            let element: Element = element.into();
            if cursor.as_ref() == Some(&element) {
                cursor = element.next_element_sibling();
            } else {
                parent.insert_before(&element, cursor.as_ref().map(AsRef::as_ref))?;
            }
        }
        // (A moved element lost the focus: it takes it again.)
        if let Some(focused) = focused.filter(|f| self.root.contains(Some(f)))
            && self.document.active_element().as_ref() != Some(&focused)
        {
            focused.unchecked_into::<HtmlElement>().focus()?;
        }
        Ok(())
    }

    /// An element for node `id` of `kind`.
    fn make(&self, id: u32, kind: u32) -> Result<HtmlElement, JsValue> {
        let create = |tag: &str| self.document.create_element(tag);
        let element: HtmlElement = match kind {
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
            SELECT => {
                // (Its `value` is read and set as a property: the shell carries no binding for the element.)
                let select: HtmlElement = create("select")?.unchecked_into();
                let (link, chosen) = (self.link.clone(), select.clone());
                on(&select, "input", false, move |_: web_sys::Event| {
                    tell(&link, VALUE, id, &worker::get(&chosen, "value"));
                })?;
                select
            }
            IMAGE => create("img")?.unchecked_into(),
            CHECK => {
                let input: HtmlInputElement = create("input")?.unchecked_into();
                input.set_type("checkbox");
                input.into()
            }
            _ => create("div")?.unchecked_into(),
        };
        element.set_attribute(NODE, &id.to_string())?;
        Ok(element)
    }

    /// The element's own text: its first child, before the nodes inside it. (Set only when it changed: a live
    /// region is read again when its text is set.)
    fn text(&self, element: &HtmlElement, text: &str) -> Result<(), JsValue> {
        match element.first_child() {
            Some(first) if first.node_type() == web_sys::Node::TEXT_NODE => {
                if first.text_content().as_deref() != Some(text) {
                    first.set_text_content(Some(text));
                }
            }
            _ if !text.is_empty() => element.insert_adjacent_text("afterbegin", text)?,
            _ => {}
        }
        Ok(())
    }

    fn set(&self, op: &Array) -> Result<(), JsValue> {
        let number = |at: u32| op.get(at).as_f64().unwrap_or(0.0);
        let (id, parent, kind) = (number(1) as u32, number(2) as u32, number(3) as u32);
        let (name, value) = (
            op.get(4).as_string().unwrap_or_default(),
            op.get(5).as_string(),
        );
        let kept = self.nodes.borrow().get(&id).cloned();
        let mut entry = match kept {
            Some(entry) if entry.kind == kind => entry,
            other => {
                if let Some(old) = other {
                    old.element.remove();
                }
                Entry {
                    kind,
                    element: self.make(id, kind)?,
                    attrs: Vec::new(),
                    options: String::new(),
                }
            }
        };
        let element = entry.element.clone();
        let parent = self.element(parent).ok_or("no parent")?;
        if element.parent_element().as_ref() != Some(parent.as_ref()) {
            parent.append_child(&element)?;
        }
        let look = match kind {
            BUTTON => "pointer-events:auto;cursor:pointer".to_string(),
            TEXT => textfield::style(
                &self.family.borrow(),
                number(10),
                number(11),
                number(12) as u32,
                number(13),
                op.get(14).as_bool() == Some(true),
            ),
            RANGE | SELECT | CHECK => "pointer-events:auto;opacity:0".to_string(),
            // (An `<img>` without a picture shows the broken image's frame: over a drawn face, a grey square.)
            IMAGE => "pointer-events:none;opacity:0".to_string(),
            _ => "pointer-events:none".to_string(),
        };
        element.style().set_css_text(&format!(
            "{BASE}left:{};top:{};width:{};height:{};{look}",
            px(number(6)),
            px(number(7)),
            px(number(8)),
            px(number(9)),
        ));
        // Attributes: what is said is set, what is no longer said goes.
        let attrs: Array = op.get(15).unchecked_into();
        let mut said = Vec::new();
        let mut options = String::new();
        for at in (0..attrs.length()).step_by(2) {
            let (attr, to) = (
                attrs.get(at).as_string().unwrap_or_default(),
                attrs.get(at + 1).as_string().unwrap_or_default(),
            );
            if attr == "options" {
                options = to;
                continue;
            }
            if element.get_attribute(&attr).as_deref() != Some(&to) {
                element.set_attribute(&attr, &to)?;
            }
            said.push(attr);
        }
        for gone in entry.attrs.iter().filter(|a| !said.contains(a)) {
            element.remove_attribute(gone)?;
        }
        if kind == CHECK {
            let on = element.get_attribute("aria-checked").as_deref() == Some("true");
            element.unchecked_ref::<HtmlInputElement>().set_checked(on);
        }
        entry.attrs = said;
        match kind {
            BUTTON | BOX => self.text(&element, &name)?,
            // (Parsed only when the path changed: its data is the client's own numbers.)
            PATH if entry.options != name => {
                element.set_inner_html(&format!(
                    "<svg class=ghost><path fill=none d=\"{name}\"/></svg>"
                ));
                entry.options = name;
            }
            PATH => {}
            // (A node that names itself in its attributes (`El::named`, the kit's images and portraits) has said it
            // above: an empty name must not take that name back, or the element loses it in the browser too.)
            _ if !name.is_empty() => element.set_attribute("aria-label", &name)?,
            _ => {}
        }
        if kind == SELECT {
            let chosen = || {
                worker::get(&element, "value")
                    .as_string()
                    .unwrap_or_default()
            };
            let choose = |value: &str| worker::set(&element, "value", &value.into());
            if entry.options != options {
                let before = chosen();
                element.set_inner_html("");
                for (at, words) in options.lines().enumerate() {
                    let option = self.document.create_element("option")?;
                    option.set_attribute("value", &at.to_string())?;
                    option.set_text_content(Some(words));
                    element.append_child(&option)?;
                }
                entry.options = options;
                // (The options are new: the chosen one is set again.)
                choose(value.as_ref().unwrap_or(&before));
            }
            if let Some(value) = value.as_ref().filter(|v| chosen() != **v) {
                choose(value);
            }
        }
        if let Some(input) = element.dyn_ref::<HtmlInputElement>() {
            if kind == RANGE {
                input.set_min(&self::number(number(10)));
                input.set_max(&self::number(number(11)));
                input.set_step(&self::number(number(12)));
            }
            // (Only when it differs: setting a focused field's value moves its caret.)
            if let Some(value) = value.filter(|v| input.value() != *v) {
                input.set_value(&value);
            }
        }
        self.nodes.borrow_mut().insert(id, entry);
        Ok(())
    }
}
