//! The highlighter's layered tips: the felt marker (TIP_HIGHLIGHTER_MARKER), one pass an even shade with no dab
//! stripes that darkens again where the pen comes back, and the even one (TIP_HIGHLIGHTER_EVEN), one shade a stroke.

use grimoire::prelude::*;

const DPI: f32 = 300.0;

/// A highlighter stroke through the given points, `steps` samples between each two.
fn hl_path(pts: &[(f32, f32)], tip: u8) -> Box<Stroke> {
    let mut prm = ToolParams::default();
    tool_params_default(TOOL_HIGHLIGHTER, &mut prm);
    let mut s = stroke_new(TOOL_HIGHLIGHTER, &prm, 7);
    s.ext[2] = tip;
    let steps = 40;
    let mut t_ms = 0;
    for w in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let pt = PenSample { x: x0 + (x1 - x0) * t, y: y0 + (y1 - y0) * t, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, t_ms };
            stroke_append(&mut s, &pt, DPI);
            t_ms += 8;
        }
    }
    let &(x, y) = pts.last().unwrap();
    stroke_append(&mut s, &PenSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, t_ms }, DPI);
    s
}

fn render(strokes: Vec<Box<Stroke>>, w: i32, h: i32) -> (Canvas, Box<Page>) {
    let mut pg = page_new(w, h, PAPER_BLANK);
    for s in strokes {
        page_add(&mut pg, s);
    }
    let mut c = Canvas::default();
    assert_eq!(canvas_init(&mut c, w, h), 0);
    page_render(&mut c, &pg, Rect { x: 0, y: 0, w, h }, DPI);
    (c, pg)
}

fn px(c: &Canvas, x: i32, y: i32) -> u8 {
    c.px[(y * c.stride + x) as usize]
}

#[test]
fn marker_pass_has_no_vertical_stripes() {
    let (c, pg) = render(vec![hl_path(&[(40.0, 80.0), (360.0, 80.0)], TIP_HIGHLIGHTER_MARKER)], 400, 160);
    let first = px(&c, 60, 80);
    assert!(first > 120 && first < 230, "a mid-gray highlight, got {first}");
    for y in [65, 80, 95] {
        for x in 60..=340 {
            assert_eq!(px(&c, x, y), first, "stripe at ({x},{y})");
        }
    }
    // the vertical tip (variant 1) keeps its old striped look
    let (old, old_pg) = render(vec![hl_path(&[(40.0, 80.0), (360.0, 80.0)], TIP_HIGHLIGHTER_VERTICAL)], 400, 160);
    let row: Vec<u8> = (60..=340).map(|x| px(&old, x, 80)).collect();
    assert!(row.iter().max().unwrap() - row.iter().min().unwrap() >= 20, "the vertical tip is unchanged");
    page_free(pg);
    page_free(old_pg);
}

#[test]
fn marker_darkens_where_one_stroke_comes_back() {
    // Back and forth in one stroke: x 300..340 is passed twice, 60..100 three times, 200..260 four.
    let path = [(40.0, 100.0), (340.0, 100.0), (180.0, 100.0), (290.0, 100.0), (40.0, 100.0), (120.0, 100.0)];
    let (one, p1) = render(vec![hl_path(&[(40.0, 100.0), (340.0, 100.0)], TIP_HIGHLIGHTER_MARKER)], 400, 200);
    let (c, pg) = render(vec![hl_path(&path, TIP_HIGHLIGHTER_MARKER)], 400, 200);
    let once = px(&one, 320, 100);
    let twice = px(&c, 320, 100);
    let thrice = px(&c, 80, 100);
    let four = px(&c, 230, 100);
    assert!(twice + 20 < once, "two passes darker than one: {twice} vs {once}");
    assert!(thrice + 5 < twice, "three passes darker than two: {thrice} vs {twice}");
    assert!(four + 3 < thrice, "four passes darker than three: {four} vs {thrice}");
    assert!(four >= 110, "never past the ink's own gray: {four}");
    // a pass is even: no stripes where the stroke went back and forth
    for x in 205..=255 {
        assert_eq!(px(&c, x, 100), four, "stripe at x={x}");
    }
    page_free(p1);
    // drawn tile by tile, the stroke's passes are the same
    let mut tiled = Canvas::default();
    assert_eq!(canvas_init(&mut tiled, 400, 200), 0);
    let mut mask = tile_mask_new(400, 200).unwrap();
    tile_mask_mark(&mut mask, Rect { x: 0, y: 0, w: 400, h: 200 });
    tile_mask_seal(&mut mask);
    page_render_tiles(&mut tiled, &pg, Rect { x: 0, y: 0, w: 400, h: 200 }, &std::rc::Rc::new(mask), DPI);
    assert!(tiled.px == c.px, "tiled render equals the full one");
    // a stroke going one way and back over a small wobble does not darken it
    let wobble = [(40.0, 100.0), (200.0, 100.0), (195.0, 100.0), (360.0, 100.0)];
    let (cw, pw) = render(vec![hl_path(&wobble, TIP_HIGHLIGHTER_MARKER)], 400, 200);
    assert_eq!(px(&cw, 198, 100), px(&cw, 100, 100), "a 5 px wobble blends in");
    page_free(pg);
    page_free(pw);
}

