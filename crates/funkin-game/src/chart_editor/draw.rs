//! Drawing the chart editor's world layer: the background, the grid
//! (`gridTiledSprite`), the measure ticks, notes, holds, events, selection
//! squares, the playhead, the note preview, health icons and waveforms. The
//! HaxeUI layer comes from [`super::ui`] commands built in [`super::panels`].

use funkin_core::editor::util::{self, swap_column};
use funkin_core::editor::{EVENT_COLUMN, STRUMLINE_SIZE};
use funkin_core::song::SongNoteData;

use super::ui::{self, argb};
use super::*;
use crate::gfx::ttf::TtfFont;
use crate::gfx::Affine;
use crate::notestyle::NoteSkin;

/// `PLAYHEAD_COLOR`.
const PLAYHEAD_COLOR: u32 = 0xC0BD0231;
/// `Strumline.STRUMLINE_SIZE`: hold trails are scaled by `GRID_SIZE / 104`.
const STRUMLINE_PX: f32 = 104.0;
/// Custom UI command ids (`Cmd::Custom`).
pub(crate) const CUSTOM_PREVIEW_PLAYER: u32 = 0;
pub(crate) const CUSTOM_PREVIEW_OPPONENT: u32 = 1;
pub(crate) const CUSTOM_EVENT_DEFAULT: u32 = 2;
/// `1000 + i` draws `custom_tex[i]` stretched over the rect.
pub(crate) const CUSTOM_TEX_BASE: u32 = 1000;
/// `2000 + i` draws the event icon of `custom_events[i]`.
pub(crate) const CUSTOM_EVENT_BASE: u32 = 2000;

/// `FlxTextBorderStyle.OUTLINE` with a colour.
#[allow(clippy::too_many_arguments)]
pub(crate) fn outlined(gfx: &mut Gfx, f: &TtfFont, s: &str, x: f32, y: f32, size: f32, col: [f32; 4], border: [f32; 4], bw: f32) {
    for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
        f.draw(gfx, s, x + dx * bw, y + dy * bw, size, border);
    }
    f.draw(gfx, s, x, y, size, col);
}

/// A `FlxSliceSprite` of the selection-square bitmap: a 1 px border round a fill.
fn slice_box(gfx: &mut Gfx, r: [f32; 4], fill: [f32; 4], border: [f32; 4]) {
    if r[2] <= 0.0 || r[3] <= 0.0 {
        return;
    }
    let t = 1.0f32.min(r[2] / 2.0).min(r[3] / 2.0);
    gfx.rect(r[0] + t, r[1] + t, r[2] - 2.0 * t, r[3] - 2.0 * t, fill);
    gfx.rect(r[0], r[1], r[2], t, border);
    gfx.rect(r[0], r[1] + r[3] - t, r[2], t, border);
    gfx.rect(r[0], r[1] + t, t, r[3] - 2.0 * t, border);
    gfx.rect(r[0] + r[2] - t, r[1] + t, t, r[3] - 2.0 * t, border);
}

/// Where a note is drawn this frame (`overrideStepTime` / `overrideData`).
struct Placed {
    col: i32,
    step: f64,
    len_steps: f64,
}

impl ChartEditor {
    fn event_icon(&self, kind: &str) -> Option<&Atlas> {
        self.event_icons.get(kind).and_then(|a| a.as_ref()).or_else(|| self.event_icons.get("Default").and_then(|a| a.as_ref()))
    }

    /// Load event icons the chart and the menus use (`ChartEditorEventSprite.buildFrames`).
    pub fn prepare_draw(&mut self, gfx: &mut Gfx) {
        let mut kinds: Vec<String> = self.s.events().iter().map(|e| e.event_kind.clone()).collect();
        kinds.push("Default".into());
        kinds.push(self.s.event_kind_to_place.clone());
        kinds.extend(self.schemas.iter().map(|s| s.id.clone()));
        for k in kinds {
            if self.event_icons.contains_key(&k) {
                continue;
            }
            let spec = format!("ui/chart-editor/events/{k}");
            let atlas = funkin_core::vfs::is_file(&self.assets.image_path(&spec)).then(|| self.assets.atlas(gfx, &spec).ok()).flatten();
            self.event_icons.insert(k, atlas);
        }
    }

