//! The image resolver: a card's pictures name images by id, and the app hands the card what
//! each id draws. An id it cannot find draws a placeholder in the picture's box ("Picture not
//! available"), so a card never reads a file or the network itself.

use std::collections::HashMap;

use rune::Pixels;

use crate::doc::Picture;

/// What resolves a picture's `image` id.
pub trait ImageSource {
    fn get(&self, id: &str) -> Option<&Pixels>;
}

/// Images by id, filled by the app (a scene builds its fixtures in with `include_bytes!`).
#[derive(Default)]
pub struct Images(HashMap<String, Pixels>);

impl Images {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, id: impl Into<String>, pixels: Pixels) {
        self.0.insert(id.into(), pixels);
    }
}

impl ImageSource for Images {
    fn get(&self, id: &str) -> Option<&Pixels> {
        self.0.get(id)
    }
}

/// No images: every picture draws its placeholder.
pub struct NoImages;

impl ImageSource for NoImages {
    fn get(&self, _: &str) -> Option<&Pixels> {
        None
    }
}

impl Picture {
    /// The picture's box (points) in a card `width` wide: its own size, scaled down to fit and
    /// never up, keeping its shape. No room (or a picture with no size, which reading a card
    /// refuses) gives no box.
    pub fn fit(&self, width: f32) -> (f32, f32) {
        let (w, h) = (self.width as f32, self.height as f32);
        if w <= 0.0 || h <= 0.0 || width <= 0.0 {
            return (0.0, 0.0);
        }
        let scale = (width / w).min(1.0);
        (w * scale, h * scale)
    }
}

#[cfg(test)]
mod tests;