#[test]
fn marker_curve_that_never_crosses_itself_is_one_shade() {
    // a half circle and an S: the pen turns but never comes back over a spot
    let mut pts = Vec::new();
    for i in 0..=24 {
        let a = std::f32::consts::PI * i as f32 / 24.0;
        pts.push((200.0 - 120.0 * a.cos(), 200.0 - 120.0 * a.sin()));
    }
    for i in 1..=24 {
        let a = std::f32::consts::PI * i as f32 / 24.0;
        pts.push((440.0 - 120.0 * a.cos(), 200.0 + 120.0 * a.sin()));
    }
    let (c, pg) = render(vec![hl_path(&pts, TIP_HIGHLIGHTER_MARKER)], 640, 400);
    let (one, p1) = render(vec![hl_path(&[(40.0, 100.0), (340.0, 100.0)], TIP_HIGHLIGHTER_MARKER)], 400, 200);
    let shade = px(&one, 200, 100);
    let darkest = *c.px.iter().min().unwrap();
    assert_eq!(darkest, shade, "no spot of a curve darker than one pass");
    page_free(pg);
    page_free(p1);
}

#[test]
fn marker_strokes_darken_each_other_and_keep_black_text() {
    let mut fl = ToolParams::default();
    tool_params_default(TOOL_FINELINER, &mut fl);
    let mut text = stroke_new(TOOL_FINELINER, &fl, 9);
    stroke_mark_tip(&mut text);
    for i in 0..=30 {
        let x = 100.0 + 200.0 * i as f32 / 30.0;
        stroke_append(&mut text, &PenSample { x, y: 90.0, pressure: 1.0, tilt_x: 0.0, tilt_y: 0.0, t_ms: i * 8 }, DPI);
    }
    let strokes = vec![
        text,
        hl_path(&[(40.0, 90.0), (360.0, 90.0)], TIP_HIGHLIGHTER_MARKER),
        hl_path(&[(140.0, 90.0), (360.0, 90.0)], TIP_HIGHLIGHTER_MARKER),
    ];
    let (c, pg) = render(strokes, 400, 180);
    assert!(px(&c, 180, 75) + 15 < px(&c, 80, 75), "two strokes darker than one");
    assert!(px(&c, 200, 90) <= 15, "black ink under the highlight stays black");

    // drawn live, stroke by stroke, the page is the same byte for byte
    let mut live = Canvas::default();
    assert_eq!(canvas_init(&mut live, 400, 180), 0);
    page_paper_render(&mut live, &pg, Rect { x: 0, y: 0, w: 400, h: 180 }, DPI);
    for s in &pg.strokes {
        let mut b = BrushState::default();
        stroke_brush_begin(&mut b, s, DPI, None, 0, 0, 0);
        for pt in &s.pts {
            brush_add(&mut b, &mut live, pt);
        }
    }
    assert!(live.px == c.px, "live drawing equals the page rendered");
    page_free(pg);
}

#[test]
fn even_tip_is_one_shade_however_often_the_pen_comes_back() {
    // The same back and forth as the marker's: Even keeps the shade of one pass everywhere, with no stripes.
    let path = [(40.0, 100.0), (340.0, 100.0), (180.0, 100.0), (290.0, 100.0), (40.0, 100.0), (120.0, 100.0)];
    let (one, p1) = render(vec![hl_path(&[(40.0, 100.0), (340.0, 100.0)], TIP_HIGHLIGHTER_EVEN)], 400, 200);
    let (c, pg) = render(vec![hl_path(&path, TIP_HIGHLIGHTER_EVEN)], 400, 200);
    let once = px(&one, 320, 100);
    assert!(once < 250, "it inks: {once}");
    for x in [80, 230, 320] {
        assert_eq!(px(&c, x, 100), once, "x={x}: as one pass");
    }
    for x in 205..=255 {
        assert_eq!(px(&c, x, 100), once, "stripe at x={x}");
    }
    // a second stroke over it still darkens it
    let (two, p2) = render(vec![hl_path(&[(40.0, 100.0), (340.0, 100.0)], TIP_HIGHLIGHTER_EVEN), hl_path(&[(40.0, 100.0), (340.0, 100.0)], TIP_HIGHLIGHTER_EVEN)], 400, 200);
    assert!(px(&two, 200, 100) + 20 < once, "two strokes darker than one");
    page_free(p1);
    page_free(pg);
    page_free(p2);
}

#[test]
fn the_tip_setting_picks_new_strokes_tip() {
    // Classic is the default; each of the three gives new strokes its variant, and a stroke keeps the one it got.
    assert_eq!(HL_TIPS[HL_TIP_DEFAULT as usize], TIP_HIGHLIGHTER_VERTICAL);
    let mut kept = Vec::new();
    for (i, want) in HL_TIPS.iter().enumerate() {
        brush_set_highlighter_tip(i as i32);
        let mut s = hl_path(&[(40.0, 80.0), (360.0, 80.0)], 0);
        stroke_mark_tip(&mut s);
        assert_eq!(stroke_tip(&s), *want);
        assert!(brush_tip_known(TOOL_HIGHLIGHTER, *want));
        kept.push(s);
    }
    brush_set_highlighter_tip(HL_TIP_DEFAULT);
    assert_eq!(brush_tip_current(TOOL_HIGHLIGHTER), TIP_HIGHLIGHTER_VERTICAL);
    for (s, want) in kept.iter().zip(HL_TIPS) {
        assert_eq!(stroke_tip(s), want, "a stroke keeps its tip");
    }
    assert!(!brush_tip_known(TOOL_HIGHLIGHTER, 4));
}