    pub fn draw(&self, gfx: &mut Gfx, skin: &NoteSkin) {
        let font = self.font.as_deref();
        gfx.begin([0.0, 0.0, 0.0, 1.0]);
        // `menuBG`: menuDesat at 110% of the screen width, tinted by theme.
        let tint = if self.theme_dark { argb(0xFF361E60) } else { argb(0xFF673AB7) };
        match self.bg {
            Some(bg) => {
                let (w, h) = gfx.texture_size(bg);
                let sc = 1280.0 * 1.1 / w;
                gfx.sprite(bg, (1280.0 - w * sc) / 2.0, (720.0 - h * sc) / 2.0, sc, tint);
            }
            None => gfx.rect(0.0, 0.0, 1280.0, 720.0, tint),
        }
        // zIndex order: waveforms (0), grid (10), ticks (20), ghosts (21-22),
        // notes and events (25), selection squares (26), playhead, icons and
        // the note preview (30-31), the copy text (120), then HaxeUI.
        self.draw_waveforms(gfx);
        self.draw_grid(gfx);
        self.draw_measure_ticks(gfx, font);
        self.draw_items(gfx, skin, font);
        self.draw_playhead(gfx);
        self.draw_health_icons(gfx);
        self.draw_note_preview(gfx);
        self.draw_selection_box(gfx);
        self.draw_copy_notif(gfx, font);
        self.draw_subtitles(gfx, font);
        let ui_font = self.ui_font.as_deref().or(font);
        let wins = [self.win.player_preview.rect, self.win.opponent_preview.rect];
        ui::draw_cmds(gfx, ui_font, &self.cmds, &mut |gfx, id, r| match id {
            CUSTOM_PREVIEW_PLAYER | CUSTOM_PREVIEW_OPPONENT => {
                let i = id as usize;
                if let Some(p) = self.previews.get(i).and_then(|p| p.as_ref()) {
                    let _ = wins;
                    // The character sits at the top-left of the toolbox's content.
                    let cam = crate::menus::screen_camera(-r[0], -r[1]);
                    p.ch.actor.draw(gfx, &cam);
                }
            }
            CUSTOM_EVENT_DEFAULT => self.draw_event_in(gfx, "Default", r, 1.0),
            _ if id >= CUSTOM_EVENT_BASE => {
                if let Some(k) = self.custom_events.get((id - CUSTOM_EVENT_BASE) as usize) {
                    self.draw_event_in(gfx, k, r, 1.0);
                }
            }
            _ if id >= CUSTOM_TEX_BASE => {
                if let Some(&t) = self.custom_tex.get((id - CUSTOM_TEX_BASE) as usize) {
                    let (w, h) = gfx.texture_size(t);
                    let sc = (r[2] / w).min(r[3] / h);
                    gfx.sprite(t, r[0] + (r[2] - w * sc) / 2.0, r[1] + (r[3] - h * sc) / 2.0, sc, [1.0, 1.0, 1.0, 1.0]);
                }
            }
            _ => {}
        });
    }

    /// An event icon fitted into `r` (HaxeUI button icons).
    fn draw_event_in(&self, gfx: &mut Gfx, kind: &str, r: [f32; 4], alpha: f32) {
        if let Some((a, fi)) = self.event_frame(kind) {
            let f = &a.frames[fi];
            let fw = if f.frame_w > 0.0 { f.frame_w } else { f.w };
            let fh = if f.frame_h > 0.0 { f.frame_h } else { f.h };
            let sc = (r[2] / fw.max(1.0)).min(r[3] / fh.max(1.0)).min(1.0);
            a.draw(gfx, fi, r[0] + (r[2] - fw * sc) / 2.0, r[1] + (r[3] - fh * sc) / 2.0, sc, [1.0, 1.0, 1.0, alpha]);
        }
    }

