//! A panel can span columns. Panels flow in the document's order into `columns`, a row at a
//! time, and a panel's `width` is each of its columns', so one that spans two is two widths and
//! the gap between them. A column's panels agree on its width, and a row's on its height.

use pencil_core::frame::Inputs;
use pencil_core::{Composition, compose};

/// Two panels side by side and a wide one, whose place in the document says where it goes.
fn panels(wide_first: bool) -> String {
    let small = "panel a \"A\" { viewport { x: 0..1, y: 0..1 } }
panel b \"B\" { viewport { x: 0..1, y: 0..1 } }";
    // The wide panel looks at a strip as wide as its shape, with a dot at its middle.
    let wide = "panel wide \"Wide\" { viewport { x: 0..4.4, y: 0..1 } dot M }";
    let order = match wide_first {
        true => [wide, small],
        false => [small, wide],
    };
    format!("let M = (2.2, 0.5)\n{}\n{}", order[0], order[1])
}

/// Panels 100 by 80 under bands 30 high, 20 apart, and the wide one 50 high.
const LAID: &str = "style paper { fill: rgb(242, 240, 235) }
style panels { columns: 2; gap: 20px; title: 30px }
style panel { width: 100px; height: 80px }
style panel.wide { span: 2; height: 50px }
style M { fill: black; radius: 4px }";

/// Each panel's place in design pixels: `x y width height`.
fn places(composition: &Composition) -> Vec<(&str, [f64; 4])> {
    let [w, h] = composition.size;
    composition
        .panels
        .iter()
        .map(|p| {
            let [x, y, pw, ph] = p.rect;
            (
                p.id.as_str(),
                [x * w, y * h, pw * w, ph * h].map(|v| (v * 1e9).round() / 1e9),
            )
        })
        .collect()
}

