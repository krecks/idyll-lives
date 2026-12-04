//! The browser's own text (U-11D): an `OffscreenCanvas`'s 2D context (in the client worker or on the main thread alike)
//! measuring and rasterising the faces the TS takes from the system (`system-ui`, `ui-monospace`) and the letters its
//! face lacks, as Chrome draws them (`client-ui`'s `text::Browser`).

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{OffscreenCanvas, OffscreenCanvasRenderingContext2d};

/// A letter's coverage: its box from the pen (`left`, `top` upwards from the baseline), `width` × `height`, a byte a pixel.
pub struct Letter {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub struct CanvasText {
    canvas: OffscreenCanvas,
    ctx: OffscreenCanvasRenderingContext2d,
    /// The font the context is set to.
    font: String,
}

impl CanvasText {
    pub fn new() -> Result<CanvasText, JsValue> {
        let canvas = OffscreenCanvas::new(64, 64)?;
        // (Read back a letter at a time: kept on the CPU.)
        let options = js_sys::Object::new();
        js_sys::Reflect::set(&options, &"willReadFrequently".into(), &true.into())?;
        let ctx = canvas
            .get_context_with_context_options("2d", &options)?
            .ok_or_else(|| JsValue::from_str("no 2d context"))?
            .dyn_into()?;
        Ok(CanvasText {
            canvas,
            ctx,
            font: String::new(),
        })
    }

    fn font(&mut self, font: &str) {
        if self.font != font {
            self.ctx.set_font(font);
            self.font = font.to_string();
        }
    }

    /// The advance of `text` in the CSS `font`.
    pub fn width(&mut self, font: &str, text: &str) -> f32 {
        self.font(font);
        self.ctx
            .measure_text(text)
            .map_or(0.0, |m| m.width() as f32)
    }

    /// The face's ascent and descent.
    pub fn metrics(&mut self, font: &str) -> (f32, f32) {
        self.font(font);
        self.ctx.measure_text("x").map_or((0.0, 0.0), |m| {
            (
                m.font_bounding_box_ascent() as f32,
                m.font_bounding_box_descent() as f32,
            )
        })
    }

    /// `text` in `font`, its pen `x` (0 to 1) of a pixel along the baseline. None: no ink.
    pub fn raster(&mut self, font: &str, text: &str, x: f32) -> Option<Letter> {
        self.font(font);
        let m = self.ctx.measure_text(text).ok()?;
        let x = f64::from(x);
        // (A pixel of room round the ink the metrics say.)
        let left = (x - m.actual_bounding_box_left()).floor() as i32 - 1;
        let right = (x + m.actual_bounding_box_right()).ceil() as i32 + 1;
        let top = m.actual_bounding_box_ascent().ceil() as i32 + 1;
        let bottom = m.actual_bounding_box_descent().ceil() as i32 + 1;
        let (width, height) = ((right - left).max(0) as u32, (top + bottom).max(0) as u32);
        if width == 0 || height == 0 || width > 1024 || height > 1024 {
            return None;
        }
        if self.canvas.width() < width || self.canvas.height() < height {
            // (A canvas sized again forgets its context's state.)
            self.canvas.set_width(self.canvas.width().max(width));
            self.canvas.set_height(self.canvas.height().max(height));
            self.font.clear();
            self.font(font);
        }
        let (w, h) = (f64::from(width), f64::from(height));
        self.ctx.clear_rect(0.0, 0.0, w, h);
        self.ctx.set_fill_style_str("#000");
        self.ctx
            .fill_text(text, x - f64::from(left), f64::from(top))
            .ok()?;
        let rgba = self.ctx.get_image_data(0.0, 0.0, w, h).ok()?.data();
        let data: Vec<u8> = rgba.iter().skip(3).step_by(4).copied().collect();
        data.iter().any(|&a| a > 0).then_some(Letter {
            left,
            top,
            width,
            height,
            data,
        })
    }
}