    /// The frame an event sprite rests on: the end of its `'${kind}0'` animation.
    fn event_frame(&self, kind: &str) -> Option<(&Atlas, usize)> {
        let a = self.event_icon(kind)?;
        if a.frames.is_empty() {
            return None;
        }
        let k = if self.event_icons.get(kind).and_then(|a| a.as_ref()).is_some() { kind } else { "Default" };
        let prefix = format!("{k}0");
        let fi = a.frames.iter().rposition(|f| f.name.starts_with(&prefix)).unwrap_or(0);
        Some((a, fi))
    }

    /// `audioWaveforms`: each vocal track under its health icon, 2 cells wide
    /// and 16 steps tall, white (`WaveformSprite`, VERTICAL), starting at the
    /// scroll position.
    fn draw_waveforms(&self, gfx: &mut Gfx) {
        if !self.show_waveforms {
            return;
        }
        let (w, h, y0) = (G * 2.0, G * 16.0, GRID_INITIAL_Y_POS.max(GRID_INITIAL_Y_POS - GRID_TOP_PAD));
        let start = self.scroll_ms() / 1000.0;
        let dur = self.s.conductor.step_length_ms() * 16.0 / 1000.0;
        // Under each icon where it rests: the opponent's icon grows leftwards
        // as it bops, and the waveform mustn't move with it.
        let opp_w = self.icons[1].as_ref().map(|ic| ic.base_width()).unwrap_or(G * 2.0);
        let xs = [GRID_X_POS + GRID_W, GRID_X_POS - PLAYHEAD_SCROLL_AREA_WIDTH - opp_w];
        for (wave, x) in self.waves.iter().zip(xs) {
            let Some(wave) = wave else { continue };
            let per_px = dur / h as f64;
            let center = x + w / 2.0;
            for py in 0..h as i32 {
                let a = start + py as f64 * per_px;
                let Some((lo, hi)) = wave.range(a, a + per_px) else { continue };
                let left = (center + lo.max(-1.0) * w / 2.0).min(center - 0.5);
                let right = (center + hi.min(1.0) * w / 2.0).max(center + 0.5);
                gfx.rect(left, y0 + py as f32, right - left, 1.0, [1.0, 1.0, 1.0, 1.0]);
            }
        }
    }

    /// `Subtitles` (0, 78): VCR 30 lines centred above the bottom, on a half-black box.
    fn draw_subtitles(&self, gfx: &mut Gfx, font: Option<&TtfFont>) {
        if !self.show_subtitles || self.subtitles.is_empty() {
            return;
        }
        let Some(f) = font else { return };
        let t = self.playhead_ms();
        let mut lines: Vec<&str> = vec![];
        for sub in self.subtitles.iter().filter(|s| t >= s.start && t <= s.end) {
            lines.extend(sub.text.lines());
        }
        if lines.is_empty() {
            return;
        }
        let line_h = 34.0;
        let h = lines.len() as f32 * line_h + 4.0;
        let w = lines.iter().map(|l| f.measure(l, 30.0)).fold(0.0, f32::max) + 4.0;
        let y = 720.0 - h - 78.0;
        gfx.rect((1280.0 - w) / 2.0, y, w, h, [0.0, 0.0, 0.0, 0.5]);
        for (i, l) in lines.iter().enumerate() {
            let lw = f.measure(l, 30.0);
            f.draw(gfx, l, (1280.0 - lw) / 2.0, y + 2.0 + i as f32 * line_h, 30.0, [1.0, 1.0, 1.0, 1.0]);
        }
    }

