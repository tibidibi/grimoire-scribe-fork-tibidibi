//! export.h: turning notebooks into files people can use elsewhere. Pure (no UI);
//! shared by the app, the share server, and the host-side tools/grimoire-export CLI.
//! Compression is zpieces.rs: the bytes of stbi_zlib_compress (third_party/stb_image_write.h), never in
//! one growing block.

use crate::prelude::*;
use std::sync::atomic::{AtomicI32, Ordering};

// ---- Highlighter export colour ----

/// The colour the highlighter renders in when exporting PDFs, PNGs and ZIPs, and on a colour Kindle's
/// screen (Canvas::tint; a gray panel shows it gray). Persisted in settings.ini as `highlighter_color` by `NAMES`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HighlighterColor {
    #[default]
    Gray = 0,
    Yellow = 1,
    Green = 2,
    Blue = 3,
    Pink = 4,
    Orange = 5,
    Purple = 6,
}

impl HighlighterColor {
    pub const COUNT: usize = 7;
    pub const NAMES: [&'static str; 7] = ["gray", "yellow", "green", "blue", "pink", "orange", "purple"];

    pub fn from_index(i: i32) -> HighlighterColor {
        match i {
            1 => HighlighterColor::Yellow,
            2 => HighlighterColor::Green,
            3 => HighlighterColor::Blue,
            4 => HighlighterColor::Pink,
            5 => HighlighterColor::Orange,
            6 => HighlighterColor::Purple,
            _ => HighlighterColor::Gray,
        }
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Full-saturation multiply tint `(R, G, B)` for this highlighter colour, or `None` for grayscale.
    pub fn rgb(self) -> Option<[u8; 3]> {
        match self {
            HighlighterColor::Gray => None,
            HighlighterColor::Yellow => Some([255, 228, 0]),
            HighlighterColor::Green => Some([90, 235, 90]),
            HighlighterColor::Blue => Some([75, 195, 255]),
            HighlighterColor::Pink => Some([255, 105, 190]),
            HighlighterColor::Orange => Some([255, 155, 30]),
            HighlighterColor::Purple => Some([185, 115, 255]),
        }
    }
}

static HL_EXPORT_COLOR: AtomicI32 = AtomicI32::new(0);

/// Sets the highlighter colour picked (Pen feel, the quick-size card): the colour new highlighter strokes are
/// drawn in (the editor writes it into each, ext[0]; exports draw every stroke in its own), and the one a colour
/// Kindle's screen shows highlights in.
pub fn export_set_highlighter_color(c: HighlighterColor) {
    HL_EXPORT_COLOR.store(c as i32, Ordering::Relaxed);
}

/// The highlighter colour picked now.
pub fn export_highlighter_color() -> HighlighterColor {
    HighlighterColor::from_index(HL_EXPORT_COLOR.load(Ordering::Relaxed))
}

/// The colour a highlighter stroke was drawn in (docs/FORMAT.md, ext[0]: the palette's index, which is
/// HighlighterColor's); Gray for any other stroke, and for an index this version does not have.
pub fn stroke_highlighter_color(s: &Stroke) -> HighlighterColor {
    if s.tool == TOOL_HIGHLIGHTER { HighlighterColor::from_index(s.ext[0] as i32) } else { HighlighterColor::Gray }
}

// ---- Buf ----

#[derive(Clone, Debug, Default)]
pub struct Buf {
    /// the bytes (the C's data, len, cap)
    pub data: Vec<u8>,
    /// sticky: an append ran out of memory, the contents are incomplete
    pub err: bool,
}
pub fn buf_free(b: &mut Buf) {
    *b = Buf::default();
}
/// -1 (and err, sticky) when the memory is not there, as the C's realloc failing.
pub fn buf_append(b: &mut Buf, p: &[u8]) -> i32 {
    if b.err {
        return -1;
    }
    if b.data.try_reserve(p.len()).is_err() {
        b.err = true;
        return -1;
    }
    b.data.extend_from_slice(p);
    0
}
/// printf into the buffer (cfmt.rs): `buf_printf!(b, "%s", x)`.
pub fn buf_printf(b: &mut Buf, fmt: &str, args: &[Arg]) -> i32 {
    let t = crate::cfmt::cformat(fmt, args);
    buf_append(b, t.as_bytes())
}

#[macro_export]
macro_rules! buf_printf {
    ($b:expr, $fmt:expr $(, $a:expr)* $(,)?) => {
        $crate::export::buf_printf($b, $fmt, &[$($crate::cfmt::Arg::from($a)),*])
    };
}

// ---- Sink: where a streamed file goes ----

/// Somewhere bytes go as they are made: a Buf, a file, the connection of a download, or nothing (a
/// count). false when they could not be taken (the memory or the disk is full, the reader is gone);
/// the writer then stops.
pub trait Sink {
    fn put(&mut self, b: &[u8]) -> bool;
}

/// The bytes into a Buf, after what it holds.
pub struct BufSink<'a>(pub &'a mut Buf);
impl Sink for BufSink<'_> {
    fn put(&mut self, b: &[u8]) -> bool {
        buf_append(self.0, b) == 0
    }
}

/// The bytes only counted: what a download's Content-Length is.
#[derive(Default)]
pub struct CountSink(pub u64);
impl Sink for CountSink {
    fn put(&mut self, b: &[u8]) -> bool {
        self.0 += b.len() as u64;
        true
    }
}

/// The bytes into a file, written as they come.
pub struct FileSink {
    f: std::fs::File,
    len: u64,
    failed: bool,
}
impl FileSink {
    /// Makes the file afresh: what stands at the name is removed, never opened or written (util.rs
    /// create_fresh_nofollow). None when it cannot be (the simulator's full storage too).
    pub fn create(path: &str) -> Option<FileSink> {
        #[cfg(feature = "sim")]
        if crate::util::SIM_STORAGE_FULL.load(std::sync::atomic::Ordering::Relaxed) {
            qlog!("write %s: %s (simulated: storage full)", path, &strerror(libc::ENOSPC));
            return None;
        }
        match create_fresh_nofollow(path) {
            Ok(f) => Some(FileSink { f, len: 0, failed: false }),
            Err(e) => {
                qlog!("write %s: %s", path, &strerror(e.raw_os_error().unwrap_or(0)));
                None
            }
        }
    }
    /// A file to be made and read back (a spool): the caller unlinks it when it likes. (Kept out of line: made
    /// small by util::create_fresh_nofollow_as, it was inlined into both of the share server's respond_made
    /// specializations, 5 KB more of the Kindle binary.)
    #[inline(never)]
    pub fn create_spool(path: &str) -> Option<FileSink> {
        #[cfg(feature = "sim")]
        if crate::util::SIM_STORAGE_FULL.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        // (made afresh, O_EXCL|O_NOFOLLOW, mode 0600: a spool is written as root, and a planted link at its name, which
        // the pid makes easy to guess, must never be truncated and written through; security review 2026-11)
        let f = create_fresh_nofollow_as(path, true, 0o600).ok()?;
        Some(FileSink { f, len: 0, failed: false })
    }
    /// A write failed (the disk is full): the file is not whole.
    pub fn failed(&self) -> bool {
        self.failed
    }
    /// Everything written, into `to` in blocks of 64 KB. false when `to` stops taking it.
    pub fn send_all(&self, to: &mut dyn Sink) -> bool {
        use std::os::unix::fs::FileExt;
        let mut block = vec![0u8; 1 << 16];
        let mut at = 0u64;
        while at < self.len {
            let want = block.len().min((self.len - at) as usize);
            match self.f.read_at(&mut block[..want], at) {
                Ok(0) | Err(_) => return false,
                Ok(n) => {
                    if !to.put(&block[..n]) {
                        return false;
                    }
                    at += n as u64;
                }
            }
        }
        true
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Makes the data durable, as write_file_atomic does before its rename. false on an error.
    pub fn sync(&self) -> bool {
        self.f.sync_all().is_ok()
    }
}
impl Sink for FileSink {
    fn put(&mut self, b: &[u8]) -> bool {
        use std::io::Write;
        if self.failed || self.f.write_all(b).is_err() {
            self.failed = true;
            return false;
        }
        self.len += b.len() as u64;
        true
    }
}

/// A C string for a path or a name, cut where the C would see its NUL.
fn cstr(s: &str) -> std::ffi::CString {
    let end = s.bytes().position(|b| b == 0).unwrap_or(s.len());
    std::ffi::CString::new(&s.as_bytes()[..end]).unwrap_or_default()
}

/// File-name-safe version of a notebook/folder name ("/" ":" etc. replaced, never empty).
pub fn export_safe_name(in_: &str, out: &mut String, cap: usize) {
    // Bytes, as the C works: a cut at cap - 1 can fall inside a character, and a String cannot hold
    // that, so the partial character is dropped at the very end (PORTING.md, Text).
    let mut o: Vec<u8> = Vec::new();
    for &ch in in_.as_bytes() {
        if ch == 0 || o.len() + 1 >= cap {
            break;
        }
        o.push(if ch < 32 || b"/\\:*?\"<>|".contains(&ch) { b'_' } else { ch });
    }
    // Trim leading/trailing spaces and dots (hidden files, Windows quirks).
    let mut s = 0;
    while s < o.len() && (o[s] == b' ' || o[s] == b'.') {
        s += 1;
    }
    o.drain(..s);
    while let Some(&last) = o.last() {
        if last == b' ' || last == b'.' {
            o.pop();
        } else {
            break;
        }
    }
    if o.is_empty() {
        strlcpy_q(out, "Untitled", cap);
        return;
    }
    *out = match String::from_utf8(o) {
        Ok(t) => t,
        Err(e) => {
            let good = e.utf8_error().valid_up_to();
            let mut b = e.into_bytes();
            b.truncate(good);
            String::from_utf8(b).unwrap_or_default()
        }
    };
}

// ---- stb ----

/// A block stb allocated with malloc, freed with free.
struct StbBytes {
    p: *mut u8,
    len: usize,
}
impl StbBytes {
    fn as_slice(&self) -> &[u8] {
        // SAFETY: p points at len initialized bytes that stb wrote and nothing else touches; they
        // stay allocated until this value drops.
        unsafe { std::slice::from_raw_parts(self.p, self.len) }
    }
}
impl AsRef<[u8]> for StbBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}
impl Drop for StbBytes {
    fn drop(&mut self) {
        // SAFETY: p came from stb's malloc (STBIW_MALLOC is the C library's) and is freed once.
        unsafe { libc::free(self.p as *mut libc::c_void) }
    }
}

