//! How the kit meets the shell: what happened on a mirror element, and the interface's ops as the shell takes them.

use super::*;

/// What happened on a mirror element: `[kind, id, value]` as the shell's `mirror.rs` numbers them.
pub fn heard(event: &Array) -> Option<Heard> {
    let id = event.get(1).as_f64()? as u32;
    let value = event.get(2);
    Some(match event.get(0).as_f64()? as u32 {
        0 => Heard::Activate(id),
        1 => Heard::Value(id, value.as_string()?),
        2 => Heard::Focus(id, value.as_bool()?),
        3 => Heard::Composing(id, value.as_bool()?),
        _ => return None,
    })
}

/// The mirror's ops as the shell's `mirror.rs` reads them.
pub fn encode(ops: &[Op]) -> Array {
    ops.iter()
        .map(|op| match op {
            Op::Remove(id) => Array::of2(&1.into(), &(*id).into()),
            Op::Order(parent, ids) => {
                let ids: Array = ids.iter().map(|id| JsValue::from(*id)).collect();
                Array::of3(&3.into(), &(*parent).into(), &ids)
            }
            Op::Focus(id) => Array::of2(&4.into(), &(*id).into()),
            Op::Set { node, value } => {
                let (kind, extra): (u32, [JsValue; 5]) = match node.kind {
                    // (A checkbox is an `<input type="checkbox">`: the tools look for one.)
                    Kind::Button
                        if node
                            .attrs
                            .iter()
                            .any(|(k, v)| *k == "role" && v == "checkbox") =>
                    {
                        (7, Default::default())
                    }
                    Kind::Button => (0, Default::default()),
                    Kind::Text {
                        size,
                        weight,
                        color,
                        pad,
                        live,
                    } => (
                        1,
                        [
                            size.into(),
                            weight.into(),
                            color.into(),
                            pad.into(),
                            live.into(),
                        ],
                    ),
                    Kind::Range { min, max, step } => (
                        2,
                        [
                            min.into(),
                            max.into(),
                            step.into(),
                            JsValue::NULL,
                            JsValue::NULL,
                        ],
                    ),
                    // (An image is an `<img>`: the tools look for one in a face.)
                    Kind::Box if node.attrs.iter().any(|(k, v)| *k == "role" && v == "img") => {
                        (5, Default::default())
                    }
                    Kind::Box => (3, Default::default()),
                    Kind::Select => (4, Default::default()),
                    Kind::Path => (6, Default::default()),
                };
                let set = Array::of5(
                    &0.into(),
                    &node.id.into(),
                    &node.parent.into(),
                    &kind.into(),
                    &node.name.as_str().into(),
                );
                // (Null: the element keeps the value it holds.)
                set.push(
                    &value
                        .then(|| JsValue::from(node.value.as_str()))
                        .unwrap_or(JsValue::NULL),
                );
                for v in node.rect {
                    set.push(&v.into());
                }
                for v in &extra {
                    set.push(v);
                }
                let attrs = Array::new();
                for (name, value) in &node.attrs {
                    attrs.push(&(*name).into());
                    attrs.push(&value.as_str().into());
                }
                set.push(&attrs);
                set
            }
        })
        .collect()
}
