//! What time drives in a figure, so a host knows whether it needs a clock at all, and whether
//! stepping a param means seeking time or setting the param.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::compile::SIGNALS;
use crate::ir::{Arc, Expr, Form, Scene, Shape, Shown, Subject};
use crate::style::{CaptionStyle, MarkStyle, PanelStyle, Styled};
use crate::{Composition, Figure};

const TIME: &str = SIGNALS[0];

/// The bindings whose values change with time, directly or through the bindings they read, in
/// the scene's order. A param among them follows time until a reader takes it over.
pub fn time_driven(scene: &Scene) -> Vec<String> {
    let mut driven: HashSet<&str> = HashSet::from([TIME]);
    let mut found = Vec::new();
    // Bindings come in the order they're evaluated, so each reads only those before it.
    for binding in &scene.bindings {
        let mut reads = false;
        binding
            .expr
            .visit_syms(&mut |s| reads |= driven.contains(s));
        if let Expr::App(head, args) = &binding.expr
            && head == "Solved"
            && let Some(Expr::Num(system)) = args.first()
        {
            let depends = &scene.systems[*system as usize].depends;
            reads |= depends.iter().any(|d| driven.contains(d.as_str()));
        }
        // A param kept in a range that moves with time moves with it.
        if let Some(param) = scene.params.iter().find(|p| p.id == binding.id) {
            reads |= param.follows().iter().any(|f| driven.contains(f.as_str()));
        }
        if reads {
            driven.insert(&binding.id);
            found.push(binding.id.clone());
        }
    }
    found
}

/// For each param, in the scene's order, the other params its binding reads: directly, through
/// the bindings it reads, through a choice's options, through a system it's solved in, or
/// through the range of a param it reads. A param has two drivers, its binding and the reader,
/// and the reader's last action picks: setting one of these hands the param back to its binding.
/// A param's own range isn't its binding's value, so the params that range follows aren't in it.
pub fn param_reads(scene: &Scene) -> Vec<(String, Vec<String>)> {
    let params: HashMap<&str, &crate::ir::Param> =
        scene.params.iter().map(|p| (p.id.as_str(), p)).collect();
    // What each binding reads directly: the names in its expression, which holds a choice's
    // options, and the inputs of a system it's solved in.
    let mut direct: Vec<(&str, Vec<String>)> = Vec::new();
    for binding in &scene.bindings {
        let mut names: Vec<String> = Vec::new();
        binding.expr.visit_syms(&mut |s| {
            if !names.iter().any(|n| n == s) {
                names.push(s.to_string());
            }
        });
        if let Expr::App(head, args) = &binding.expr
            && head == "Solved"
            && let Some(Expr::Num(system)) = args.first()
        {
            for depend in &scene.systems[*system as usize].depends {
                if !names.contains(depend) {
                    names.push(depend.clone());
                }
            }
        }
        direct.push((&binding.id, names));
    }
    // A param read is read with its range, so what its range follows counts too.
    let follows: HashMap<&str, Vec<String>> = scene
        .params
        .iter()
        .map(|p| (p.id.as_str(), p.follows()))
        .collect();
    // Then what each reads through those, until nothing more is found. Bindings are in the order
    // they're evaluated, but a range's end can be bound later than a binding that reads the param,
    // so one pass in order isn't enough.
    let mut reads: HashMap<&str, BTreeSet<String>> = HashMap::new();
    loop {
        let mut changed = false;
        for (id, names) in &direct {
            let mut found: BTreeSet<String> = reads.get(id).cloned().unwrap_or_default();
            let before = found.len();
            let through = |name: &str, found: &mut BTreeSet<String>| {
                found.insert(name.to_string());
                found.extend(reads.get(name).into_iter().flatten().cloned());
            };
            for name in names {
                through(name, &mut found);
                for follow in follows.get(name.as_str()).into_iter().flatten() {
                    through(follow, &mut found);
                }
            }
            if found.len() != before {
                changed = true;
                reads.insert(id, found);
            }
        }
        if !changed {
            break;
        }
    }
    scene
        .params
        .iter()
        .map(|p| {
            let read = reads.get(p.id.as_str()).into_iter().flatten();
            let read = read.filter(|name| *name != &p.id && params.contains_key(name.as_str()));
            (p.id.clone(), read.cloned().collect())
        })
        .collect()
}