/// stbi_write_png_to_mem on one gray plane (the canvas's pixels, its stride).
fn png_to_mem(c: &Canvas) -> Option<StbBytes> {
    let mut len: libc::c_int = 0;
    // SAFETY: px holds h rows of stride bytes (canvas_init makes w * h with stride w), which stb
    // reads for w x h one-component pixels; len receives the size of the block it returns.
    let p = unsafe { crate::ffi_stb::stbi_write_png_to_mem(c.px.as_ptr(), c.stride, c.w, c.h, 1, &mut len) };
    if p.is_null() {
        return None;
    }
    Some(StbBytes { p, len: len as usize })
}

/// The zlib stream of data at the quality the exports use (8): stbi_zlib_compress's bytes, in pieces.
fn zlib_compress(data: &[u8]) -> Option<crate::zpieces::ZStream> {
    crate::zpieces::zlib_compress(data, 8)
}

/// stbi_write_png_to_mem on one 8-bit RGB plane (3 bytes a pixel, stride = w * 3).
fn png_to_mem_rgb(rgb: &[u8], w: i32, h: i32) -> Option<StbBytes> {
    let mut len: libc::c_int = 0;
    // SAFETY: rgb holds h rows of w * 3 bytes, which stb reads for w x h three-component pixels.
    let p = unsafe { crate::ffi_stb::stbi_write_png_to_mem(rgb.as_ptr(), w * 3, w, h, 3, &mut len) };
    if p.is_null() {
        return None;
    }
    Some(StbBytes { p, len: len as usize })
}

// ---- rendering helpers ----

// Link boxes found on a rendered page (render_page_links).
struct PageLinks<'a> {
    nav: &'a Nav,
    /// the notebook's document links (doclinks.ini), and the open page's, as (target page id, exact area):
    /// a vector beside the 64-entry arrays, since a planner's month page has 365
    docs: &'a DocLinks,
    doc: Vec<(u32, Rect)>,
    links: [NavLink; NAV_LINKS_PER_PAGE as usize],
    areas: [Rect; NAV_LINKS_PER_PAGE as usize],
    n: i32,
}

thread_local! {
    /// The colour picture the last coloured page drew from (notebook id, paper kind, page size), kept only
    /// when the next page is on the same picture (a colour template's pages): such a notebook decodes it
    /// once, and a notebook whose pages each have their own (an imported PDF's) holds one RGB copy at a
    /// time. Cleared when the PDF is done.
    static COLOR_PIC: std::cell::RefCell<Option<(String, u32, i32, i32, BgPicture)>> = const { std::cell::RefCell::new(None) };
}

/// bgimage_render_color, or the copy kept from the page before when it was on this picture; a copy is
/// kept for the next page when `keep` (it is on this picture too), and only then.
fn color_picture(nb: &str, paper: PaperKind, w: i32, h: i32, keep: bool) -> Option<BgPicture> {
    let kept = COLOR_PIC.with(|c| c.borrow_mut().take()).filter(|k| k.0 == nb && k.1 == paper.0 && k.2 == w && k.3 == h).map(|k| k.4);
    // (taken out before any decode: what the page before kept is this page's to draw on, or gone)
    let pic = match kept {
        Some(p) => p,
        None => bgimage_render_color(nb, paper, w, h)?,
    };
    if keep {
        let mut px: Vec<u8> = Vec::new();
        if px.try_reserve_exact(pic.px.len()).is_ok() {
            px.extend_from_slice(&pic.px);
            COLOR_PIC.with(|c| *c.borrow_mut() = Some((nb.to_string(), paper.0, w, h, BgPicture { px, ..pic })));
        }
    }
    Some(pic)
}

