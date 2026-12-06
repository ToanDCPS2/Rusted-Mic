//! `funkin.ui.freeplay.BGScrollingText`: an `FlxText` in the `5by7` font drawn
//! as a row of copies `placementOffset` apart that scrolls by `speed` px per
//! 60 fps frame, wrapping copies from one end to the other.

use std::rc::Rc;

use crate::gfx::ttf::TtfFont;
use crate::gfx::{Color, Gfx};

/// `FlxText` pads its field by 2 px on each side.
const GUTTER: f32 = 4.0;

pub struct Marquee {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub width_shit: f32,
    pub placement: f32,
    pub speed: f32,
    pub size: f32,
    pub color: Color,
    pub alpha: f32,
    pub visible: bool,
    font: Option<Rc<TtfFont>>,
    /// `_textPositions`: each copy's offset from (x, y).
    positions: Vec<f32>,
    frame_w: f32,
}

impl Marquee {
    /// `new BGScrollingText(x, y, text, widthShit, bold, size)`; `font` is `5by7`
    /// (bold or not).
    pub fn new(x: f32, y: f32, text: String, width_shit: f32, size: f32, font: Option<Rc<TtfFont>>) -> Self {
        let mut m = Self {
            x,
            y,
            text,
            width_shit,
            placement: 20.0,
            speed: 1.0,
            size,
            color: [1.0; 4],
            alpha: 1.0,
            visible: true,
            font,
            positions: Vec::new(),
            frame_w: 0.0,
        };
        m.regen();
        m
    }

    /// `frameWidth`: the text plus the field's gutters.
    pub fn frame_width(&self) -> f32 {
        self.frame_w
    }

    /// `frameHeight`.
    pub fn frame_height(&self) -> f32 {
        self.font.as_ref().map(|f| f.text_height(self.size, 1)).unwrap_or(self.size)
    }

    /// `updateText`: new text, copies laid out again from the start.
    pub fn update_text(&mut self, text: &str) {
        self.text = text.to_owned();
        self.regen();
    }

    fn regen(&mut self) {
        self.frame_w = self.font.as_ref().map(|f| f.measure(&self.text, self.size)).unwrap_or(0.0) + GUTTER;
        let needed = (self.width_shit / self.frame_w.max(1.0)).ceil().max(0.0) as usize + 1;
        // (i * frameWidth) + (i * 20): the first spacing is 20 whatever placementOffset is.
        self.positions = (0..needed).map(|i| i as f32 * self.frame_w + i as f32 * 20.0).collect();
    }

    pub fn update(&mut self, elapsed: f32) {
        let fw = self.frame_w;
        // Iterates the live array by index, as Haxe does after a re-sort.
        let mut i = 0;
        while i < self.positions.len() {
            self.positions[i] -= self.speed * (elapsed / (1.0 / 60.0));
            if self.speed > 0.0 {
                if self.positions[i] < -fw {
                    self.positions[i] = self.positions[self.positions.len() - 1] + fw + self.placement;
                    self.sort();
                }
            } else if self.positions[i] > fw * 2.0 {
                self.positions[i] = self.positions[0] - fw - self.placement;
                self.sort();
            }
            i += 1;
        }
    }

    fn sort(&mut self) {
        self.positions.sort_by(|a, b| a.total_cmp(b));
    }

    pub fn draw(&self, gfx: &mut Gfx) {
        let Some(font) = &self.font else { return };
        if !self.visible || self.alpha <= 0.0 {
            return;
        }
        let c = [self.color[0], self.color[1], self.color[2], self.alpha];
        for p in &self.positions {
            font.draw(gfx, &self.text, self.x + p, self.y, self.size, c);
        }
    }
}