    /// `gridTiledSprite`: a checkerboard with 6 px selection borders between
    /// cells (halved at the outer edges) and strumline dividers after columns
    /// 4 and 8, as tall as the song.
    fn draw_grid(&self, gfx: &mut Gfx) {
        let (c1, c2, c3, div) = if self.theme_dark {
            (argb(0xFF181919), argb(0xFF202020), argb(0xFF262A2A), argb(0xFFC4C4C4))
        } else {
            (argb(0xFFE7E6E6), argb(0xFFF8F8F8), argb(0xFFD9D5D5), argb(0xFF111111))
        };
        let top = self.grid_top();
        let len_px = self.song_px() as f32;
        let y_start = top.max(0.0);
        let y_end = (top + len_px).min(720.0);
        if y_end <= y_start {
            return;
        }
        let first = ((y_start - top) / G).floor() as i64;
        let last = ((y_end - top) / G).ceil() as i64;
        for row in first..last {
            let y = top + row as f32 * G;
            let (ya, yb) = (y.max(y_start), (y + G).min(y_end));
            if yb <= ya {
                continue;
            }
            for col in 0..COLUMNS {
                let c = if (row + col as i64) % 2 == 0 { c1 } else { c2 };
                gfx.rect(GRID_X_POS + col as f32 * G, ya, G, yb - ya, c);
            }
        }
        let bw = GRID_SELECTION_BORDER_WIDTH;
        for row in first..=last {
            let y = top + row as f32 * G - bw / 2.0;
            let (ya, yb) = (y.max(y_start).max(top), (y + bw).min(y_end));
            if yb > ya {
                gfx.rect(GRID_X_POS, ya, GRID_W, yb - ya, c3);
            }
        }
        for col in 0..=COLUMNS {
            let strum = col % STRUMLINE_SIZE == 0 && col > 0 && col < COLUMNS;
            let x = GRID_X_POS + col as f32 * G - bw / 2.0;
            let (xa, xb) = (x.max(GRID_X_POS), (x + bw).min(GRID_X_POS + GRID_W));
            gfx.rect(xa, y_start, xb - xa, y_end - y_start, if strum { div } else { c3 });
        }
    }

    /// `ChartEditorMeasureTicks`: a column left of the grid tiled every 16
    /// steps (measure, beat and step ticks), with measure numbers and
    /// dividers across the grid for the measures around the scroll position.
    fn draw_measure_ticks(&self, gfx: &mut Gfx, font: Option<&TtfFont>) {
        let (back, div) = if self.theme_dark { (argb(0xFF484848), argb(0xFFC4C4C4)) } else { (argb(0xFFC1C1C1), argb(0xFF111111)) };
        let top = self.grid_top();
        let len_px = self.song_px() as f32;
        let x = GRID_X_POS - G;
        let (y_start, y_end) = (top.max(0.0), (top + len_px).min(720.0));
        if y_end <= y_start {
            return;
        }
        gfx.rect(x, y_start, G, y_end - y_start, back);
        let clip = |gfx: &mut Gfx, rx: f32, ry: f32, rw: f32, rh: f32| {
            let (a, b) = (ry.max(y_start), (ry + rh).min(y_end));
            if b > a {
                gfx.rect(rx, a, rw, b - a, div);
            }
        };
        let first = ((y_start - top) / G).floor() as i64 - 1;
        let last = ((y_end - top) / G).ceil() as i64 + 1;
        for step in first.max(0)..=last {
            let y = top + step as f32 * G;
            match step % 16 {
                0 => clip(gfx, x, y - 3.0, G, 6.0),
                s if s % 4 == 0 => clip(gfx, x, y - 2.0, G * 2.0 / 3.0, 4.0),
                _ => clip(gfx, x, y - 1.0, G / 3.0, 2.0),
            }
        }
        // `updateMeasureNumbers`: five measures from the one before the scroll position.
        let c = &self.s.conductor;
        let current = c.time_in_measures(self.scroll_ms()).floor().max(0.0) as i64;
        for i in 0..5 {
            let m = current + i - 1;
            if m < 0 {
                continue;
            }
            let px = (c.time_in_steps(c.measure_time_in_ms(m as f64)) * G as f64) as f32;
            if px > len_px {
                break;
            }
            let y = px + top;
            if y > 720.0 + G / 2.0 {
                break;
            }
            if px + 24.0 <= len_px {
                if let Some(f) = font {
                    outlined(gfx, f, &format!("{}", m + 1), x, y + 2.0, 20.0, [1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0], 1.0);
                }
            }
            gfx.rect(x + G, y - 3.0, GRID_W, 6.0, div);
        }
    }

