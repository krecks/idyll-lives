//! The text-field bridge (RUST-PLAN.md 4.2, U-01): a text field of the interface is a real `<input>` in the ARIA
//! mirror, placed over the drawn field. Without the focus it is transparent and the interface draws the text; with
//! it (`live`, said by the client on the focus reported here) it is the field: its text shows in the same face,
//! size, weight and colour, and the caret, the selection, the composition window, paste and the right-click menu
//! are the browser's. What is typed goes to the client as the whole value on every `input` event, a composition's
//! unfinished text included.

use crate::events::on;
use crate::mirror::{self, COMPOSING, FOCUS, VALUE};
use client_web::worker::Link;
use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlInputElement};

/// The field for node `id`, with its listeners.
pub fn make(document: &Document, link: &Link, id: u32) -> Result<HtmlInputElement, JsValue> {
    let input: HtmlInputElement = document.create_element("input")?.unchecked_into();
    input.set_type("text");
    input.set_attribute("autocomplete", "off")?;
    input.set_attribute("spellcheck", "false")?;
    {
        let (link, field) = (link.clone(), input.clone());
        on(&input, "input", false, move |_: web_sys::Event| {
            mirror::tell(&link, VALUE, id, &field.value().into());
        })?;
    }
    for (name, kind, state) in [
        ("focus", FOCUS, true),
        ("blur", FOCUS, false),
        ("compositionstart", COMPOSING, true),
        ("compositionend", COMPOSING, false),
    ] {
        let link = link.clone();
        on(&input, name, false, move |_: web_sys::Event| {
            mirror::tell(&link, kind, id, &state.into());
        })?;
    }
    Ok(input)
}

/// The field's CSS after its place: the face as the interface draws it, the text shown only while `live`.
pub fn style(family: &str, size: f64, weight: f64, color: u32, pad: f64, live: bool) -> String {
    let ink = if live {
        format!("#{color:06x}")
    } else {
        "transparent".into()
    };
    format!(
        "pointer-events:auto;outline:none;padding:0 {pad};font:{weight} {size} '{family}',system-ui,sans-serif;\
         color:{ink};caret-color:{ink};-webkit-font-smoothing:antialiased",
        pad = mirror::px(pad),
        weight = mirror::number(weight),
        size = mirror::px(size),
    )
}