/// Renders `p` (all layers) into both the gray canvas `c` and an 8-bit RGB plane, drawing every
/// highlighter stroke in a colour (stroke_highlighter_color) as a translucent multiply filter in its colour
/// while keeping all other ink, Gray highlighter strokes too, grayscale and preserving draw order, overlays, erase strokes,
/// scoped floor layers and any 3-channel RGB background picture (`pic_px`).
/// Returns `None` on out-of-memory (falling back to normal gray rendering in `c`).
fn render_page_color(p: &Page, dpi: f32, c: &mut Canvas, pic_px: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let (w, h) = (p.w, p.h);
    let full = Rect { x: 0, y: 0, w, h };
    page_paper_render(c, p, full, dpi);

    let npx = (w as usize) * (h as usize);
    let mut rgb = match pic_px {
        Some(v) if v.len() == npx * 3 => v,
        _ => {
            let mut v = Vec::new();
            if v.try_reserve_exact(npx * 3).is_err() {
                page_render_layers(c, p, full, dpi, PAGE_LAYER_ALL);
                return None;
            }
            for &g in &c.px[..npx] {
                v.push(g);
                v.push(g);
                v.push(g);
            }
            v
        }
    };

    let has_pic_rgb = rgb.chunks_exact(3).zip(c.px.iter()).any(|(ch, &g)| ch[0] != g || ch[1] != g || ch[2] != g);
    let has_erase = p.strokes.iter().any(|s| stroke_is_erase(s) && !is_floor_marker(s));
    let paper_gray: Option<std::rc::Rc<Vec<u8>>> = if has_erase {
        let mut pg = Vec::new();
        if pg.try_reserve_exact(c.px.len()).is_err() {
            page_render_layers(c, p, full, dpi, PAGE_LAYER_ALL);
            return None;
        }
        pg.extend_from_slice(&c.px);
        Some(std::rc::Rc::new(pg))
    } else {
        None
    };
    let paper_rgb: Option<Vec<u8>> = if has_erase && has_pic_rgb {
        let mut pr = Vec::new();
        if pr.try_reserve_exact(rgb.len()).is_err() {
            page_render_layers(c, p, full, dpi, PAGE_LAYER_ALL);
            return None;
        }
        pr.extend_from_slice(&rgb);
        Some(pr)
    } else {
        None
    };

    // Scoped erase floor snapshots (lasso layers), only when the page has floor markers.
    let floors = page_floors(p);
    let fl = floors.as_deref();
    let mut ug = [RECT_EMPTY; FLOOR_LAYERS];
    let mut floor_gray: Vec<Option<std::rc::Rc<Vec<u8>>>> = if fl.is_some() { vec![None; FLOOR_LAYERS] } else { Vec::new() };
    let mut floor_rgb: Vec<Option<Vec<u8>>> = if fl.is_some() { vec![None; FLOOR_LAYERS] } else { Vec::new() };
    if fl.is_some() {
        for (i, s) in p.strokes.iter().enumerate() {
            let g = floor_of(p, fl, i) as usize;
            if g != 0 {
                ug[g] = rect_union(ug[g], rect_intersect(s.bbox, full));
            }
        }
    }

    // Precompute the 146-entry multiply transmittance table (0..=256 fixed point) for highlighter
    // coverage on fresh white (255 down to highlighter ink 110: delta = 0..=145).
    // A stroke in the Dark shade (quicksize.rs HL_SHADES, kept in its params) is the colour darkened, not only
    // fuller: its own table, from the colour times HL_DARK.
    const HL_SPAN: f32 = 255.0 - 110.0;
    const HL_DARK: f32 = 0.7;
    let lut_of = |rgb: [u8; 3], k: f32| {
        let mut lut = [[256u16; 3]; 146];
        for (delta, row) in lut.iter_mut().enumerate().skip(1) {
            let a = (delta as f32 / HL_SPAN).min(1.0);
            let ac = 1.0 - (1.0 - a).powf(1.4);
            for ch in 0..3 {
                let t = 1.0 - ac * (1.0 - k * rgb[ch] as f32 / 255.0);
                row[ch] = ((t * 256.0 + 0.5) as i32).clamp(0, 256) as u16;
            }
        }
        lut
    };
    // (each colour's two tables, by HighlighterColor's index; Gray has none)
    let luts: Vec<_> = (0..HighlighterColor::COUNT as i32)
        .map(|i| HighlighterColor::from_index(i).rgb().map(|rgb| [lut_of(rgb, 1.0), lut_of(rgb, HL_DARK)]))
        .collect();
    let dark_from = (HL_SHADES[1] + HL_SHADES[2]) / 2.0;

    let mut b = BrushState::default();
    let mut before = Vec::<u8>::new();
    for (i, s) in p.strokes.iter().enumerate() {
        if let Some(fl) = fl {
            if is_floor_marker(s) {
                let g = s.ext[1] as usize;
                if g != 0 && fl.at[g] == i as i32 && !rect_is_empty(ug[g]) {
                    let q = ug[g];
                    let mut fg = Vec::new();
                    let mut fr = Vec::new();
                    if fg.try_reserve_exact((q.w * q.h) as usize).is_ok() && fr.try_reserve_exact((q.w * q.h * 3) as usize).is_ok() {
                        for y in q.y..q.y + q.h {
                            let row = (y * c.stride + q.x) as usize;
                            fg.extend_from_slice(&c.px[row..row + q.w as usize]);
                            let rrow = ((y * w + q.x) * 3) as usize;
                            fr.extend_from_slice(&rgb[rrow..rrow + (q.w * 3) as usize]);
                        }
                        floor_gray[g] = Some(std::rc::Rc::new(fg));
                        floor_rgb[g] = Some(fr);
                    }
                }
                continue;
            }
        }
        if (s.tool.0 as u32) >= TOOL_COUNT as u32 {
            continue;
        }
        let r = rect_intersect(s.bbox, full);
        if rect_is_empty(r) {
            continue;
        }

        if let Some(tables) = luts[stroke_highlighter_color(s) as usize].as_ref() {
            // Render this single highlighter stroke on a fresh white scratch canvas of size r to
            // extract its exact per-pixel coverage (works for every tip variant: round, old vertical,
            // and uniform vertical), then multiply-composite it onto rgb and also draw onto gray c.
            let mut hc = Canvas::default();
            if canvas_init(&mut hc, r.w, r.h) == 0 {
                let mut hb = BrushState::default();
                stroke_brush_begin(&mut hb, s, dpi, None, 0, 0, 0);
                for pt in &s.pts {
                    let mut q = *pt;
                    q.x -= r.x as f32;
                    q.y -= r.y as f32;
                    brush_add(&mut hb, &mut hc, &q);
                }
                for ly in 0..r.h {
                    let hrow = (ly * hc.stride) as usize;
                    let rrow = (((r.y + ly) * w + r.x) * 3) as usize;
                    for lx in 0..r.w {
                        let v = hc.px[hrow + lx as usize];
                        if v < 255 {
                            let lut = tables[(s.params.opacity_max > dark_from) as usize][(255 - v).min(145) as usize];
                            let at = rrow + (lx * 3) as usize;
                            rgb[at] = ((rgb[at] as u32 * lut[0] as u32 + 128) >> 8) as u8;
                            rgb[at + 1] = ((rgb[at + 1] as u32 * lut[1] as u32 + 128) >> 8) as u8;
                            rgb[at + 2] = ((rgb[at + 2] as u32 * lut[2] as u32 + 128) >> 8) as u8;
                        }
                    }
                }
                canvas_free(&mut hc);
            }
            canvas_set_clip(c, r);
            stroke_brush_begin(&mut b, s, dpi, None, 0, 0, 0);
            for pt in &s.pts {
                brush_add(&mut b, c, pt);
            }
            continue;
        }

        // Snapshot gray canvas inside r before drawing this ink or erase stroke.
        let rlen = (r.w * r.h) as usize;
        before.clear();
        if before.try_reserve(rlen).is_err() {
            page_render_layers(c, p, full, dpi, PAGE_LAYER_ALL);
            return None;
        }
        for ly in 0..r.h {
            let row = ((r.y + ly) * c.stride + r.x) as usize;
            before.extend_from_slice(&c.px[row..row + r.w as usize]);
        }

        if stroke_is_erase(s) {
            let g = floor_of(p, fl, i) as usize;
            let (rest, rx, ry, rstride) = if g != 0 {
                let q = ug[g];
                (floor_gray[g].clone(), q.x, q.y, q.w)
            } else {
                (paper_gray.clone(), 0, 0, c.stride)
            };
            canvas_set_clip(c, r);
            stroke_brush_begin(&mut b, s, dpi, rest, rx, ry, rstride);
            for pt in &s.pts {
                brush_add(&mut b, c, pt);
            }
            for ly in 0..r.h {
                let y = r.y + ly;
                let brow = (ly * r.w) as usize;
                let crow = (y * c.stride + r.x) as usize;
                let rrow = ((y * w + r.x) * 3) as usize;
                for lx in 0..r.w {
                    let g0 = before[brow + lx as usize];
                    let g1 = c.px[crow + lx as usize];
                    if g1 <= g0 {
                        continue;
                    }
                    let x = r.x + lx;
                    let (tg, target) = if g != 0 {
                        let q = ug[g];
                        let fi = ((y - q.y) * q.w + (x - q.x)) as usize;
                        let tg = floor_gray[g].as_deref().map_or(255, |v| v[fi]);
                        let target = match floor_rgb[g].as_deref() {
                            Some(fr) => [fr[fi * 3], fr[fi * 3 + 1], fr[fi * 3 + 2]],
                            None => [tg, tg, tg],
                        };
                        (tg, target)
                    } else {
                        let pi = (y * w + x) as usize;
                        let tg = paper_gray.as_deref().map_or(255, |v| v[pi]);
                        let target = match paper_rgb.as_deref() {
                            Some(pr) => [pr[pi * 3], pr[pi * 3 + 1], pr[pi * 3 + 2]],
                            None => [tg, tg, tg],
                        };
                        (tg, target)
                    };
                    let at = rrow + (lx * 3) as usize;
                    if g1 >= tg || tg <= g0 {
                        rgb[at] = target[0];
                        rgb[at + 1] = target[1];
                        rgb[at + 2] = target[2];
                    } else {
                        let num = (g1 - g0) as i32;
                        let den = (tg - g0) as i32;
                        for ch in 0..3 {
                            let diff = target[ch] as i32 - rgb[at + ch] as i32;
                            let delta = if diff >= 0 { (diff * num + den / 2) / den } else { -((-diff * num + den / 2) / den) };
                            rgb[at + ch] = (rgb[at + ch] as i32 + delta).clamp(0, 255) as u8;
                        }
                    }
                }
            }
        } else {
            // Regular ink stroke: darken rgb proportionally where gray darkened.
            canvas_set_clip(c, r);
            stroke_brush_begin(&mut b, s, dpi, None, 0, 0, 0);
            for pt in &s.pts {
                brush_add(&mut b, c, pt);
            }
            for ly in 0..r.h {
                let y = r.y + ly;
                let brow = (ly * r.w) as usize;
                let crow = (y * c.stride + r.x) as usize;
                let rrow = ((y * w + r.x) * 3) as usize;
                for lx in 0..r.w {
                    let g0 = before[brow + lx as usize];
                    let g1 = c.px[crow + lx as usize];
                    if g1 < g0 {
                        let at = rrow + (lx * 3) as usize;
                        for ch in 0..3 {
                            rgb[at + ch] = ((rgb[at + ch] as u32 * g1 as u32 + (g0 as u32) / 2) / g0 as u32) as u8;
                        }
                    }
                }
            }
        }
    }
    canvas_set_clip(c, full);
    Some(rgb)
}

/// One page drawn into c (its paper kind in `paper`, its links in `links`). With `color` asked for (the
/// notebook PDF or full-page PNG, all layers), a page whose picture has colour OR that has highlighter
/// strokes with a coloured highlighter export setting also gets `color`: the page as 8-bit RGB; any
/// other page leaves it None, and the gray canvas is the page. `read` is told the page's paper once the
/// page is read, before anything of its picture is (the notebook PDF's cache takes the picture's stamp
/// then).
#[allow(clippy::too_many_arguments)]
fn render_page_links(
    nb: &NotebookInfo,
    index: i32,
    dpi: f32,
    layers: i32,
    c: &mut Canvas,
    paper: Option<&mut u32>,
    links: Option<&mut PageLinks>,
    color: Option<&mut Option<Vec<u8>>>,
    read: Option<&mut dyn FnMut(PaperKind)>,
) -> i32 {
    // Rendered at the notebook's page size, as the editor has the page: one an older version scaled
    // to another screen goes back to that size, and a missing or damaged page is blank paper of it.
    let mut p: Option<Box<Page>> = None;
    if store_read_page(nb, index, &mut p) != 0 {
        return -1;
    }
    // A page bigger than any e-ink screen is damaged or hostile: do not try to allocate it.
    if p.as_ref().is_some_and(|p| p.w > 6000 || p.h > 6000) {
        if let Some(p) = p {
            page_free(p);
        }
        return -1;
    }
    let Some(p) = p else { return -1 };
    if let Some(read) = read {
        read(p.paper);
    }
    // A colour page's picture first, before the page's canvas: decoded once, its luma kept in the picture
    // cache for the gray page below (bgimage_render_color), so the decode never sits beside the canvases.
    let colour = color.is_some() && layers == PAGE_LAYER_ALL && paper_is_image(p.paper) && bgimage_channels(nb.id.as_str(), p.paper) == 3;
    let has_hl = color.is_some() && layers == PAGE_LAYER_ALL && p.strokes.iter().any(|s| stroke_highlighter_color(s) != HighlighterColor::Gray);
    let mut pic = None;
    let mut next_shares = false;
    if colour {
        next_shares = index + 1 < nb.npages() && store_page_paper(nb, index + 1) == p.paper;
        pic = color_picture(nb.id.as_str(), p.paper, p.w, p.h, next_shares);
    }
    if canvas_init(c, p.w, p.h) != 0 {
        page_free(p);
        return -1;
    }
    if let Some(paper) = paper {
        *paper = p.paper.0;
    }
    if let Some(links) = links {
        links.n = nav_link_areas(links.nav, &p, nb.page_ids[index as usize], NAV_LINK_MIN_MM * dpi / 25.4, &mut links.links, &mut links.areas);
        links.doc = doclinks_targets(links.docs, &p, nb.page_ids[index as usize]);
    }
    if has_hl {
        let rgb = render_page_color(&p, dpi, c, pic.map(|b| b.px));
        if let Some(color) = color {
            *color = rgb;
        }
    } else {
        page_render_layers(c, &p, Rect { x: 0, y: 0, w: p.w, h: p.h }, dpi, layers);
        if let Some(color) = color {
            *color = None;
            if let Some(mut pic) = pic {
                // The paper alone, as the gray page has it under its ink: where the page is the paper, the
                // picture shows as it is; where ink changed it, the picture takes the same change.
                let mut cp = Canvas::default();
                if canvas_init(&mut cp, p.w, p.h) == 0 {
                    page_render_layers(&mut cp, &p, Rect { x: 0, y: 0, w: p.w, h: p.h }, dpi, PAGE_LAYER_PAPER);
                    ink_over_colour(&mut pic.px, &cp.px, &c.px);
                    *color = Some(std::mem::take(&mut pic.px));
                } else {
                    bgimage_note_missing(); // (drawn gray for want of memory: not the page, never kept)
                }
                canvas_free(&mut cp);
            }
        }
    }
    if colour && !next_shares {
        // (the next page is on another picture: this one's luma goes now, not after two more pages)
        bgimage_drop(nb.id.as_str(), paper_image_id(p.paper));
    }
    page_free(p);
    0
}