    fn draw_note_sprite(&self, gfx: &mut Gfx, skin: &NoteSkin, data: i32, x: f32, y: f32, alpha: f32, scale: f32, angle: f32) {
        let lane = data.rem_euclid(4) as usize;
        let fi = skin.note_frames[lane];
        let Some(fr) = skin.notes.frames.get(fi) else { return };
        let fw = if fr.frame_w > 0.0 { fr.frame_w } else { fr.w };
        let fh = if fr.frame_h > 0.0 { fr.frame_h } else { fr.h };
        // `setGraphicSize(GRID_SIZE, 0)` + `updateHitbox()`.
        let sc = G / fw.max(1.0);
        let (cx, cy) = (x + G / 2.0, y + fh * sc / 2.0);
        // `renderedNotes.flipX = isViewDownscroll`.
        let m = Affine::translate(cx, cy)
            .then(&Affine::rotate_deg(angle))
            .then(&Affine::scale(sc * scale, sc * scale))
            .then(&Affine::translate(-fw / 2.0, -fh / 2.0));
        skin.notes.draw_xf(gfx, fi, &m, self.downscroll, [1.0, 1.0, 1.0, alpha]);
    }

    /// `ChartEditorHoldNoteSprite` (a `SustainTrail`): from the middle of the
    /// note's cell down `len_px`, `holdScale * 0.7 * GRID_SIZE / 104` zoom.
    fn draw_hold(&self, gfx: &mut Gfx, skin: &NoteSkin, data: i32, x: f32, y: f32, len_px: f32, alpha: f32) {
        if len_px <= 0.0 {
            return;
        }
        let (tw, th) = gfx.texture_size(skin.hold);
        let lane = data.rem_euclid(4) as f32;
        let zoom = skin.hold_scale * 0.7 * (G / STRUMLINE_PX);
        let (end_offset, bottom_clip) = if skin.hold_pixel { (1.0, 1.0) } else { (0.5, 0.9) };
        let col_w = tw / 8.0;
        let w = col_w * zoom;
        let cx = x + G / 2.0;
        let y0 = y + G / 2.0;
        let tile = th * zoom;
        let color = [1.0, 1.0, 1.0, alpha];
        let (x0, x1) = (cx - w / 2.0, cx + w / 2.0);
        let (u_body, u_cap) = (lane * 2.0 * col_w, (lane * 2.0 + 1.0) * col_w);
        let mut seg = |u: f32, d0: f32, d1: f32, v0: f32, v1: f32| {
            let (a, b) = (y0 + d0, y0 + d1);
            gfx.quad(skin.hold, [u, v0 * th, col_w, (v1 - v0) * th], [[x0, a], [x1, a], [x1, b], [x0, b]], color);
        };
        let bottom_h = tile * end_offset;
        let part = len_px - bottom_h;
        if part > 0.0 {
            let mut end = part;
            while end > 0.0 {
                let start = (end - tile).max(0.0);
                seg(u_body, start, end, 1.0 - (end - start) / tile, 1.0);
                end = start;
            }
        }
        let cap_v0 = if part > 0.0 { 0.0 } else { (bottom_h - len_px) / tile };
        seg(u_cap, part.max(0.0), len_px + tile * (bottom_clip - end_offset), cap_v0, bottom_clip);
    }

    fn draw_event_icon(&self, gfx: &mut Gfx, kind: &str, x: f32, y: f32, alpha: f32, scale: f32, angle: f32) {
        if let Some((a, fi)) = self.event_frame(kind) {
            // `setGraphicSize(GRID_SIZE)` + `updateHitbox()`.
            let f = &a.frames[fi];
            let fw = if f.frame_w > 0.0 { f.frame_w } else { f.w };
            let fh = if f.frame_h > 0.0 { f.frame_h } else { f.h };
            let sc = G / fw.max(1.0);
            a.draw_centered_xf(gfx, fi, x + G / 2.0, y + fh * sc / 2.0, sc * scale, sc * scale, angle, [1.0, 1.0, 1.0, alpha]);
        }
    }

    /// The copy bounce (`CopyItemsCommand`): ×1.2 easing back over 0.7 s,
    /// ±10° easing back over 0.8 s, both `elasticOut`.
    fn bounce(&self, key: f64, note: Option<&SongNoteData>, event: Option<&funkin_core::song::SongEventData>) -> (f32, f32) {
        let Some((notes, events, t)) = &self.copy_bounce else { return (1.0, 0.0) };
        let hit = note.is_some_and(|n| notes.iter().any(|o| util::note_eq(o, n))) || event.is_some_and(|e| events.iter().any(|o| o == e));
        if !hit {
            return (1.0, 0.0);
        }
        let ease = |d: f32| funkin_core::camera::ease("elasticOut", (*t / d).min(1.0) as f64) as f32;
        // `FlxG.random.bool()`: a stable coin per item.
        let sign = if (key.to_bits() >> 7) & 1 == 0 { -1.0 } else { 1.0 };
        (1.2 + (1.0 - 1.2) * ease(0.7), sign * 10.0 * (1.0 - ease(0.8)))
    }