fn error(pen: &str, sheets: &[&str]) -> String {
    match compose(pen, sheets) {
        Ok(_) => panic!("composed, and should have failed"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_wide_panel_under_two_spans_both_columns_and_the_gap() {
    let composition = compose(&panels(false), &[LAID]).unwrap();
    // Two columns of 100 and the gap; two rows, each under its band, 20 apart.
    assert_eq!(composition.size, [220.0, 30.0 + 80.0 + 20.0 + 30.0 + 50.0]);
    assert_eq!(
        places(&composition),
        [
            ("a", [0.0, 30.0, 100.0, 80.0]),
            ("b", [120.0, 30.0, 100.0, 80.0]),
            ("wide", [0.0, 160.0, 220.0, 50.0]),
        ]
    );
    // Its viewport has its shape, so a `px` in it is a design pixel, as in the others.
    let wide = &composition.panels[2].figure.scene.viewport;
    assert_eq!(
        (wide.design_width, wide.design_height),
        (Some(220.0), Some(50.0))
    );
}

#[test]
fn a_wide_panel_over_two_is_first_in_the_document() {
    let composition = compose(&panels(true), &[LAID]).unwrap();
    assert_eq!(composition.size, [220.0, 30.0 + 50.0 + 20.0 + 30.0 + 80.0]);
    assert_eq!(
        places(&composition),
        [
            ("wide", [0.0, 30.0, 220.0, 50.0]),
            ("a", [0.0, 130.0, 100.0, 80.0]),
            ("b", [120.0, 130.0, 100.0, 80.0]),
        ]
    );
}

#[test]
fn the_wide_panel_draws_where_it_sits() {
    let composition = compose(&panels(false), &[LAID]).unwrap();
    let [w, h] = composition.size.map(|v| v as u32);
    let rgba = composition.rgba(&Inputs::at(0.0), w, h).unwrap();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    };
    const PAPER: [u8; 4] = [242, 240, 235, 255];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];
    // M is the middle of the wide panel's strip, so it's the middle of the panel: (110, 185).
    assert_eq!(
        at(110, 185),
        [0, 0, 0, 255],
        "the dot at the strip's middle"
    );
    assert_eq!(at(110 + 6, 185), PAPER, "past the dot's 4 px radius");
    assert_eq!(at(110, 185 - 6), PAPER);
    // The wide panel's paper runs across the gap between the columns above it.
    assert_eq!(at(110, 200), PAPER, "the wide panel under the gap");
    assert_eq!(at(110, 70), CLEAR, "the gap between a and b");
    // Between the rows: the gap, then the wide panel's band.
    assert_eq!(at(50, 115), CLEAR, "the gap between the rows");
    assert_eq!(at(50, 145), CLEAR, "the wide panel's title band");
    assert_eq!(at(1, 161), PAPER, "the wide panel's top left");
    assert_eq!(at(218, 208), PAPER, "its bottom right");
}

#[test]
fn a_span_is_a_whole_number_of_the_figure_s_columns() {
    let pen = panels(false);
    let with = |rule: &str| format!("{LAID}\nstyle panel.wide {{ {rule} }}");
    assert!(
        error(&pen, &[&with("span: 3")])
            .contains("panel `wide` spans 3 columns, and the figure has 2"),
        "{}",
        error(&pen, &[&with("span: 3")])
    );
    // Both are the sheet's mistake, so the error is at the sheet's line.
    for (span, n) in [("span: 1.5", "1.5"), ("span: 0", "0")] {
        let e = compose(&pen, &[&with(span)]).expect_err("an error");
        assert!(
            e.message.contains(&format!(
                "`span` is how many columns, a whole number, 1 or more, not {n}"
            )),
            "{span}: {e}"
        );
        assert_eq!((e.sheet, e.line), (Some(0), 6), "{span}: {e}");
    }
    let e = compose(&pen, &["style panels { columns: 2.5 }"]).expect_err("an error");
    assert!(
        e.message
            .contains("`columns` is how many columns, a whole number, 1 or more, not 2.5"),
        "{e}"
    );
    let e = error(&pen, &[&with("span: 2px")]);
    assert!(
        e.contains("`span` is how many columns, with no unit"),
        "{e}"
    );
}

#[test]
fn a_wide_panel_needs_room_left_in_its_row() {
    // a, then the wide one beside it, where one column is left.
    let pen = "let M = (0.5, 0.5)
panel a { viewport { x: 0..1, y: 0..1 } dot M }
panel wide { viewport { x: 0..1, y: 0..1 } }
panel b { viewport { x: 0..1, y: 0..1 } }";
    let e = error(pen, &[LAID]);
    assert!(
        e.contains("panel `wide` spans 2 columns, and its row has 1 left"),
        "{e}"
    );
}

#[test]
fn a_column_s_panels_agree_on_its_width_and_a_row_s_on_its_height() {
    let pen = panels(false);
    let e = error(
        &pen,
        &[&format!("{LAID}\nstyle panel.b {{ width: 120px }}")],
    );
    assert!(
        e.contains(
            "panels `b` and `wide` share column 2, so they need one `width`, not 120px and 100px"
        ),
        "{e}"
    );
    // A wide panel's width is each column's, not the whole.
    let e = error(
        &pen,
        &[&format!("{LAID}\nstyle panel.wide {{ width: 220px }}")],
    );
    assert!(
        e.contains("panels `a` and `wide` share column 1, so they need one `width`, not 100px and 220px. A panel that spans columns needs them to be one width, and its `width` is that"),
        "{e}"
    );
    // Where neither spans, the error doesn't say how a span takes its width.
    let three = "panel a { viewport { x: 0..1, y: 0..1 } }
panel b { viewport { x: 0..1, y: 0..1 } }
panel c { viewport { x: 0..1, y: 0..1 } }";
    let e = error(
        three,
        &[
            "style panels { columns: 2 }\nstyle panel { width: 100px }\nstyle panel.c { width: 120px }",
        ],
    );
    assert!(
        e.contains(
            "panels `a` and `c` share column 1, so they need one `width`, not 100px and 120px"
        ) && !e.contains("spans"),
        "{e}"
    );
    let e = error(
        &pen,
        &[&format!("{LAID}\nstyle panel.b {{ height: 90px }}")],
    );
    assert!(
        e.contains("panels `a` and `b` share row 1, so they need one `height`, not 80px and 90px"),
        "{e}"
    );
}

#[test]
fn every_column_has_a_panel() {
    let pen = "panel a { viewport { x: 0..1, y: 0..1 } }
panel b { viewport { x: 0..1, y: 0..1 } }";
    let e = error(pen, &["style panels { columns: 3 }"]);
    assert!(
        e.contains("`style panels { columns: 3 }`, and the panels fill 2"),
        "{e}"
    );
}

#[test]
fn a_figure_without_panels_has_nothing_to_span() {
    let pen = "viewport { x: 0..1, y: 0..1 }\nlet P = (0.5, 0.5)\ndot P";
    let e = error(pen, &["style panel { span: 2 }"]);
    assert!(
        e.contains("a figure without panels has no columns for `span`"),
        "{e}"
    );
}

#[test]
fn panels_of_one_size_lay_out_as_before() {
    let pen = "panel a { viewport { x: 0..1, y: 0..1 } }
panel b { viewport { x: 0..1, y: 0..1 } }
panel c { viewport { x: 0..1, y: 0..1 } }";
    let composition = compose(
        pen,
        &["style panels { columns: 2; gap: 10px; title: 20px }
style panel { width: 100px; height: 60px }"],
    )
    .unwrap();
    assert_eq!(composition.size, [210.0, 20.0 + 60.0 + 10.0 + 20.0 + 60.0]);
    assert_eq!(
        places(&composition),
        [
            ("a", [0.0, 20.0, 100.0, 60.0]),
            ("b", [110.0, 20.0, 100.0, 60.0]),
            ("c", [0.0, 110.0, 100.0, 60.0]),
        ]
    );
}