/// Whether anything in the figure changes with time: a binding time drives, or `time` read
/// directly by a mark, a style or the paper. A figure where nothing does needs no clock.
pub fn uses_time(figure: &Figure) -> bool {
    // A binding that time drives is there to be read, so it's taken to be.
    if !time_driven(&figure.scene).is_empty() {
        return true;
    }
    let mut found = false;
    let mut look = |e: &Expr| e.visit_syms(&mut |s| found |= s == TIME);
    scene_exprs(&figure.scene, &mut look);
    styled_exprs(&figure.styles, &mut look);
    found
}

/// Whether any panel of a composition changes with time.
pub fn composition_uses_time(composition: &Composition) -> bool {
    composition.panels.iter().any(|p| uses_time(&p.figure))
}

fn pair(p: &[Expr; 2], f: &mut impl FnMut(&Expr)) {
    p.iter().for_each(&mut *f);
}

fn arc(a: &Arc, f: &mut impl FnMut(&Expr)) {
    pair(&a.point, f);
    pair(&a.range, f);
    if let Some(depth) = &a.depth {
        f(depth);
    }
}

/// Every expression a scene draws from, outside its bindings.
fn scene_exprs(scene: &Scene, f: &mut impl FnMut(&Expr)) {
    for mark in &scene.marks {
        mark.life.iter().chain(&mark.focus).for_each(&mut *f);
        match &mark.form {
            Form::Field {
                field,
                grad,
                curvature,
                line,
                branches,
                ..
            } => {
                f(field);
                pair(grad, f);
                curvature.iter().for_each(&mut *f);
                line.iter().for_each(|a| arc(a, f));
                for branch in branches {
                    f(&branch.field);
                    pair(&branch.grad, f);
                }
            }
            Form::Parametric(a) => arc(a, f),
            Form::Polyline { points, .. } => points.iter().for_each(|p| pair(p, f)),
            Form::Region(parts) | Form::Path(parts) => {
                for part in parts {
                    match part {
                        crate::ir::Part::Point(p) => pair(p, f),
                        crate::ir::Part::Arc(a) => arc(a, f),
                    }
                }
            }
            Form::Dot(p) => pair(p, f),
            Form::Arrow { from, to } => {
                pair(from, f);
                pair(to, f);
            }
            Form::Many { vars, lets, shape } => {
                vars.iter().for_each(|(_, range)| pair(range, f));
                lets.iter().for_each(|(_, e)| f(e));
                match shape {
                    Shape::Dots(p) => pair(p, f),
                    Shape::Circles { center, r } => {
                        pair(center, f);
                        f(r);
                    }
                    Shape::Cycles { a, b, c } => {
                        f(a);
                        pair(b, f);
                        f(c);
                    }
                    Shape::Curves(a) => arc(a, f),
                    Shape::Fields {
                        field,
                        grad,
                        branches,
                        ..
                    } => {
                        f(field);
                        pair(grad, f);
                        for branch in branches {
                            f(&branch.field);
                            pair(&branch.grad, f);
                        }
                    }
                }
            }
            Form::Term { .. } | Form::Outline { .. } => {}
            Form::Label {
                values,
                subject,
                at,
                offset,
                away,
                ..
            } => {
                values.iter().flat_map(Shown::exprs).for_each(&mut *f);
                subject.iter().flat_map(Subject::exprs).for_each(&mut *f);
                at.iter().for_each(|p| pair(p, f));
                pair(offset, f);
                away.iter().for_each(|p| pair(p, f));
            }
        }
    }
    for expression in &scene.expressions {
        f(&expression.by);
    }
    for spot in &scene.spots {
        pair(&spot.at, f);
        pair(&spot.offset, f);
    }
    let view = &scene.viewport;
    view.fit.iter().flatten().for_each(&mut *f);
    view.at.iter().for_each(|(_, by)| f(by));
    view.fit_curves.iter().for_each(|a| arc(a, f));
    for family in &view.fit_families {
        family.vars.iter().for_each(|(_, range)| pair(range, f));
        family.lets.iter().for_each(|(_, e)| f(e));
        arc(&family.arc, f);
    }
}

