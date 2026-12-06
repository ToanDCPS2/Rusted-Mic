//! `CharacterUnlockState`: "You can now play as Pico." after a week that
//! unlocked a playable character.

use crate::assets::Assets;
use super::Music;
use crate::audio::Audio;
use crate::gfx::ttf::TtfFont;
use crate::gfx::{Gfx, TexId, VIEW_H, VIEW_W};
use crate::health_icon::HealthIcon;

/// `DIALOG_COLOR`.
const DIALOG_COLOR: [u8; 3] = [0x43, 0x44, 0xF6];
/// The scale-in: `FlxTween.num(0, 1, 0.75, elasticOut)`.
const POP_SECS: f64 = 0.75;
/// `startClose`: `FlxG.camera.fade(BLACK, 0.75)`.
const CLOSE_FADE: f32 = 0.75;
const FONT_SIZE: f32 = 32.0;

pub struct UnlockScreen {
    text: String,
    bg: Option<(TexId, f32, f32)>,
    icon: Option<HealthIcon>,
    t: f32,
    closing: Option<f32>,
}

impl UnlockScreen {
    /// `name`: the playable character's name; `icon_char`: its first owned character.
    pub fn new(gfx: &mut Gfx, assets: &Assets, audio: &Audio, music: &mut Music, font: Option<&TtfFont>, name: &str, icon_char: &str) -> Self {
        // handleMusic.
        music.stop(audio);
        if let Some(s) = assets.sound("default:confirmMenu") {
            audio.play_sfx(s, 1.0);
        }
        let text = format!("You can now play as     {name}.");
        // The dialog is the text's size plus 16 px all round, with 16 px round corners.
        let bg = font.map(|f| {
            let w = (f.width(gfx, &text, FONT_SIZE) + 4.0 + 32.0).floor();
            let h = (f.text_height(FONT_SIZE, 1) + 32.0).floor();
            (gfx.upload_rgba(w as u32, h as u32, &round_rect(w as u32, h as u32, 8.0)), w, h)
        });
        let mut icon = HealthIcon::load(gfx, assets, icon_char, true);
        if let Some(i) = &mut icon {
            i.snap_size(0.5);
        }
        Self { text, bg, icon, t: 0.0, closing: None }
    }

    /// Accept / Back.
    pub fn close(&mut self) {
        if self.closing.is_none() {
            self.closing = Some(self.t);
        }
    }

    /// True once the fade to black is over.
    pub fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.closing.is_some_and(|c| self.t - c >= CLOSE_FADE)
    }

    pub fn draw(&self, gfx: &mut Gfx, font: Option<&TtfFont>) {
        gfx.begin([0.0, 0.0, 0.0, 1.0]);
        let s = funkin_core::camera::ease("elasticOut", self.t as f64 / POP_SECS) as f32;
        if let Some((tex, w, h)) = self.bg {
            // screenCenter; each member of the group scales about its own centre.
            let (x, y) = (((VIEW_W - w) / 2.0).floor(), ((VIEW_H - h) / 2.0).floor());
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            gfx.image(tex, [0.0, 0.0, w, h], cx - w * s / 2.0, cy - h * s / 2.0, w * s, h * s, [1.0; 4]);
            if let Some(f) = font {
                let (tx, ty) = (x + 16.0, y + 16.0);
                let tw = f.width(gfx, &self.text, FONT_SIZE) + 4.0;
                let th = f.text_height(FONT_SIZE, 1);
                let (ox, oy) = (tx + tw / 2.0 - tw * s / 2.0, ty + th / 2.0 - th * s / 2.0);
                f.draw_scaled(gfx, &self.text, ox, oy, FONT_SIZE, s, s, [1.0; 4]);
            }
            if let Some(i) = &self.icon {
                // `healthIcon.size.set(0.5 * s)`: re-snapped from its top-left corner.
                i.draw_scaled(gfx, x + 390.0, y + 6.0, s, Some(true));
            }
        }
        if let Some(c) = self.closing {
            let k = ((self.t - c) / CLOSE_FADE).clamp(0.0, 1.0);
            gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, k]);
        }
    }
}

/// `drawRoundRect(0, 0, w, h, 16, 16, DIALOG_COLOR)` on a transparent bitmap.
fn round_rect(w: u32, h: u32, r: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (r - px).max(px - (w as f32 - r)).max(0.0);
            let dy = (r - py).max(py - (h as f32 - r)).max(0.0);
            let d = (dx * dx + dy * dy).sqrt();
            let a = (r + 0.5 - d).clamp(0.0, 1.0);
            out.extend_from_slice(&[DIALOG_COLOR[0], DIALOG_COLOR[1], DIALOG_COLOR[2], (a * 255.0) as u8]);
        }
    }
    out
}