    fn draw_items(&self, gfx: &mut Gfx, skin: &NoteSkin, font: Option<&TtfFont>) {
        let top = self.grid_top();
        let c = &self.s.conductor;
        // `viewAreaTopPixels` / `viewAreaBottomPixels`.
        let (view_top, view_bottom) = (MENU_BAR_HEIGHT, 720.0 - PLAYBAR_HEIGHT);
        let len_steps = self.s.song_length_in_steps();
        let ratio = self.s.snap_ratio();
        let dragging = self.drag_step != 0.0 || self.drag_col != 0;
        let (sel_fill, sel_border) = (argb(0x4033FF33), argb(0xFF339933));
        // `selectionSquare.color = RED` multiplies the bitmap.
        let (red_fill, red_border) = ([0x33 as f32 / 255.0, 0.0, 0.0, 0x40 as f32 / 255.0], [0x33 as f32 / 255.0, 0.0, 0.0, 1.0]);
        let mut squares: Vec<([f32; 4], bool)> = vec![];
        let placing = self.place_note.as_ref();

        let placed = |n: &SongNoteData| -> Placed {
            let step = c.time_in_steps(n.time);
            let col = swap_column(n.data);
            let mut p = Placed { col, step, len_steps: c.time_in_steps(n.time + n.length) - step };
            if self.s.is_note_selected(n) {
                if self.drag_step != 0.0 {
                    p.step = (step + self.drag_step).clamp(0.0, len_steps - ratio);
                }
                if self.drag_col != 0 {
                    p.col = (col + self.drag_col).clamp(0, STRUMLINE_SIZE * 2 - 1);
                }
            }
            p
        };

        // Holds (under the notes).
        for n in self.s.notes() {
            if n.length <= 0.0 || placing.is_some_and(|p| util::note_eq(p, n)) {
                continue;
            }
            let p = placed(n);
            let y = top + (p.step * G as f64) as f32;
            let h = (p.len_steps * G as f64) as f32;
            if y + G / 2.0 + h < view_top || y > view_bottom {
                continue;
            }
            self.draw_hold(gfx, skin, swap_column(p.col), GRID_X_POS + p.col as f32 * G, y, h, 1.0);
        }
        // Ghost holds: the note being placed and live-input notes (alpha 0.6).
        if let Some(n) = placing {
            if self.drag_len > 0.0 {
                let y = top + (c.time_in_steps(n.time) * G as f64) as f32;
                self.draw_hold(gfx, skin, n.data, GRID_X_POS + swap_column(n.data) as f32 * G, y, (self.drag_len * G as f64) as f32, 0.6);
            }
        }
        for col in 0..8 {
            if let Some((n, steps)) = self.live_ghost(col) {
                let y = top + (c.time_in_steps(n.time) * G as f64) as f32;
                self.draw_hold(gfx, skin, n.data, GRID_X_POS + swap_column(n.data) as f32 * G, y, (steps * G as f64) as f32, 0.6);
            }
        }
        // The ghost note / event under the cursor.
        match self.ghost {
            Some(Ghost::Note { data, step }) => {
                let col = swap_column(data);
                self.draw_note_sprite(gfx, skin, data, GRID_X_POS + col as f32 * G, top + step as f32 * G, 0.6, 1.0, 0.0);
            }
            Some(Ghost::Event { step }) => {
                self.draw_event_icon(gfx, &self.s.event_kind_to_place, GRID_X_POS + EVENT_COLUMN as f32 * G, top + step as f32 * G, 0.6, 1.0, 0.0);
            }
            None => {}
        }
        // Notes, sorted by y descending (`renderedNotes.sort(byY, DESCENDING)`).
        let mut notes: Vec<(&SongNoteData, Placed)> = self
            .s
            .notes()
            .iter()
            .filter_map(|n| {
                let p = placed(n);
                let y = top + (p.step * G as f64) as f32;
                let selected_dragged = self.s.is_note_selected(n) && dragging;
                (selected_dragged || (y + G >= view_top && y <= view_bottom)).then_some((n, p))
            })
            .collect();
        notes.sort_by(|a, b| b.1.step.partial_cmp(&a.1.step).unwrap_or(std::cmp::Ordering::Equal));
        for (n, p) in &notes {
            let (x, y) = (GRID_X_POS + p.col as f32 * G, top + (p.step * G as f64) as f32);
            let (scale, angle) = self.bounce(n.time + n.data as f64 * 0.001, Some(n), None);
            self.draw_note_sprite(gfx, skin, swap_column(p.col), x, y, 1.0, scale, angle);
            // `kindIndicator`: a yellow '*' at the note's corner.
            if self.indicators && n.kind.as_deref().is_some_and(|k| !k.is_empty()) {
                if let Some(f) = font {
                    outlined(gfx, f, "*", x, y, 24.0, argb(0xFFFFFF00), [0.0, 0.0, 0.0, 1.0], 1.0);
                }
            }
            if self.s.is_note_selected(n) {
                let sl = (p.len_steps).max(0.0);
                let h = if n.length <= 0.0 || sl <= 0.0 { G } else { ((sl + 1.0) * G as f64) as f32 };
                squares.push(([x, y, G, h], false));
            } else if self.overlapping.iter().any(|o| util::note_eq(o, n)) {
                squares.push(([x, y, G, G], true));
            }
        }
        // Events (column 8). Selected events only follow a forward drag.
        let event_drag = self.drag_step > 0.0 || self.drag_col > 0;
        let mut events: Vec<(&funkin_core::song::SongEventData, f64)> = self
            .s
            .events()
            .iter()
            .filter_map(|e| {
                let mut step = c.time_in_steps(e.time);
                let selected = self.s.is_event_selected(e);
                if selected && event_drag {
                    step = (step + self.drag_step).clamp(0.0, len_steps);
                }
                let y = top + (step * G as f64) as f32;
                ((selected && dragging) || (y + G >= view_top && y <= view_bottom)).then_some((e, step))
            })
            .collect();
        events.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let ex = GRID_X_POS + EVENT_COLUMN as f32 * G;
        for (e, step) in &events {
            let y = top + (*step * G as f64) as f32;
            let (scale, angle) = self.bounce(e.time, None, Some(e));
            self.draw_event_icon(gfx, &e.event_kind, ex, y, 1.0, scale, angle);
            if self.s.is_event_selected(e) {
                squares.push(([ex, y, G, G], false));
            }
        }
        for (r, red) in squares {
            if red {
                slice_box(gfx, r, red_fill, red_border);
            } else {
                slice_box(gfx, r, sel_fill, sel_border);
            }
        }
    }

