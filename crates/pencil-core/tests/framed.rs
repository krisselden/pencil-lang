//! Each panel is its own box on the page: its paper fills it, its frame lies inside its edge, and
//! what's around the panels, their gaps, their titles' bands and their corners, is clear. A video
//! and a card lay that on the paper.

use pencil_core::frame::{self, Inputs};
use pencil_core::{Composition, compose};

const PANELS: &str = "let P = (0.8, 0.2)
panel left \"Left\" { viewport { x: 0..1, y: 0..1 } dot P }
panel right \"Right\" { viewport { x: 0..1, y: 0..1 } dot P }";

/// Two panels 100 px square, 20 apart, under bands 30 high, framed 2 px wide with corners of 10.
const LAID: &str = "style paper { fill: rgb(242, 240, 235) }
style panels { columns: 2; gap: 20px; title: 30px }
style panel { width: 100px; height: 100px; stroke: rgb(214, 212, 207); border: 2px; radius: 10px }
style P { fill: black; radius: 4px }";

const PAPER: [u8; 4] = [242, 240, 235, 255];
const RULE: [u8; 4] = [214, 212, 207, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// The oracle's canvas at the figure's design size, and a pixel of it.
fn canvas(composition: &Composition) -> impl Fn(u32, u32) -> [u8; 4] {
    let [w, h] = composition.size.map(|v| v as u32);
    let rgba = composition.rgba(&Inputs::at(0.0), w, h).unwrap();
    move |x, y| {
        let at = ((y * w + x) * 4) as usize;
        rgba[at..at + 4].try_into().unwrap()
    }
}

#[test]
fn around_the_panels_is_clear_and_each_is_framed_on_its_paper() {
    let composition = compose(PANELS, &[LAID]).unwrap();
    assert_eq!(composition.size, [220.0, 130.0]);
    let at = canvas(&composition);
    // The gap between the panels, and the bands their titles sit in.
    assert_eq!(at(110, 80), CLEAR, "the gap");
    assert_eq!(at(50, 10), CLEAR, "the left title's band");
    assert_eq!(
        at(170, 29),
        CLEAR,
        "the right title's band, just above its panel"
    );
    // The corners, outside their radius.
    assert_eq!(at(0, 30), CLEAR, "the left panel's top left corner");
    assert_eq!(at(219, 129), CLEAR, "the right panel's bottom right corner");
    // Inside, the paper.
    assert_eq!(at(30, 60), PAPER);
    assert_eq!(at(150, 100), PAPER);
    // The frame lies inside the edge, 2 px wide, over the paper.
    assert_eq!(
        at(50, 30),
        RULE,
        "the frame's outer pixel, on the panel's edge"
    );
    assert_eq!(at(50, 31), RULE);
    assert_eq!(at(50, 32), PAPER, "inside the frame");
    assert_eq!(at(120, 80), RULE, "the right panel's left edge");
    assert_eq!(at(119, 80), CLEAR, "the gap beside it");
}

#[test]
fn a_rounded_corner_is_covered_as_much_as_the_panel_covers_it() {
    let composition = compose(PANELS, &[LAID]).unwrap();
    let at = canvas(&composition);
    let mut partial = 0;
    for y in 30..130 {
        for x in 0..220 {
            let [r, g, b, a] = at(x, y);
            // Premultiplied: no channel is more than what covers it.
            assert!(
                r <= a && g <= a && b <= a,
                "({x}, {y}) is {:?}",
                [r, g, b, a]
            );
            partial += usize::from(a > 0 && a < 255);
        }
    }
    // Only the eight round corners have edges that cross pixels, each along its quarter turn of
    // about 16 px: the straight ones lie between pixels.
    assert!(
        partial > 8 * 12 && partial < 8 * 24,
        "{partial} pixels part covered"
    );
    // Along the corner's diagonal, from clear to the frame.
    let diagonal: Vec<u8> = (0..6).map(|i| at(i, 30 + i)[3]).collect();
    assert_eq!(diagonal[0], 0, "{diagonal:?}");
    assert_eq!(diagonal[5], 255, "{diagonal:?}");
    assert!(diagonal.windows(2).all(|w| w[0] <= w[1]), "{diagonal:?}");
}

#[test]
fn one_panel_can_have_no_frame_and_still_its_paper() {
    let doc = compose(PANELS, &[LAID, "style panel.right { stroke: none }"]).unwrap();
    let at = canvas(&doc);
    assert_eq!(at(50, 30), RULE, "the left keeps its frame");
    assert_eq!(at(170, 30), PAPER, "the right has none");
    assert_eq!(at(219, 129), CLEAR, "and keeps its corners");
    // No width is no frame, with or without a color.
    let none = compose(PANELS, &[LAID, "style panel { border: 0 }"]).unwrap();
    let at = canvas(&none);
    assert_eq!(at(50, 30), PAPER);
    assert_eq!(at(0, 30), CLEAR);
    // And square corners have nothing outside them.
    let square = compose(PANELS, &[LAID, "style panel { radius: 0 }"]).unwrap();
    assert_eq!(canvas(&square)(0, 30), RULE);
    // `none` takes back what an earlier rule set: no frame, and square corners.
    let taken = compose(
        PANELS,
        &[LAID, "style panel { border: none; radius: none }"],
    )
    .unwrap();
    let at = canvas(&taken);
    assert_eq!(at(50, 30), PAPER);
    assert_eq!(at(0, 30), PAPER);
}

#[test]
fn a_figure_without_panels_is_one_panel() {
    let doc = "viewport { x: 0..1, y: 0..1 }\nlet P = (0.8, 0.2)\ndot P";
    let sheet = "style paper { fill: rgb(242, 240, 235) }
                 style figure { width: 100px; height: 100px }
                 style panel { stroke: rgb(214, 212, 207); border: 1px; radius: 8px }";
    let composition = compose(doc, &[sheet]).unwrap();
    let at = canvas(&composition);
    assert_eq!(at(0, 0), CLEAR);
    assert_eq!(at(99, 99), CLEAR);
    assert_eq!(at(50, 0), RULE);
    assert_eq!(at(50, 1), PAPER);
    assert_eq!(at(50, 50), PAPER);
    // What its `style panel` takes is said without the size, which it doesn't take.
    let err = compose(doc, &["style panel { frame: 1px }"]).unwrap_err();
    assert!(
        err.message
            .contains("`panel` takes `pad`, `stroke`, `border`, `radius`, `transition` and `transition_out`, not `frame`"),
        "{err}"
    );
    // Its size is the figure's, and a panel's would be another figure's.
    for prop in ["width", "height"] {
        let err = compose(doc, &[&format!("style panel {{ {prop}: 300px }}")]).unwrap_err();
        assert!(
            err.message
                .contains(&format!("`style figure {{ {prop} }}`")),
            "{err}"
        );
    }
    // Without a frame or corners, it's the paper to its edges, as it was.
    let plain = compose(
        doc,
        &["style paper { fill: rgb(242, 240, 235) } style figure { width: 100px; height: 100px }"],
    )
    .unwrap();
    let at = canvas(&plain);
    assert_eq!(at(0, 0), PAPER);
}

#[test]
fn a_panel_rule_for_the_frame_is_checked() {
    for (rule, says) in [
        ("style panel { border: 2 }", "needs a unit"),
        ("style panel { radius: 1em }", "`em`"),
        ("style panel { stroke: 2px }", "needs a Color"),
        // It holds for the whole figure, so a param is no name it can read.
        ("style panel { border: q }", "unknown name `q`"),
        (
            "style panel { frame: 2px }",
            "`border`, `radius`, `transition` and `transition_out`, not `frame`",
        ),
    ] {
        let err = compose(&format!("param q in 0..1\n{PANELS}"), &[LAID, rule]).unwrap_err();
        assert!(err.message.contains(says), "{rule}: {err}");
    }
}

#[test]
fn a_video_and_a_card_lay_it_on_the_paper() {
    let composition = compose(PANELS, &[LAID]).unwrap();
    let [w, h] = composition.size.map(|v| v as u32);
    let mut rgba = composition.rgba(&Inputs::at(0.0), w, h).unwrap();
    let paper = [242.0, 240.0, 235.0].map(|c: f64| pencil_core::eval::srgb_decode(c / 255.0));
    frame::on_paper(&mut rgba, paper);
    assert!(rgba.chunks(4).all(|p| p[3] == 255), "every pixel is opaque");
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    };
    assert_eq!(at(110, 80), PAPER, "the gap is the paper");
    assert_eq!(at(0, 30), PAPER, "and so is a corner");
    assert_eq!(at(50, 30), RULE, "the frame is as it was");
}