/// One page rendered at full size (paper + ink) as an 8-bit PNG (RGB when coloured highlighter export is active on a highlighted page, otherwise grayscale).
pub fn export_page_png(nb: &NotebookInfo, index: i32, dpi: f32, out: &mut Buf) -> i32 {
    export_page_png_ex(nb, index, dpi, PAGE_LAYER_ALL, 1, None, out)
}

// The box of the pixels darker than 250 (the studio's "ink" threshold too), empty if none.
fn dark_box(c: &Canvas) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (c.w, c.h, -1, -1);
    for y in 0..c.h {
        let row = &c.px[(y * c.stride) as usize..];
        let (mut first, mut last) = (-1, -1);
        for x in 0..c.w {
            if row[x as usize] < 250 {
                if first < 0 {
                    first = x;
                }
                last = x;
            }
        }
        if first < 0 {
            continue;
        }
        if first < x0 {
            x0 = first;
        }
        if last > x1 {
            x1 = last;
        }
        if y < y0 {
            y0 = y;
        }
        y1 = y;
    }
    if x1 < 0 {
        Rect { x: 0, y: 0, w: 0, h: 0 }
    } else {
        Rect { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 }
    }
}

/// What export_page_png_ex drew.
#[derive(Clone, Copy, Debug, Default)]
pub struct PageRender {
    /// the page's full size, px
    pub w: i32,
    pub h: i32,
    /// its PaperKind
    pub paper: u32,
    /// ink-only renders: box of the pixels darker than 250 (empty if none)
    pub ink: Rect,
}
/// The same with only some layers (PAGE_LAYER_* from page.h; a left-out layer is white), shrunk
/// `shrink` times by averaging whole blocks (1 = full size). info may be NULL.
pub fn export_page_png_ex(nb: &NotebookInfo, index: i32, dpi: f32, layers: i32, shrink: i32, info: Option<&mut PageRender>, out: &mut Buf) -> i32 {
    let mut c = Canvas::default();
    let mut paper: u32 = 0;
    let mut color: Option<Vec<u8>> = None;
    let want_color = layers == PAGE_LAYER_ALL;
    if index < 0
        || index >= nb.npages()
        || shrink < 1
        || render_page_links(nb, index, dpi, layers, &mut c, Some(&mut paper), None, if want_color { Some(&mut color) } else { None }, None) != 0
    {
        return -1;
    }
    if let Some(info) = info {
        *info = PageRender { w: c.w, h: c.h, paper, ink: if layers == PAGE_LAYER_INK { dark_box(&c) } else { Rect { x: 0, y: 0, w: 0, h: 0 } } };
    }
    if let Some(mut rgb) = color {
        let (mut w, mut h) = (c.w, c.h);
        canvas_free(&mut c);
        if shrink > 1 {
            let (sw, sh) = (w / shrink, h / shrink);
            if sw < 1 || sh < 1 {
                return -1;
            }
            let mut s = Vec::new();
            if s.try_reserve_exact((sw * sh * 3) as usize).is_err() {
                return -1;
            }
            s.resize((sw * sh * 3) as usize, 255);
            let n = shrink * shrink;
            for y in 0..sh {
                for x in 0..sw {
                    let mut sum = [0i32; 3];
                    for j in 0..shrink {
                        let row = (((y * shrink + j) * w + x * shrink) * 3) as usize;
                        for i in 0..shrink {
                            let at = row + (i * 3) as usize;
                            sum[0] += rgb[at] as i32;
                            sum[1] += rgb[at + 1] as i32;
                            sum[2] += rgb[at + 2] as i32;
                        }
                    }
                    let dst = ((y * sw + x) * 3) as usize;
                    s[dst] = ((sum[0] + n / 2) / n) as u8;
                    s[dst + 1] = ((sum[1] + n / 2) / n) as u8;
                    s[dst + 2] = ((sum[2] + n / 2) / n) as u8;
                }
            }
            rgb = s;
            w = sw;
            h = sh;
        }
        let png = png_to_mem_rgb(&rgb, w, h);
        drop(rgb);
        let Some(png) = png else { return -1 };
        return buf_append(out, png.as_slice());
    }
    if shrink > 1 {
        // whole shrink x shrink blocks from the top left; leftover edge pixels drop
        let mut s = Canvas::default();
        if c.w / shrink < 1 || c.h / shrink < 1 || canvas_init(&mut s, c.w / shrink, c.h / shrink) != 0 {
            canvas_free(&mut c);
            return -1;
        }
        let n = shrink * shrink;
        for y in 0..s.h {
            for x in 0..s.w {
                let mut sum: i32 = 0;
                for j in 0..shrink {
                    let at = ((y * shrink + j) * c.stride + x * shrink) as usize;
                    for i in 0..shrink {
                        sum += c.px[at + i as usize] as i32;
                    }
                }
                s.px[(y * s.stride + x) as usize] = ((sum + n / 2) / n) as u8;
            }
        }
        canvas_free(&mut c);
        c = s;
    }
    let png = png_to_mem(&c);
    canvas_free(&mut c);
    let Some(png) = png else { return -1 };
    buf_append(out, png.as_slice())
}

// ---- PDF ----

// PDF text string as UTF-16BE hex with BOM (handles any UTF-8 name).
fn pdf_text(b: &mut Buf, s: &[u8]) {
    buf_printf!(b, "<FEFF");
    let mut i = 0;
    while i < s.len() {
        let mut c = s[i] as u32;
        i += 1;
        let mut extra: i32 = if c >= 0xF0 {
            3
        } else if c >= 0xE0 {
            2
        } else if c >= 0xC0 {
            1
        } else {
            0
        };
        if extra != 0 {
            c &= 0x3F >> extra;
        }
        while extra > 0 && i < s.len() && (s[i] & 0xC0) == 0x80 {
            extra -= 1;
            c = (c << 6) | (s[i] as u32 & 0x3F);
            i += 1;
        }
        if c >= 0x10000 {
            c -= 0x10000;
            buf_printf!(b, "%04X%04X", 0xD800 + (c >> 10), 0xDC00 + (c & 0x3FF));
        } else {
            buf_printf!(b, "%04X", c);
        }
    }
    buf_printf!(b, ">");
}

/// Whole notebook as a PDF: one page per notebook page, each a Flate-compressed DeviceGray
/// image at the page's physical size (w/dpi inches), or DeviceRGB for a page whose picture has
/// colour (the ink drawn over it). Title = notebook name. The section names (nav.ini) are its
/// outline, and the links drawn to pages (links.ini) and the document's own (doclinks.ini) are
/// links on its pages. It is made in a Buf here; `export_notebook_pdf_to` writes it to any Sink,
/// object by object, one page in memory at a time.
pub fn export_notebook_pdf(nb: &NotebookInfo, dpi: f32, out: &mut Buf) -> i32 {
    export_notebook_pdf_progress(nb, dpi, out, None)
}

/// The PDF's writer: objects go to a scratch buffer, which is handed to the sink at the end of each
/// page (and before a page's image, which goes to the sink straight), keeping the offsets the xref wants.
struct PdfOut<'a> {
    sink: &'a mut dyn Sink,
    buf: Buf,
    /// bytes the sink has taken (64 bits on the 32-bit Kindle too: a PDF may pass 4 GiB)
    pos: u64,
    off: Vec<u64>,
}
/// The most bytes a PDF may have: its xref writes each offset in 10 digits.
const PDF_MAX_BYTES: u64 = 9_999_999_999;
impl PdfOut<'_> {
    fn here(&self) -> u64 {
        self.pos + self.buf.data.len() as u64
    }
    /// The C's OBJ(i): notes where object i starts and opens it.
    fn obj(&mut self, i: i32) {
        let at = self.here();
        self.off[i as usize] = at;
        buf_printf!(&mut self.buf, "%d 0 obj\n", i);
    }
    fn flush(&mut self) {
        if self.buf.data.is_empty() {
            return;
        }
        if self.buf.err || !self.sink.put(&self.buf.data) {
            self.buf.err = true;
        }
        self.pos += self.buf.data.len() as u64;
        self.buf.data.clear();
    }
    /// A big block, straight to the sink.
    fn big(&mut self, b: &[u8]) {
        self.flush();
        if self.buf.err || !self.sink.put(b) {
            self.buf.err = true;
        }
        self.pos += b.len() as u64;
    }
}

/// Optional page-completion callback, including (0, total) before rendering. No global state;
/// the Share child uses it to report preparation without changing the PDF bytes.
pub fn export_notebook_pdf_progress(nb: &NotebookInfo, dpi: f32, out: &mut Buf, progress: Option<&mut dyn FnMut(i32, i32)>) -> i32 {
    let mut sink = BufSink(out);
    export_notebook_pdf_to(nb, dpi, &mut sink, PdfCacheMode::Read, progress)
}

