//! Tests for the coloured highlighter export (PDFs, PNGs, cache invalidation and settings persistence).

use grimoire::prelude::*;
use std::io::Cursor;

const DPI: f32 = 300.0;

fn hl_line(x0: f32, y0: f32, x1: f32, y1: f32, pressure: f32, seed: u32, tip: u8) -> Box<Stroke> {
    let mut prm = ToolParams::default();
    tool_params_default(TOOL_HIGHLIGHTER, &mut prm);
    let mut s = stroke_new(TOOL_HIGHLIGHTER, &prm, seed);
    s.ext[2] = tip;
    let steps = 40;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let pt = PenSample {
            x: x0 + (x1 - x0) * t,
            y: y0 + (y1 - y0) * t,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            t_ms: (i * 8) as u32,
        };
        stroke_append(&mut s, &pt, DPI);
    }
    s
}

fn pen_line(tool: ToolKind, x0: f32, y0: f32, x1: f32, y1: f32, pressure: f32, seed: u32) -> Box<Stroke> {
    let mut prm = ToolParams::default();
    tool_params_default(tool, &mut prm);
    let mut s = stroke_new(tool, &prm, seed);
    stroke_mark_tip(&mut s);
    let steps = 30;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let pt = PenSample {
            x: x0 + (x1 - x0) * t,
            y: y0 + (y1 - y0) * t,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            t_ms: (i * 8) as u32,
        };
        stroke_append(&mut s, &pt, DPI);
    }
    s
}

fn decode_png(bytes: &[u8]) -> (u32, u32, png::ColorType, Vec<u8>) {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("valid PNG");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut buf).expect("decode PNG frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, info.color_type, buf)
}

// Each highlighter stroke of `p` in colour `c` (ext[0], as the editor gives a stroke the colour picked when it is drawn).
fn recolor(p: &mut Page, c: HighlighterColor) {
    for s in p.strokes.iter_mut().filter(|s| s.tool == TOOL_HIGHLIGHTER) {
        s.ext[0] = c as u8;
    }
}