    /// `gridPlayhead`: a 5 px line from the ticks column across the grid and
    /// a 40×10 block (2 px border) on the ticks column.
    fn draw_playhead(&self, gfx: &mut Gfx) {
        let y = GRID_INITIAL_Y_POS + self.playhead_px as f32;
        let x = GRID_X_POS - PLAYHEAD_SCROLL_AREA_WIDTH;
        gfx.rect(x, y, GRID_W + PLAYHEAD_SCROLL_AREA_WIDTH, PLAYHEAD_HEIGHT, argb(PLAYHEAD_COLOR));
        let by = y - PLAYHEAD_HEIGHT / 2.0;
        let (bw, bh) = (PLAYHEAD_SCROLL_AREA_WIDTH, PLAYHEAD_HEIGHT * 2.0);
        gfx.rect(x, by, bw, bh, argb(0xFF9D0011));
        gfx.rect(x + 2.0, by + 2.0, bw - 4.0, bh - 4.0, argb(0xFFBD0231));
    }

    /// `healthIconBF` / `healthIconDad`, half size; the player's is flipped.
    fn draw_health_icons(&self, gfx: &mut Gfx) {
        let rects = self.health_icon_rects();
        for (i, ic) in self.icons.iter().enumerate() {
            if let (Some(ic), Some(r)) = (ic, rects[i]) {
                // Loaded with `player` set, the player's icon is already `!flipX`.
                ic.draw_at(gfx, r[0], r[1], 1.0, None);
            }
        }
    }