/// The notebook's PDF into a sink, a page at a time. `mode` says how the page-stream cache is used
/// (pdfcache.rs): the bytes are the same in every mode, a page being drawn or found.
pub fn export_notebook_pdf_to(nb: &NotebookInfo, dpi: f32, sink: &mut dyn Sink, mode: PdfCacheMode, mut progress: Option<&mut dyn FnMut(i32, i32)>) -> i32 {
    let np = nb.npages();
    if let Some(f) = progress.as_deref_mut() {
        f(0, np);
    }
    // The section names make the outline (a viewer's table of contents), and the links drawn on the
    // pages links to their pages (one to the Index has no place to go in the PDF).
    let mut named = vec![0i32; if np > 0 { np as usize } else { 1 }];
    let mut nav = Nav::default();
    nav_init(&mut nav);
    nav_load(nb.id.as_str(), &mut nav); // what does not read is left out
    let nnamed = nav_index(&nav, nb, &mut named[..np as usize]);
    let dl = doclinks_load(nb.id.as_str()); // what does not read is left out
    let page_at: std::collections::HashMap<u32, i32> = nb.page_ids.iter().enumerate().map(|(i, &p)| (p, i as i32)).collect();
    let mut pl = PageLinks {
        nav: &nav,
        docs: &dl,
        doc: Vec::new(),
        links: [NavLink::default(); NAV_LINKS_PER_PAGE as usize],
        areas: [Rect::default(); NAV_LINKS_PER_PAGE as usize],
        n: 0,
    };
    let mut cache = PdfCache::open(nb, dpi, mode);
    // Objects: 1 catalog, 2 pages, 3 info, then 3 per page (page, content, image), then the outline
    // (its root, then one per section) when there are names, then each link as its page comes.
    let outline = 4 + 3 * np;
    let mut nobj = 3 + 3 * np + if nnamed != 0 { 1 + nnamed } else { 0 };
    let mut cap = nobj + 16;
    let mut out = PdfOut { sink, buf: Buf::default(), pos: 0, off: vec![0; cap as usize + 1] };
    let mut rc = 0;
    // The comment's four bytes above 127 mark the file as binary for the tools that move it. They are
    // not UTF-8, so the line cannot be a Rust format string: the C's buf_printf copies them as they
    // are, and so does this.
    buf_append(&mut out.buf, b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    out.obj(1);
    if nnamed != 0 {
        buf_printf!(&mut out.buf, "<< /Type /Catalog /Pages 2 0 R /Outlines %d 0 R /PageMode /UseOutlines >>\nendobj\n", outline);
    } else {
        buf_printf!(&mut out.buf, "<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    }
    out.obj(2);
    buf_printf!(&mut out.buf, "<< /Type /Pages /Count %d /Kids [", np);
    for i in 0..np {
        buf_printf!(&mut out.buf, " %d 0 R", 4 + 3 * i);
    }
    buf_printf!(&mut out.buf, " ] >>\nendobj\n");
    out.obj(3);
    buf_printf!(&mut out.buf, "<< /Title ");
    pdf_text(&mut out.buf, nb.name.as_bytes());
    buf_printf!(&mut out.buf, " /Creator (Grimoire %s) /Producer (Grimoire) >>\nendobj\n", GRIMOIRE_VERSION);
    for i in 0..np {
        if rc != 0 {
            break;
        }
        let Some(img) = page_image(nb, i, dpi, &mut cache, &mut pl) else {
            rc = -1;
            break;
        };
        let pw = (img.w as f32) * 72.0 / dpi;
        let ph = (img.h as f32) * 72.0 / dpi;
        let pobj = 4 + 3 * i;
        let cobj = pobj + 1;
        let iobj = pobj + 2;
        // This page's links that go to a page: their objects come next.
        let mut to = [0i32; NAV_LINKS_PER_PAGE as usize];
        let mut nannot: i32 = 0;
        let first_annot = nobj + 1;
        for k in 0..pl.n as usize {
            let at = nav_link_page(&pl.links[k], nb);
            if at >= 0 {
                pl.areas[nannot as usize] = pl.areas[k];
                to[nannot as usize] = at;
                nannot += 1;
            }
        }
        // The page's document links follow the user's, each at its exact area (a viewer's tap box).
        let mut areas: Vec<Rect> = pl.areas[..nannot as usize].to_vec();
        let mut tos: Vec<i32> = to[..nannot as usize].to_vec();
        for (t, r) in &pl.doc {
            if let Some(&at) = page_at.get(t) {
                areas.push(*r);
                tos.push(at);
            }
        }
        let nannot = areas.len() as i32;
        if nobj + nannot > cap {
            let grown = (nobj + nannot) * 2;
            if out.off.try_reserve_exact((grown as usize + 1).saturating_sub(out.off.len())).is_err() {
                rc = -1;
                break;
            }
            out.off.resize(grown as usize + 1, 0);
            cap = grown;
        }
        nobj += nannot;
        out.obj(pobj);
        buf_printf!(
            &mut out.buf,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %.2f %.2f] /Contents %d 0 R /Resources << /XObject << /Im0 %d 0 R >> >>",
            pw,
            ph,
            cobj,
            iobj
        );
        if nannot != 0 {
            buf_printf!(&mut out.buf, " /Annots [");
            for k in 0..nannot {
                buf_printf!(&mut out.buf, " %d 0 R", first_annot + k);
            }
            buf_printf!(&mut out.buf, " ]");
        }
        buf_printf!(&mut out.buf, " >>\nendobj\n");
        for k in 0..nannot {
            let r = areas[k as usize];
            let s = 72.0f32 / dpi;
            out.obj(first_annot + k);
            buf_printf!(
                &mut out.buf,
                "<< /Type /Annot /Subtype /Link /Rect [%.2f %.2f %.2f %.2f] /Border [0 0 0] /Dest [%d 0 R /Fit] >>\nendobj\n",
                (r.x as f32) * s,
                fmla(-((r.y + r.h) as f32), s, ph),
                ((r.x + r.w) as f32) * s,
                fmla(-(r.y as f32), s, ph),
                4 + 3 * tos[k as usize]
            );
        }
        let mut content = String::new();
        let cl = csnprintf!(&mut content, 128, "q %.2f 0 0 %.2f 0 0 cm /Im0 Do Q\n", pw, ph);
        out.obj(cobj);
        buf_printf!(&mut out.buf, "<< /Length %d >>\nstream\n%s\nendstream\nendobj\n", cl, &content);
        out.obj(iobj);
        buf_printf!(
            &mut out.buf,
            "<< /Type /XObject /Subtype /Image /Width %d /Height %d /ColorSpace /%s /BitsPerComponent 8 /Filter /FlateDecode /Length %d >>\nstream\n",
            (pw * dpi / 72.0 + 0.5) as i32,
            (ph * dpi / 72.0 + 0.5) as i32,
            if img.ch == 3 { "DeviceRGB" } else { "DeviceGray" },
            img.stream_len() as i32
        );
        for piece in img.pieces() {
            out.big(piece);
        }
        drop(img);
        buf_printf!(&mut out.buf, "\nendstream\nendobj\n");
        out.flush();
        if out.buf.err {
            rc = -1;
        }
        if rc == 0 {
            if let Some(f) = progress.as_deref_mut() {
                f(i + 1, np);
            }
        }
    }
    if rc == 0 && nnamed != 0 {
        out.obj(outline);
        buf_printf!(&mut out.buf, "<< /Type /Outlines /First %d 0 R /Last %d 0 R /Count %d >>\nendobj\n", outline + 1, outline + nnamed, nnamed);
        for k in 0..nnamed {
            out.obj(outline + 1 + k);
            buf_printf!(&mut out.buf, "<< /Title ");
            pdf_text(&mut out.buf, nav_name(&nav, nb.page_ids[named[k as usize] as usize]).as_bytes());
            buf_printf!(&mut out.buf, " /Parent %d 0 R", outline);
            if k != 0 {
                buf_printf!(&mut out.buf, " /Prev %d 0 R", outline + k);
            }
            if k + 1 < nnamed {
                buf_printf!(&mut out.buf, " /Next %d 0 R", outline + 2 + k);
            }
            buf_printf!(&mut out.buf, " /Dest [%d 0 R /Fit] >>\nendobj\n", 4 + 3 * named[k as usize]);
        }
    }
    nav_free(&mut nav);
    if rc == 0 && out.here() > PDF_MAX_BYTES {
        rc = -1; // (an offset the xref cannot write: the PDF fails, never a broken one handed over as good)
    }
    if rc == 0 {
        let xref = out.here();
        buf_printf!(&mut out.buf, "xref\n0 %d\n0000000000 65535 f \n", nobj + 1);
        for i in 1..=nobj {
            buf_append(&mut out.buf, format!("{:010} 00000 n \n", out.off[i as usize]).as_bytes());
        }
        buf_printf!(&mut out.buf, "trailer\n<< /Size %d /Root 1 0 R /Info 3 0 R >>\nstartxref\n", nobj + 1);
        buf_append(&mut out.buf, format!("{xref}\n%%EOF\n").as_bytes());
    }
    out.flush();
    COLOR_PIC.with(|c| *c.borrow_mut() = None);
    if rc != 0 || out.buf.err {
        -1
    } else {
        0
    }
}

/// Page `index`'s image for the PDF, and its links in `pl`: the cache's record when it fits the page
/// as it is, else the page drawn (and kept, when the cache is written). None when it cannot be drawn.
fn page_image(nb: &NotebookInfo, index: i32, dpi: f32, cache: &mut Option<PdfCache>, pl: &mut PageLinks) -> Option<PageImage> {
    let pid = nb.page_ids[index as usize];
    // (the page file's stamp before anything reads it: a save that comes while the page is drawn must not
    // make the picture drawn from the old page pass for the new one's)
    let stamp = cache.as_ref().map(|c| c.stamp_of(nb, pid));
    if let Some(img) = cache.as_mut().zip(stamp.as_ref()).and_then(|(c, st)| c.get(nb, pid, st)) {
        // A page with no links needs no reading: its image is all the PDF takes from it.
        let mut first = 0;
        pl.n = 0;
        pl.doc.clear();
        if nav_links_of(pl.nav, pid, &mut first) > 0 || !doclinks_of(pl.docs, pid).is_empty() {
            let mut p: Option<Box<Page>> = None;
            if store_read_page(nb, index, &mut p) != 0 {
                return None;
            }
            let p = p?;
            pl.n = nav_link_areas(pl.nav, &p, pid, NAV_LINK_MIN_MM * dpi / 25.4, &mut pl.links, &mut pl.areas);
            pl.doc = doclinks_targets(pl.docs, &p, pid);
            page_free(p);
        }
        return Some(img);
    }
    pdf_page_rendered();
    let mut c = Canvas::default();
    let mut paper = 0u32;
    let mut color: Option<Vec<u8>> = None;
    // (the picture's stamp once the page is read, before its picture is: a picture made or replaced while
    // the page is drawn leaves the record stale, never trusted)
    let mut pic: Option<PicStamp> = None;
    let mut stamp_picture = |k: PaperKind| {
        if let Some(cache) = cache.as_mut().filter(|c| c.writes()) {
            pic = Some(cache.picture(nb, k.0));
        }
    };
    bgimage_take_missing(); // (what drew white before: not this page's)
    if render_page_links(nb, index, dpi, PAGE_LAYER_ALL, &mut c, Some(&mut paper), Some(pl), Some(&mut color), Some(&mut stamp_picture)) != 0 {
        return None;
    }
    // A page drawn while its picture was missing or did not decode (white paper, or gray for colour) is
    // the PDF of this run only: never kept, so the next mirror draws it again with its picture.
    let missing = bgimage_take_missing();
    let (w, h) = (c.w, c.h);
    let ch = if color.is_some() { 3 } else { 1 };
    if color.is_some() {
        canvas_free(&mut c); // (a colour page is its RGB plane: the gray canvas goes before the compressor)
    }
    let z = {
        let plane: &[u8] = match &color {
            Some(rgb) => rgb,
            None => &c.px[..(w * h) as usize],
        };
        zlib_compress(plane)
    };
    // (the pixels go before the stream is kept or sent: one copy of the page at a time)
    drop(color);
    canvas_free(&mut c);
    let img = PageImage::new(w, h, ch, z?);
    if let (Some(cache), Some(stamp), Some(pic)) = (cache.as_mut(), stamp.as_ref(), pic) {
        if !missing {
            cache.put(pid, stamp, paper, pic, &img);
        }
    }
    Some(img)
}

/// `rgb` (3 bytes a pixel) given the change from the gray paper to the gray page: a darker pixel
/// scales each channel by the same ratio, a lighter one (white ink) moves each toward white by the
/// same share. Untouched pixels stay the picture's own.
pub fn ink_over_colour(rgb: &mut [u8], paper: &[u8], page: &[u8]) {
    for (i, (&g0, &g1)) in paper.iter().zip(page.iter()).enumerate() {
        if g0 == g1 {
            continue;
        }
        let px = &mut rgb[3 * i..3 * i + 3];
        if g1 < g0 {
            for v in px.iter_mut() {
                *v = ((*v as u32 * g1 as u32 + (g0 as u32) / 2) / g0 as u32) as u8;
            }
        } else {
            let (num, den) = ((g1 - g0) as u32, (255 - g0) as u32);
            for v in px.iter_mut() {
                *v = (*v as u32 + ((255 - *v as u32) * num + den / 2) / den) as u8;
            }
        }
    }
}

// ---- zip ----

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB88320u32 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};
fn crc32_of(p: &[u8]) -> u32 {
    let mut c = 0xFFFFFFFFu32;
    for &b in p {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFFFFFFu32
}

fn le16(b: &mut Buf, v: u16) {
    buf_append(b, &[v as u8, (v >> 8) as u8]);
}
fn le32(b: &mut Buf, v: u32) {
    buf_append(b, &[v as u8, (v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8]);
}

fn dos_time() -> (u16, u16) {
    let tm = local_tm(wall_time());
    let t = ((tm.tm_hour << 11) | (tm.tm_min << 5) | (tm.tm_sec / 2)) as u16;
    let d = (((tm.tm_year - 80) << 9) | ((tm.tm_mon + 1) << 5) | tm.tm_mday) as u16;
    (t, d)
}

/// A zip (stored or deflated entries, CRC32, no zip64) streaming builder: with a sink, each entry goes
/// out as it is finished and `out` is only the scratch it is built in. An entry refused (past the
/// format's 4 GiB, out of memory, a streamed entry whose maker failed midway) cannot be taken back from
/// what is already out: it fails the whole zip, and zip_end says so.
pub struct ZipWriter<'a> {
    pub out: &'a mut Buf,
    pub central: Buf,
    pub count: i32,
    sink: Option<&'a mut dyn Sink>,
    /// bytes already handed to the sink
    flushed: u64,
    /// an entry was refused or broken: the zip is no good
    failed: bool,
}
/// The most a zip without zip64 can say: an offset or a size in 32 bits.
const ZIP_MAX: u64 = 0xFFFFFFF0;
/// (The C's zip_begin(z, out) fills a ZipWriter in place; here it makes one.)
pub fn zip_begin(out: &mut Buf) -> ZipWriter<'_> {
    ZipWriter { out, central: Buf::default(), count: 0, sink: None, flushed: 0, failed: false }
}
/// A zip made into a sink as it goes, `scratch` holding one entry at a time.
pub fn zip_begin_to<'a>(scratch: &'a mut Buf, sink: &'a mut dyn Sink) -> ZipWriter<'a> {
    ZipWriter { out: scratch, central: Buf::default(), count: 0, sink: Some(sink), flushed: 0, failed: false }
}
fn zip_pos(z: &ZipWriter) -> u64 {
    z.flushed + z.out.data.len() as u64
}
/// Hands what is built to the sink (when there is one).
fn zip_spill(z: &mut ZipWriter) {
    if let Some(s) = z.sink.as_deref_mut() {
        if z.out.data.is_empty() {
            return;
        }
        if z.out.err || !s.put(&z.out.data) {
            z.out.err = true;
        }
        z.flushed += z.out.data.len() as u64;
        z.out.data.clear();
    }
}

#[allow(clippy::too_many_arguments)]
fn zip_central(z: &mut ZipWriter, name: &[u8], flags: u16, method: u16, crc: u32, csize: u32, usize_: u32, local_off: u32) {
    let (t, d) = dos_time();
    let c = &mut z.central;
    le32(c, 0x02014b50);
    le16(c, 0x0314); // made by: unix, 2.0
    le16(c, 20);
    le16(c, flags);
    le16(c, method);
    le16(c, t);
    le16(c, d);
    le32(c, crc);
    le32(c, csize);
    le32(c, usize_);
    le16(c, name.len() as u16);
    le16(c, 0);
    le16(c, 0);
    le16(c, 0);
    le16(c, 0);
    le32(c, 0o100644u32 << 16);
    le32(c, local_off);
    buf_append(c, name);
    z.count += 1;
}

pub fn zip_add(z: &mut ZipWriter, name: &str, data: &[u8], deflate: bool) -> i32 {
    let len = data.len();
    if len as u64 > ZIP_MAX || zip_pos(z) > ZIP_MAX || z.count >= 0xFFFF {
        z.failed = true;
        return -1; // no zip64
    }
    let crc = crc32_of(data);
    let mut method: u16 = 0;
    let mut plen = len;
    // Zip wants raw deflate: the zlib stream without its 2-byte header and 4-byte adler32 trailer,
    // and only where that is shorter than the data.
    let zbuf = if deflate && len > 64 { zlib_compress(data).filter(|zb| zb.len() > 6 && zb.len() - 6 < len) } else { None };
    if let Some(zb) = &zbuf {
        plen = zb.len() - 6;
        method = 8;
    }
    let (t, d) = dos_time();
    let nl = name.len() as u16;
    let name_bytes = &name.as_bytes()[..nl as usize];
    let local_off = zip_pos(z) as u32;
    let o = &mut *z.out;
    le32(o, 0x04034b50);
    le16(o, 20);
    le16(o, 0x0800); // UTF-8 names
    le16(o, method);
    le16(o, t);
    le16(o, d);
    le32(o, crc);
    le32(o, plen as u32);
    le32(o, len as u32);
    le16(o, nl);
    le16(o, 0);
    buf_append(o, name_bytes);
    let rc = match &zbuf {
        Some(zb) => zb.range(2, zb.len() - 4).map(|piece| buf_append(o, piece)).min().unwrap_or(0),
        None => buf_append(o, data),
    };
    zip_central(z, name_bytes, 0x0800, method, crc, plen as u32, len as u32, local_off);
    zip_spill(z);
    if rc != 0 || z.out.err {
        z.failed = true;
        return -1;
    }
    0
}

/// The CRC-32 running state after p (start from 0xFFFFFFFF, and xor the end with it).
fn crc32_run(mut c: u32, p: &[u8]) -> u32 {
    for &b in p {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c
}

/// An entry's bytes as they are made: counted, checksummed, and written as the stored blocks of a
/// deflate stream (65535 bytes at most each), the entry's sizes being known only at its end.
struct EntrySink<'b, 'a> {
    z: &'b mut ZipWriter<'a>,
    block: Vec<u8>,
    crc: u32,
    size: u64,
    packed: u64,
}
impl EntrySink<'_, '_> {
    fn emit(&mut self, last: bool) {
        let n = self.block.len() as u16;
        let o = &mut *self.z.out;
        buf_append(o, &[last as u8]);
        le16(o, n);
        le16(o, !n);
        buf_append(o, &self.block);
        self.packed += 5 + self.block.len() as u64;
        self.block.clear();
        if self.z.out.data.len() >= 1 << 16 {
            zip_spill(self.z);
        }
    }
}
impl Sink for EntrySink<'_, '_> {
    fn put(&mut self, mut b: &[u8]) -> bool {
        self.crc = crc32_run(self.crc, b);
        self.size += b.len() as u64;
        while !b.is_empty() {
            let room = 65535 - self.block.len();
            let n = room.min(b.len());
            self.block.extend_from_slice(&b[..n]);
            b = &b[n..];
            if self.block.len() == 65535 {
                self.emit(false);
            }
        }
        !self.z.out.err
    }
}

/// An entry whose bytes `fill` makes into the sink it is given, written as they come: a local header
/// that leaves the sizes to the data descriptor after the data (flag bit 3), the data as stored
/// deflate blocks, then the descriptor; the central directory has the true sizes. Memory: one block.
/// -1 when `fill` fails (the zip is then broken: the caller stops) or the zip is full.
pub fn zip_add_stream(z: &mut ZipWriter, name: &str, fill: &mut dyn FnMut(&mut dyn Sink) -> i32) -> i32 {
    if zip_pos(z) > ZIP_MAX || z.count >= 0xFFFF {
        z.failed = true;
        return -1;
    }
    let (t, d) = dos_time();
    let nl = name.len() as u16;
    let name_bytes = &name.as_bytes()[..nl as usize];
    let local_off = zip_pos(z) as u32;
    {
        let o = &mut *z.out;
        le32(o, 0x04034b50);
        le16(o, 20);
        le16(o, 0x0808); // UTF-8 names, sizes after the data
        le16(o, 8);
        le16(o, t);
        le16(o, d);
        le32(o, 0);
        le32(o, 0);
        le32(o, 0);
        le16(o, nl);
        le16(o, 0);
        buf_append(o, name_bytes);
    }
    let mut es = EntrySink { z: &mut *z, block: Vec::new(), crc: 0xFFFFFFFF, size: 0, packed: 0 };
    let rc = fill(&mut es);
    es.emit(true); // (the last block, empty or not)
    let (crc, size, packed) = (es.crc ^ 0xFFFFFFFF, es.size, es.packed);
    drop(es);
    if rc != 0 || size > ZIP_MAX || packed > ZIP_MAX {
        z.failed = true; // (its header and bytes are out: the zip is broken)
        return -1;
    }
    let o = &mut *z.out;
    le32(o, 0x08074b50);
    le32(o, crc);
    le32(o, packed as u32);
    le32(o, size as u32);
    zip_central(z, name_bytes, 0x0808, 8, crc, packed as u32, size as u32, local_off);
    zip_spill(z);
    if z.out.err {
        z.failed = true;
        -1
    } else {
        0
    }
}

/// The central directory and its end. -1 when the zip is no good: an entry was refused or broken, or
/// the directory itself starts or ends past what 32 bits can say.
pub fn zip_end(z: &mut ZipWriter) -> i32 {
    let at = zip_pos(z);
    let past = at > ZIP_MAX || at + z.central.data.len() as u64 + 22 > u32::MAX as u64;
    let cd_off = at as u32;
    buf_append(z.out, &z.central.data);
    let o = &mut *z.out;
    le32(o, 0x06054b50);
    le16(o, 0);
    le16(o, 0);
    le16(o, z.count as u16);
    le16(o, z.count as u16);
    le32(o, z.central.data.len() as u32);
    le32(o, cd_off);
    let rc = buf_append(o, b"\0\0");
    zip_spill(z);
    let bad = z.central.err || z.out.err || z.failed || past;
    buf_free(&mut z.central);
    if rc != 0 || bad {
        -1
    } else {
        0
    }
}

// The notebook's image papers (docs/FORMAT.md): raw/bg/<id>.png, index.ini and pages.ini, so a raw
// copy of the notebook draws its pages as the Kindle does. PNGs are stored, not deflated again.
fn add_raw_pictures(dir: &str, z: &mut ZipWriter, dirprefix: &str) -> i32 {
    let mut bg = String::new();
    csnprintf!(&mut bg, 760, "%s/bg", dir);
    let Ok(dd) = std::fs::read_dir(&bg) else { return 0 };
    let mut names: Vec<String> = Vec::new();
    for e in dd.flatten() {
        // (A name that is not UTF-8 is none of the three kinds below.)
        let Some(f) = e.file_name().to_str().map(|s| s.to_string()) else { continue };
        // <6 hex digits>.png
        let fb = f.as_bytes();
        let pic = fb.len() == 10 && &fb[6..] == b".png" && fb[..6].iter().all(|&c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        if !pic && f != "index.ini" && f != "pages.ini" {
            continue;
        }
        names.push(f);
    }
    names.sort();
    for nm in &names {
        let mut path = String::new();
        let mut name = String::new();
        csnprintf!(&mut path, 1000, "%s/%s", &bg, nm);
        if let Some(d) = read_file(&path) {
            csnprintf!(&mut name, 700, "%sraw/bg/%s", dirprefix, nm);
            zip_add(z, &name, &d, !nm.contains(".png"));
        }
    }
    0
}

fn add_raw_files(nb: &NotebookInfo, z: &mut ZipWriter, dirprefix: &str) -> i32 {
    let mut dir = String::new();
    store_notebook_dir(nb.id.as_str(), &mut dir, 700);
    let mut path = String::new();
    let mut name = String::new();
    // Notebook metadata, the book-page map and named sections: a notebook put back from the zip
    // keeps its navigation as well as its ink and pictures (and, from 2.2, its web links).
    const K_INFO: [&str; 6] = ["notebook.ini", "source.ini", "nav.ini", "links.ini", "doclinks.ini", WEBLINKS_FILE];
    for k in K_INFO {
        csnprintf!(&mut path, 900, "%s/%s", &dir, k);
        let Some(d) = read_file(&path) else { continue };
        csnprintf!(&mut name, 600, "%sraw/%s", dirprefix, k);
        zip_add(z, &name, &d, true);
    }
    for i in 0..nb.page_ids.len() {
        csnprintf!(&mut path, 900, "%s/p%u.qpg", &dir, nb.page_ids[i]);
        let Some(d) = read_file(&path) else { continue };
        csnprintf!(&mut name, 600, "%sraw/p%u.qpg", dirprefix, nb.page_ids[i]);
        zip_add(z, &name, &d, true);
    }
    add_raw_pictures(&dir, z, dirprefix)
}

fn notebook_into_zip(nb: &NotebookInfo, dpi: f32, z: &mut ZipWriter, prefix: &str, dirname_: Option<&str>, pngs: bool) -> i32 {
    let mut safe = String::new();
    export_safe_name(nb.name.as_str(), &mut safe, STORE_NAME_LEN);
    let mut dirp = String::new();
    let mut name = String::new();
    csnprintf!(&mut dirp, 400, "%s%s/", prefix, dirname_.unwrap_or(&safe));
    // The PDF is made into the zip entry as its pages come (a data descriptor ends it): never whole in memory.
    csnprintf!(&mut name, 600, "%s%s.pdf", &dirp, &safe);
    if zip_add_stream(z, &name, &mut |s| export_notebook_pdf_to(nb, dpi, s, PdfCacheMode::Read, None)) != 0 {
        return -1;
    }
    if pngs {
        for i in 0..nb.npages() {
            let mut png = Buf::default();
            if export_page_png(nb, i, dpi, &mut png) == 0 {
                csnprintf!(&mut name, 600, "%spage-%03d.png", &dirp, i + 1);
                zip_add(z, &name, &png.data, false);
            }
            buf_free(&mut png);
        }
    }
    add_raw_files(nb, z, &dirp)
}

/// Notebook zip: "<name>/<name>.pdf", "<name>/page-001.png"..., "<name>/raw/" (notebook.ini + .qpg,
/// nav.ini section names, links.ini links, and bg/ with the notebook's image papers: <id>.png,
/// index.ini, pages.ini).
pub fn export_notebook_zip(nb: &NotebookInfo, dpi: f32, z: &mut ZipWriter, prefix: &str) -> i32 {
    notebook_into_zip(nb, dpi, z, prefix, None, true)
}

/// Sanitize each logical component, retaining hierarchy in folder ZIPs.
fn export_folder_components(path: &str) -> String {
    let mut result = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        let mut safe = String::new();
        export_safe_name(part, &mut safe, STORE_NAME_LEN);
        if !result.is_empty() {
            result.push('/');
        }
        result.push_str(&safe);
    }
    result
}

/// Every notebook in folder ("" = all notebooks, grouped "<folder>/<name>/..."). To bound memory
/// on the device, folder/all zips carry each notebook's PDF + raw files, not per-page PNGs.
pub fn export_folder_zip(folder: &str, dpi: f32, out: &mut Buf) -> i32 {
    let mut z = zip_begin(out);
    let rc = export_folder_zip_into(folder, dpi, &mut z);
    if zip_end(&mut z) != 0 {
        -1
    } else {
        rc
    }
}

/// export_folder_zip into a sink, an entry at a time.
pub fn export_folder_zip_to(folder: &str, dpi: f32, sink: &mut dyn Sink) -> i32 {
    let mut scratch = Buf::default();
    let mut z = zip_begin_to(&mut scratch, sink);
    let rc = export_folder_zip_into(folder, dpi, &mut z);
    if zip_end(&mut z) != 0 {
        -1
    } else {
        rc
    }
}

/// export_notebook_zip into a sink, an entry at a time.
pub fn export_notebook_zip_to(nb: &NotebookInfo, dpi: f32, sink: &mut dyn Sink) -> i32 {
    let mut scratch = Buf::default();
    let mut z = zip_begin_to(&mut scratch, sink);
    let rc = export_notebook_zip(nb, dpi, &mut z, "");
    if zip_end(&mut z) != 0 {
        -1
    } else {
        rc
    }
}

fn export_folder_zip_into(folder: &str, dpi: f32, z: &mut ZipWriter) -> i32 {
    let mut nbs: Vec<NotebookInfo> = Vec::new();
    if store_list(&mut nbs) != 0 {
        return -1;
    }
    // Track used "<folder>/<name>" paths to disambiguate duplicates.
    let mut used: Vec<String> = Vec::new();
    for nb in &nbs {
        if !store_folder_contains(folder, nb.folder.as_str()) {
            continue;
        }
        let sf;
        let mut sn = String::new();
        let mut prefix = String::new();
        let mut dir = String::new();
        let relative = if folder.is_empty() {
            nb.folder.as_str()
        } else {
            nb.folder.as_str().strip_prefix(folder).unwrap_or("").trim_start_matches('/')
        };
        if !relative.is_empty() {
            sf = export_folder_components(relative);
            csnprintf!(&mut prefix, 400, "%s/", &sf);
        }
        export_safe_name(nb.name.as_str(), &mut sn, STORE_NAME_LEN);
        strlcpy_q(&mut dir, &sn, 400);
        let mut k = 2;
        loop {
            let mut key = String::new();
            csnprintf!(&mut key, 400, "%s%s", &prefix, &dir);
            if !used.contains(&key) {
                let mut u = String::new();
                strlcpy_q(&mut u, &key, 400);
                used.push(u);
                break;
            }
            csnprintf!(&mut dir, 400, "%s (%d)", &sn, k);
            k += 1;
        }
        notebook_into_zip(nb, dpi, z, &prefix, Some(&dir), false);
    }
    0
}

/// Where export_mirror_pdf puts (or put) this notebook's PDF.
pub fn export_mirror_path(nb: &NotebookInfo, mirror_dir: &str, buf: &mut String, cap: usize) {
    let mut sf = String::new();
    let mut sn = String::new();
    export_safe_name(nb.name.as_str(), &mut sn, STORE_NAME_LEN);
    if !nb.folder.is_empty() {
        export_safe_name(nb.folder.as_str(), &mut sf, STORE_NAME_LEN);
        csnprintf!(buf, cap, "%s/%s/%s.pdf", mirror_dir, &sf, &sn);
    } else {
        csnprintf!(buf, cap, "%s/%s.pdf", mirror_dir, &sn);
    }
}

/// After removing/renaming a logical folder: remove only its empty mirror directory, without
/// following symlinks or removing a directory another folder uses. 1 removed, 0 kept, -1 error.
pub fn export_mirror_prune_folder(folder: &str, mirror_dir: &str) -> i32 {
    if folder.is_empty() {
        return 0; // never remove the mirror root
    }
    let mut name = String::new();
    export_safe_name(folder, &mut name, STORE_NAME_LEN);
    let cdir = cstr(mirror_dir);
    // SAFETY: open reads the NUL-terminated path we own.
    let fd = unsafe { libc::open(cdir.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return if errno() == libc::ENOENT { 0 } else { -1 };
    }
    // SAFETY: stat is plain data; zeroed is a valid value, and fstatat fills it.
    let mut target: libc::stat = unsafe { std::mem::zeroed() };
    let cname = cstr(&name);
    // SAFETY: fstatat reads the NUL-terminated name relative to the open directory fd, and writes
    // one stat into our local.
    let rc = unsafe { libc::fstatat(fd, cname.as_ptr(), &mut target, libc::AT_SYMLINK_NOFOLLOW) };
    if rc != 0 || (target.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        // SAFETY: fd is the descriptor opened above, closed once.
        unsafe { libc::close(fd) };
        return 0;
    }
    // Sanitized names may collide; case-folding filesystems and aliases may share an inode too.
    // Keep the directory if any remaining logical folder still uses it.
    let mut folders: Vec<String> = Vec::new();
    if store_list_folders(&mut folders) != 0 {
        // SAFETY: fd is the descriptor opened above, closed once.
        unsafe { libc::close(fd) };
        return -1;
    }
    let mut used = false;
    for f in &folders {
        if used {
            break;
        }
        let mut safe = String::new();
        export_safe_name(f, &mut safe, STORE_NAME_LEN);
        used = name == safe || {
            let csafe = cstr(&safe);
            // SAFETY: stat is plain data; zeroed is a valid value, and fstatat fills it.
            let mut other: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: as the fstatat above, following symlinks this time.
            unsafe { libc::fstatat(fd, csafe.as_ptr(), &mut other, 0) == 0 && target.st_dev == other.st_dev && target.st_ino == other.st_ino }
        };
    }
    let mut rc = 0;
    if !used {
        // SAFETY: unlinkat removes the empty directory named relative to the open directory fd.
        if unsafe { libc::unlinkat(fd, cname.as_ptr(), libc::AT_REMOVEDIR) } == 0 {
            rc = 1;
        } else {
            let e = errno();
            if e != libc::ENOENT && e != libc::ENOTEMPTY && e != libc::EEXIST {
                rc = -1;
            }
        }
    }
    // A nonempty directory, including one with KOReader sidecars, is deliberately left alone.
    // SAFETY: fd is the descriptor opened above, closed once.
    unsafe { libc::close(fd) };
    rc
}

/// The temporary file a mirror writes for `path` (`<name>.pdf`): `<name>.pdf.<pid>.tmp`, this process's
/// own, so two mirrors of one notebook (or of two notebooks of one name) never write one file.
fn mirror_tmp(path: &str) -> String {
    format!("{path}.{}.tmp", std::process::id())
}

/// The temporary files of mirrors that are gone, in the mirror's folder and its folders: a
/// `<name>.pdf.<pid>.tmp` whose process is not running (killed by its cap, the kernel or a power cut),
/// and an older build's `<name>.pdf.tmp` an hour old. A temporary file of a running process stays.
fn mirror_sweep(mirror_dir: &str) {
    let now = std::time::SystemTime::now();
    let sweep_in = |dir: &std::path::Path, deeper: bool| -> Vec<std::path::PathBuf> {
        let mut subdirs = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else { return subdirs };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && deeper {
                subdirs.push(e.path());
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let Some(name) = e.file_name().to_str().map(|s| s.to_string()) else { continue };
            let Some(stem) = name.strip_suffix(".tmp") else { continue };
            let stale = if stem.ends_with(".pdf") {
                e.metadata().ok().and_then(|m| m.modified().ok()).is_some_and(|t| now.duration_since(t).is_ok_and(|d| d.as_secs() > 3600))
            } else {
                match stem.rsplit_once('.') {
                    Some((base, pid)) if base.ends_with(".pdf") && !pid.is_empty() && pid.len() <= 10 && pid.bytes().all(|c| c.is_ascii_digit()) => {
                        let pid: i64 = pid.parse().unwrap_or(0);
                        // SAFETY: kill with signal 0 only asks whether the process exists.
                        pid > 0 && pid <= i32::MAX as i64 && unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 && errno() == libc::ESRCH
                    }
                    _ => false,
                }
            };
            if stale {
                let _ = std::fs::remove_file(e.path());
            }
        }
        subdirs
    };
    for sub in sweep_in(std::path::Path::new(mirror_dir), true) {
        sweep_in(&sub, false);
    }
}

/// Writes the mirror <mirror_dir>/<folder>/<name>.pdf atomically. 0 on success. It holds the notebook's
/// mirror lock for the whole job (pdf_mirror_lock: a mirror an earlier run left running finishes first),
/// is made into its own `<name>.pdf.<pid>.tmp` as its pages are drawn (or found in the page-stream cache,
/// pdfcache.rs, which a finished mirror brings up to date and prunes), then synced and renamed over the
/// old one, and the folder synced. The temporary files of mirrors that were killed are swept.
pub fn export_mirror_pdf(nb: &NotebookInfo, dpi: f32, mirror_dir: &str) -> i32 {
    let mut sf = String::new();
    let mut sn = String::new();
    let mut dir = String::new();
    let mut path = String::new();
    export_safe_name(nb.name.as_str(), &mut sn, STORE_NAME_LEN);
    if !nb.folder.is_empty() {
        export_safe_name(nb.folder.as_str(), &mut sf, STORE_NAME_LEN);
        csnprintf!(&mut dir, 800, "%s/%s", mirror_dir, &sf);
    } else {
        csnprintf!(&mut dir, 800, "%s", mirror_dir);
    }
    if mkdir_p(&dir) != 0 {
        return -1;
    }
    csnprintf!(&mut path, 1000, "%s/%s.pdf", &dir, &sn);
    let lock = pdf_mirror_lock(nb.id.as_str());
    mirror_sweep(mirror_dir);
    let tmp = mirror_tmp(&path);
    let Some(mut sink) = FileSink::create(&tmp) else { return -1 };
    let rc = export_notebook_pdf_to(nb, dpi, &mut sink, PdfCacheMode::ReadWrite, None);
    let ok = rc == 0 && sink.sync();
    drop(sink);
    if !ok || std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return -1;
    }
    // (the rename made durable, as write_file_atomic does: best effort)
    if let Ok(d) = std::fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    pdf_cache_prune(nb);
    drop(lock);
    0
}