/// A toned paper is the panels' ground as they show it, and what a video or a card lays the canvas
/// on, so their round corners and what's around them match it, and not the paper before its tone.
#[test]
fn a_video_and_a_card_lay_it_on_the_paper_as_its_tone_shows_it() {
    let sheet = format!("{LAID}\nstyle paper {{ tone: tanh }}\nstyle panel {{ radius: 20px }}");
    let composition = compose(PANELS, &[&sheet]).unwrap();
    let [w, h] = composition.size.map(|v| v as u32);
    let inputs = Inputs::at(0.0);
    let frames = composition
        .prepare(&inputs, w, h, 1.0, None, &pencil_core::terms::Estimate)
        .unwrap();
    let mut rgba = composition.rgba(&inputs, w, h).unwrap();
    frame::on_paper(&mut rgba, frames[0].prepared.ground);
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    };
    let ground = at(30, 60);
    assert_ne!(ground, PAPER, "the paper goes through its tone");
    assert_eq!(ground, [189, 188, 185, 255]);
    assert_eq!(at(0, 30), ground, "a round corner");
    assert_eq!(at(110, 80), ground, "the gap");
    assert_eq!(at(50, 10), ground, "a title's band");
}

#[test]
fn a_file_holds_what_the_canvas_premultiplied_straight() {
    let straight = frame::straight(&[100, 50, 0, 128, 0, 0, 0, 0, 242, 240, 235, 255]);
    assert_eq!(straight, [199, 100, 0, 128, 0, 0, 0, 0, 242, 240, 235, 255]);
}

/// A view's `transition` is each panel's own, as its frame is.
#[test]
fn a_transition_is_one_panels() {
    let one = "style panel.right { transition: 2; transition_out: 0.5 }";
    let composition = compose(PANELS, &[LAID, one]).unwrap();
    let timing = |k: usize| composition.panels[k].figure.scene.viewport.transition;
    assert_eq!(timing(0), None);
    assert_eq!(
        timing(1),
        Some(pencil_core::zoom::Transition {
            longest: 2.0,
            out: 0.5
        })
    );
}