    /// `ChartEditorNotePreview`: 5 px per column, 1 px per note (2 when
    /// selected, 3 when stacked), events in the last column; the viewport
    /// box and a red playhead line.
    fn draw_note_preview(&self, gfx: &mut Gfx) {
        let (px, py, pw, ph) = (NOTE_PREVIEW_X_POS, NOTE_PREVIEW_Y_POS, NOTE_PREVIEW_W, NOTE_PREVIEW_H.floor());
        gfx.rect(px, py, pw, ph, argb(0xFF606060));
        let len_px = (self.song_px() as i64).max(1) as f32;
        let c = &self.s.conductor;
        let colors = [argb(0xFFFF22AA), argb(0xFF00EEFF), argb(0xFF00CC00), argb(0xFFCC1111)];
        let put = |gfx: &mut Gfx, x: f32, time: f64, h: f32, col: [f32; 4]| {
            let strum_px = (c.time_in_steps((time as i64) as f64) * G as f64).trunc() as f32;
            let y = strum_px / len_px * ph;
            let (a, b) = ((py + y).max(py), (py + y + h).min(py + ph));
            if b > a {
                gfx.rect(px + x, a, 5.0, b - a, col);
            }
        };
        let note_x = |n: &SongNoteData| -> f32 {
            let dir = n.data.rem_euclid(4);
            // Player notes (strumline 0) sit right of the opponent's.
            let must_hit = n.data.rem_euclid(8) < 4;
            5.0 * dir as f32 + if must_hit { 20.0 } else { 0.0 }
        };
        for n in self.s.notes() {
            put(gfx, note_x(n), n.time, 1.0, colors[n.data.rem_euclid(4) as usize]);
        }
        for n in &self.overlapping {
            put(gfx, note_x(n), n.time, 3.0, argb(0xFF640000));
        }
        for n in &self.s.note_selection {
            put(gfx, note_x(n), n.time, 2.0, argb(0xFFFFFF00));
        }
        for e in self.s.events() {
            put(gfx, 40.0, e.time, 1.0, argb(0xFF111111));
        }
        // `calculateNotePreviewViewportBounds`.
        let song_px = self.song_px().max(1.0) as f32;
        let mut vy = py + ph * (self.scroll_px as f32 / song_px);
        let mut vh = ph * (720.0 / song_px);
        if vy < py {
            vh -= py - vy;
            vy = py;
        } else if vy + vh > py + ph {
            vh -= (vy + vh) - (py + ph);
        }
        if vh < 8.0 {
            vy -= 8.0 - vh;
            vh = 8.0;
        }
        slice_box(gfx, [px, vy, pw, vh], argb(0x80F8A657), argb(0xFFF8A657));
        let phy = py + ph * ((self.scroll_px + self.playhead_px) as f32 / song_px);
        gfx.rect(px, phy, pw, 1.0, argb(0xFFFF0000));
    }

    /// `selectionBoxSprite`.
    fn draw_selection_box(&self, gfx: &mut Gfx) {
        if let Some(r) = self.selection_box() {
            slice_box(gfx, r, argb(0x4033FF33), argb(0xFF339933));
        }
    }

    /// `txtCopyNotif`: 24 px green text with a dark green outline, rising 32
    /// px over 0.5 s (`quadOut`).
    fn draw_copy_notif(&self, gfx: &mut Gfx, font: Option<&TtfFont>) {
        let (Some((text, x, y, t)), Some(f)) = (&self.copy_notif, font) else { return };
        let k = (*t / 0.5).min(1.0);
        let e = 1.0 - (1.0 - k) * (1.0 - k);
        let w = f.measure(text, 24.0);
        outlined(gfx, f, text, x - w / 2.0, y - 32.0 * e, 24.0, argb(0xFF52FF77), argb(0xFF074809), 1.0);
    }
}