/// Every expression a figure's styles evaluate. Destructured whole, so a new property can't be
/// missed here.
fn styled_exprs(styled: &Styled, f: &mut impl FnMut(&Expr)) {
    let Styled {
        marks,
        paper,
        tone: _,
        title_fill,
        title_size,
        caption,
        formula_fill,
        no_title_fill: _,
        no_formula_fill: _,
        panels,
        // Words and kinds: nothing a frame evaluates.
        controls: _,
    } = styled;
    for style in marks {
        let MarkStyle {
            negative,
            positive,
            inside,
            outside,
            stroke,
            width,
            draw: _,
            dash,
            gap,
            blend: _,
            cap: _,
            font: _,
            opacity,
            fill_opacity,
            radius,
            size,
            halo,
            distance,
            place: _,
            show,
            head,
            head_span,
            trim,
            ticks,
            tick,
            leader,
            leader_gap,
            format: _,
            digits,
            text: _,
            no_stroke: _,
            no_fill: _,
        } = style;
        [
            negative,
            positive,
            inside,
            outside,
            stroke,
            width,
            dash,
            gap,
            opacity,
            fill_opacity,
            radius,
            size,
            halo,
            distance,
            show,
            head,
            head_span,
            trim,
            ticks,
            tick,
            leader,
            leader_gap,
            digits,
        ]
        .into_iter()
        .flatten()
        .for_each(&mut *f);
    }
    if let Some(CaptionStyle {
        fill,
        size,
        halo,
        distance,
        font: _,
        no_fill: _,
    }) = caption
    {
        [fill, size, halo, distance]
            .into_iter()
            .flatten()
            .for_each(&mut *f);
    }
    let PanelStyle {
        columns,
        gap,
        title,
        width,
        height,
        span,
        pad,
        em,
        stroke,
        border,
        radius,
        transition,
        transition_out,
    } = panels;
    [
        paper,
        title_fill,
        title_size,
        formula_fill,
        columns,
        gap,
        title,
        width,
        height,
        span,
        pad,
        em,
        stroke,
        border,
        radius,
        transition,
        transition_out,
    ]
    .into_iter()
    .flatten()
    .for_each(&mut *f);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Source, Sources, compose};

    fn compiled(doc: &str, sheets: &[&str]) -> Composition {
        compose(doc, sheets).unwrap()
    }

    #[test]
    fn a_binding_follows_time_through_the_bindings_it_reads() {
        let c = compiled(
            "param a in 0..1\nbind a = time / 10\nlet b = 2·a\nlet k = 3\nlet p = (b, k)\ndot p\n",
            &[],
        );
        let driven = time_driven(&c.panels[0].figure.scene);
        assert!(driven.contains(&"a".to_string()), "{driven:?}");
        assert!(driven.contains(&"b".to_string()), "{driven:?}");
        assert!(!driven.contains(&"k".to_string()), "{driven:?}");
        assert!(composition_uses_time(&c));
    }

    #[test]
    fn a_figure_without_time_needs_no_clock() {
        let c = compiled("param a in 0..1\nlet p = (a, 0)\ndot p\n", &[]);
        assert!(time_driven(&c.panels[0].figure.scene).is_empty());
        assert!(!composition_uses_time(&c));
    }

    #[test]
    fn time_in_a_style_alone_needs_a_clock() {
        let doc = "let p = (0, 0)\ndot p\n";
        assert!(!composition_uses_time(&compiled(doc, &[])));
        let sheet = "style p { opacity: 0.5 + 0.5·sin(time) }\n";
        assert!(composition_uses_time(&compiled(doc, &[sheet])));
    }

    fn figure(pen: &str, sheets: &[&str]) -> Composition {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
        let read = |p: &str| std::fs::read_to_string(format!("{root}{p}")).ok();
        let texts: Vec<String> = sheets.iter().map(|s| read(s).unwrap()).collect();
        let sheets: Vec<Source> = (sheets.iter().zip(&texts))
            .map(|(name, text)| Source { name, text })
            .collect();
        let doc = read(pen).unwrap();
        // The explainer is a file to a part, each read from beside it.
        Sources::read(
            Source {
                name: pen,
                text: &doc,
            },
            &sheets,
            &read,
        )
        .and_then(|sources| sources.compose())
        .unwrap()
    }

    #[test]
    fn beats_bound_to_time_are_stepped_by_seeking_it() {
        // Untimed beats that a `bind` drives from time, and beats with lengths.
        for (pen, sheets) in [
            (
                "corpus/004-bounds/bounds.pen",
                &["corpus/004-bounds/blog.style"][..],
            ),
            (
                "lab/explainer/limacon.pen",
                &["corpus/theme.style", "lab/explainer/limacon.style"][..],
            ),
        ] {
            let c = figure(pen, sheets);
            let driven = time_driven(&c.panels[0].figure.scene);
            assert!(driven.contains(&"beat".to_string()), "{pen}: {driven:?}");
        }
    }

    #[test]
    fn a_bound_param_reads_the_params_its_binding_does() {
        // θ is bound to the case, whose options read q: setting either hands θ back.
        let c = figure(
            "corpus/004-bounds/bounds.pen",
            &["corpus/004-bounds/blog.style"],
        );
        let reads: HashMap<String, Vec<String>> =
            param_reads(&c.panels[0].figure.scene).into_iter().collect();
        let mut theta = reads["theta"].clone();
        theta.sort();
        assert_eq!(theta, ["case.index", "q"]);
        assert!(reads["q"].is_empty(), "{:?}", reads["q"]);
        assert!(reads["case.index"].is_empty(), "{:?}", reads["case.index"]);
        // `beat` reads time, which isn't a param.
        assert!(reads["beat"].is_empty(), "{:?}", reads["beat"]);
    }

    #[test]
    fn reads_go_through_bindings_and_ranges_but_not_a_params_own_range() {
        let c = compiled(
            "param n = 4 in 1..9 step 1\nparam p = 2 in 0..n\nparam a in 0..1\nlet half = p / 2\nbind a = half / 10\nlet q = (a, 0)\ndot q\n",
            &[],
        );
        let reads: HashMap<String, Vec<String>> =
            param_reads(&c.panels[0].figure.scene).into_iter().collect();
        // a reads p through `half`, and n through p's range.
        let mut a = reads["a"].clone();
        a.sort();
        assert_eq!(a, ["n", "p"]);
        // p's range follows n, but p's binding is a number: setting n keeps a held p.
        assert!(reads["p"].is_empty(), "{:?}", reads["p"]);
    }

    #[test]
    fn reads_go_through_a_range_bound_later_in_either_order() {
        // `a` reads p, whose range follows n, which q drives: setting q hands a back, whichever
        // of the two bindings is written first.
        let head =
            "param q = 1 in 0..5\nparam n = 2 in 1..9\nparam p = 1 in 0..n\nparam a in 0..10\n";
        let tail = "let pt = (a, 0)\ndot pt\n";
        for binds in [
            "bind a = p\nbind n = q + 1\n",
            "bind n = q + 1\nbind a = p\n",
        ] {
            let c = compiled(&format!("{head}{binds}{tail}"), &[]);
            let reads: HashMap<String, Vec<String>> =
                param_reads(&c.panels[0].figure.scene).into_iter().collect();
            assert_eq!(reads["a"], ["n", "p", "q"], "{binds}");
            assert_eq!(reads["n"], ["q"], "{binds}");
            // p's own range follows n, but p's binding is a number.
            assert!(reads["p"].is_empty(), "{binds}: {:?}", reads["p"]);
        }
    }

    #[test]
    fn which_corpus_figures_need_a_clock() {
        let theme = "corpus/theme.style";
        for (pen, sheets, clock) in [
            (
                "corpus/001-circle/circle.pen",
                vec!["corpus/001-circle/circle.style"],
                true,
            ),
            (
                "corpus/002-strokes/ring.pen",
                vec!["corpus/002-strokes/filled.style"],
                false,
            ),
            (
                "corpus/002-strokes/wave.pen",
                vec!["corpus/002-strokes/taper.style"],
                false,
            ),
            (
                "corpus/003-unroll/unroll.pen",
                vec!["corpus/003-unroll/blog.style"],
                true,
            ),
            (
                "corpus/006-square/square.pen",
                vec![theme, "corpus/006-square/plain.style"],
                true,
            ),
            (
                "corpus/007-lattice/lattice.pen",
                vec![theme, "corpus/007-lattice/plain.style"],
                false,
            ),
            (
                "corpus/012-limacon/limacon.pen",
                vec!["corpus/012-limacon/plain.style"],
                true,
            ),
        ] {
            assert_eq!(composition_uses_time(&figure(pen, &sheets)), clock, "{pen}");
        }
    }
}
