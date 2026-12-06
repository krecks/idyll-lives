//! The interface's text with the browser's own faces (`client_ui::text::Browser` by `client_web::text::CanvasText`).

use client_ui::text::{Browser, Mask, Text};
use client_web::text::CanvasText;

struct Canvas(CanvasText);

impl Browser for Canvas {
    fn width(&mut self, font: &str, text: &str) -> f32 {
        self.0.width(font, text)
    }

    fn metrics(&mut self, font: &str) -> (f32, f32) {
        self.0.metrics(font)
    }

    fn raster(&mut self, font: &str, text: &str, x: f32) -> Option<Mask> {
        let l = self.0.raster(font, text, x)?;
        Some(Mask {
            left: l.left,
            top: l.top,
            width: l.width,
            height: l.height,
            data: l.data,
        })
    }
}

/// `font` as the interface's text, the browser drawing the system's faces (none where it has no 2D canvas).
pub fn text(font: Vec<u8>) -> Option<Text> {
    let mut text = Text::new(font)?;
    if let Ok(canvas) = CanvasText::new() {
        text.set_browser(Box::new(Canvas(canvas)));
    }
    Some(text)
}