#[test]
fn colorful_highlighter_pdf_and_png_export_and_cache() {
    let root = std::env::temp_dir().join(format!("grimoire-hl-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    assert_eq!(store_init(root.to_str().unwrap()), 0);
    store_set_device(DPI, 400, 500);

    let mut nb = NotebookInfo::default();
    assert_eq!(store_create("HLColor", "", PAPER_BLANK, &mut nb), 0);
    assert_eq!(store_add_page(&mut nb, 1, PAPER_BLANK), 0); // page 1: plain pen only

    // Page 0: black text + two overlapping highlighter strokes + separate ballpoint stroke + erase stroke
    let mut p0 = page_new(400, 500, PAPER_BLANK);
    // Regular ballpoint stroke (must stay neutral gray, never tinted!)
    page_add(&mut p0, pen_line(TOOL_BALLPOINT, 40.0, 230.0, 360.0, 230.0, 0.7, 50));
    // Black fineliner text underneath highlighter
    page_add(&mut p0, pen_line(TOOL_FINELINER, 60.0, 100.0, 340.0, 100.0, 1.0, 51));
    // First highlighter pass across y=100 (x=40..360)
    page_add(&mut p0, hl_line(40.0, 100.0, 360.0, 100.0, 0.5, 52, TIP_HIGHLIGHTER_VERTICAL));
    // Second overlapping highlighter pass (x=180..360)
    page_add(&mut p0, hl_line(180.0, 100.0, 360.0, 100.0, 0.5, 53, TIP_HIGHLIGHTER_VERTICAL));
    // Erase stroke wiping the far-right portion of the highlight (x=310..350)
    let mut eprm = ToolParams::default();
    tool_params_default(TOOL_ERASER, &mut eprm);
    let mut er = stroke_new(TOOL_ERASER, &eprm, erase_seed(TOOL_ERASER, 54));
    for i in 0..=10 {
        let pt = PenSample { x: 315.0 + 3.0 * i as f32, y: 100.0, pressure: 1.0, t_ms: i * 8, ..Default::default() };
        stroke_append(&mut er, &pt, DPI);
    }
    page_add(&mut p0, er);
    assert_eq!(store_save_page(&nb, 0, &p0), 0);

    // Page 1: NO highlighter strokes -> must remain compact DeviceGray even when Yellow is active!
    let mut p1 = page_new(400, 500, PAPER_BLANK);
    page_add(&mut p1, pen_line(TOOL_BALLPOINT, 40.0, 100.0, 360.0, 100.0, 0.8, 60));
    assert_eq!(store_save_page(&nb, 1, &p1), 0);

    // 1. Strokes drawn in Gray: PDF uses DeviceGray only, PNG is Grayscale, whatever colour is picked now
    export_set_highlighter_color(HighlighterColor::Purple);
    let mut pdf_gray = Buf::default();
    assert_eq!(export_notebook_pdf(&nb, DPI, &mut pdf_gray), 0);
    let pdf_gray_str = String::from_utf8_lossy(&pdf_gray.data);
    assert!(pdf_gray_str.contains("/ColorSpace /DeviceGray"));
    assert!(!pdf_gray_str.contains("/ColorSpace /DeviceRGB"));

    let mut png_gray = Buf::default();
    assert_eq!(export_page_png(&nb, 0, DPI, &mut png_gray), 0);
    let (_, _, ct, _) = decode_png(&png_gray.data);
    assert_eq!(ct, png::ColorType::Grayscale);

    // 2. Yellow strokes: Page 0 is DeviceRGB (and RGB PNG), Page 1 stays DeviceGray!
    recolor(&mut p0, HighlighterColor::Yellow);
    assert_eq!(store_save_page(&nb, 0, &p0), 0);
    let mut pdf_yellow = Buf::default();
    assert_eq!(export_notebook_pdf(&nb, DPI, &mut pdf_yellow), 0);
    let pdf_y_str = String::from_utf8_lossy(&pdf_yellow.data);
    assert_eq!(pdf_y_str.matches("/ColorSpace /DeviceRGB").count(), 1, "only page 0 has highlighter");
    assert_eq!(pdf_y_str.matches("/ColorSpace /DeviceGray").count(), 1, "page 1 stays DeviceGray");

    let mut png_yellow = Buf::default();
    assert_eq!(export_page_png(&nb, 0, DPI, &mut png_yellow), 0);
    let (pw, ph, ct, rgb) = decode_png(&png_yellow.data);
    assert_eq!((pw, ph, ct), (400, 500, png::ColorType::Rgb));
    let px_at = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * 400 + x) * 3;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    // Single-pass yellow highlight at (100, 80)
    let y1 = px_at(100, 80);
    assert!(y1[0] >= 245 && y1[1] >= 220 && y1[2] <= 130, "expected vivid yellow, got {y1:?}");
    // Overlay (2-pass) yellow highlight at (220, 80) must be deeper / lower blue & green
    let y2 = px_at(220, 80);
    assert!(y2[0] >= 245 && y2[1] < y1[1] && y2[2] < y1[2] - 25, "overlay yellow should be richer: {y2:?} vs {y1:?}");
    // Black fineliner underneath at (120, 100) stays crisp black
    let blk = px_at(120, 100);
    assert!(blk[0] <= 20 && blk[1] <= 20 && blk[2] <= 20, "black ink under yellow must stay black: {blk:?}");
    // Separate ballpoint stroke at (200, 230) stays neutral gray (R == G == B)
    let bp = px_at(200, 230);
    assert!(bp[0] < 100 && bp[0] == bp[1] && bp[1] == bp[2], "ballpoint must stay neutral gray: {bp:?}");
    // Erased spot at (330, 100) is cleanly restored to white
    let er_px = px_at(330, 100);
    assert_eq!(er_px, [255, 255, 255], "erased highlight must return to pure white: {er_px:?}");

    // Shrunk RGB PNG (shrink = 2) also decodes as valid 200x250 RGB with yellow highlight
    let mut png_half = Buf::default();
    assert_eq!(export_page_png_ex(&nb, 0, DPI, PAGE_LAYER_ALL, 2, None, &mut png_half), 0);
    let (sw, sh, sct, srgb) = decode_png(&png_half.data);
    assert_eq!((sw, sh, sct), (200, 250, png::ColorType::Rgb));
    let si = (40 * 200 + 50) * 3;
    assert!(srgb[si] >= 240 && srgb[si + 1] >= 215 && srgb[si + 2] <= 135, "shrunk yellow: {:?}", &srgb[si..si + 3]);

    // Share Studio ink/paper layers remain 1-channel Grayscale
    let mut png_ink = Buf::default();
    assert_eq!(export_page_png_ex(&nb, 0, DPI, PAGE_LAYER_INK, 1, None, &mut png_ink), 0);
    let (_, _, ict, _) = decode_png(&png_ink.data);
    assert_eq!(ict, png::ColorType::Grayscale);

    // 3. Verify every other colour choice produces its distinct hue
    let checks: [(HighlighterColor, &dyn Fn([u8; 3]) -> bool); 5] = [
        (HighlighterColor::Green, &|c| c[1] > c[0] + 40 && c[1] > c[2] + 40),
        (HighlighterColor::Blue, &|c| c[2] > c[0] + 60 && c[1] > c[0] + 30),
        (HighlighterColor::Pink, &|c| c[0] > c[1] + 50 && c[2] > c[1] + 20),
        (HighlighterColor::Orange, &|c| c[0] > c[1] + 30 && c[1] > c[2] + 40),
        (HighlighterColor::Purple, &|c| c[2] > c[1] + 50 && c[0] > c[1] + 20),
    ];
    for (col, pred) in checks {
        recolor(&mut p0, col);
        assert_eq!(store_save_page(&nb, 0, &p0), 0);
        let mut buf = Buf::default();
        assert_eq!(export_page_png(&nb, 0, DPI, &mut buf), 0);
        let (_, _, ct, data) = decode_png(&buf.data);
        assert_eq!(ct, png::ColorType::Rgb);
        let i = (80 * 400 + 100) * 3;
        let px = [data[i], data[i + 1], data[i + 2]];
        assert!(pred(px), "color {:?} did not match expected hue: {px:?}", col);
    }

    // 4. The PDF cache: the colour is the page's, so another colour picked keeps the records; a stroke recoloured
    // (a page saved again) draws its page again
    let mirror = root.join("PDFs");
    std::fs::create_dir_all(&mirror).unwrap();
    recolor(&mut p0, HighlighterColor::Yellow);
    assert_eq!(store_save_page(&nb, 0, &p0), 0);
    assert_eq!(export_mirror_pdf(&nb, DPI, mirror.to_str().unwrap()), 0);
    let mpath = mirror.join("HLColor.pdf");
    let bytes_yellow = std::fs::read(&mpath).unwrap();
    let r0 = pdf_pages_rendered();
    export_set_highlighter_color(HighlighterColor::Blue);
    assert_eq!(export_mirror_pdf(&nb, DPI, mirror.to_str().unwrap()), 0);
    assert_eq!(pdf_pages_rendered(), r0, "another colour picked: the pages are as they were, from the cache");
    assert_eq!(std::fs::read(&mpath).unwrap(), bytes_yellow);
    recolor(&mut p0, HighlighterColor::Blue);
    assert_eq!(store_save_page(&nb, 0, &p0), 0);
    assert_eq!(export_mirror_pdf(&nb, DPI, mirror.to_str().unwrap()), 0);
    assert!(pdf_pages_rendered() > r0, "a recoloured page is drawn again");
    assert_ne!(bytes_yellow, std::fs::read(&mpath).unwrap(), "Blue PDF must differ from Yellow PDF");

    // 5. Settings persistence round-trip & unknown value preservation
    for idx in 0..HighlighterColor::COUNT as i32 {
        let mut s = Settings::default();
        settings_default(&mut s);
        s.highlighter_color = idx;
        assert_eq!(settings_save(&s), 0);
        let mut back = Settings::default();
        assert_eq!(settings_load(&mut back), 0);
        assert_eq!(back.highlighter_color, idx);
    }
    let ini_path = root.join("settings.ini");
    std::fs::write(&ini_path, "highlighter_color=ultraviolet\n").unwrap();
    let mut unk = Settings::default();
    assert_eq!(settings_load(&mut unk), 0);
    assert_eq!(unk.highlighter_color, 0, "unknown colour falls back to Gray");
    assert_eq!(settings_save(&unk), 0);
    let saved_ini = std::fs::read_to_string(&ini_path).unwrap();
    assert!(saved_ini.contains("highlighter_color=ultraviolet"), "unknown colour preserved on disk:\n{saved_ini}");

    // 6. Each stroke keeps the colour it was drawn in (the owner's Scribe: one page of samples came out all in the
    // colour picked last): yellow, blue and gray strokes on one page, purple picked now.
    let mut mixed = NotebookInfo::default();
    assert_eq!(store_create("Mixed", "", PAPER_BLANK, &mut mixed), 0);
    let mut pm = page_new(400, 500, PAPER_BLANK);
    for (y, c) in [(100.0, HighlighterColor::Yellow), (250.0, HighlighterColor::Blue), (400.0, HighlighterColor::Gray)] {
        let mut s = hl_line(40.0, y, 360.0, y, 0.5, 80 + y as u32, TIP_HIGHLIGHTER_VERTICAL);
        s.ext[0] = c as u8;
        page_add(&mut pm, s);
    }
    assert_eq!(store_save_page(&mixed, 0, &pm), 0);
    export_set_highlighter_color(HighlighterColor::Purple);
    let mut png = Buf::default();
    assert_eq!(export_page_png(&mixed, 0, DPI, &mut png), 0);
    let (_, _, ct, data) = decode_png(&png.data);
    assert_eq!(ct, png::ColorType::Rgb);
    let at = |y: usize| {
        let i = (y * 400 + 200) * 3;
        [data[i] as i32, data[i + 1] as i32, data[i + 2] as i32]
    };
    let (yl, bl, gr) = (at(100), at(250), at(400));
    assert!(yl[0] >= 240 && yl[1] >= 215 && yl[2] <= 130, "the yellow stroke stays yellow: {yl:?}");
    assert!(bl[2] > bl[0] + 60 && bl[1] > bl[0] + 30, "the blue stroke stays blue: {bl:?}");
    assert!(gr[0] < 250 && gr[0] == gr[1] && gr[1] == gr[2], "the gray stroke stays gray: {gr:?}");
    let mut pdf = Buf::default();
    assert_eq!(export_notebook_pdf(&mixed, DPI, &mut pdf), 0);
    assert!(String::from_utf8_lossy(&pdf.data).contains("/ColorSpace /DeviceRGB"));
    page_free(pm);

    // 7. The Dark shade darkens the colour itself, not only fills it in: a Dark stroke's middle is the colour at
    // HL_DARK (0.7), still blue, and well below a Medium one's.
    let mut shades = NotebookInfo::default();
    assert_eq!(store_create("Shades", "", PAPER_BLANK, &mut shades), 0);
    let mut ps = page_new(400, 500, PAPER_BLANK);
    page_add(&mut ps, hl_line(40.0, 100.0, 360.0, 100.0, 1.0, 70, TIP_HIGHLIGHTER_VERTICAL));
    let mut dark = hl_line(40.0, 300.0, 360.0, 300.0, 1.0, 71, TIP_HIGHLIGHTER_VERTICAL);
    highlighter_shade_apply(&mut dark.params, 2);
    page_add(&mut ps, dark);
    recolor(&mut ps, HighlighterColor::Blue);
    assert_eq!(store_save_page(&shades, 0, &ps), 0);
    let mut png = Buf::default();
    assert_eq!(export_page_png(&shades, 0, DPI, &mut png), 0);
    let (_, _, _, data) = decode_png(&png.data);
    let px = |y: usize| {
        let i = (y * 400 + 200) * 3;
        [data[i] as i32, data[i + 1] as i32, data[i + 2] as i32]
    };
    let (medium, darkpx) = (px(100), px(300));
    assert!(darkpx[2] > darkpx[0] + 60 && darkpx[1] > darkpx[0] + 30, "Dark is still blue: {darkpx:?}");
    assert!(darkpx.iter().zip(&medium).all(|(d, m)| d <= m), "Dark {darkpx:?} under Medium {medium:?}");
    assert!(darkpx.iter().sum::<i32>() * 10 < medium.iter().sum::<i32>() * 8, "Dark {darkpx:?} darker than Medium {medium:?}");
    assert!(darkpx.iter().zip([75, 195, 255]).all(|(&d, c)| (d - c * 7 / 10).abs() <= 12), "Dark is the colour at 0.7: {darkpx:?}");
    page_free(ps);

    export_set_highlighter_color(HighlighterColor::Gray);
    page_free(p0);
    page_free(p1);
    let _ = std::fs::remove_dir_all(&root);
}

// While tags are on (Live view, a colour panel), each highlighter stroke tags the pixels it inks with its own
// colour (Canvas::tint), a Gray one none; off, no canvas gets a tint plane.
#[test]
fn each_highlight_tags_its_own_colour() {
    let mut pg = page_new(400, 300, PAPER_BLANK);
    // (the felt marker, the tip new strokes get, draws by a loop of its own: it tags too)
    for (y, c, tip) in [
        (50.0, HighlighterColor::Blue, TIP_HIGHLIGHTER_VERTICAL),
        (100.0, HighlighterColor::Green, TIP_HIGHLIGHTER_MARKER),
        (150.0, HighlighterColor::Yellow, TIP_HIGHLIGHTER_VERTICAL),
        (250.0, HighlighterColor::Gray, TIP_HIGHLIGHTER_VERTICAL),
    ] {
        let mut s = hl_line(40.0, y, 360.0, y, 0.5, 90 + y as u32, tip);
        s.ext[0] = c as u8;
        page_add(&mut pg, s);
    }
    let full = Rect { x: 0, y: 0, w: 400, h: 300 };
    let mut c = Canvas::default();
    assert_eq!(canvas_init(&mut c, 400, 300), 0);
    page_render(&mut c, &pg, full, DPI);
    assert!(c.tint.is_empty(), "tags off: no plane");
    grimoire::canvas::CANVAS_TINT_LIVE.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(canvas_init(&mut c, 400, 300), 0);
    page_render(&mut c, &pg, full, DPI);
    grimoire::canvas::CANVAS_TINT_LIVE.store(false, std::sync::atomic::Ordering::Relaxed);
    let at = |y: i32| canvas_tint_color(&c, (y * c.stride + 200) as usize);
    assert_eq!((at(50), at(100), at(150), at(250), at(200)), (HighlighterColor::Blue as u8, HighlighterColor::Green as u8, HighlighterColor::Yellow as u8, 0, 0));
    canvas_free(&mut c);
    page_free(pg);
}
