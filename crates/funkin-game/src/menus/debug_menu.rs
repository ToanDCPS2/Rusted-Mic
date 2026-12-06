//! `DebugMenuSubState`: the debug menu over the main menu (DEBUG_MENU, `` ` ``).
//! The chart editor is its only working entry; the other editors aren't ported.

use std::sync::Arc;

use winit::keyboard::KeyCode;

use crate::assets::Assets;
use crate::audio::{Audio, Pcm};
use crate::gfx::text::Font;
use crate::gfx::{Gfx, TexId};

pub enum DebugAction {
    None,
    Close,
    ChartEditor,
}

pub struct DebugMenu {
    items: Vec<(&'static str, bool)>,
    selected: usize,
    bg: Option<TexId>,
    scroll: Option<Arc<Pcm>>,
    confirm: Option<Arc<Pcm>>,
    cancel: Option<Arc<Pcm>>,
    /// Camera y following the selected item.
    cam_y: f32,
}

impl DebugMenu {
    pub fn new(gfx: &mut Gfx, assets: &Assets) -> Self {
        Self {
            // (name, available)
            items: vec![("CHART EDITOR", true)],
            selected: 0,
            bg: assets.texture(gfx, "menuDesat").ok(),
            scroll: assets.sound("scrollMenu"),
            confirm: assets.sound("confirmMenu"),
            cancel: assets.sound("cancelMenu"),
            cam_y: 0.0,
        }
    }

    pub fn key(&mut self, code: KeyCode, audio: &Audio) -> DebugAction {
        let play = |s: &Option<Arc<Pcm>>| {
            if let Some(p) = s {
                audio.play_sfx(p.clone(), 1.0);
            }
        };
        match code {
            KeyCode::ArrowUp | KeyCode::KeyW => {
                self.selected = (self.selected + self.items.len() - 1) % self.items.len();
                play(&self.scroll);
                DebugAction::None
            }
            KeyCode::ArrowDown | KeyCode::KeyS => {
                self.selected = (self.selected + 1) % self.items.len();
                play(&self.scroll);
                DebugAction::None
            }
            KeyCode::Enter | KeyCode::Space => {
                play(&self.confirm);
                match self.items[self.selected] {
                    ("CHART EDITOR", true) => DebugAction::ChartEditor,
                    _ => DebugAction::None,
                }
            }
            KeyCode::Escape | KeyCode::Backspace => {
                play(&self.cancel);
                DebugAction::Close
            }
            _ => DebugAction::None,
        }
    }

    pub fn update(&mut self, dt: f32) {
        let target = 100.0 + self.selected as f32 * 100.0 - 300.0;
        self.cam_y += (target - self.cam_y) * (1.0 - (-dt * 60.0 * 0.06).exp());
    }

    pub fn draw(&self, gfx: &mut Gfx, font: &Font) {
        // Green background (`menuBG.color = 0xFF4CAF50`).
        let tint = [0x4C as f32 / 255.0, 0xAF as f32 / 255.0, 0x50 as f32 / 255.0, 1.0];
        match self.bg {
            Some(bg) => {
                let (w, h) = gfx.texture_size(bg);
                let sc = 1.1 * 1280.0 / w;
                gfx.sprite(bg, (1280.0 - w * sc) / 2.0, (720.0 - h * sc) / 2.0, sc, tint);
            }
            None => gfx.rect(0.0, 0.0, 1280.0, 720.0, tint),
        }
        for (i, (name, ok)) in self.items.iter().enumerate() {
            let alpha = if i == self.selected { 1.0 } else { 0.6 };
            let a = if *ok { alpha } else { alpha * 0.5 };
            font.draw_centered(gfx, name, 640.0, 100.0 + i as f32 * 100.0 - self.cam_y, 1.0, [1.0, 1.0, 1.0, a]);
        }
    }
}
