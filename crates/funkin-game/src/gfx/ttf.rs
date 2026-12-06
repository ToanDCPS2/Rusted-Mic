//! `FlxText` with the game's TrueType fonts (`5by7`, `VCR OSD Mono`), which are
//! extracted from the user's own `Funkin.exe` at import. Glyphs are rasterised
//! with `fontdue` on first use, per size, into white alpha atlas pages shared by
//! the font, so a run of text is one draw instead of one per letter.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use super::{Color, Gfx, TexId};

/// `FlxText` pads its text field by 2 px on each side.
const GUTTER: f32 = 2.0;

/// Space between glyphs on an atlas page, so smooth sampling at a glyph's edge
/// doesn't pick up its neighbour.
const PAD: u32 = 1;
/// The first page's side; later pages double, up to [`MAX_PAGE`].
const FIRST_PAGE: u32 = 256;
const MAX_PAGE: u32 = 1024;

/// One atlas texture, filled shelf by shelf (rows of glyphs, left to right).
struct Page {
    tex: TexId,
    size: u32,
    x: u32,
    y: u32,
    shelf_h: u32,
}

impl Page {
    /// Room for a `w`×`h` glyph (plus padding): its top-left, or `None` when full.
    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 2 * PAD, h + 2 * PAD);
        if w > self.size || h > self.size {
            return None;
        }
        if self.x + w > self.size {
            self.x = 0;
            self.y += self.shelf_h;
            self.shelf_h = 0;
        }
        if self.y + h > self.size {
            return None;
        }
        let at = (self.x + PAD, self.y + PAD);
        self.x += w;
        self.shelf_h = self.shelf_h.max(h);
        Some(at)
    }
}

struct Glyph {
    tex: Option<TexId>,
    /// Top-left of the glyph in `tex` (an atlas page, or its own texture at 0, 0).
    src: [f32; 2],
    w: f32,
    h: f32,
    xmin: f32,
    ymin: f32,
    advance: f32,
}

pub struct TtfFont {
    font: fontdue::Font,
    /// Line pitch per em (see [`Self::load`]).
    em: Option<f32>,
    glyphs: RefCell<HashMap<(char, u32), Glyph>>,
    pages: RefCell<Vec<Page>>,
}

impl TtfFont {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = funkin_core::vfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // The line pitch per em. OpenFL spaces lines `Math.ceil(ascent +
        // descent)` apart; measured against the original, VCR OSD Mono at 32
        // sits 29 px apart, which is ascent + descent less the font's line gap.
        let em = ttf_parser::Face::parse(&bytes, 0).ok().map(|f| {
            let upm = f.units_per_em().max(1) as f32;
            (f.ascender() as f32 - f.descender() as f32 - f.line_gap() as f32).max(0.0) / upm
        });
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { font, em, glyphs: RefCell::new(HashMap::new()), pages: RefCell::new(Vec::new()) })
    }

    /// Height of one line, as the original spaces lines (rounded up, as
    /// OpenFL's TextEngine does).
    pub fn line_height(&self, size: f32) -> f32 {
        match self.em {
            Some(e) if e > 0.0 => (e * size).ceil(),
            _ => self.font.horizontal_line_metrics(size).map(|m| m.new_line_size).unwrap_or(size * 1.15),
        }
    }

    /// `FlxText.height` for `lines` lines: the text plus the 2 px gutters.
    pub fn text_height(&self, size: f32, lines: usize) -> f32 {
        self.line_height(size) * lines.max(1) as f32 + 2.0 * GUTTER
    }

    fn ascent(&self, size: f32) -> f32 {
        self.font.horizontal_line_metrics(size).map(|m| m.ascent).unwrap_or(size * 0.8)
    }

    fn with_glyph<R>(&self, gfx: &mut Gfx, c: char, size: f32, f: impl FnOnce(&Glyph) -> R) -> R {
        let key = (c, size.round() as u32);
        let mut cache = self.glyphs.borrow_mut();
        let g = cache.entry(key).or_insert_with(|| {
            let (m, cov) = self.font.rasterize(c, key.1 as f32);
            let (mut tex, mut src) = (None, [0.0; 2]);
            if m.width > 0 && m.height > 0 {
                let (w, h) = (m.width as u32, m.height as u32);
                let rgba: Vec<u8> = cov.iter().flat_map(|&a| [255, 255, 255, a]).collect();
                match self.place(gfx, w, h) {
                    Some((page, x, y)) => {
                        gfx.write_rgba(page, x, y, w, h, &rgba);
                        tex = Some(page);
                        src = [x as f32, y as f32];
                    }
                    // Bigger than a page: a texture of its own.
                    None => tex = Some(gfx.with_scope(0, |g| g.upload_rgba(w, h, &rgba))),
                }
            }
            Glyph { tex, src, w: m.width as f32, h: m.height as f32, xmin: m.xmin as f32, ymin: m.ymin as f32, advance: m.advance_width }
        });
        f(g)
    }

    /// Room for a `w`×`h` glyph on an atlas page (a new one when the last is full).
    fn place(&self, gfx: &mut Gfx, w: u32, h: u32) -> Option<(TexId, u32, u32)> {
        let mut pages = self.pages.borrow_mut();
        if let Some(p) = pages.last_mut() {
            if let Some((x, y)) = p.alloc(w, h) {
                return Some((p.tex, x, y));
            }
        }
        let mut size = pages.last().map_or(FIRST_PAGE, |p| (p.size * 2).min(MAX_PAGE));
        // A big glyph gets a bigger page, but never past the largest.
        while size < MAX_PAGE && (w + 2 * PAD > size || h + 2 * PAD > size) {
            size *= 2;
        }
        if w + 2 * PAD > size || h + 2 * PAD > size {
            return None;
        }
        let mut p = Page { tex: gfx.new_writable(size, size), size, x: 0, y: 0, shelf_h: 0 };
        let (x, y) = p.alloc(w, h)?;
        let tex = p.tex;
        pages.push(p);
        Some((tex, x, y))
    }

    /// Width of `text` at `size` px (without the gutter), without a renderer.
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        let px = size.round();
        text.chars().map(|c| self.font.metrics(c, px).advance_width).sum()
    }

    /// Width of `text` at `size` px (without the gutter).
    pub fn width(&self, gfx: &mut Gfx, text: &str, size: f32) -> f32 {
        text.chars().map(|c| self.with_glyph(gfx, c, size, |g| g.advance)).sum()
    }

    /// Draw like an `FlxText` whose top-left is `(x, y)`; `sx`/`sy` scale about
    /// that corner. Returns the drawn width.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_scaled(&self, gfx: &mut Gfx, text: &str, x: f32, y: f32, size: f32, sx: f32, sy: f32, color: Color) -> f32 {
        let base = GUTTER + self.ascent(size);
        let mut pen = GUTTER;
        for c in text.chars() {
            let (tex, src, gx, gy, w, h, adv) = self.with_glyph(gfx, c, size, |g| (g.tex, g.src, pen + g.xmin, base - g.ymin - g.h, g.w, g.h, g.advance));
            if let Some(t) = tex {
                gfx.image(t, [src[0], src[1], w, h], x + gx * sx, y + gy * sy, w * sx, h * sy, color);
            }
            pen += adv;
        }
        (pen - GUTTER) * sx
    }

    pub fn draw(&self, gfx: &mut Gfx, text: &str, x: f32, y: f32, size: f32, color: Color) -> f32 {
        self.draw_scaled(gfx, text, x, y, size, 1.0, 1.0, color)
    }
}
