//! The corpus is the contract: each case's IR is checked against a golden file.
//! After an intended change, run with `UPDATE_GOLDENS=1` and review the diff.

use std::path::Path;

use pencil_core::{build, compile::compile, parse::parse};

/// A golden file, with each expression on one line, so a diff shows which binding changed.
fn golden_text(value: &serde_json::Value) -> String {
    fn has_object(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(_) => true,
            serde_json::Value::Array(items) => items.iter().any(has_object),
            _ => false,
        }
    }
    fn write(v: &serde_json::Value, indent: usize, out: &mut String) {
        let pad = "  ".repeat(indent + 1);
        match v {
            serde_json::Value::Object(map) if !map.is_empty() => {
                out.push_str("{\n");
                for (i, (key, item)) in map.iter().enumerate() {
                    out.push_str(&format!("{pad}{}: ", serde_json::to_string(key).unwrap()));
                    write(item, indent + 1, out);
                    out.push_str(if i + 1 < map.len() { ",\n" } else { "\n" });
                }
                out.push_str(&"  ".repeat(indent));
                out.push('}');
            }
            serde_json::Value::Array(items) if has_object(v) => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    out.push_str(&pad);
                    write(item, indent + 1, out);
                    out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
                }
                out.push_str(&"  ".repeat(indent));
                out.push(']');
            }
            other => out.push_str(&serde_json::to_string(other).unwrap()),
        }
    }
    let mut out = String::new();
    write(value, 0, &mut out);
    out.push('\n');
    out
}

fn corpus() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/001-circle")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(corpus().join(name)).unwrap()
}

#[test]
fn circle_ir_matches_golden() {
    let scene = compile(&parse(&read("circle.pen")).unwrap()).unwrap();
    let actual = golden_text(&scene.to_json());
    let golden = corpus().join("expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn unroll_read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/003-unroll")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn unroll_ir_matches_golden() {
    let scene = compile(&parse(&unroll_read("unroll.pen")).unwrap()).unwrap();
    let actual = golden_text(&scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/003-unroll/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The site's identity, from the figure: the triangle and wedge always total π.
#[test]
fn unrolls_area_is_always_pi() {
    use pencil_core::eval::frame_env;
    use pencil_core::frame::Inputs;
    let figure = build(&unroll_read("unroll.pen"), &[&unroll_read("blog.style")]).unwrap();
    let pi = std::f64::consts::PI;
    for time in [0.0, 1.5, 3.0, 4.0, 6.0, 7.5, 10.0, 12.0] {
        let env = frame_env(&figure, &Inputs::at(time)).unwrap();
        let total = env.get("triangle_area").unwrap() + env.get("wedge_area").unwrap();
        assert!((total - pi).abs() < 1e-9, "t={time}: {total}");
    }
    // Held at the full turn, the triangle alone is the circle.
    let env = frame_env(&figure, &Inputs::at(8.0)).unwrap();
    assert!((env.get("triangle_area").unwrap() - pi).abs() < 1e-9);
}

fn bounds_read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/004-bounds")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn bounds_ir_matches_golden() {
    let scene = compile(&parse(&bounds_read("bounds.pen")).unwrap()).unwrap();
    let actual = golden_text(&scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/004-bounds/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn bounds_env(params: &[(&str, f64)]) -> pencil_core::eval::Env {
    use pencil_core::frame::Inputs;
    let figure = build(&bounds_read("bounds.pen"), &[&bounds_read("blog.style")]).unwrap();
    let inputs = Inputs {
        time: 0.0,
        params: params.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
    };
    pencil_core::eval::frame_env(&figure, &inputs).unwrap()
}

/// Whether two named circles touch from outside.
fn touching(env: &pencil_core::eval::Env, a: &str, b: &str) -> f64 {
    let v = |n: &str, f: &str| env.get(&format!("{n}.{f}")).unwrap();
    let centers = (v(a, "x") - v(b, "x")).hypot(v(a, "y") - v(b, "y"));
    (centers - v(a, "r") - v(b, "r")).abs()
}

/// The construction's geometry, not just its drawing: neighbors really touch, at any θ.
#[test]
fn bounds_neighbors_touch_the_circle_at_one_at_any_angle() {
    for theta in [0.3, 0.6, 1.0, 1.2, 1.5, 1.8] {
        let env = bounds_env(&[("theta", theta)]);
        let k = (theta / 2.0_f64).sin();
        assert!((env.get("d.r").unwrap() - k).abs() < 1e-9, "k at {theta}");
        for name in ["t", "c_1", "d_1", "p", "r", "q_1", "s"] {
            let gap = touching(&env, "d", name);
            assert!(gap < 1e-9, "{name} misses d by {gap} at θ = {theta}");
        }
    }
}

/// Every circle the same ratio k to its distance from 0, as the caption says.
#[test]
fn bounds_circles_keep_the_ratio_to_their_distance() {
    for theta in [0.4, 0.9, 1.4] {
        let env = bounds_env(&[("theta", theta)]);
        let k = (theta / 2.0_f64).sin();
        for name in [
            "d", "t", "c_1", "d_1", "t_m", "e_1", "g_1", "p", "r", "q_1", "s", "p_m", "r_m",
        ] {
            let v = |f: &str| env.get(&format!("{name}.{f}")).unwrap();
            let ratio = v("r") / v("x").hypot(v("y"));
            assert!(
                (ratio - k).abs() < 1e-9,
                "{name} at θ = {theta}: {ratio} vs {k}"
            );
        }
    }
}

/// Each case makes its angle a q-th of a turn, as the blog's `closingTheta` does: θ itself for
/// p = 0, and F's angle for q = 2p.
#[test]
fn bounds_closes_where_it_should() {
    use std::f64::consts::TAU;
    for q in 4..=12 {
        let q = q as f64;
        let env = bounds_env(&[("q", q), ("case.index", 0.0)]);
        assert!((env.get("theta").unwrap() - TAU / q).abs() < 1e-9);
        assert!((env.get("ring_count").unwrap() - q).abs() < 1e-9);
        // For q = 2p, the neighbors sit at 360°/q, so π/φ is p.
        let env = bounds_env(&[("q", q), ("case.index", 1.0)]);
        assert!(
            (env.get("zoom_count").unwrap() - q / 2.0).abs() < 1e-9,
            "q = {q}"
        );
    }
}

/// A drag can go anywhere in the range, so nothing there may become undefined.
#[test]
fn bounds_is_defined_across_its_whole_range() {
    let figure = build(&bounds_read("bounds.pen"), &[&bounds_read("blog.style")]).unwrap();
    for i in 0..=100 {
        let theta = 0.2 + (1.85 - 0.2) * i as f64 / 100.0;
        let env = bounds_env(&[("theta", theta)]);
        for binding in &figure.scene.bindings {
            let v = env.get(&binding.id).unwrap();
            assert!(v.is_finite(), "{} is {v} at θ = {theta}", binding.id);
        }
    }
}

#[test]
fn bounds_beats_step_with_time_for_video_and_hold_at_the_end() {
    use pencil_core::eval::frame_env;
    use pencil_core::frame::Inputs;
    let figure = build(&bounds_read("bounds.pen"), &[&bounds_read("blog.style")]).unwrap();
    assert_eq!(figure.scene.beats.len(), 10);
    let at = |t: f64| {
        frame_env(&figure, &Inputs::at(t))
            .unwrap()
            .get("beat")
            .unwrap()
    };
    assert_eq!((at(0.0), at(3.5), at(29.9), at(90.0)), (0.0, 1.0, 9.0, 9.0));
}

/// Hints choose how a stroke is drawn, never what it means, so every form of one shape
/// and every `draw` choice has to agree, apart from small differences on edge pixels.
fn tangents_read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/005-tangents")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn tangents_ir_matches_golden() {
    let scene = compile(&parse(&tangents_read("tangents.pen")).unwrap()).unwrap();
    let actual = golden_text(&scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/005-tangents/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn tangents() -> pencil_core::Figure {
    let theme = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/theme.style"),
    )
    .unwrap();
    build(
        &tangents_read("tangents.pen"),
        &[&theme, &tangents_read("plain.style")],
    )
    .unwrap()
}

fn tangents_env(f: &pencil_core::Figure, d: f64) -> pencil_core::eval::Env {
    let inputs = pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![("d".to_string(), d)],
    };
    pencil_core::eval::frame_env(f, &inputs).unwrap()
}

fn tangents_point(env: &pencil_core::eval::Env, name: &str) -> Option<(f64, f64)> {
    Some((
        env.get(&format!("{name}.x"))?,
        env.get(&format!("{name}.y"))?,
    ))
}

/// The geometry decides what exists: a tangent needs the point outside, a chord inside.
#[test]
fn tangents_exist_outside_the_circle_and_chords_inside() {
    let f = tangents();
    for i in 0..=300 {
        let d = 0.15 + 0.01 * i as f64;
        if (d - 1.0f64).abs() < 1e-6 {
            continue;
        }
        let env = tangents_env(&f, d);
        let (t, u) = (tangents_point(&env, "T"), tangents_point(&env, "U"));
        let (e, g) = (tangents_point(&env, "E"), tangents_point(&env, "F"));
        let p = tangents_point(&env, "P").unwrap();
        if d > 1.0 {
            assert!(e.is_none() && g.is_none(), "d={d}");
            for touch in [t.unwrap(), u.unwrap()] {
                // On the circle, with the radius square to the tangent.
                assert!((touch.0.hypot(touch.1) - 1.0).abs() < 1e-9, "d={d}");
                let square = touch.0 * (p.0 - touch.0) + touch.1 * (p.1 - touch.1);
                assert!(square.abs() < 1e-9, "d={d}: {square}");
                let length = (p.0 - touch.0).hypot(p.1 - touch.1);
                assert!((length - (d * d - 1.0).sqrt()).abs() < 1e-9, "d={d}");
            }
            assert_eq!(env.get("outside"), Some(1.0));
            assert!((env.get("tangent_length").unwrap() - (d * d - 1.0).sqrt()).abs() < 1e-9);
            assert_eq!(env.get("half_chord"), Some(0.0));
        } else {
            assert!(t.is_none() && u.is_none(), "d={d}");
            for end in [e.unwrap(), g.unwrap()] {
                assert!((end.0.hypot(end.1) - 1.0).abs() < 1e-9, "d={d}");
                let length = (p.0 - end.0).hypot(p.1 - end.1);
                assert!((length - (1.0 - d * d).sqrt()).abs() < 1e-9, "d={d}");
            }
            assert_eq!(env.get("outside"), Some(0.0));
            assert_eq!(env.get("tangent_length"), Some(0.0));
            assert!((env.get("half_chord").unwrap() - (1.0 - d * d).sqrt()).abs() < 1e-9);
        }
    }
}

/// On the circle, both constructions land on the point itself and neither flickers out.
#[test]
fn tangents_meet_the_chord_at_the_circle() {
    let f = tangents();
    let env = tangents_env(&f, 1.0);
    let p = tangents_point(&env, "P").unwrap();
    for name in ["T", "U", "E", "F"] {
        let q = tangents_point(&env, name).unwrap_or_else(|| panic!("{name} is absent"));
        assert!((p.0 - q.0).hypot(p.1 - q.1) < 1e-6, "{name}");
    }
}

/// PLAN's M3 test: dense sampling finds no teleports. Each root is one formula, so it
/// holds without a tracker. A point moves fast near the tangency, as √(d − 1), so that
/// stretch gets its own bound.
#[test]
fn tangent_points_do_not_teleport() {
    let f = tangents();
    for name in ["T", "U"] {
        let step = 0.001;
        let mut previous: Option<(f64, (f64, f64))> = None;
        for i in 0..2000 {
            let d = 1.001 + step * i as f64;
            let at = tangents_point(&tangents_env(&f, d), name).unwrap();
            if let Some((was_d, was)) = previous {
                let moved = (at.0 - was.0).hypot(at.1 - was.1);
                // |dT/dd| is 1 / (d·√(d² − 1)), taken at the step's start.
                let limit = 1.1 * step / (was_d * (was_d * was_d - 1.0).sqrt());
                assert!(moved < limit, "{name} at d={d}: {moved} over {limit}");
            }
            previous = Some((d, at));
        }
    }
}

/// How a set of labels moves: the biggest step, and how often a visible dodge turns back on
/// itself, which is what wiggling and indecision look like.
#[derive(Default)]
struct Motion {
    last: std::collections::HashMap<String, [f64; 2]>,
    heading: std::collections::HashMap<String, [f64; 2]>,
    biggest: f64,
    reversals: usize,
    travel: f64,
}

impl Motion {
    fn see(&mut self, labels: &[pencil_core::frame::Label]) {
        for l in labels {
            let offset = [l.x - l.anchor[0], l.y - l.anchor[1]];
            if let Some(was) = self.last.get(&l.id) {
                let step = [offset[0] - was[0], offset[1] - was[1]];
                let size = step[0].hypot(step[1]);
                self.biggest = self.biggest.max(size);
                self.travel += size;
                if size > 0.25 {
                    if let Some(h) = self.heading.get(&l.id)
                        && h[0] * step[0] + h[1] * step[1] < 0.0
                    {
                        self.reversals += 1;
                    }
                    self.heading.insert(l.id.clone(), step);
                }
            }
            self.last.insert(l.id.clone(), offset);
        }
        // A label that vanished comes back at its spot, which isn't motion.
        self.last.retain(|id, _| labels.iter().any(|l| l.id == *id));
    }
}

/// Kris's test: a label moves only smoothly, and doesn't keep changing its mind.
#[test]
fn tangent_labels_glide_and_do_not_change_their_minds() {
    use pencil_core::frame::{Inputs, prepare};
    use pencil_core::place::{SPRING_RATE, SpringCache, spring};
    let f = tangents();
    let mut cache = SpringCache::new();
    let (mut settled, mut sprung) = (Motion::default(), Motion::default());
    for frame in 0..720 {
        let inputs = Inputs::at(frame as f64 / 60.0);
        let mut p = prepare(&f, &inputs, 640, 400, 1.0).unwrap();
        settled.see(&p.labels);
        spring(&f, &inputs, 640, 400, &mut p, &mut cache).unwrap();
        sprung.see(&p.labels);
    }
    println!(
        "settled: biggest {:.1}, reversals {}, travel {:.0}; sprung: biggest {:.1}, reversals {}, travel {:.0}",
        settled.biggest,
        settled.reversals,
        settled.travel,
        sprung.biggest,
        sprung.reversals,
        sprung.travel
    );
    assert!(sprung.travel > 20.0, "the labels do dodge here");
    // The spring's peak speed: rate / e of a leap, per second. Leaps close together add up,
    // so this allows for two at once, however far the spot goes. A label that has just
    // appeared has to obey this too.
    let peak = SPRING_RATE / std::f64::consts::E / 60.0;
    assert!(
        sprung.biggest <= 2.0 * peak * settled.biggest,
        "{} against a leap of {}",
        sprung.biggest,
        settled.biggest
    );
    assert!(
        sprung.reversals * 2 < settled.reversals.max(1),
        "{} reversals, against {} without the spring",
        sprung.reversals,
        settled.reversals
    );
}

/// A dashed construction circle follows its own path instead of being traced.
#[test]
fn a_dashed_circle_is_not_traced() {
    use pencil_core::frame::{Inputs, prepare};
    let doc = "viewport { x: -2..2, y: -2..2 }
               curve c = circle((0, 0), (1, 0))";
    let sheet = "style c { stroke: black; width: 2px; dash: 4px }";
    let f = build(doc, &[sheet]).unwrap();
    let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
    // World radius 1 is 100 px, and these all sit on it.
    for s in p.strokes[0].chunks(pencil_core::stroke::FLOATS_PER_SEGMENT) {
        let r = (s[0] as f64 - 200.0).hypot(s[1] as f64 - 200.0);
        assert!((r - 100.0).abs() < 1e-2, "{r}");
    }
    assert!(!p.strokes[0].is_empty());
}

/// Absent or not, a frame is a pure function of its inputs.
#[test]
fn tangents_seek_in_any_order() {
    use pencil_core::eval::Frame;
    use pencil_core::frame::Inputs;
    let f = tangents();
    let at = |t: f64| {
        Frame::new(&f, &Inputs::at(t), 48, 30)
            .unwrap()
            .rgba()
            .unwrap()
    };
    let forward: Vec<_> = [0.0, 4.0, 6.0, 8.0].map(at).into();
    let shuffled: Vec<_> = [6.0, 0.0, 8.0, 4.0].map(at).into();
    assert_eq!(forward[0], shuffled[1]);
    assert_eq!(forward[1], shuffled[3]);
    assert_eq!(forward[2], shuffled[0]);
    assert_eq!(forward[3], shuffled[2]);
    // Time 0 has the point outside, and time 6 inside, so they differ.
    assert_ne!(forward[0], forward[2]);
}

fn square_read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

fn square() -> pencil_core::Figure {
    build(
        &square_read("006-square/square.pen"),
        &[
            &square_read("theme.style"),
            &square_read("006-square/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn square_ir_matches_golden() {
    let scene = compile(&parse(&square_read("006-square/square.pen")).unwrap()).unwrap();
    let actual = golden_text(&scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/006-square/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The point of the figure: F.O. + I.L. is z², and its triangle is the first one, scaled by
/// |z| and turned. The geometry is the authority, so this holds without looking at a frame.
#[test]
fn foil_builds_the_similar_triangle() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let f = square();
    let env = frame_env(&f, &Inputs::at(17.0)).unwrap();
    let get = |n: &str| env.get(n).unwrap();
    let (a, b) = (get("a"), get("b"));
    let (fo, il) = ((get("AZ.x"), get("AZ.y")), (get("BIZ.x"), get("BIZ.y")));
    let z2 = (get("Z_2.x"), get("Z_2.y"));
    // F.O. is a·z and I.L. is bi·z, so together they're the complex square.
    assert!((z2.0 - (a * a - b * b)).abs() < 1e-12, "{z2:?}");
    assert!((z2.1 - 2.0 * a * b).abs() < 1e-12, "{z2:?}");
    // The legs are square to each other, as a and bi are.
    assert!((fo.0 * il.0 + fo.1 * il.1).abs() < 1e-12);
    // Each side is the small triangle's, scaled by |z|.
    let size = a.hypot(b);
    assert!((fo.0.hypot(fo.1) - a * size).abs() < 1e-12);
    assert!((il.0.hypot(il.1) - b * size).abs() < 1e-12);
    assert!((z2.0.hypot(z2.1) - size * size).abs() < 1e-12);
    // And turned by arg z: twice the angle.
    assert!((z2.1.atan2(z2.0) - 2.0 * b.atan2(a)).abs() < 1e-12);
    // All of which the moving arrows have reached by then.
    assert!((get("tip_a.x") - fo.0).abs() < 1e-12);
    assert!((get("tip_b.x") - z2.0).abs() < 1e-12 && (get("tip_b.y") - z2.1).abs() < 1e-12);
}

/// What matches moves, solidly and without leaping, through the whole of Kris's sequence.
#[test]
fn square_terms_move_without_leaps() {
    use pencil_core::frame::{Inputs, prepare};
    use std::collections::HashMap;
    let f = square();
    let mut last: HashMap<String, (f64, f64)> = HashMap::new();
    let mut biggest = (0.0f64, String::new(), 0.0);
    for frame in 0..(19 * 60) {
        let time = frame as f64 / 60.0;
        let p = prepare(&f, &Inputs::at(time), 340, 235, 1.0).unwrap();
        let mut now = HashMap::new();
        for l in p.labels.iter().filter(|l| l.id.starts_with("work.")) {
            if let Some((x, y)) = last.get(&l.id) {
                let moved = (l.x - x).hypot(l.y - y);
                if moved > biggest.0 {
                    biggest = (moved, l.id.clone(), time);
                }
            }
            now.insert(l.id.clone(), (l.x, l.y));
        }
        last = now;
    }
    println!("biggest term step: {biggest:?}");
    // The blog's jumps 89 px here. The fastest honest move is a term on the sliding arrow,
    // which covers about 225 px with a quintic start.
    assert!(biggest.0 < 40.0, "{biggest:?}");
}

/// A frame depends only on its time, wherever it's sought from.
#[test]
fn square_seeks_in_any_order() {
    use pencil_core::frame::{Inputs, prepare};
    let f = square();
    let labels = |t: f64| prepare(&f, &Inputs::at(t), 340, 235, 1.0).unwrap().labels;
    let forward: Vec<_> = [3.0, 8.5, 13.2, 14.6].map(labels).into();
    let shuffled: Vec<_> = [14.6, 3.0, 13.2, 8.5].map(labels).into();
    assert_eq!(forward[0], shuffled[1]);
    assert_eq!(forward[1], shuffled[3]);
    assert_eq!(forward[2], shuffled[2]);
    assert_eq!(forward[3], shuffled[0]);
}

fn lattice() -> pencil_core::Composition {
    pencil_core::compose(
        &square_read("007-lattice/lattice.pen"),
        &[
            &square_read("theme.style"),
            &square_read("007-lattice/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn lattice_ir_matches_golden() {
    let composition = lattice();
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/007-lattice/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The lattice under some sheets, on top of its plain one.
fn lattice_with(more: &[&str]) -> pencil_core::Composition {
    let [theme, plain] = [
        square_read("theme.style"),
        square_read("007-lattice/plain.style"),
    ];
    let extra: Vec<String> = more.iter().map(|f| square_read(f)).collect();
    let mut sheets = vec![theme.as_str(), plain.as_str()];
    sheets.extend(extra.iter().map(String::as_str));
    pencil_core::compose(&square_read("007-lattice/lattice.pen"), &sheets).unwrap()
}

fn lattice_labels(composition: &pencil_core::Composition) -> Vec<pencil_core::frame::Label> {
    use pencil_core::{frame::Inputs, terms::Estimate};
    let inputs = Inputs {
        params: vec![("q".into(), 7.0), ("p".into(), 2.0)],
        ..Default::default()
    };
    let [w, h] = composition.size;
    let frames = composition
        .prepare(&inputs, w as u32, h as u32, 1.0, None, &Estimate)
        .unwrap();
    composition.labels(&frames, &inputs, &Estimate).unwrap()
}

/// WCAG's contrast ratio, from linear colors.
fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The test of a style sheet: the same document, down to every mark, in another theme and shape.
#[test]
fn sheets_restyle_the_lattice_without_changing_a_mark() {
    let plain = lattice_with(&[]);
    for more in [
        &["dark.style"][..],
        &["007-lattice/narrow.style"],
        &["007-lattice/narrow.style", "dark.style"],
    ] {
        let other = lattice_with(more);
        assert_eq!(plain.panels.len(), other.panels.len());
        for (a, b) in plain.panels.iter().zip(&other.panels) {
            assert_eq!(a.id, b.id);
            assert_eq!(
                a.figure.scene.to_json()["marks"],
                b.figure.scene.to_json()["marks"],
                "{more:?} changed a mark in {}",
                a.id
            );
        }
        let ids = |c: &pencil_core::Composition| {
            let mut ids: Vec<String> = lattice_labels(c).into_iter().map(|l| l.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(ids(&plain), ids(&other), "{more:?} changed what's labelled");
    }
}

#[test]
fn a_later_sheet_changes_what_the_colors_mean_for_the_whole_figure() {
    use pencil_core::{frame::Inputs, terms::Estimate};
    for (more, dark) in [(&[][..], false), (&["dark.style"][..], true)] {
        let composition = lattice_with(more);
        let inputs = Inputs {
            params: vec![("q".into(), 7.0), ("p".into(), 2.0)],
            ..Default::default()
        };
        let frames = composition
            .prepare(&inputs, 800, 780, 1.0, None, &Estimate)
            .unwrap();
        for frame in &frames {
            let paper = frame.prepared.paper;
            let light = 0.2126 * paper[0] + 0.7152 * paper[1] + 0.0722 * paper[2];
            assert_eq!(light < 0.2, dark, "{more:?}: paper is {paper:?}");
        }
        // Every label stays readable on its paper, whichever theme it's in.
        let paper = frames[0].prepared.paper;
        for label in lattice_labels(&composition) {
            let ratio = contrast(label.color, paper);
            assert!(
                ratio >= 4.5,
                "{more:?}: `{}` is only {ratio:.2}:1",
                label.id
            );
        }
    }
}

#[test]
fn a_sheet_sets_how_the_panels_sit() {
    let wide = lattice_with(&[]);
    assert_eq!(wide.size, [814.0, 826.0]);
    assert_eq!(wide.panels[1].rect[0], 414.0 / 814.0);

    // The phone's sheet keeps the grid, with smaller panels.
    let narrow = lattice_with(&["007-lattice/narrow.style"]);
    assert_eq!(narrow.size, [2.0 * 168.0 + 8.0, 2.0 * (160.0 + 20.0) + 8.0]);
    for (i, panel) in narrow.panels.iter().enumerate() {
        let (column, row) = ((i % 2) as f64, (i / 2) as f64);
        assert_eq!(
            panel.rect[0],
            column * (168.0 + 8.0) / narrow.size[0],
            "{}",
            panel.id
        );
        assert_eq!(panel.rect[2], 168.0 / narrow.size[0]);
        let top = (row * (160.0 + 20.0 + 8.0) + 20.0) / narrow.size[1];
        assert!((panel.rect[1] - top).abs() < 1e-12, "{}", panel.id);
        assert_eq!(panel.figure.scene.viewport.design_height, Some(160.0));
    }
    // And a sheet can stack them in one column.
    let [theme, plain, phone] = [
        square_read("theme.style"),
        square_read("007-lattice/plain.style"),
        square_read("007-lattice/narrow.style"),
    ];
    let column = pencil_core::compose(
        &square_read("007-lattice/lattice.pen"),
        &[&theme, &plain, &phone, "style panels { columns: 1 }"],
    )
    .unwrap();
    assert_eq!(column.size, [168.0, 4.0 * (160.0 + 20.0) + 3.0 * 8.0]);
    for (i, panel) in column.panels.iter().enumerate() {
        assert_eq!(panel.rect[0], 0.0, "{} isn't in the one column", panel.id);
        assert_eq!(panel.rect[2], 1.0);
        let top = (i as f64 * (160.0 + 20.0 + 8.0) + 20.0) / column.size[1];
        assert!((panel.rect[1] - top).abs() < 1e-12, "{}", panel.id);
    }
    // An outline shows what its panel shows under this sheet, not under the document alone.
    let outlined = narrow.panels[2]
        .figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            pencil_core::ir::Form::Outline { view, .. } => view.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(outlined.design_height, Some(160.0));
    assert_eq!(outlined.pad, 0.08);
    assert_eq!(wide.panels[0].figure.scene.viewport.pad, 0.15);
    assert_eq!(wide.panels[3].figure.scene.viewport.pad, 0.08);
}

#[test]
fn a_panel_rule_is_checked() {
    let doc = square_read("007-lattice/lattice.pen");
    let [theme, plain] = [
        square_read("theme.style"),
        square_read("007-lattice/plain.style"),
    ];
    for (rule, says) in [
        ("style panel.nope { pad: 0.1 }", "no panel named `nope`"),
        ("style panel { width: 300 }", "needs a unit"),
        ("style panels { columns: q }", "q"),
        ("style panels { rows: 2 }", "not `rows`"),
        ("style panel { size: 2px }", "not `size`"),
    ] {
        let err = pencil_core::compose(&doc, &[&theme, &plain, rule]).unwrap_err();
        assert!(err.message.contains(says), "{rule}: {err}");
    }
    // A document draws on its own, at a default size.
    let bare = pencil_core::compose(&doc, &[]).unwrap();
    assert_eq!(
        bare.panels[0].figure.scene.viewport.design_width,
        Some(400.0)
    );
    let err = pencil_core::compose(&doc, &[&theme, &plain, "style panel.flat { width: 300px }"])
        .unwrap_err();
    assert!(
        err.message
            .contains("panels `flat` and `whole` share column 1, so they need one `width`"),
        "{err}"
    );
}

#[test]
fn a_page_can_read_a_themes_colors() {
    let [theme, dark] = [square_read("theme.style"), square_read("dark.style")];
    let light = pencil_core::named_colors(&[&theme]).unwrap();
    let night = pencil_core::named_colors(&[&theme, &dark]).unwrap();
    let names = |c: &[(String, [f64; 3])]| c.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    // The dark theme defines every color the light one does, and each comes out different.
    assert_eq!(names(&light), names(&night));
    assert!(names(&light).contains(&"paper_color".to_string()));
    for (a, b) in light.iter().zip(&night) {
        assert_ne!(a.1, b.1, "`{}` doesn't change in the dark theme", a.0);
    }
}

/// A circle from the spiral's collection, by its grid point.
fn spiral_circle(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    a: f64,
    b: f64,
) -> ([f64; 2], f64) {
    use pencil_core::{ir::Form, stroke::instance};
    let (lets, shape) = figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            Form::Many { lets, shape, .. } if m.id == "spiral_circles" => Some((lets, shape)),
            _ => None,
        })
        .unwrap();
    let mut local = env.clone();
    local.set("a", a);
    local.set("b", b);
    let pencil_core::stroke::Instance::Circle(center, r) =
        instance(lets, shape, &mut local).unwrap().unwrap()
    else {
        panic!("a spiral's circles have centers");
    };
    (center, r)
}

/// What makes it a Doyle spiral: every circle touches its six neighbors. The geometry is the
/// authority, so this checks what `solve` found rather than trusting it, for every q and p
/// that the blog's sliders allow.
#[test]
fn every_circle_touches_its_six_neighbors_for_every_q_and_p() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = lattice();
    let whole = &composition
        .panels
        .iter()
        .find(|p| p.id == "whole")
        .unwrap()
        .figure;
    let mut checked = 0;
    for q in 3..=12 {
        for p in 0..=q.min(7) {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("q".to_string(), q as f64), ("p".to_string(), p as f64)],
            };
            let env = frame_env(whole, &inputs).unwrap();
            assert!(env.get("mu").is_some(), "q={q}, p={p} has no solution");
            for a in -4..=4 {
                for b in -4..=4 {
                    let (a, b) = (a as f64, b as f64);
                    let (c, r) = spiral_circle(whole, &env, a, b);
                    for (da, db) in [
                        (1.0, 0.0),
                        (0.0, 1.0),
                        (1.0, 1.0),
                        (-1.0, 0.0),
                        (0.0, -1.0),
                        (-1.0, -1.0),
                    ] {
                        let (n, s) = spiral_circle(whole, &env, a + da, b + db);
                        let gap = (c[0] - n[0]).hypot(c[1] - n[1]) - (r + s);
                        // Relative, since the circles span a wide range of sizes.
                        assert!(
                            gap.abs() < 1e-9 * (r + s),
                            "q={q}, p={p}, ({a}, {b}) to ({da}, {db}): {gap}"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 30_000, "{checked}");
}

/// The same numbers as the site's own solver, at its default.
#[test]
fn solve_agrees_with_the_sites_newton() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = lattice();
    let env = frame_env(&composition.panels[0].figure, &Inputs::at(0.0)).unwrap();
    let get = |n: &str| env.get(n).unwrap();
    assert!(
        (get("mu") - -0.00018454203190822107).abs() < 1e-9,
        "{}",
        get("mu")
    );
    assert!(
        (get("nu") - 1.0450243194841884).abs() < 1e-9,
        "{}",
        get("nu")
    );
    assert!(
        (get("k") - 0.48205844419983157).abs() < 1e-9,
        "{}",
        get("k")
    );
}

/// Remembering the last answer is only a shortcut: it gives what solving afresh would.
#[test]
fn remembering_a_system_changes_nothing() {
    use pencil_core::{
        eval::{frame_env, scene_env},
        frame::Inputs,
    };
    let composition = lattice();
    let figure = &composition.panels[0].figure;
    for (q, p) in [(7.0, 2.0), (7.0, 2.0), (12.0, 7.0), (3.0, 0.0), (7.0, 2.0)] {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("q".to_string(), q), ("p".to_string(), p)],
        };
        let remembered = frame_env(figure, &inputs).unwrap();
        let fresh = scene_env(&figure.scene, &inputs, None).unwrap();
        for name in ["mu", "nu", "k"] {
            assert_eq!(remembered.get(name), fresh.get(name), "{name} at {q}, {p}");
        }
    }
}

/// Looked at from any order, it's the same frame: it starts over every time, with no memory.
#[test]
fn solve_has_no_memory_of_the_last_answer() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = lattice();
    let figure = &composition.panels[0].figure;
    let at = |q: f64, p: f64| {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("q".to_string(), q), ("p".to_string(), p)],
        };
        frame_env(figure, &inputs).unwrap().get("nu").unwrap()
    };
    let first = at(7.0, 2.0);
    at(12.0, 7.0);
    at(3.0, 0.0);
    assert_eq!(first.to_bits(), at(7.0, 2.0).to_bits());
}

fn hearts(sheets: &[&str]) -> pencil_core::Figure {
    pencil_core::build(&square_read("008-hearts/hearts.pen"), sheets).unwrap()
}

#[test]
fn hearts_ir_matches_golden() {
    let figure = hearts(&[]);
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/008-hearts/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// A point of a curve in the hearts, with this shift and angle.
fn hearts_curve(
    figure: &pencil_core::Figure,
    id: &str,
    shift: f64,
    theta: f64,
    t: f64,
) -> [f64; 2] {
    use pencil_core::{eval::frame_env, eval::real, frame::Inputs, ir::Form};
    let inputs = Inputs {
        time: 0.0,
        params: vec![("shift".to_string(), shift), ("theta".to_string(), theta)],
    };
    let mut env = frame_env(figure, &inputs).unwrap();
    let arc = figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            Form::Parametric(arc) if m.id == id => Some(arc),
            _ => None,
        })
        .unwrap();
    env.set(&arc.var, t);
    [
        real(&arc.point[0], &env).unwrap(),
        real(&arc.point[1], &env).unwrap(),
    ]
}

/// Against the textbook's form of bipolar coordinates, and against what σ and τ mean, neither
/// of which goes through coth: x = sinh τ / D and y = sin σ / D, with D = cosh τ − cos σ.
#[test]
fn hearts_are_bipolar_coordinates() {
    let figure = hearts(&[]);
    let tau_of = |a: f64| ((a - std::f64::consts::PI).cos() * 0.999999).atanh();
    for shift in [0.0, 0.8, std::f64::consts::FRAC_PI_2, 2.5] {
        for i in 1..200 {
            let t = i as f64 / 200.0 * std::f64::consts::TAU;
            let (sigma, tau) = (t + shift, tau_of(t));
            let d = tau.cosh() - sigma.cos();
            if d < 1e-3 {
                continue; // At the pole.
            }
            let want = [tau.sinh() / d, sigma.sin() / d];
            let got = hearts_curve(&figure, "heart_a", shift, 0.0, t);
            let scale = 1.0 + want[0].abs() + want[1].abs();
            assert!(
                (got[0] - want[0]).abs() < 1e-9 * scale && (got[1] - want[1]).abs() < 1e-9 * scale,
                "shift {shift}, t {t}: {got:?} {want:?}"
            );
            // τ is the log of the ratio of distances to the foci, and σ the angle between them.
            let [x, y] = got;
            let ratio = ((x + 1.0).hypot(y) / (x - 1.0).hypot(y)).ln();
            assert!(
                (ratio - tau).abs() < 1e-7 * (1.0 + tau.abs()),
                "τ at {t}: {ratio} {tau}"
            );
            let turn = y.atan2(x + 1.0) - y.atan2(x - 1.0) + sigma;
            let off = (turn / std::f64::consts::TAU).round() * std::f64::consts::TAU - turn;
            assert!(off.abs() < 1e-7, "σ at {t}: {off}");
        }
    }
}

/// The grid is the coordinate circles: constant σ has its center at i·cot σ and radius |csc σ|, and
/// constant τ its center at coth τ and radius |csch τ|. σ = π and τ = 0 are lines.
#[test]
fn hearts_grid_is_the_coordinate_circles() {
    use pencil_core::{
        eval::frame_env,
        frame::Inputs,
        ir::Form,
        stroke::{Instance, instance},
    };
    let figure = hearts(&[]);
    // A circle of the grid as (center, radius), or nothing for a line.
    let circle = |id: &str, k: f64| {
        let inputs = Inputs {
            time: 0.0,
            params: Vec::new(),
        };
        let mut env = frame_env(&figure, &inputs).unwrap();
        let (lets, shape) = figure
            .scene
            .marks
            .iter()
            .find_map(|mark| match &mark.form {
                Form::Many { lets, shape, .. } if mark.id == id => Some((lets, shape)),
                _ => None,
            })
            .unwrap();
        env.set("k", k);
        let Instance::Cycle([a, bx, by, _]) = instance(lets, shape, &mut env).unwrap().unwrap()
        else {
            panic!("the grid's circles go through three points");
        };
        (a.abs() > 1e-9 * bx.hypot(by)).then(|| ([bx / a, by / a], 1.0 / a.abs()))
    };
    let near = |got: f64, want: f64, what: &str| {
        assert!(
            (got - want).abs() < 1e-9 * (1.0 + want.abs()),
            "{what}: {got} {want}"
        );
    };
    for k in 1..=8 {
        let sigma = k as f64 * std::f64::consts::TAU / 16.0;
        match circle("through_foci", k as f64) {
            Some(([x, y], r)) => {
                near(x, 0.0, "σ center");
                near(y, sigma.cos() / sigma.sin(), "σ center");
                near(r, 1.0 / sigma.sin().abs(), "σ radius");
                // Through both foci.
                near((1.0f64).hypot(y), r, "σ circle at a focus");
            }
            None => assert_eq!(k, 8, "only σ = π is a line"),
        }
    }
    for k in 1..=15 {
        let angle = k as f64 * std::f64::consts::PI / 16.0 - std::f64::consts::PI;
        let tau = (angle.cos() * 0.999999).atanh();
        match circle("around_foci", k as f64) {
            Some(([x, y], r)) => {
                near(x, 1.0 / tau.tanh(), "τ center");
                near(y, 0.0, "τ center");
                near(r, 1.0 / tau.sinh().abs(), "τ radius");
            }
            None => assert_eq!(k, 8, "only τ = 0 is a line"),
        }
    }
}

/// A figure keeps what a frame traced and worked out for its collections while nothing they read
/// changes. A frame must be what a figure that kept nothing would draw: at the same moment
/// again, after another moment, at another size, and after a param the hearts read has moved.
#[test]
fn what_a_figure_keeps_between_frames_changes_none_of_them() {
    use pencil_core::frame::{Inputs, prepare};
    let sheet = square_read("008-hearts/glow.style");
    let frame = |figure: &pencil_core::Figure, time: f64, shift: f64, width: u32| {
        let inputs = Inputs {
            time,
            params: vec![("shift".to_string(), shift)],
        };
        let p = prepare(figure, &inputs, width, width, 1.0).unwrap();
        (p.sides, p.traced, p.nearest, p.strokes, p.values)
    };
    let kept = hearts(&[&sheet]);
    for (time, shift, width) in [
        (2.4, 0.0, 320),
        (2.4, 0.0, 320),
        (7.0, 0.0, 320),
        (7.0, 0.0, 200),
        (7.0, 0.9, 200),
        (2.4, 0.0, 320),
    ] {
        let fresh = hearts(&[&sheet]);
        assert!(
            frame(&kept, time, shift, width) == frame(&fresh, time, shift, width),
            "time {time}, shift {shift}, width {width}"
        );
    }
    // And there is something to keep: the hearts are traced, and the grid has sides.
    let (sides, traced, ..) = frame(&kept, 2.4, 0.0, 320);
    assert!(!sides.is_empty() && traced.iter().filter(|t| !t.is_empty()).count() == 2);
}

/// The coordinate curves are the circles they should be. Constant τ has its center at coth τ and
/// radius |csch τ|, and constant σ has its center at i·cot σ and radius |csc σ|.
#[test]
fn hearts_coordinate_curves_are_circles() {
    let figure = hearts(&[]);
    let tau_of = |a: f64| ((a - std::f64::consts::PI).cos() * 0.999999).atanh();
    for theta in [0.4, 1.2, 2.945, 4.0, 5.5] {
        let tau: f64 = tau_of(theta);
        let (center, radius) = (1.0 / tau.tanh(), (1.0 / tau.sinh()).abs());
        let sigma: f64 = theta;
        let (rise, reach) = (sigma.cos() / sigma.sin(), (1.0 / sigma.sin()).abs());
        for i in 1..50 {
            let t = i as f64 / 50.0 * std::f64::consts::TAU;
            let [x, y] = hearts_curve(&figure, "level_tau", 0.0, theta, t);
            assert!(
                ((x - center).hypot(y) - radius).abs() < 1e-9 * (1.0 + radius),
                "τ circle at {theta}"
            );
            let [x, y] = hearts_curve(&figure, "level_sigma_a", 0.0, theta, t);
            assert!(
                (x.hypot(y - rise) - reach).abs() < 1e-9 * (1.0 + reach),
                "σ circle at {theta}"
            );
        }
    }
}

/// Everything drawn in the frame has to be on the curve. A coordinate circle goes through infinity
/// as it turns into a line and back, and a heart can too, and samples either side of a pole
/// mustn't be joined by a chord across the figure. The truth here is dense sampling, not the
/// sampler's own subdivision.
#[test]
fn hearts_draw_no_false_chords_at_a_pole() {
    use pencil_core::{
        eval::{frame_env, real},
        frame::{Inputs, view_for},
        ir::Form,
        stroke::sample_arc,
    };
    use std::collections::HashSet;
    use std::f64::consts::{FRAC_PI_2, PI};
    let figure = hearts(&[]);
    const CELL: f64 = 0.08;
    let cell = |x: f64, y: f64| ((x / CELL).floor() as i64, (y / CELL).floor() as i64);
    for (shift, theta) in [
        (0.0, FRAC_PI_2),
        (0.0, FRAC_PI_2 + 1e-7),
        (0.0, FRAC_PI_2 - 1e-7),
        (0.0, FRAC_PI_2 + 1e-4),
        (0.0, FRAC_PI_2 + 0.02),
        (0.0, 3.0 * FRAC_PI_2 + 1e-7),
        (0.123, FRAC_PI_2 + 1e-7),
        (0.123, FRAC_PI_2 - 3e-7),
        (0.123, FRAC_PI_2 + 2e-8),
        (FRAC_PI_2, 0.9),
        (1.57, 0.9),
        (FRAC_PI_2 + 3e-4, FRAC_PI_2),
        (3.0 * FRAC_PI_2, 2.0),
    ] {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("shift".to_string(), shift), ("theta".to_string(), theta)],
        };
        let env = frame_env(&figure, &inputs).unwrap();
        let view = view_for(&figure, &inputs, 900, 765).unwrap();
        let [x0, x1, y0, y1] = [view.x[0], view.x[1], view.y[0], view.y[1]];
        for id in [
            "level_tau",
            "level_sigma_a",
            "level_sigma_b",
            "heart_a",
            "heart_b",
        ] {
            let arc = figure
                .scene
                .marks
                .iter()
                .find_map(|m| match &m.form {
                    Form::Parametric(arc) if m.id == id => Some(arc),
                    _ => None,
                })
                .unwrap();
            let mut truth = HashSet::new();
            let mut dense = env.clone();
            for k in 0..=6000 {
                dense.set(&arc.var, k as f64 / 6000.0 * 2.0 * PI);
                let (Ok(x), Ok(y)) = (real(&arc.point[0], &dense), real(&arc.point[1], &dense))
                else {
                    continue;
                };
                if x.is_finite() && y.is_finite() {
                    truth.insert(cell(x, y));
                }
            }
            let near = |x: f64, y: f64| {
                let (cx, cy) = cell(x, y);
                (-2..=2).any(|a| (-2..=2).any(|b| truth.contains(&(cx + a, cy + b))))
            };
            let sampled = sample_arc(arc, &env, &view, 900, 765).unwrap();
            for piece in &sampled.pieces {
                for pair in piece.windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / 0.02)
                        .ceil()
                        .clamp(1.0, 2e5) as usize;
                    // Only the part inside the frame shows.
                    for k in 0..=steps {
                        let u = k as f64 / steps as f64;
                        let (x, y) = (a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u);
                        let inside = x > x0 && x < x1 && y > y0 && y < y1;
                        assert!(
                            !inside || near(x, y),
                            "shift {shift}, θ {theta}, `{id}`: a chord crosses the frame at ({x:.2}, {y:.2}), from {a:?} to {b:?}"
                        );
                    }
                }
            }
        }
    }
}

/// The other way round from the check above: everywhere a curve is in the frame, its stroke
/// covers it. Near a pole a curve runs out to points 1e17 pixels away and more, so a piece of it is
/// that long, and what's on the frame mustn't be lost to measuring along all of it. The truth is
/// dense sampling of each curve, and the coverage is the oracle's.
#[test]
fn a_curve_with_poles_is_drawn_wherever_it_is_on_the_frame() {
    use pencil_core::{
        frame::{Inputs, device, prepare},
        stroke::rasterize,
    };
    use std::f64::consts::PI;
    let (width, height) = (560u32, 320u32);
    let mut missing = Vec::new();
    // A sample on a pole, at π or at 0, is finite or infinite by rounding, and both must draw.
    for (range, from, to) in [
        ("0..2·π", 0.0, 2.0 * PI),
        ("-2·π..2·π", -2.0 * PI, 2.0 * PI),
        ("0.001..2·π", 0.001, 2.0 * PI),
    ] {
        let doc = format!(
            "viewport {{ x: 0 ± 7, y: -1..7 }}
             curve b = parametric (x): (x, 1/sin(x)^2) for x in {range}
             curve f = parametric (x): (x, 1/x) for x in -7..7"
        );
        let sheet = "style b { stroke: black; width: 2px }
                     style f { stroke: black; width: 2px }";
        let figure = build(&doc, &[sheet]).unwrap();
        let prepared = prepare(&figure, &Inputs::at(0.0), width, height, 1.0).unwrap();
        let y = |id: &str, x: f64| match id {
            "b" => 1.0 / x.sin().powi(2),
            _ => 1.0 / x,
        };
        for (layer, (id, lo, hi)) in [("b", from, to), ("f", -7.0, 7.0)].into_iter().enumerate() {
            let coverage = rasterize(&prepared.strokes[layer], width, height);
            let at = |px: i64, py: i64| coverage[(py * width as i64 + px) as usize];
            let (mut checked, mut first) = (0, None);
            for k in 0..=200_000 {
                let x = lo + (hi - lo) * k as f64 / 200_000.0;
                let (px, py) = device(x, y(id, x), &prepared.view, width, height);
                // Away from the frame's edges, where only part of the stroke is on it.
                if !(px > 3.0 && py > 3.0 && px < width as f64 - 3.0 && py < height as f64 - 3.0) {
                    continue;
                }
                let (cx, cy) = (px.floor() as i64, py.floor() as i64);
                let most = (-1..=1)
                    .flat_map(|i| (-1..=1).map(move |j| (cx + i, cy + j)))
                    .map(|(i, j)| at(i, j))
                    .fold(0.0, f64::max);
                if most <= 0.9 && first.is_none() {
                    first = Some(format!(
                        "{range}: `{id}` at x = {x:.4} is at pixel ({px:.1}, {py:.1}), which it covers {most:.3}"
                    ));
                }
                checked += 1;
            }
            assert!(checked > 10_000, "{range}: `{id}` is on the frame");
            missing.extend(first);
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

fn squaring() -> pencil_core::Figure {
    pencil_core::build(&square_read("009-squaring/squaring.pen"), &[]).unwrap()
}

#[test]
fn squaring_ir_matches_golden() {
    let actual = golden_text(&squaring().scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/009-squaring/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// A curve in the squaring map, at this n and p. `plain_across:0` is the one with s = 0.
fn squaring_point(figure: &pencil_core::Figure, id: &str, n: f64, p: f64, t: f64) -> [f64; 2] {
    use pencil_core::{
        eval::frame_env,
        eval::real,
        frame::Inputs,
        ir::{Form, Shape},
    };
    let (id, s) = match id.split_once(':') {
        Some((id, s)) => (id, s.parse::<f64>().unwrap()),
        None => (id, 0.0),
    };
    let inputs = Inputs {
        time: 0.0,
        params: vec![("n".to_string(), n), ("p".to_string(), p)],
    };
    let mut env = frame_env(figure, &inputs).unwrap();
    let arc = figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            Form::Parametric(arc) if m.id == id => Some(arc),
            Form::Many {
                shape: Shape::Curves(arc),
                ..
            } if m.id == id => Some(arc),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no `{id}`"));
    env.set("s", s);
    env.set(&arc.var, t);
    [
        real(&arc.point[0], &env).unwrap(),
        real(&arc.point[1], &env).unwrap(),
    ]
}

/// The circle through n and 1/n squares to the limaçon r(θ) = 2k(1 + k cos θ) / (1 − k²) about 1,
/// with k = tanh(ln n), written here from the site's `doyle.ts`, not from squaring anything.
#[test]
fn the_circle_of_n_squares_to_the_limacon() {
    let figure = squaring();
    for n in [1.5, 3.3, 5.0f64] {
        let k = n.ln().tanh();
        for i in 0..240 {
            let t = i as f64 / 240.0 * std::f64::consts::TAU;
            let [x, y] = squaring_point(&figure, "square_orbit", n, 1.5, t);
            let (dx, dy) = (x - 1.0, y);
            let theta = dy.atan2(dx);
            let r = 2.0 * k * (1.0 + k * theta.cos()) / (1.0 - k * k);
            assert!(
                (dx.hypot(dy) - r).abs() < 1e-9 * (1.0 + r),
                "n {n}, t {t}: {} from 1, the limaçon has {r}",
                dx.hypot(dy)
            );
        }
        // It reaches n² and 1/n².
        let far = squaring_point(&figure, "square_orbit", n, 1.5, 0.0);
        assert!((far[0] - n * n).abs() < 1e-9, "{far:?}");
        let near = squaring_point(&figure, "square_orbit", n, 1.5, std::f64::consts::PI);
        assert!((near[0] - 1.0 / (n * n)).abs() < 1e-9, "{near:?}");
    }
}

/// z^p is the plain figure at p = 1 and the square at p = 2, and conformal in between, so the grid's
/// lines still cross square.
#[test]
fn the_morph_runs_from_the_figure_to_its_square_and_keeps_right_angles() {
    let figure = squaring();
    let n = 3.3f64;
    for (plain, moving, square) in [
        ("plain_across:0", "moving_across:0", "square_across:0"),
        ("plain_up:2", "moving_up:2", "square_up:2"),
        ("orbit", "moving_orbit", "square_orbit"),
    ] {
        for t in [0.1, 0.5, 1.0] {
            let a = squaring_point(&figure, plain, n, 1.0, t);
            let b = squaring_point(&figure, moving, n, 1.0, t);
            assert!(
                (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12,
                "{plain} at p = 1"
            );
            let c = squaring_point(&figure, moving, n, 2.0, t);
            let d = squaring_point(&figure, square, n, 2.0, t);
            assert!(
                (c[0] - d[0]).abs() < 1e-9 && (c[1] - d[1]).abs() < 1e-9,
                "{moving} at p = 2"
            );
        }
    }
    // Where across(0) meets up(0): x0 on the real axis. Their images cross at 90° for every p.
    let x0 = n.ln().cosh();
    for p in [1.0, 1.3, 1.7, 2.0] {
        let h = 1e-5;
        let along = |id: &str, t: f64| {
            let (a, b) = (
                squaring_point(&figure, id, n, p, t - h),
                squaring_point(&figure, id, n, p, t + h),
            );
            [b[0] - a[0], b[1] - a[1]]
        };
        let v = along("moving_across:0", 0.0);
        let u = along("moving_up:0", x0);
        let cosine = (v[0] * u[0] + v[1] * u[1]) / (v[0].hypot(v[1]) * u[0].hypot(u[1]));
        assert!(cosine.abs() < 1e-6, "p {p}: {cosine}");
    }
}

fn mobius() -> pencil_core::Composition {
    let [theme, plain] = [
        square_read("theme.style"),
        square_read("010-mobius/plain.style"),
    ];
    pencil_core::compose(&square_read("010-mobius/mobius.pen"), &[&theme, &plain]).unwrap()
}

#[test]
fn mobius_ir_matches_golden() {
    let scenes: Vec<_> = mobius()
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/010-mobius/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn circumcircle() -> pencil_core::Figure {
    build(
        &square_read("011-circumcircle/circumcircle.pen"),
        &[&square_read("011-circumcircle/plain.style")],
    )
    .unwrap()
}

#[test]
fn circumcircle_ir_matches_golden() {
    let actual = golden_text(&circumcircle().scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/011-circumcircle/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The triangle turns over at about 0.59 s, and the circle goes through a line and comes back
/// from the other side, inside out. Its curvature changes sign, and nothing else notices.
#[test]
fn the_circumcircle_passes_through_a_line_without_a_flash() {
    use pencil_core::eval::{Frame, frame_env};
    use pencil_core::frame::Inputs;
    use pencil_core::ir::Expr;
    let figure = circumcircle();
    let curvature = |time: f64| {
        let env = frame_env(&figure, &Inputs::at(time)).unwrap();
        pencil_core::eval::real(&Expr::sym("around.a"), &env).unwrap()
    };
    let (mut before, mut after) = (0.5, 0.7);
    assert!(curvature(before) > 0.0 && curvature(after) < 0.0);
    for _ in 0..50 {
        let middle = (before + after) / 2.0;
        if curvature(middle) > 0.0 {
            before = middle;
        } else {
            after = middle;
        }
    }
    let (w, h) = (160, 100);
    let frame = |time| Frame::new(&figure, &Inputs::at(time), w, h).unwrap();
    let (near, far) = (frame(before - 1e-4), frame(after + 1e-4));
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let (a, b) = (near.shade(px, py).unwrap(), far.shade(px, py).unwrap());
            for channel in 0..3 {
                assert!(
                    (a[channel] - b[channel]).abs() < 0.02,
                    "{px}, {py}: {a:?} and {b:?}"
                );
            }
        }
    }
    // Which isn't how the disk behaves: it's on the other side now, so the same pixels would swap.
    let sheet = square_read("011-circumcircle/plain.style")
        .replace("::negative", "::inside")
        .replace("::positive", "::outside");
    let disk = build(&square_read("011-circumcircle/circumcircle.pen"), &[&sheet]).unwrap();
    let frame = |time| Frame::new(&disk, &Inputs::at(time), w, h).unwrap();
    let (near, far) = (frame(before - 1e-4), frame(after + 1e-4));
    let (a, b) = (near.shade(5.5, 5.5).unwrap(), far.shade(5.5, 5.5).unwrap());
    assert!((a[0] - b[0]).abs() > 0.05, "{a:?} and {b:?}");
}

#[test]
fn limacon_ir_matches_golden() {
    let figure = build(
        &square_read("012-limacon/limacon.pen"),
        &[&square_read("012-limacon/plain.style")],
    )
    .unwrap();
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/012-limacon/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn tube_sheets() -> [String; 2] {
    [
        square_read("theme.style"),
        square_read("013-tube/plain.style"),
    ]
}

#[test]
fn tube_ir_matches_golden() {
    let [theme, plain] = tube_sheets();
    let figure = build(&square_read("013-tube/tube.pen"), &[&theme, &plain]).unwrap();
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/013-tube/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// What the tube is for: a row that runs off the top of the strip comes back in at the bottom as
/// the row p along, which is the next row of its own arm, so rolled up they're one line.
#[test]
fn a_row_off_the_top_of_the_tube_comes_back_as_the_next_of_its_arm() {
    for p in 1..=3 {
        let doc = square_read("013-tube/tube.pen")
            + "\nlet out = row(0, last(0, height))
               let back = row(p, first(p, height))
               let other = row(1, first(1, height))
               let out_rolled = rolled(out)
               let back_rolled = rolled(back)";
        let figure = build(&doc, &[]).unwrap();
        // Fully rolled, and partly, which the seam hasn't closed yet.
        for roll in [1.0, 0.5] {
            let env = pencil_core::eval::frame_env(
                &figure,
                &pencil_core::frame::Inputs {
                    time: 0.0,
                    params: vec![("p".to_string(), p as f64), ("roll".to_string(), roll)],
                },
            )
            .unwrap();
            let get = |name: &str| env.get(name).unwrap();
            let tau = 2.0 * std::f64::consts::PI;
            // Row 0 leaves through the top, and row p comes in through the bottom, right below.
            assert!(
                (get("out.y") - tau).abs() < 1e-9,
                "p = {p}: out at {}",
                get("out.y")
            );
            assert!(
                get("back.y").abs() < 1e-9,
                "p = {p}: back at {}",
                get("back.y")
            );
            assert!((get("out.x") - get("back.x")).abs() < 1e-9, "p = {p}");
            // The row beside it is another arm's unless there's only one arm, and comes in elsewhere.
            if p > 1 {
                assert!((get("out.x") - get("other.x")).abs() > 0.1, "p = {p}");
            }
            let apart = ["x", "y", "z"]
                .map(|f| get(&format!("out_rolled.{f}")) - get(&format!("back_rolled.{f}")))
                .iter()
                .map(|d| d * d)
                .sum::<f64>()
                .sqrt();
            // The seam is closed once it's fully rolled: top and bottom are one line of the tube.
            match roll == 1.0 {
                true => assert!(apart < 1e-9, "p = {p}: {apart} apart when rolled"),
                false => assert!(apart > 0.1, "p = {p}: {apart} apart when half rolled"),
            }
        }
    }
}

/// The far side is `z < 0` however far it's rolled: the strip's middle faces the reader, and what
/// a turn carries to the back has gone behind the axis.
#[test]
fn the_tubes_far_side_is_behind_its_axis() {
    let doc = square_read("013-tube/tube.pen") + "\nlet middle = rolled(π·i)\nlet seam = rolled(0)";
    let figure = build(&doc, &[]).unwrap();
    let at = |roll: f64, turn: f64| {
        let env = pencil_core::eval::frame_env(
            &figure,
            &pencil_core::frame::Inputs {
                time: 0.0,
                params: vec![("roll".to_string(), roll), ("turn".to_string(), turn)],
            },
        )
        .unwrap();
        (env.get("middle.z").unwrap(), env.get("seam.z").unwrap())
    };
    // Not turned, the middle faces the reader at every stage, and nothing is behind until the
    // strip is rolled more than half way round.
    for roll in [0.01, 0.3, 0.5, 1.0] {
        let (middle, seam) = at(roll, 0.0);
        assert!((middle - 1.0 / roll).abs() < 1e-9, "roll = {roll}");
        assert_eq!(
            seam < -1e-9,
            roll > 0.5,
            "roll = {roll}: the seam is at z = {seam}"
        );
    }
    // Rolled and turned half way, they've changed places.
    let (middle, seam) = at(1.0, 180.0);
    assert!((middle + 1.0).abs() < 1e-9 && (seam - 1.0).abs() < 1e-9);
}

// Complex numbers here are worked out by hand, apart from anything the compiler does.
type Z = (f64, f64);
fn z_mul(a: Z, b: Z) -> Z {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn z_div(a: Z, b: Z) -> Z {
    let n = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / n, (a.1 * b.0 - a.0 * b.1) / n)
}
fn z_pow(w: Z, m: i32) -> Z {
    let mut out = (1.0, 0.0);
    for _ in 0..m.abs() {
        out = z_mul(out, w);
    }
    if m < 0 { z_div((1.0, 0.0), out) } else { out }
}
const COXETER_W: Z = (-1.7861513777574234, 2.272019649514069);
fn coxeter_k() -> f64 {
    (3.0 * 5f64.sqrt() / 2.0 - 2.5).sqrt()
}
fn z_abs(z: Z) -> f64 {
    z.0.hypot(z.1)
}
/// The map, directly.
fn z_map(map: [f64; 4], z: Z) -> Z {
    let [a, b, c, d] = map;
    z_div((a * z.0 - b, a * z.1), (c * z.0 + d, c * z.1))
}

/// A circle's center and radius, fitted through three points.
fn circle_through(p: Z, q: Z, r: Z) -> (Z, f64) {
    let d = 2.0 * (p.0 * (q.1 - r.1) + q.0 * (r.1 - p.1) + r.0 * (p.1 - q.1));
    let (pp, qq, rr) = (
        p.0 * p.0 + p.1 * p.1,
        q.0 * q.0 + q.1 * q.1,
        r.0 * r.0 + r.1 * r.1,
    );
    let c = (
        (pp * (q.1 - r.1) + qq * (r.1 - p.1) + rr * (p.1 - q.1)) / d,
        (pp * (r.0 - q.0) + qq * (p.0 - r.0) + rr * (q.0 - p.0)) / d,
    );
    (c, (p.0 - c.0).hypot(p.1 - c.1))
}

/// A circle from the image panel's collection, at this power and map.
fn mobius_rim(
    composition: &pencil_core::Composition,
    panel: usize,
    m: f64,
    map: [f64; 4],
) -> Option<(Z, f64)> {
    use pencil_core::{
        eval::frame_env,
        frame::Inputs,
        ir::Form,
        stroke::{Instance, instance},
    };
    let figure = &composition.panels[panel].figure;
    let inputs = Inputs {
        time: 3.5,
        params: ["a", "b", "c", "d"]
            .iter()
            .zip(map)
            .map(|(n, v)| (n.to_string(), v))
            .collect(),
    };
    let mut env = frame_env(figure, &inputs).unwrap();
    let (lets, shape) = figure
        .scene
        .marks
        .iter()
        .find_map(|mark| match &mark.form {
            Form::Many { lets, shape, .. } if mark.id == "rims" => Some((lets, shape)),
            _ => None,
        })
        .unwrap();
    env.set("m", m);
    let Instance::Cycle([a, bx, by, _]) = instance(lets, shape, &mut env).unwrap()? else {
        panic!("rims are circles through three points");
    };
    Some(((bx / a, by / a), 1.0 / a.abs()))
}

/// The sequence itself: every circle touches the ones one, two and three steps along, and no others.
#[test]
fn coxeters_circles_touch_their_neighbors() {
    let composition = mobius();
    // A map that does nothing shows the sequence itself.
    let map = [1.0, 0.0, 0.0, 1.0];
    for m in -4..=4 {
        let (center, r) = mobius_rim(&composition, 0, m as f64, map).unwrap();
        let z = z_pow(COXETER_W, m);
        assert!(
            (center.0 - z.0).abs() < 1e-9 * (1.0 + z_abs(z)),
            "power {m}: {center:?}, {z:?}"
        );
        assert!(
            (r - coxeter_k() * z_abs(z)).abs() < 1e-9 * (1.0 + r),
            "radius of power {m}"
        );
        for step in 1..=3 {
            let (other, s) = mobius_rim(&composition, 0, (m + step) as f64, map).unwrap();
            let gap = (center.0 - other.0).hypot(center.1 - other.1) - (r + s);
            assert!(
                gap.abs() < 1e-9 * (r + s),
                "{m} and {} are {gap} apart",
                m + step
            );
        }
        let (other, s) = mobius_rim(&composition, 0, (m + 4) as f64, map).unwrap();
        assert!(
            (center.0 - other.0).hypot(center.1 - other.1) > r + s + 1e-3,
            "{m} touches its fourth"
        );
    }
}

/// The closed form for an image circle, against three points of the circle sent through the map
/// directly, for maps with the pole inside a circle, outside them all, and nearly on one.
#[test]
fn a_mobius_map_sends_each_circle_to_the_circle_written_for_it() {
    let composition = mobius();
    let k = coxeter_k();
    for map in [
        [1.0, 1.0, 0.5, 2.0],
        [1.0, 1.0, 0.5, 0.8],
        [2.0, 3.0, 1.0, 1.5],
        [1.0, 0.0, 0.0, 1.0],
        [-1.0, 4.0, 2.0, -3.0],
        [3.0, 1.0, -0.25, 2.0],
    ] {
        for m in -6..=6 {
            let z = z_pow(COXETER_W, m);
            let r = k * z_abs(z);
            let on = |t: f64| z_map(map, (z.0 + r * t.cos(), z.1 + r * t.sin()));
            let (center, radius) = circle_through(on(0.3), on(2.2), on(4.4));
            let (got, size) = mobius_rim(&composition, 0, m as f64, map).unwrap();
            let scale = 1.0 + radius + z_abs(center);
            assert!(
                (got.0 - center.0).hypot(got.1 - center.1) < 1e-6 * scale,
                "map {map:?}, power {m}: center {got:?}, wanted {center:?}"
            );
            assert!(
                (size - radius).abs() < 1e-6 * scale,
                "map {map:?}, power {m}: radius {size}, wanted {radius}"
            );
        }
    }
}

/// So they all still touch, inside or out.
#[test]
fn circles_still_touch_after_a_mobius_map() {
    let composition = mobius();
    for map in [
        [1.0, 1.0, 0.5, 2.0],
        [1.0, 1.0, 0.5, 0.8],
        [2.0, 3.0, 1.0, 1.5],
    ] {
        for m in -5..=5 {
            let (p, r) = mobius_rim(&composition, 0, m as f64, map).unwrap();
            for step in 1..=3 {
                let (q, s) = mobius_rim(&composition, 0, (m + step) as f64, map).unwrap();
                let apart = (p.0 - q.0).hypot(p.1 - q.1);
                let off = (apart - (r + s)).abs().min((apart - (r - s).abs()).abs());
                assert!(
                    off < 1e-7 * (1.0 + r + s),
                    "map {map:?}: {m} and {} miss by {off}",
                    m + step
                );
            }
        }
    }
}

/// The pole exactly on a circle makes it a line, the pole at its center is an ordinary circle, and
/// a map with ad + bc = 0 squashes everything to a point. Nothing unusable reaches the GPU.
#[test]
fn a_pole_on_a_circle_draws_nothing_it_cant() {
    use pencil_core::{frame::Inputs, terms::Estimate};
    let composition = mobius();
    let k = coxeter_k();
    let finite = |map: [f64; 4]| {
        let inputs = Inputs {
            time: 3.5,
            params: ["a", "b", "c", "d"]
                .iter()
                .zip(map)
                .map(|(n, v)| (n.to_string(), v))
                .collect(),
        };
        let frames = composition
            .prepare(&inputs, 720, 590, 1.0, None, &Estimate)
            .unwrap();
        for frame in &frames {
            for (layer, floats) in frame.prepared.strokes.iter().enumerate() {
                assert!(
                    floats.iter().all(|v| v.is_finite()),
                    "map {map:?}, layer {layer}"
                );
            }
            assert!(
                frame.prepared.sides.iter().all(|v| v.is_finite()),
                "map {map:?}, sides"
            );
        }
    };
    // z = 1 has radius k, so these put −d/c on it, and at its center.
    finite([1.0, 1.0, 1.0, -(1.0 + k)]);
    finite([1.0, 1.0, 1.0, -(1.0 - k)]);
    finite([2.0, 1.0, 1.0, -1.0]);
    finite([1.0, -2.0, 1.0, 2.0]);
    finite([0.0, 0.0, 0.0, 0.0]);
    // (2z − 1) / (z − 1) = 2 + 1 / (z − 1), so the circle of radius k around 1 goes to the one of
    // radius 1/k around 2.
    let (center, r) = mobius_rim(&composition, 0, 0.0, [2.0, 1.0, 1.0, -1.0]).unwrap();
    assert!(
        (center.0 - 2.0).abs() < 1e-9 && center.1.abs() < 1e-9,
        "{center:?}"
    );
    assert!((r - 1.0 / k).abs() < 1e-9, "{r}");
}

/// What's drawn, not only what's worked out. Kris's values send two circles out to nearly lines, about
/// 26,000 px across, where any difference between the two axes' scales moves them by tens of pixels. So
/// this asks for a canvas that isn't the shape of the view, and holds every piece of every rim and
/// every disk to circles fitted through points sent through the map directly.
#[test]
fn nearly_straight_circles_are_drawn_where_they_are() {
    use pencil_core::{frame::Inputs, stroke::FLOATS_PER_SEGMENT, terms::Estimate};
    let composition = mobius();
    let map = [3.6, 4.24, -2.53, -0.97];
    let k = coxeter_k();
    let truth: Vec<(Z, f64)> = (-8..=8)
        .map(|m| {
            let z = z_pow(COXETER_W, m);
            let r = k * z_abs(z);
            let on = |t: f64| z_map(map, (z.0 + r * t.cos(), z.1 + r * t.sin()));
            circle_through(on(0.3), on(2.2), on(4.4))
        })
        .collect();
    assert!(
        truth.iter().filter(|(_, r)| *r > 500.0).count() == 2,
        "{truth:?}"
    );
    let inputs = Inputs {
        time: 3.5,
        params: ["a", "b", "c", "d"]
            .iter()
            .zip(map)
            .map(|(n, v)| (n.to_string(), v))
            .collect(),
    };
    let (w, h) = (900u32, 1400u32);
    let frames = composition
        .prepare(&inputs, w, h, 1.0, None, &Estimate)
        .unwrap();
    let prepared = &frames[0].prepared;
    let view = &prepared.view;
    let (sx, sy) = (
        w as f64 / (view.x[1] - view.x[0]),
        h as f64 / (view.y[1] - view.y[0]),
    );
    assert!(
        (sx / sy - 1.0).abs() < 1e-12,
        "the view is stretched: {sx} and {sy}"
    );
    let figure = &composition.panels[0].figure;
    let layer_of = |id: &str| {
        figure
            .scene
            .marks
            .iter()
            .zip(&figure.styles.marks)
            .take_while(|(mark, _)| mark.id != id)
            .filter(|(mark, style)| style.stroke_is_line(&mark.form))
            .count()
    };
    let world = |x: f64, y: f64| (view.x[0] + x / sx, view.y[1] - y / sy);
    let rims = &prepared.strokes[layer_of("rims")];
    assert!(
        rims.len() > 100 * FLOATS_PER_SEGMENT,
        "{} floats",
        rims.len()
    );
    for segment in rims.chunks(FLOATS_PER_SEGMENT) {
        for (x, y) in [(segment[0], segment[1]), (segment[2], segment[3])] {
            let (px, py) = world(x as f64, y as f64);
            // Off the frame, it doesn't show.
            if !(px > view.x[0] && px < view.x[1] && py > view.y[0] && py < view.y[1]) {
                continue;
            }
            let off = truth
                .iter()
                .map(|(c, r)| ((px - c.0).hypot(py - c.1) - r).abs() * sx)
                .fold(f64::INFINITY, f64::min);
            assert!(
                off < 0.25,
                "a rim is {off} px from every circle, at ({px}, {py})"
            );
        }
    }
    // The sides come from coefficients, in single precision, as the shader gets them. Each is
    // measured against its true circle at a point on the frame.
    let sided = figure.sided();
    let group = sided
        .iter()
        .find(|g| figure.scene.marks[g.mark].id == "rims")
        .unwrap();
    let count = prepared.values[group.slot] as usize;
    assert_eq!(count, truth.len());
    let (px, py) = (0.4 * view.x[1], 0.3 * view.y[1]);
    let rows = prepared.sides[group.base * 4..].chunks(group.stride * 4);
    for (row, (center, r)) in rows.take(count).zip(&truth) {
        let [a, bx, by, c] = [row[0], row[1], row[2], row[3]];
        let (x, y) = (px as f32, py as f32);
        let f = a * (x * x + y * y) - 2.0 * (bx * x + by * y) + c;
        let d = f / (1.0 + (1.0 + a * f).max(0.0).sqrt());
        let exact = (px - center.0).hypot(py - center.1) - r;
        assert!(
            (d.abs() as f64 - exact.abs()).abs() * sx < 0.5,
            "off by {} px, where its radius is {r}",
            (d.abs() as f64 - exact.abs()) * sx
        );
    }
}

/// A view keeps equal scales, whatever shape it's drawn at, by showing more and cropping nothing.
#[test]
fn an_explicit_view_never_stretches() {
    use pencil_core::frame::{Inputs, view_for};
    let doc = "viewport { x: -2..2, y: -1..1 }\ncurve c = circle(0, 1)";
    let figure = pencil_core::build(doc, &[]).unwrap();
    for (w, h) in [
        (400u32, 200u32),
        (400, 400),
        (800, 200),
        (300, 500),
        (1000, 501),
    ] {
        let view = view_for(&figure, &Inputs::at(0.0), w, h).unwrap();
        let (sx, sy) = (
            w as f64 / (view.x[1] - view.x[0]),
            h as f64 / (view.y[1] - view.y[0]),
        );
        assert!((sx / sy - 1.0).abs() < 1e-12, "{w}×{h}: {sx} and {sy}");
        // All of what was asked for is still there, and it's still centered.
        assert!(
            view.x[0] <= -2.0 && view.x[1] >= 2.0 && view.y[0] <= -1.0 && view.y[1] >= 1.0,
            "{view:?}"
        );
        assert!((view.x[0] + view.x[1]).abs() < 1e-12 && (view.y[0] + view.y[1]).abs() < 1e-12);
    }
    // Exactly the right shape, it's exactly what was written.
    let view = view_for(&figure, &Inputs::at(0.0), 400, 200).unwrap();
    assert_eq!((view.x, view.y), ([-2.0, 2.0], [-1.0, 1.0]));
}

/// The spiral itself runs through the pole when −d/c lands on it, where it crosses the negative real
/// axis. With the pole exactly there, and either side of it, what's drawn is still the curve.
#[test]
fn the_mapped_spiral_draws_no_false_chord_through_the_pole() {
    use pencil_core::{
        eval::{frame_env, real},
        frame::{Inputs, view_for},
        ir::Form,
        stroke::sample_arc,
    };
    use std::collections::HashSet;
    let composition = mobius();
    let figure = &composition.panels[0].figure;
    let arc = figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            Form::Parametric(arc) if m.id == "loxodrome" => Some(arc),
            _ => None,
        })
        .unwrap();
    // w^t is on the negative real axis where t·arg w is an odd multiple of π.
    let arg = COXETER_W.1.atan2(COXETER_W.0);
    let t0 = std::f64::consts::PI / arg;
    let pole = -z_abs(COXETER_W).powf(t0);
    const CELL: f64 = 0.1;
    let cell = |x: f64, y: f64| ((x / CELL).floor() as i64, (y / CELL).floor() as i64);
    for off in [0.0, -1e-9, 1e-7, 0.01] {
        let params = vec![
            ("a".to_string(), 1.0),
            ("b".to_string(), 1.0),
            ("c".to_string(), 1.0),
            ("d".to_string(), -(pole + off)),
        ];
        let inputs = Inputs { time: 3.5, params };
        let env = frame_env(figure, &inputs).unwrap();
        let view = view_for(figure, &inputs, 720, 1180).unwrap();
        let mut truth = HashSet::new();
        let mut dense = env.clone();
        for k in 0..=40_000 {
            dense.set(&arc.var, -8.0 + 16.0 * k as f64 / 40_000.0);
            if let (Ok(x), Ok(y)) = (real(&arc.point[0], &dense), real(&arc.point[1], &dense))
                && x.is_finite()
                && y.is_finite()
            {
                truth.insert(cell(x, y));
            }
        }
        let near = |x: f64, y: f64| {
            let (cx, cy) = cell(x, y);
            (-2..=2).any(|a| (-2..=2).any(|b| truth.contains(&(cx + a, cy + b))))
        };
        let sampled = sample_arc(arc, &env, &view, 720, 1180).unwrap();
        for piece in &sampled.pieces {
            for pair in piece.windows(2) {
                let [p, q] = [pair[0], pair[1]];
                let steps = ((q[0] - p[0]).hypot(q[1] - p[1]) / 0.03)
                    .ceil()
                    .clamp(1.0, 2e5) as usize;
                for i in 0..=steps {
                    let u = i as f64 / steps as f64;
                    let (x, y) = (p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u);
                    let inside = x > view.x[0] && x < view.x[1] && y > view.y[0] && y < view.y[1];
                    assert!(
                        !inside || near(x, y),
                        "off {off}: a chord crosses the frame at ({x:.2}, {y:.2}), from {p:?} to {q:?}"
                    );
                }
            }
        }
    }
}

/// The panels ask the same question, so a q or p change only answers it once.
#[test]
fn panels_with_the_same_systems_share_their_answers() {
    let composition = lattice();
    let first = &composition.panels[0].figure.solved;
    for panel in &composition.panels {
        assert!(
            std::sync::Arc::ptr_eq(first, &panel.figure.solved),
            "{}",
            panel.id
        );
    }
    // A panel with a system of its own keeps its own answers.
    let own = pencil_core::compose(
        "panel a { viewport { x: 0..1, y: 0..1 }
           solve (u) from 1: u² = 4
         }
         panel b { viewport { x: 0..1, y: 0..1 }
           solve (u) from 1: u² = 9
         }",
        &[],
    )
    .unwrap();
    assert!(!std::sync::Arc::ptr_eq(
        &own.panels[0].figure.solved,
        &own.panels[1].figure.solved
    ));
}

/// The way the post writes it: T(w) = 2πi·w / A, and i turns a thing 90°.
#[test]
fn the_figures_are_written_in_complex_numbers() {
    let lattice = square_read("007-lattice/lattice.pen");
    assert!(lattice.contains("fn to_turn(w) = 2·π·i·w / A"));
    assert!(lattice.contains("fn grid(a, b) = a + b·omega"));
    for gone in ["times_i", "fn over", "fn polar"] {
        assert!(!lattice.contains(gone), "`{gone}` is back");
    }
    let square = square_read("006-square/square.pen");
    assert!(square.contains("let BIZ = i·BZ"));
    assert!(square.contains("let Z = a + b·i"));
}

/// Where a panel's map sends a point: its dot.
fn dot_at(figure: &pencil_core::Figure, env: &pencil_core::eval::Env, id: &str) -> [f64; 2] {
    use pencil_core::{eval::real, ir::Form};
    let at = figure
        .scene
        .marks
        .iter()
        .find_map(|m| match &m.form {
            Form::Dot(at) if m.id == id => Some(at),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no dot `{id}`"));
    [real(&at[0], env).unwrap(), real(&at[1], env).unwrap()]
}

/// The period closes it: A lands on 2πi in log space, and on 1 in the spiral, where 0 lands too.
#[test]
fn the_period_closes_the_triangle() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = lattice();
    let log = &composition
        .panels
        .iter()
        .find(|p| p.id == "log")
        .unwrap()
        .figure;
    let env = frame_env(log, &Inputs::at(0.0)).unwrap();
    let end = dot_at(log, &env, "end_point");
    assert!(end[0].abs() < 1e-12);
    assert!((end[1] - std::f64::consts::TAU).abs() < 1e-12);
    let whole = &composition
        .panels
        .iter()
        .find(|p| p.id == "whole")
        .unwrap()
        .figure;
    let env = frame_env(whole, &Inputs::at(0.0)).unwrap();
    let (at_a, _) = spiral_circle(whole, &env, -2.0, 5.0);
    let (at_zero, _) = spiral_circle(whole, &env, 0.0, 0.0);
    assert!(
        (at_a[0] - 1.0).abs() < 1e-12 && at_a[1].abs() < 1e-12,
        "{at_a:?}"
    );
    assert_eq!(at_zero, [1.0, 0.0]);
}

/// A thing is declared once, in the lattice's own coordinates. Panels only choose a map.
#[test]
fn each_thing_in_the_lattice_is_declared_once() {
    let doc = square_read("007-lattice/lattice.pen");
    for declaration in [
        "curve minus_one =",
        "curve along_omega =",
        "curve up_to_a =",
        "curve down_to_a =",
        "dots steps_one =",
        "dots grid_points =",
        "circles spiral_circles =",
        "segment period_line =",
        "label count_one at",
        "label zero at",
        "label name_end at",
        "dot zero, end_point",
    ] {
        assert_eq!(
            doc.matches(declaration).count(),
            1,
            "`{declaration}` should be written once"
        );
    }
    // Each panel draws it through a map, so each is the map's image of the same curve.
    use pencil_core::{eval::frame_env, frame::Inputs, ir::Form};
    let composition = lattice();
    let point = |panel: usize, id: &str, t: f64| {
        let figure = &composition.panels[panel].figure;
        let mut env = frame_env(figure, &Inputs::at(0.0)).unwrap();
        let arc = figure
            .scene
            .marks
            .iter()
            .find_map(|m| match &m.form {
                Form::Parametric(arc) if m.id == id => Some(arc),
                _ => None,
            })
            .unwrap();
        env.set(&arc.var, t);
        [
            pencil_core::eval::real(&arc.point[0], &env).unwrap(),
            pencil_core::eval::real(&arc.point[1], &env).unwrap(),
        ]
    };
    // T(w) = 2πi·w / A, worked out here, for q = 7, p = 2, where A = −2 + 5ω.
    let omega = [-0.5, 3f64.sqrt() / 2.0];
    let a = [-2.0 + 5.0 * omega[0], 5.0 * omega[1]];
    let tau = std::f64::consts::TAU;
    let t_of = |w: [f64; 2]| {
        let norm = a[0] * a[0] + a[1] * a[1];
        let over = [
            (w[0] * a[0] + w[1] * a[1]) / norm,
            (w[1] * a[0] - w[0] * a[1]) / norm,
        ];
        [-over[1] * tau, over[0] * tau]
    };
    for t in [0.0, 1.5, 3.0, 7.0] {
        let flat = point(0, "minus_one", t);
        assert_eq!(flat, [-t, 0.0]);
        let log = point(1, "minus_one", t);
        let want = t_of(flat);
        assert!(
            (log[0] - want[0]).abs() < 1e-12 && (log[1] - want[1]).abs() < 1e-12,
            "{log:?} {want:?}"
        );
        // The whole and the close-up look at one image, and differ only in their views.
        assert_eq!(point(2, "minus_one", t), point(3, "minus_one", t));
    }
}

/// A count sits out of the triangle in every panel, because its direction is worked out once in
/// the lattice and carried through each map, which keeps sides.
#[test]
fn a_count_stays_on_the_same_side_of_its_edge_through_every_map() {
    use pencil_core::{eval::frame_env, eval::real, frame::Inputs, ir::Form};
    let composition = lattice();
    let edges = [
        ("count_one", "minus_one", 0.5),
        ("count_omega", "along_omega", 0.5),
        ("count_up", "up_to_a", 0.5),
        ("count_down", "down_to_a", 0.5),
    ];
    for (q, p) in [(7.0, 2.0), (12.0, 7.0), (5.0, 3.0), (9.0, 1.0)] {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("q".to_string(), q), ("p".to_string(), p)],
        };
        for (label, edge, _) in edges {
            let mut sides = Vec::new();
            for panel in &composition.panels {
                let figure = &panel.figure;
                let mut env = frame_env(figure, &inputs).unwrap();
                let marks = &figure.scene.marks;
                let Some(Form::Label { away, .. }) =
                    marks.iter().find(|m| m.id == label).map(|m| &m.form)
                else {
                    panic!("no {label} in {}", panel.id);
                };
                let away = away.as_ref().unwrap();
                let direction = [real(&away[0], &env).unwrap(), real(&away[1], &env).unwrap()];
                let arc = marks
                    .iter()
                    .find_map(|m| match &m.form {
                        Form::Parametric(arc) if m.id == edge => Some(arc),
                        _ => None,
                    })
                    .unwrap();
                let end = real(&arc.range[1], &env).unwrap();
                let mut at = |t: f64| {
                    env.set(&arc.var, t);
                    [
                        real(&arc.point[0], &env).unwrap(),
                        real(&arc.point[1], &env).unwrap(),
                    ]
                };
                let (before, after) = (at(end / 2.0 - 1e-5), at(end / 2.0 + 1e-5));
                let tangent = [after[0] - before[0], after[1] - before[1]];
                let cross = tangent[0] * direction[1] - tangent[1] * direction[0];
                sides.push((panel.id.clone(), cross.signum()));
            }
            assert!(
                sides.iter().all(|(_, s)| *s == sides[0].1),
                "q={q}, p={p}, {label}: {sides:?}"
            );
        }
    }
}

#[test]
fn panels_lay_out_in_a_grid_and_keep_their_own_views() {
    use pencil_core::frame::{Inputs, view_for};
    let composition = lattice();
    assert_eq!(composition.panels.len(), 4);
    assert_eq!(composition.size, [814.0, 826.0]);
    // Second column, second row.
    let rect = composition.rect_px(3, 814, 826);
    assert_eq!(rect, [414, 446, 400, 380]);
    let width = |id: &str| {
        let panel = composition.panels.iter().find(|p| p.id == id).unwrap();
        let view = view_for(&panel.figure, &Inputs::at(0.0), 400, 380).unwrap();
        view.x[1] - view.x[0]
    };
    // The close-up is much tighter than the whole spiral, which is why it's there.
    assert!(
        width("detail") < width("whole") / 4.0,
        "{} {}",
        width("detail"),
        width("whole")
    );
    assert_ne!(width("flat"), width("log"));
}

/// A rule that names a mark only has to find it in one panel, but it has to find it somewhere.
#[test]
fn a_style_for_one_panel_is_not_a_mistake_but_a_typo_is() {
    let doc = square_read("007-lattice/lattice.pen");
    let plain = square_read("007-lattice/plain.style");
    let theme = square_read("theme.style");
    assert!(pencil_core::compose(&doc, &[&theme, &plain]).is_ok());
    let err =
        pencil_core::compose(&doc, &[&theme, "style nothing_here { stroke: black }"]).unwrap_err();
    assert!(
        err.message.contains("no mark named `nothing_here`"),
        "{err}"
    );
}

/// The count follows a param, one layer per collection, whatever it comes to.
#[test]
fn the_lattice_count_follows_q() {
    use pencil_core::frame::Inputs;
    use pencil_core::stroke::FLOATS_PER_SEGMENT;
    let composition = lattice();
    let segments = |q: f64| {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("q".to_string(), q)],
        };
        let frames = composition
            .prepare(&inputs, 814, 826, 1.0, None, &pencil_core::terms::Estimate)
            .unwrap();
        frames[0].prepared.strokes[0].len() / FLOATS_PER_SEGMENT
    };
    assert!(
        segments(12.0) > segments(4.0),
        "{} {}",
        segments(12.0),
        segments(4.0)
    );
}

/// Kris's catch: exp sends 0 to 1, so the spiral's panels have to say so, and 0's label does,
/// since it says where the map draws it. The flat ones sign their step counts, and the spiral's
/// leave that to the arrowheads.
#[test]
fn each_panel_names_things_for_its_own_space() {
    use pencil_core::frame::Inputs;
    let composition = lattice();
    let frames = composition
        .prepare(
            &Inputs::at(0.0),
            814,
            826,
            1.0,
            None,
            &pencil_core::terms::Estimate,
        )
        .unwrap();
    let texts = |i: usize| -> Vec<String> {
        frames[i]
            .prepared
            .labels
            .iter()
            .map(|l| l.words())
            .collect()
    };
    let has = |i: usize, text: &str| texts(i).iter().any(|t| t == text);
    assert!(
        has(0, "0") && has(0, "A") && has(0, "−7") && has(0, "+5") && has(0, "+7") && has(0, "−2")
    );
    assert!(has(1, "0") && has(1, "2πi") && !has(1, "A"));
    // The whole spiral labels the long arcs, and the close-up the short ones.
    assert!(has(2, "1") && !has(2, "0"));
    assert_eq!(texts(2).iter().filter(|t| *t == "7").count(), 1);
    assert!(has(2, "2") && !has(2, "5"));
    assert!(has(3, "1") && !has(3, "0") && has(3, "5") && !has(3, "2"));
    assert!(has(3, "7"));
}

/// A thing is the same thing in every panel: one declaration, wherever its map sends it. Only what
/// it's called changes with the space. So 0 and A are two points until exp makes them one, at 1.
#[test]
fn the_same_points_are_in_every_panel() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = lattice();
    let point = |panel: &str, name: &str, q: f64, p: f64| {
        let figure = &composition
            .panels
            .iter()
            .find(|x| x.id == panel)
            .unwrap()
            .figure;
        let inputs = Inputs {
            time: 0.0,
            params: vec![("q".to_string(), q), ("p".to_string(), p)],
        };
        let env = frame_env(figure, &inputs).unwrap();
        dot_at(figure, &env, name)
    };
    for (q, p) in [(7.0, 2.0), (12.0, 7.0), (3.0, 0.0), (5.0, 5.0)] {
        // Apart in the flat views.
        assert_eq!(point("flat", "zero", q, p), [0.0, 0.0]);
        assert_eq!(point("log", "zero", q, p), [0.0, 0.0]);
        let end = point("log", "end_point", q, p);
        assert!(
            end[0].abs() < 1e-12 && (end[1] - std::f64::consts::TAU).abs() < 1e-12,
            "{end:?}"
        );
        // One point, 1, in both of the spiral's.
        for panel in ["whole", "detail"] {
            for name in ["zero", "end_point"] {
                let at = point(panel, name, q, p);
                assert!(
                    (at[0] - 1.0).abs() < 1e-12 && at[1].abs() < 1e-12,
                    "{panel} {name}: {at:?}"
                );
            }
        }
    }
    // The label on that one point keeps its identity across panels, and says where the map draws
    // it, with no text written for any panel.
    let frames = composition
        .prepare(
            &Inputs::at(0.0),
            814,
            826,
            1.0,
            None,
            &pencil_core::terms::Estimate,
        )
        .unwrap();
    let names: Vec<(&str, String)> = composition
        .panels
        .iter()
        .zip(&frames)
        .map(|(panel, frame)| {
            let label = frame
                .prepared
                .labels
                .iter()
                .find(|l| l.id == "zero")
                .unwrap();
            (panel.id.as_str(), label.words())
        })
        .collect();
    assert_eq!(
        names,
        [
            ("flat", "0".to_string()),
            ("log", "0".to_string()),
            ("whole", "1".to_string()),
            ("detail", "1".to_string())
        ]
    );
    // The spiral has no second name for the same point, so there's nothing to collide with it.
    for panel in composition
        .panels
        .iter()
        .filter(|p| p.id == "whole" || p.id == "detail")
    {
        assert!(!panel.figure.scene.marks.iter().any(|m| m.id == "name_end"));
    }
}

/// With nothing to step along, an edge has no count and no head, as at p = 0.
#[test]
fn an_edge_with_no_steps_draws_nothing() {
    use pencil_core::frame::Inputs;
    let composition = lattice();
    let inputs = Inputs {
        time: 0.0,
        params: vec![("p".to_string(), 0.0)],
    };
    let frames = composition
        .prepare(&inputs, 814, 826, 1.0, None, &pencil_core::terms::Estimate)
        .unwrap();
    assert!(
        !frames[0]
            .prepared
            .labels
            .iter()
            .any(|l| l.id == "count_down")
    );
}

/// The wrapped copies are the edges a turn up and a turn down: the same crossings as the spiral.
#[test]
fn log_space_wraps_by_one_turn() {
    use pencil_core::{eval::frame_env, frame::Inputs, ir::Form};
    let composition = lattice();
    let log = &composition.panels[1].figure;
    let ids: Vec<&str> = log.scene.marks.iter().map(|m| m.id.as_str()).collect();
    for id in [
        "up_minus_one",
        "down_minus_one",
        "minus_one",
        "up_steps_up",
        "down_steps_down",
    ] {
        assert!(ids.contains(&id), "{id} in {ids:?}");
    }
    let curve = |id: &str| {
        log.scene
            .marks
            .iter()
            .find_map(|m| match &m.form {
                Form::Parametric(arc) if m.id == id => Some(arc.clone()),
                _ => None,
            })
            .unwrap()
    };
    let mut env = frame_env(log, &Inputs::at(0.0)).unwrap();
    env.set("t", 3.0);
    let y = |id: &str| pencil_core::eval::real(&curve(id).point[1], &env).unwrap();
    let tau = std::f64::consts::TAU;
    assert!((y("up_minus_one") - y("minus_one") - tau).abs() < 1e-12);
    assert!((y("down_minus_one") - y("minus_one") + tau).abs() < 1e-12);
}

/// The fast evaluator has to agree with the real one to the bit, on every expression in the
/// corpus, at several states, including ones where things don't exist.
#[test]
fn the_fast_evaluator_agrees_with_the_real_one() {
    use pencil_core::eval::frame_env;
    use pencil_core::fast::agrees;
    use pencil_core::frame::Inputs;
    use pencil_core::ir::{Form, Part, Shape};
    let docs = [
        ("001-circle/circle.pen", ""),
        ("003-unroll/unroll.pen", ""),
        ("004-bounds/bounds.pen", ""),
        ("005-tangents/tangents.pen", "d"),
        ("006-square/square.pen", "step"),
        ("007-lattice/lattice.pen", "q"),
        ("008-hearts/hearts.pen", "shift"),
        ("009-squaring/squaring.pen", "n"),
        ("010-mobius/mobius.pen", "d"),
    ];
    let mut checked = 0;
    for (doc, param) in docs {
        let composition = pencil_core::compose(&square_read(doc), &[]).unwrap();
        for panel in &composition.panels {
            let figure = &panel.figure;
            for value in [0.5, 1.0, 3.0, 7.0, 12.0] {
                let inputs = Inputs {
                    time: value,
                    params: if param.is_empty() {
                        Vec::new()
                    } else {
                        vec![(param.to_string(), value)]
                    },
                };
                let mut env = frame_env(figure, &inputs).unwrap();
                let mut check = |e: &pencil_core::ir::Expr, env: &pencil_core::eval::Env| {
                    agrees(e, env).unwrap();
                    checked += 1;
                };
                for binding in &figure.scene.bindings {
                    check(&binding.expr, &env);
                }
                for system in &figure.scene.systems {
                    for e in system.equations.iter().chain(&system.jacobian) {
                        check(e, &env);
                    }
                }
                for mark in &figure.scene.marks {
                    match &mark.form {
                        Form::Parametric(arc) => {
                            for t in [0.0, 0.25, 1.0, 2.5] {
                                env.set(&arc.var, t);
                                check(&arc.point[0], &env);
                                check(&arc.point[1], &env);
                            }
                        }
                        Form::Region(parts) => {
                            for part in parts {
                                if let Part::Arc(arc) = part {
                                    env.set(&arc.var, 0.5);
                                    check(&arc.point[0], &env);
                                    check(&arc.point[1], &env);
                                }
                            }
                        }
                        Form::Many { vars, lets, shape } => {
                            for (i, j) in [(-2.0, 1.0), (0.0, 0.0), (3.0, 4.0)] {
                                for (k, (name, _)) in vars.iter().enumerate() {
                                    env.set(name, if k == 0 { i } else { j });
                                }
                                for (name, e) in lets {
                                    check(e, &env);
                                    if let Ok(v) = pencil_core::eval::real(e, &env) {
                                        env.set(name, v);
                                    }
                                }
                                match shape {
                                    Shape::Dots(at) => {
                                        check(&at[0], &env);
                                        check(&at[1], &env);
                                    }
                                    Shape::Circles { center, r } => {
                                        check(&center[0], &env);
                                        check(&center[1], &env);
                                        check(r, &env);
                                    }
                                    Shape::Curves(arc) => {
                                        let lo = pencil_core::eval::real(&arc.range[0], &env);
                                        if let Ok(lo) = lo {
                                            env.set(&arc.var, lo + 0.25);
                                            check(&arc.point[0], &env);
                                            check(&arc.point[1], &env);
                                        }
                                    }
                                    Shape::Cycles { a, b, c } => {
                                        check(a, &env);
                                        check(&b[0], &env);
                                        check(&b[1], &env);
                                        check(c, &env);
                                    }
                                    Shape::Fields {
                                        vars,
                                        field,
                                        grad,
                                        branches,
                                    } => {
                                        env.set(&vars[0], 0.75);
                                        env.set(&vars[1], -0.5);
                                        let own = [field, &grad[0], &grad[1]];
                                        let traced = branches
                                            .iter()
                                            .flat_map(|b| [&b.field, &b.grad[0], &b.grad[1]]);
                                        for e in own.into_iter().chain(traced) {
                                            check(e, &env);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(checked > 1000, "{checked}");
}

#[test]
fn every_form_and_hint_draws_the_same_circle() {
    use pencil_core::eval::Frame;
    use pencil_core::frame::Inputs;
    let implicit = "curve c = implicit (x, y): x^2 + y^2 = 1.3225";
    let sdf = "curve c = sdf (x, y): sqrt(x^2 + y^2) - 1.15";
    let parametric = "curve c = parametric (t): (1.15 * cos(t), 1.15 * sin(t)) for t in 0..2·π";
    let plain = "style c { stroke: black; width: 3px }";
    let line = "style c { stroke: black; width: 3px; draw: line }";
    let field = "style c { stroke: black; width: 3px; draw: field }";
    let cases = [
        ("implicit traced", implicit, plain),
        ("implicit by field", implicit, field),
        ("sdf by field", sdf, plain),
        ("sdf traced", sdf, line),
        ("parametric", parametric, plain),
    ];
    let render = |doc: &str, sheet: &str| {
        let figure = build(doc, &[sheet]).unwrap();
        Frame::new(&figure, &Inputs::at(0.0), 256, 256)
            .unwrap()
            .rgba()
            .unwrap()
    };
    let reference = render(sdf, plain);
    for (name, doc, sheet) in cases {
        let image = render(doc, sheet);
        let mut total = 0u64;
        let mut worst = 0u8;
        for (a, b) in image.iter().zip(&reference) {
            let d = a.abs_diff(*b);
            total += d as u64;
            worst = worst.max(d);
        }
        let mean = total as f64 / image.len() as f64;
        // Measured at 256px: tracing is the loosest, at a mean of 0.11 and at most 26/255
        // on edge pixels, because its fixed grid gives coarser chords than the others.
        assert!(mean < 0.15, "{name}: mean difference {mean}");
        assert!(worst < 32, "{name}: largest difference {worst}");
    }
}

/// Restyling changes the look, never the document's IR.
#[test]
fn unroll_restyles_without_touching_the_ir() {
    let doc = unroll_read("unroll.pen");
    let blog = build(&doc, &[&unroll_read("blog.style")]).unwrap();
    let night = build(&doc, &[&unroll_read("night.style")]).unwrap();
    assert_eq!(blog.scene, night.scene);
    assert_ne!(blog.styles, night.styles);
}

/// Both style files build, and neither changes the document's IR.
#[test]
fn restyling_leaves_the_ir_alone() {
    let doc = read("circle.pen");
    let plain = build(&doc, &[&read("circle.style")]).unwrap();
    let bands = build(&doc, &[&read("bands.style")]).unwrap();
    assert_eq!(plain.scene, bands.scene);
    assert_ne!(plain.styles, bands.styles);
}

fn scaled_copy() -> pencil_core::Figure {
    build(
        &square_read("014-scaled-copy/scaled-copy.pen"),
        &[
            &square_read("theme.style"),
            &square_read("014-scaled-copy/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn scaled_copy_ir_matches_golden() {
    let actual = golden_text(&scaled_copy().scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/014-scaled-copy/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// A mark of a figure, by its id.
fn mark_form<'a>(figure: &'a pencil_core::Figure, id: &str) -> &'a pencil_core::ir::Form {
    &figure
        .scene
        .marks
        .iter()
        .find(|m| m.id == id)
        .unwrap_or_else(|| panic!("no `{id}`"))
        .form
}

/// One instance of a collection, with its variables set as given.
fn instance_of(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
    vars: &[(&str, f64)],
) -> (
    pencil_core::eval::Env,
    Option<pencil_core::stroke::Instance>,
) {
    use pencil_core::ir::Form;
    let Form::Many { lets, shape, .. } = mark_form(figure, id) else {
        panic!("`{id}` isn't a collection");
    };
    let mut local = env.clone();
    for (name, value) in vars {
        local.set(name, *value);
    }
    let made = pencil_core::stroke::instance(lets, shape, &mut local).unwrap();
    (local, made)
}

/// A point along a curve, or along one curve of a collection whose variables are set in `env`.
fn arc_point(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
    t: f64,
) -> [f64; 2] {
    use pencil_core::{
        eval::real,
        ir::{Form, Shape},
    };
    let arc = match mark_form(figure, id) {
        Form::Parametric(arc) => arc,
        Form::Many {
            shape: Shape::Curves(arc),
            ..
        } => arc,
        _ => panic!("`{id}` isn't a curve"),
    };
    let mut env = env.clone();
    env.set(&arc.var, t);
    [
        real(&arc.point[0], &env).unwrap(),
        real(&arc.point[1], &env).unwrap(),
    ]
}

fn near(a: [f64; 2], b: [f64; 2], tolerance: f64) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < tolerance
}

/// zᵗ for the spiral's z = R·e^{iθ}, from R = 1.45 and θ = 40°, written here and not read from the
/// figure.
fn scaled_copy_power(t: f64) -> [f64; 2] {
    let (r, theta) = (1.45f64, 40f64.to_radians());
    let (m, a) = (r.powf(t), t * theta);
    [m * a.cos(), m * a.sin()]
}

fn complex_mul(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// The copy is circle 0, about 1 with radius K, and its tick from 1 to 1 + Ki, multiplied by zˢ:
/// grown by |z|ˢ and turned by s·arg z. Its circle is checked through its own field, as drawn.
#[test]
fn the_copy_is_circle_zero_scaled_and_turned() {
    use pencil_core::{eval::frame_env, eval::real, frame::Inputs, ir::Form};
    let figure = scaled_copy();
    let k = {
        let z = scaled_copy_power(1.0);
        (z[0] - 1.0).hypot(z[1]) / (1.45 + 1.0)
    };
    let Form::Field { vars, field, .. } = mark_form(&figure, "copy") else {
        panic!("the copy is a circle");
    };
    let Form::Polyline { points, .. } = mark_form(&figure, "copy_tick") else {
        panic!("the tick is a segment");
    };
    for s in [0.0, 0.2, 0.5, 0.83, 1.0] {
        let inputs = Inputs {
            time: 1.8,
            params: vec![("s".to_string(), s)],
        };
        let env = frame_env(&figure, &inputs).unwrap();
        let scale = scaled_copy_power(s);
        let field_at = |p: [f64; 2]| {
            let mut env = env.clone();
            env.set(&vars[0], p[0]);
            env.set(&vars[1], p[1]);
            real(field, &env).unwrap()
        };
        // Every point of circle 0, carried by zˢ, is on the copy, and its center is the image of 1.
        for j in 0..24 {
            let a = j as f64 / 24.0 * std::f64::consts::TAU;
            let on_zero = [1.0 + k * a.cos(), k * a.sin()];
            let image = complex_mul(scale, on_zero);
            assert!(field_at(image).abs() < 1e-9, "s = {s}: {}", field_at(image));
        }
        let radius = k * 1.45f64.powf(s);
        assert!(
            (field_at(scale) + radius).abs() < 1e-9,
            "s = {s}: the center is {} in",
            field_at(scale)
        );
        let ends: Vec<[f64; 2]> = points
            .iter()
            .map(|p| [real(&p[0], &env).unwrap(), real(&p[1], &env).unwrap()])
            .collect();
        assert!(
            near(ends[0], complex_mul(scale, [1.0, 0.0]), 1e-12),
            "s = {s}"
        );
        assert!(
            near(ends[1], complex_mul(scale, [1.0, k]), 1e-12),
            "s = {s}"
        );
    }
}

/// The spiral's circles are the same circle 0 carried by zⁿ, they touch their neighbors, and the copy
/// starts on circle 0 and lands on circle 1.
#[test]
fn the_spirals_circles_touch_and_the_copy_lands_on_the_next() {
    use pencil_core::{eval::frame_env, frame::Inputs, stroke::Instance};
    let figure = scaled_copy();
    let k = {
        let z = scaled_copy_power(1.0);
        (z[0] - 1.0).hypot(z[1]) / (1.45 + 1.0)
    };
    let env = frame_env(&figure, &Inputs::at(1.8)).unwrap();
    let circle = |n: f64| match instance_of(&figure, &env, "arm", &[("n", n)]).1 {
        Some(Instance::Circle(c, r)) => (c, r),
        other => panic!("circle {n} is {other:?}"),
    };
    for n in -6..=1 {
        let n = n as f64;
        let (c, r) = circle(n);
        let scale = scaled_copy_power(n);
        assert!(near(c, scale, 1e-12), "circle {n} at {c:?}");
        assert!(
            (r - k * 1.45f64.powf(n)).abs() < 1e-12,
            "circle {n} has radius {r}"
        );
        // Its tick is circle 0's, carried the same way.
        let (local, _) = instance_of(&figure, &env, "ticks", &[("n", n)]);
        assert!(near(arc_point(&figure, &local, "ticks", 0.0), scale, 1e-12));
        assert!(near(
            arc_point(&figure, &local, "ticks", 1.0),
            complex_mul(scale, [1.0, k]),
            1e-12
        ));
        if n < 1.0 {
            let (d, q) = circle(n + 1.0);
            let gap = (c[0] - d[0]).hypot(c[1] - d[1]) - (r + q);
            assert!(
                gap.abs() < 1e-12,
                "circles {n} and {} are {gap} apart",
                n + 1.0
            );
        }
    }
    // Time eases s from 0 to 1 while the copy glides, and the copy is circle 0, then circle 1.
    for (time, s) in [(0.3, 0.0), (0.9, 0.0), (1.8, 0.5), (2.7, 1.0), (3.8, 1.0)] {
        let env = frame_env(&figure, &Inputs::at(time)).unwrap();
        assert!(
            (env.get("s").unwrap() - s).abs() < 1e-12,
            "at {time}, s = {}",
            env.get("s").unwrap()
        );
        let trail_end = arc_point(&figure, &env, "trail", s);
        assert!(near(trail_end, scaled_copy_power(s), 1e-12), "at {time}");
    }
}

fn log_nearest() -> pencil_core::Figure {
    build(
        &square_read("015-log-nearest/log-nearest.pen"),
        &[
            &square_read("theme.style"),
            &square_read("015-log-nearest/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn log_nearest_ir_matches_golden() {
    let actual = golden_text(&log_nearest().scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/015-log-nearest/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn dots_instance(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
    n: f64,
) -> [f64; 2] {
    match instance_of(figure, env, id, &[("n", n)]).1 {
        Some(pencil_core::stroke::Instance::Dot(p)) => p,
        other => panic!("`{id}` {n} is {other:?}"),
    }
}

/// Which of 0, 1, 2 is nearest by this distance, worked out by trying each.
fn argmin_of(distance: impl Fn(f64) -> f64) -> f64 {
    [0.0, 1.0, 2.0]
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap()
}

/// Each line's marked dot is the nearest by that line's own distance, |eⁿ − x| on the line and
/// |n − ln x| after log, found here by trying all three. The log line puts ln x in the scale its
/// dots are on, and the shading on both lines is exactly where the two choices differ.
#[test]
fn each_line_marks_its_own_nearest_and_the_shading_is_where_they_differ() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let figure = log_nearest();
    let mut disagreed = 0;
    let steps = 4000;
    for j in 0..=steps {
        let x = 0.72 + (7.9 - 0.72) * j as f64 / steps as f64;
        let inputs = Inputs {
            time: 0.0,
            params: vec![("x".to_string(), x)],
        };
        let env = frame_env(&figure, &inputs).unwrap();
        let on_line = argmin_of(|n| (n.exp() - x).abs());
        let on_log = argmin_of(|n| (n - x.ln()).abs());
        let line_dot = dots_instance(&figure, &env, "line_dots", on_line);
        let log_dot = dots_instance(&figure, &env, "log_dots", on_log);
        assert!((line_dot[0] - on_line.exp()).abs() < 1e-12, "x = {x}");
        assert!(
            near(dot_at(&figure, &env, "nearest_on_line"), line_dot, 1e-12),
            "x = {x}: on the line"
        );
        assert!(
            near(dot_at(&figure, &env, "nearest_on_log"), log_dot, 1e-12),
            "x = {x}: after log"
        );

        // ln x on the log line, in the scale where its dots are at 0, 1 and 2.
        let [zero, one] = [0.0, 1.0].map(|n| dots_instance(&figure, &env, "log_dots", n));
        let at = |u: f64| {
            [
                zero[0] + (one[0] - zero[0]) * u,
                zero[1] + (one[1] - zero[1]) * u,
            ]
        };
        assert!(
            near(dot_at(&figure, &env, "X_log"), at(x.ln()), 1e-12),
            "x = {x}"
        );
        assert!(
            near(dot_at(&figure, &env, "X"), [x, line_dot[1]], 1e-12),
            "x = {x}"
        );

        let differ = on_line != on_log;
        assert_eq!(
            env.get("disagree").unwrap(),
            if differ { 1.0 } else { 0.0 },
            "x = {x}"
        );
        let shaded = |id: &str, place: f64| {
            (0..=1).any(|n| {
                let (local, _) = instance_of(&figure, &env, id, &[("n", n as f64)]);
                let [a, b] = [0.0, 1.0].map(|t| arc_point(&figure, &local, id, t)[0]);
                a.min(b) <= place && place <= a.max(b)
            })
        };
        assert_eq!(
            shaded("disagree_line", x),
            differ,
            "x = {x}: shaded on the line"
        );
        assert_eq!(
            shaded("disagree_log", at(x.ln())[0]),
            differ,
            "x = {x}: shaded after log"
        );
        disagreed += differ as usize;
    }
    // Both stretches are crossed: from e^½ to (1 + e)/2, and from e^{3/2} to (e + e²)/2.
    assert!(disagreed > 300, "{disagreed}");
}

fn unwrap_figure() -> pencil_core::Figure {
    build(
        &square_read("016-unwrap/unwrap.pen"),
        &[
            &square_read("theme.style"),
            &square_read("016-unwrap/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn unwrap_ir_matches_golden() {
    let actual = golden_text(&unwrap_figure().scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/016-unwrap/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The (a, b) a collection draws this frame, from its own ranges, the second read with the first set.
fn drawn_pairs(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
) -> Vec<(i64, i64)> {
    use pencil_core::{eval::real, ir::Form};
    let Form::Many { vars, .. } = mark_form(figure, id) else {
        panic!("`{id}` isn't a collection");
    };
    // A collection with a `±` has its two signs as a last variable, and each pair is drawn
    // once for each.
    let names: Vec<&str> = vars.iter().map(|v| v.0.as_str()).collect();
    assert!(
        names == ["a", "b"] || names == ["a", "b", "self.sign.index"],
        "{names:?}"
    );
    let mut env = env.clone();
    let mut out = Vec::new();
    let [a0, a1] = [&vars[0].1[0], &vars[0].1[1]].map(|e| real(e, &env).unwrap());
    let mut a = a0;
    while a <= a1 {
        env.set("a", a);
        let [b0, b1] = [&vars[1].1[0], &vars[1].1[1]].map(|e| real(e, &env).unwrap());
        let mut b = b0;
        while b <= b1 {
            assert_eq!(b.fract(), 0.0, "b starts at {b0}");
            out.push((a as i64, b as i64));
            b += 1.0;
        }
        a += 1.0;
    }
    out
}

/// The spiral's log space, worked out here from p = 4, q = 12 and the skew the figure solved for:
/// u = S(T(w)) for w = a + bω, and the turn Im T(w) that says which copy of a period it is.
struct LogSpace {
    mu: f64,
    nu: f64,
}

impl LogSpace {
    const P: f64 = 4.0;
    const Q: f64 = 12.0;
    fn grid(a: f64, b: f64) -> [f64; 2] {
        [a - b / 2.0, b * 3f64.sqrt() / 2.0]
    }
    fn turn(&self, a: f64, b: f64) -> [f64; 2] {
        // 2πi·w / A
        let w = Self::grid(a, b);
        let big = Self::grid(-Self::P, Self::Q - Self::P);
        let d = big[0] * big[0] + big[1] * big[1];
        let ratio = [
            (w[0] * big[0] + w[1] * big[1]) / d,
            (w[1] * big[0] - w[0] * big[1]) / d,
        ];
        let tau = std::f64::consts::TAU;
        [-tau * ratio[1], tau * ratio[0]]
    }
    fn log(&self, a: f64, b: f64) -> [f64; 2] {
        // ν·Re(v) / (1 − iμ) + i·Im(v)
        let v = self.turn(a, b);
        let s = self.nu * v[0] / (1.0 + self.mu * self.mu);
        [s, s * self.mu + v[1]]
    }
}

/// The strip holds exactly one circle of each period, the one in the turn from −π to π, and every
/// circle of the window has its copy there. Checked against every lattice point in a box much
/// bigger than the window, with the window and turn worked out here.
#[test]
fn the_strip_holds_exactly_one_circle_per_period() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let figure = unwrap_figure();
    let (alpha, beta) = (-LogSpace::P as i64, (LogSpace::Q - LogSpace::P) as i64);
    for t in [0.0, 0.5, 1.0] {
        let inputs = Inputs {
            time: 0.0,
            params: vec![("t".to_string(), t)],
        };
        let env = frame_env(&figure, &inputs).unwrap();
        let space = LogSpace {
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        };
        let in_window = |a: i64, b: i64| {
            let re = space.log(a as f64, b as f64)[0];
            (-2.4..=1.15).contains(&re)
        };
        let drawn = drawn_pairs(&figure, &env, "strip");
        let set: std::collections::HashSet<_> = drawn.iter().copied().collect();
        assert_eq!(set.len(), drawn.len(), "t = {t}: a circle drawn twice");
        for &(a, b) in &drawn {
            assert!(in_window(a, b), "t = {t}: ({a}, {b}) is outside the window");
            let turn = space.turn(a as f64, b as f64)[1];
            assert!(
                (-std::f64::consts::PI - 1e-9..std::f64::consts::PI - 1e-9).contains(&turn),
                "t = {t}: ({a}, {b}) is at turn {turn}"
            );
        }
        // Every point of the window, a period at a time, has exactly one copy drawn.
        let mut seen = 0;
        for a in -80..=80 {
            for b in -80..=80 {
                if !in_window(a, b) {
                    continue;
                }
                let copies = (-20..=20)
                    .filter(|j| set.contains(&(a + j * alpha, b + j * beta)))
                    .count();
                assert_eq!(copies, 1, "t = {t}: ({a}, {b}) has {copies} copies drawn");
                seen += 1;
            }
        }
        assert!(
            seen > 1000 && drawn.len() > 50,
            "{seen} points, {} circles",
            drawn.len()
        );
        // The copies a turn away are the same circles, one for each sign.
        assert_eq!(drawn_pairs(&figure, &env, "copies"), drawn);
    }
}

/// fₜ runs from the flat strip, u + 1, to the spiral, eᵘ, and keeps 1 fixed. A circle's radius is
/// k·|fₜ′(u)| = k·e^{t·Re u}: k when flat, and the spiral's k|z| wrapped, where its circles touch
/// their six neighbors, as a Doyle spiral's do.
#[test]
fn the_morph_runs_from_the_flat_strip_to_the_spiral() {
    use pencil_core::{eval::frame_env, frame::Inputs, stroke::Instance};
    let figure = unwrap_figure();
    let at = |t: f64| {
        frame_env(
            &figure,
            &Inputs {
                time: 0.0,
                params: vec![("t".to_string(), t)],
            },
        )
        .unwrap()
    };
    let signed =
        |env: &pencil_core::eval::Env, id: &str, a: i64, b: i64, branch: f64| match instance_of(
            &figure,
            env,
            id,
            &[
                ("a", a as f64),
                ("b", b as f64),
                ("self.sign.index", branch),
            ],
        )
        .1
        {
            Some(Instance::Circle(c, r)) => (c, r),
            other => panic!("({a}, {b}) is {other:?}"),
        };
    let circle =
        |env: &pencil_core::eval::Env, id: &str, a: i64, b: i64| signed(env, id, a, b, 0.0);
    let cexp = |u: [f64; 2]| [u[0].exp() * u[1].cos(), u[0].exp() * u[1].sin()];
    for t in [0.0, 0.3, 0.55, 1.0] {
        let env = at(t);
        let k = env.get("k").unwrap();
        let space = LogSpace {
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        };
        let pairs = drawn_pairs(&figure, &env, "strip");
        for &(a, b) in &pairs {
            let u = space.log(a as f64, b as f64);
            let (c, r) = circle(&env, "strip", a, b);
            match t {
                // The limit, u + 1 and k. The figure bends by a ten-thousandth there, which is off
                // the limit by its second-order term, about bend·|u|²/2, and this allows twice that.
                0.0 => {
                    let off = 1e-4 * (u[0] * u[0] + u[1] * u[1]) + 1e-12;
                    assert!(near(c, [u[0] + 1.0, u[1]], off), "({a}, {b}) flat at {c:?}");
                    assert!(
                        (r - k).abs() < 1e-4 * u[0].abs() * 2.0 * k + 1e-12,
                        "({a}, {b}) flat has radius {r}"
                    );
                }
                // eᵘ and k|eᵘ| exactly.
                1.0 => {
                    let z = cexp(u);
                    assert!(
                        near(c, z, 1e-12 * (1.0 + z[0].hypot(z[1]))),
                        "({a}, {b}) at {c:?}"
                    );
                    assert!((r - k * z[0].hypot(z[1])).abs() < 1e-12, "({a}, {b})");
                }
                // In between, (e^{tu} − 1)/t + 1, and a radius scaled as the map scales there.
                _ => {
                    let e = cexp([t * u[0], t * u[1]]);
                    let f = [(e[0] - 1.0) / t + 1.0, e[1] / t];
                    assert!(
                        near(c, f, 1e-12 * (1.0 + f[0].hypot(f[1]))),
                        "t = {t}: ({a}, {b})"
                    );
                    assert!(
                        (r - k * e[0].hypot(e[1])).abs() < 1e-12,
                        "t = {t}: ({a}, {b})"
                    );
                }
            }
            // A turn above and below: the same u, a whole turn up or down.
            if t == 0.0 {
                let tau = std::f64::consts::TAU;
                // The + branch first, a turn above.
                for (branch, shift) in [(0.0, tau), (1.0, -tau)] {
                    let (copy, _) = signed(&env, "copies", a, b, branch);
                    let v = [u[0], u[1] + shift];
                    let off = 1e-4 * (v[0] * v[0] + v[1] * v[1]);
                    assert!(
                        near(copy, [v[0] + 1.0, v[1]], off),
                        "copy {branch} ({a}, {b}) at {copy:?}"
                    );
                }
            }
        }
        // 1 never moves.
        let (one, r) = circle(&env, "strip", 0, 0);
        assert!(
            near(one, [1.0, 0.0], 1e-12) && (r - k).abs() < 1e-12,
            "t = {t}: {one:?}"
        );
    }
    // Wrapped, each circle touches its six neighbors, and the rows run through the circles' centers.
    let env = at(1.0);
    for &(a, b) in &drawn_pairs(&figure, &env, "strip") {
        let (c, r) = circle(&env, "strip", a, b);
        for (da, db) in [(1, 0), (0, 1), (1, 1), (-1, 0), (0, -1), (-1, -1)] {
            let (d, s) = circle(&env, "strip", a + da, b + db);
            let gap = (c[0] - d[0]).hypot(c[1] - d[1]) - (r + s);
            assert!(
                gap.abs() < 1e-9 * (r + s),
                "({a}, {b}) to ({da}, {db}): {gap}"
            );
        }
    }
    for (row, (a, b)) in [("row_one", (1.0, 0.0)), ("row_omega", (0.0, 1.0))] {
        let space = LogSpace {
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        };
        for n in -3..=2 {
            let n = n as f64;
            let z = cexp(space.log(a * n, b * n));
            assert!(
                near(arc_point(&figure, &env, row, n), z, 1e-9),
                "{row} at {n}"
            );
        }
    }
    // Flat, a row is folded into the turn, which keeps its height between −π and π.
    let flat = at(0.0);
    let pi = std::f64::consts::PI;
    for j in -200..=200 {
        let s = j as f64 / 20.0;
        for row in ["row_one", "row_omega"] {
            let y = arc_point(&figure, &flat, row, s)[1];
            assert!(
                (-pi - 1e-3..pi + 1e-3).contains(&y),
                "{row} at {s} is at height {y}"
            );
        }
    }
}

/// The hearts' light is measured to each heart as it is traced, which goes through both foci,
/// where the curve turns back on itself in a cusp. A level set traced on a grid loses a cusp some
/// pixels short, by an amount that changes with the frame's size, so this holds at many.
#[test]
fn the_hearts_light_reaches_both_foci_at_every_size() {
    use pencil_core::frame::{Inputs, prepare};
    let sheet = square_read("008-hearts/glow.style");
    let figure = hearts(&[&sheet]);
    for width in [
        343u32, 686, 880, 1000, 1040, 1100, 1158, 1200, 1280, 1500, 1633, 2080,
    ] {
        let inputs = Inputs {
            time: 5.0,
            params: Vec::new(),
        };
        let p = prepare(&figure, &inputs, width, width, 1.0).unwrap();
        let w = f64::from(width);
        let lit: Vec<_> = p.traced.iter().filter(|t| !t.is_empty()).collect();
        assert_eq!(lit.len(), 2, "both hearts are measured");
        for segments in lit {
            for focus in [-1.0f64, 1.0] {
                let (fx, fy) = ((focus + 2.0) / 4.0 * w, w / 2.0);
                let near = segments
                    .iter()
                    .flat_map(|s| [(s[0], s[1]), (s[2], s[3])])
                    .map(|(x, y)| (f64::from(x) - fx).hypot(f64::from(y) - fy))
                    .fold(f64::INFINITY, f64::min);
                assert!(near < 1.0, "{near} px short of {focus} at {width} px");
            }
        }
    }
}

/// A Doyle spiral's map for any (p, q), worked out here from the skew the figure solved for: grid
/// points a + bω, their logs u = S(T(w)), and centers eᵘ.
struct Doyle {
    p: f64,
    q: f64,
    mu: f64,
    nu: f64,
}

type C = [f64; 2];

fn c_mul(a: C, b: C) -> C {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

fn c_exp(u: C) -> C {
    [u[0].exp() * u[1].cos(), u[0].exp() * u[1].sin()]
}

impl Doyle {
    fn from(env: &pencil_core::eval::Env) -> Self {
        Doyle {
            p: env.get("p").unwrap(),
            q: env.get("q").unwrap(),
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        }
    }
    fn grid(a: f64, b: f64) -> C {
        [a - b / 2.0, b * 3f64.sqrt() / 2.0]
    }
    /// α and β of A = α + βω.
    fn period(&self) -> (i64, i64) {
        (-self.p as i64, (self.q - self.p) as i64)
    }
    /// u = S(T(w)), with T(w) = 2πi·w / A and S(x + iy) = νx / (1 − iμ) + iy.
    fn log(&self, w: C) -> C {
        let big = Self::grid(-self.p, self.q - self.p);
        let d = big[0] * big[0] + big[1] * big[1];
        let ratio = [
            (w[0] * big[0] + w[1] * big[1]) / d,
            (w[1] * big[0] - w[0] * big[1]) / d,
        ];
        let tau = std::f64::consts::TAU;
        let turn = [-tau * ratio[1], tau * ratio[0]];
        let s = self.nu * turn[0] / (1.0 + self.mu * self.mu);
        [s, s * self.mu + turn[1]]
    }
    fn center(&self, w: C) -> C {
        c_exp(self.log(w))
    }
    /// The radius ratio: the circle at ω touches the circle at 1 when its radius is k|z|.
    fn k(&self) -> f64 {
        let z = self.center(Self::grid(0.0, 1.0));
        let (to_one, out) = ((z[0] - 1.0).hypot(z[1]), z[0].hypot(z[1]));
        to_one / (out + 1.0)
    }
    /// Twice w's inner product with A, a whole number that rises by 2|A|² from a circle's copy to
    /// the next, so that −|A|² ≤ N < |A|² picks one of each.
    fn twice_along(&self, a: i64, b: i64) -> i64 {
        let (alpha, beta) = self.period();
        2 * a * alpha + 2 * b * beta - a * beta - b * alpha
    }
    fn square(&self) -> i64 {
        let (alpha, beta) = self.period();
        alpha * alpha - alpha * beta + beta * beta
    }
}

/// The (a, b) a collection draws are exactly one of each circle whose Re u is in the window: none
/// twice, each with −|A|² ≤ N < |A|², and every lattice point of the window has its copy among them.
fn one_per_period(drawn: &[(i64, i64)], doyle: &Doyle, window: [f64; 2], case: &str) {
    let set: std::collections::HashSet<_> = drawn.iter().copied().collect();
    assert_eq!(set.len(), drawn.len(), "{case}: a circle drawn twice");
    let size = doyle.square();
    let inside = |a: i64, b: i64| {
        let re = doyle.log(Doyle::grid(a as f64, b as f64))[0];
        re >= window[0] - 1e-9 && re <= window[1] + 1e-9
    };
    for &(a, b) in drawn {
        assert!(inside(a, b), "{case}: ({a}, {b}) is outside the window");
        let n = doyle.twice_along(a, b);
        assert!((-size..size).contains(&n), "{case}: ({a}, {b}) has N = {n}");
    }
    // Every point of a box far bigger than the window, brought to its copy with N in range.
    let (alpha, beta) = doyle.period();
    let mut expected = std::collections::HashSet::new();
    for a in -60..=60 {
        for b in -60..=60 {
            if !inside(a, b) {
                continue;
            }
            let j = (doyle.twice_along(a, b) + size).div_euclid(2 * size);
            let copy = (a - j * alpha, b - j * beta);
            assert!(
                copy.0.abs() < 50 && copy.1.abs() < 50,
                "{case}: the box is too small for {copy:?}"
            );
            expected.insert(copy);
        }
    }
    let missing: Vec<_> = expected.difference(&set).collect();
    assert!(missing.is_empty(), "{case}: not drawn: {missing:?}");
    assert_eq!(expected.len(), set.len(), "{case}");
}

fn arm_colors_with(more: &[&str]) -> pencil_core::Composition {
    let [theme, plain] = [
        square_read("theme.style"),
        square_read("017-arm-colors/plain.style"),
    ];
    let extra: Vec<String> = more.iter().map(|f| square_read(f)).collect();
    let mut sheets = vec![theme.as_str(), plain.as_str()];
    sheets.extend(extra.iter().map(String::as_str));
    pencil_core::compose(&square_read("017-arm-colors/arm-colors.pen"), &sheets).unwrap()
}

fn panel<'a>(composition: &'a pencil_core::Composition, id: &str) -> &'a pencil_core::Figure {
    &composition
        .panels
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no panel `{id}`"))
        .figure
}

#[test]
fn arm_colors_ir_matches_golden() {
    let composition = arm_colors_with(&[]);
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/017-arm-colors/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn arm_inputs(p: f64, q: f64, along: usize) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![
            ("q".to_string(), q),
            ("p".to_string(), p),
            ("along.index".to_string(), along as f64),
        ],
    }
}

/// The grid direction arms run along, as the choice lists them, the row of a + bω along it as the
/// site and the shader number it, and how many arms there are: the rows the period
/// A = −p + (q − p)ω crosses.
fn arm_direction(along: usize, p: i64, q: i64) -> (C, fn(i64, i64) -> i64, i64) {
    match along {
        0 => (Doyle::grid(0.0, 1.0), |a, _| a, p),
        1 => (Doyle::grid(1.0, 0.0), |_, b| b, q - p),
        _ => (Doyle::grid(1.0, 1.0), |a, b| b - a, q),
    }
}

/// For every q and p the sliders reach: one circle of each period, as far in as one is big enough
/// to see and out past the view's corner, and few enough to fill.
#[test]
fn arm_colors_draws_one_circle_per_period_at_every_p_and_q() {
    use pencil_core::eval::frame_env;
    let composition = arm_colors_with(&[]);
    let spiral = panel(&composition, "spiral_view");
    for q in 3..=16 {
        for p in 0..=q {
            let case = format!("p = {p}, q = {q}");
            let env = frame_env(spiral, &arm_inputs(p as f64, q as f64, 0)).unwrap();
            let doyle = Doyle::from(&env);
            let k = doyle.k();
            assert!((k - env.get("k").unwrap()).abs() < 1e-12, "{case}");
            let window = [(0.03 / k).ln(), (3.4 / (1.0 - k)).ln()];
            let drawn = drawn_pairs(spiral, &env, "spiral_circles");
            one_per_period(&drawn, &doyle, window, &case);
            // As `migration.md` says, under the 256 a collection's filled sides allow.
            assert!(drawn.len() <= 160, "{case}: {} circles", drawn.len());
        }
    }
}

/// Each circle is colored by its arm, its row mod the number of arms (mod q for rings), and its
/// arm's curve, one row carried into the spiral, passes through its center, within the stretch
/// that's drawn. A row and the row n over are one arm: the same circles, a period apart.
#[test]
fn each_arm_passes_through_its_circles() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form, ir::Shape, stroke::Instance};
    let composition = arm_colors_with(&[]);
    let spiral = panel(&composition, "spiral_view");
    let range_of = |id: &str, env: &pencil_core::eval::Env| match mark_form(spiral, id) {
        Form::Many {
            shape: Shape::Curves(arc),
            ..
        } => [
            real(&arc.range[0], env).unwrap(),
            real(&arc.range[1], env).unwrap(),
        ],
        _ => unreachable!(),
    };
    let mut checked = 0;
    for (p, q) in [
        (0, 3),
        (1, 3),
        (3, 3),
        (0, 8),
        (3, 8),
        (8, 8),
        (2, 7),
        (5, 13),
        (16, 16),
        (7, 16),
        (1, 16),
    ] {
        for along in 0..3 {
            let case = format!("p = {p}, q = {q}, along {along}");
            let env = frame_env(spiral, &arm_inputs(p as f64, q as f64, along)).unwrap();
            let doyle = Doyle::from(&env);
            let k = doyle.k();
            let (d, row, arms) = arm_direction(along, p, q);
            let wrap = if arms == 0 { q } else { arms };
            // One row up: the direction turned by ω, and back again along ω, where rows count the
            // other way round it.
            let turned = c_mul(d, Doyle::grid(0.0, 1.0));
            let next_row = [turned[0] * d[0].signum(), turned[1] * d[0].signum()];
            assert_eq!(row(0, 0) + 1, {
                let w = (
                    next_row[0] + next_row[1] / 3f64.sqrt(),
                    2.0 * next_row[1] / 3f64.sqrt(),
                );
                row(w.0.round() as i64, w.1.round() as i64)
            });
            let (alpha, beta) = doyle.period();
            assert_eq!(
                row(alpha, beta).abs(),
                arms,
                "{case}: A crosses {arms} rows"
            );
            for (a, b) in drawn_pairs(spiral, &env, "spiral_circles") {
                let (local, made) = instance_of(
                    spiral,
                    &env,
                    "spiral_circles",
                    &[("a", a as f64), ("b", b as f64)],
                );
                let Some(Instance::Circle(center, r)) = made else {
                    panic!("{case}: ({a}, {b}) is {made:?}");
                };
                let z = doyle.center(Doyle::grid(a as f64, b as f64));
                assert!(near(center, z, 1e-9 * z[0].hypot(z[1]).max(1.0)), "{case}");
                assert!((r - k * z[0].hypot(z[1])).abs() < 1e-9, "{case}");
                let arm = row(a, b).rem_euclid(wrap);
                assert_eq!(local.get("arm").unwrap(), arm as f64, "{case}: ({a}, {b})");
                // The point on its arm's row, r·(dω) + t·d, that's this circle or a copy of it.
                let (curve, mut env, start_row, period_steps) = if arms > 0 {
                    let steps = (arm - row(a, b)) / row(alpha, beta);
                    assert_eq!(steps * row(alpha, beta), arm - row(a, b), "{case}");
                    let mut env = env.clone();
                    env.set("r", arm as f64);
                    let w = (a + steps * alpha, b + steps * beta);
                    ("arm_curves", env, arm, (w, None))
                } else {
                    let ring_row = row(a, b);
                    let sign = env.get("ring_sign").unwrap();
                    let (env, _) = instance_of(
                        spiral,
                        &env,
                        "ring_curves",
                        &[("m", ring_row as f64 * sign)],
                    );
                    assert_eq!(env.get("r").unwrap(), ring_row as f64, "{case}");
                    ("ring_curves", env, ring_row, ((a, b), Some(q as f64)))
                };
                let ((wa, wb), turn) = period_steps;
                let w = Doyle::grid(wa as f64, wb as f64);
                let start = [
                    next_row[0] * start_row as f64,
                    next_row[1] * start_row as f64,
                ];
                let mut t = (w[0] - start[0]) * d[0] + (w[1] - start[1]) * d[1];
                if let Some(turn) = turn {
                    t = t.rem_euclid(turn);
                }
                let [lo, hi] = range_of(curve, &env);
                assert!(
                    t >= lo.min(hi) - 1e-9 && t <= lo.max(hi) + 1e-9,
                    "{case}: ({a}, {b}) is at {t} on its arm, drawn {lo}..{hi}"
                );
                env.set("t", t);
                let on_arm = arc_point(spiral, &env, curve, t);
                assert!(
                    near(on_arm, center, 1e-9 * z[0].hypot(z[1]).max(1.0)),
                    "{case}: ({a}, {b}): {on_arm:?} against {center:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 2000, "{checked}");
}

/// On the grid, each row's line is the row its number says, and each point is colored by the arm
/// of its row, as its circle is.
#[test]
fn the_grids_rows_and_points_are_colored_by_arm() {
    use pencil_core::{eval::frame_env, stroke::Instance};
    let composition = arm_colors_with(&[]);
    let grid = panel(&composition, "grid_view");
    for (p, q) in [(0, 8), (3, 8), (8, 8), (2, 7), (5, 16)] {
        for along in 0..3 {
            let case = format!("p = {p}, q = {q}, along {along}");
            let env = frame_env(grid, &arm_inputs(p as f64, q as f64, along)).unwrap();
            let (d, row, arms) = arm_direction(along, p, q);
            let wrap = if arms == 0 { q } else { arms };
            // A row's number is how far up across the direction it is, in rows of √3/2.
            let across = |z: C| d[0].signum() * (d[0] * z[1] - d[1] * z[0]) / (3f64.sqrt() / 2.0);
            let Some(rows) = drawn_rows(grid, &env, "grid_rows") else {
                panic!("{case}");
            };
            assert!(rows.len() > 5, "{case}");
            for r in rows {
                let mut env = env.clone();
                env.set("r", r as f64);
                for s in [-3.0, 0.5, 4.0] {
                    let at = arc_point(grid, &env, "grid_rows", s);
                    assert!((across(at) - r as f64).abs() < 1e-9, "{case}: row {r}");
                }
            }
            for (a, b) in drawn_pairs(grid, &env, "grid_points") {
                let (local, made) = instance_of(
                    grid,
                    &env,
                    "grid_points",
                    &[("a", a as f64), ("b", b as f64)],
                );
                let Some(Instance::Dot(at)) = made else {
                    panic!("{case}");
                };
                assert!(near(at, Doyle::grid(a as f64, b as f64), 1e-12), "{case}");
                assert!((across(at) - row(a, b) as f64).abs() < 1e-9, "{case}");
                assert_eq!(
                    local.get("arm").unwrap(),
                    row(a, b).rem_euclid(wrap) as f64,
                    "{case}: ({a}, {b})"
                );
            }
        }
    }
}

/// The whole numbers a collection's one variable runs over this frame.
fn drawn_rows(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
) -> Option<Vec<i64>> {
    use pencil_core::{eval::real, ir::Form};
    let Form::Many { vars, .. } = mark_form(figure, id) else {
        return None;
    };
    let [lo, hi] = [&vars[0].1[0], &vars[0].1[1]].map(|e| real(e, env).unwrap());
    Some((lo.ceil() as i64..=hi.floor() as i64).collect())
}

impl Doyle {
    /// The grid point a + bω, fractional, whose log is u: the inverse of `log`.
    fn unlog(&self, u: C) -> C {
        let x = u[0] * (1.0 + self.mu * self.mu) / self.nu;
        let y = u[1] - u[0] * self.mu;
        // w = T·A / (2πi), with T = x + iy.
        let big = Self::grid(-self.p, self.q - self.p);
        let tau = std::f64::consts::TAU;
        let w = c_mul([y / tau, -x / tau], big);
        [w[0] + w[1] / 3f64.sqrt(), 2.0 * w[1] / 3f64.sqrt()]
    }
}

/// A line stroke of a panel's frame, by its mark's name: where each segment starts, in device pixels,
/// and its own color if it has one, with the frame's view and size.
type Lines = (
    String,
    Vec<(C, Option<[f32; 3]>)>,
    pencil_core::ir::Viewport,
    [f64; 2],
);

/// Each line stroke of a panel's frame.
fn inked_lines(
    composition: &pencil_core::Composition,
    frames: &[pencil_core::PanelFrame],
    panel_id: &str,
) -> Vec<Lines> {
    use pencil_core::stroke::FLOATS_PER_SEGMENT;
    let i = composition
        .panels
        .iter()
        .position(|p| p.id == panel_id)
        .unwrap();
    let figure = &composition.panels[i].figure;
    let frame = &frames[i];
    let p = &frame.prepared;
    let lines = figure
        .scene
        .marks
        .iter()
        .zip(&figure.styles.marks)
        .filter(|(m, s)| s.stroke_is_line(&m.form))
        .map(|(m, _)| m.id.clone());
    lines
        .enumerate()
        .map(|(layer, id)| {
            let inks = &p.inks[layer];
            let segments = p.strokes[layer]
                .chunks(FLOATS_PER_SEGMENT)
                .enumerate()
                .map(|(k, s)| {
                    let color = inks.get(k).map(|&row| {
                        let at = (row as usize - 1) * 4;
                        [p.colors[at], p.colors[at + 1], p.colors[at + 2]]
                    });
                    ([f64::from(s[0]), f64::from(s[1])], color)
                })
                .collect();
            (
                id,
                segments,
                p.view.clone(),
                [frame.width as f64, frame.height as f64],
            )
        })
        .collect()
}

/// A device pixel's place in the world, in a frame looking at `view`.
fn world(at: C, view: &pencil_core::ir::Viewport, size: [f64; 2]) -> C {
    [
        view.x[0] + at[0] / size[0] * (view.x[1] - view.x[0]),
        view.y[1] - at[1] / size[1] * (view.y[1] - view.y[0]),
    ]
}

fn hue32(k: f64) -> [f32; 3] {
    pencil_core::eval::hue(k).map(|c| c as f32)
}

/// What's drawn, segment by segment, is each line's own arm's hue: an arm's curve or ring, read back
/// from where it is through the spiral's inverse, a row of the grid and a point of it, from where
/// they are. hue((row mod n) / n), with n the arms, or q for rings.
#[test]
fn each_line_and_point_is_drawn_in_its_arms_hue() {
    use pencil_core::terms::Estimate;
    let composition = arm_colors_with(&[]);
    let [w, h] = composition.size;
    let mut checked = 0;
    for (p, q) in [(3, 8), (0, 8), (8, 8), (2, 7), (5, 13)] {
        for along in 0..3 {
            let case = format!("p = {p}, q = {q}, along {along}");
            let inputs = arm_inputs(p as f64, q as f64, along);
            let frames = composition
                .prepare(&inputs, w as u32, h as u32, 1.0, None, &Estimate)
                .unwrap();
            let env =
                pencil_core::eval::frame_env(panel(&composition, "spiral_view"), &inputs).unwrap();
            let doyle = Doyle::from(&env);
            let (_, row, arms) = arm_direction(along, p, q);
            let wrap = if arms == 0 { q } else { arms };
            let want = |a: f64, b: f64, what: &str| {
                let (ra, rb) = (a.round(), b.round());
                assert!(
                    (a - ra).abs() < 1e-3 && (b - rb).abs() < 1e-3,
                    "{case}: {what} at ({a}, {b}) isn't on the grid"
                );
                hue32(row(ra as i64, rb as i64).rem_euclid(wrap) as f64 / wrap as f64)
            };
            for (id, segments, view, size) in inked_lines(&composition, &frames, "spiral_view") {
                if id != "arm_curves" && id != "ring_curves" {
                    continue;
                }
                for (at, color) in segments {
                    let z = world(at, &view, size);
                    if z[0].hypot(z[1]) < 0.05 {
                        continue;
                    }
                    // The log of a point of the curve, and the row it's on; along the curve only
                    // the place in the row changes.
                    let u = [z[0].hypot(z[1]).ln(), z[1].atan2(z[0])];
                    let [ga, gb] = doyle.unlog(u);
                    let (d, _, _) = arm_direction(along, p, q);
                    // Back along the row to a grid point, so its row can be read in whole numbers.
                    let back = |t: f64| {
                        let pt = Doyle::grid(ga, gb);
                        let pt = [pt[0] - t * d[0], pt[1] - t * d[1]];
                        [pt[0] + pt[1] / 3f64.sqrt(), 2.0 * pt[1] / 3f64.sqrt()]
                    };
                    // How far along the row from a grid point: d's coordinate in (a, b).
                    let t = match along {
                        0 => gb,
                        _ => ga,
                    };
                    let [a, b] = back(t - t.round());
                    assert_eq!(color, Some(want(a, b, &id)), "{case}: {id} at {z:?}");
                    checked += 1;
                }
            }
            for (id, segments, view, size) in inked_lines(&composition, &frames, "grid_view") {
                if id != "grid_rows" && id != "grid_points" {
                    continue;
                }
                for (at, color) in segments {
                    let z = world(at, &view, size);
                    let (a, b) = (z[0] + z[1] / 3f64.sqrt(), 2.0 * z[1] / 3f64.sqrt());
                    let [a, b] = if id == "grid_rows" {
                        let (d, _, _) = arm_direction(along, p, q);
                        // Slide along the row to the grid point nearest, as above.
                        let t = if along == 0 { b } else { a };
                        let s = t - t.round();
                        let pt = [z[0] - s * d[0], z[1] - s * d[1]];
                        [pt[0] + pt[1] / 3f64.sqrt(), 2.0 * pt[1] / 3f64.sqrt()]
                    } else {
                        [a, b]
                    };
                    assert_eq!(color, Some(want(a, b, &id)), "{case}: {id} at {z:?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 20_000, "{checked}");
}

/// The shader post states an arm's color along ω as (a mod p) / p, as `doyle.glsl` works it out:
/// at p = 3, the circle and the point at a = 1 are a third of the way round, at a = 2 two thirds,
/// and at a = −1 two thirds too.
#[test]
fn along_omega_a_circles_hue_is_a_mod_p_over_p() {
    use pencil_core::{eval::color, eval::frame_env};
    let composition = arm_colors_with(&[]);
    let spiral = panel(&composition, "spiral_view");
    let grid = panel(&composition, "grid_view");
    let inputs = arm_inputs(3.0, 8.0, 0);
    for (a, b, k) in [
        (1, 0, 1.0 / 3.0),
        (2, 0, 2.0 / 3.0),
        (-1, 4, 2.0 / 3.0),
        (3, -2, 0.0),
    ] {
        for (figure, id) in [(spiral, "spiral_circles"), (grid, "grid_points")] {
            let env = frame_env(figure, &inputs).unwrap();
            let (local, _) = instance_of(figure, &env, id, &[("a", a as f64), ("b", b as f64)]);
            let i = figure.scene.marks.iter().position(|m| m.id == id).unwrap();
            let style = &figure.styles.marks[i];
            // A circle's color is its inside's fill; a point's, its fill, which it's drawn by.
            let paint = match id {
                "spiral_circles" => style.inside.as_ref(),
                _ => style.stroke.as_ref(),
            };
            let drawn = color(paint.unwrap(), &local).unwrap();
            assert_eq!(drawn, pencil_core::eval::hue(k), "{id} at ({a}, {b})");
        }
    }
}

/// The circles touch: each one the figure draws, against its six neighbors as the figure works
/// them out, is as far from each as their radii add up to. Nothing here takes the figure's word
/// for the skew: a wrong root of `solve` would leave them apart or overlapping.
#[test]
fn the_spirals_circles_touch_their_six_neighbors() {
    use pencil_core::{eval::frame_env, stroke::Instance};
    let arm = arm_colors_with(&[]);
    let camera = camera_log();
    let cases: Vec<(
        &pencil_core::Figure,
        &str,
        pencil_core::frame::Inputs,
        String,
    )> = [
        (3, 3),
        (1, 8),
        (3, 8),
        (0, 8),
        (8, 8),
        (5, 13),
        (2, 16),
        (16, 16),
    ]
    .into_iter()
    .map(|(p, q)| {
        (
            panel(&arm, "spiral_view"),
            "spiral_circles",
            arm_inputs(p as f64, q as f64, 0),
            format!("arms, p = {p}, q = {q}"),
        )
    })
    .chain(std::iter::once((
        panel(&camera, "camera_view"),
        "start_circles",
        camera_inputs(0.0, 0),
        "camera".to_string(),
    )))
    .collect();
    let mut checked = 0;
    for (figure, id, inputs, case) in cases {
        let env = frame_env(figure, &inputs).unwrap();
        let circle = |a: i64, b: i64| match instance_of(
            figure,
            &env,
            id,
            &[("a", a as f64), ("b", b as f64)],
        )
        .1
        {
            Some(Instance::Circle(c, r)) => (c, r),
            other => panic!("{case}: ({a}, {b}) is {other:?}"),
        };
        for (a, b) in drawn_pairs(figure, &env, id) {
            let (c, r) = circle(a, b);
            for (da, db) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1)] {
                let (n, rn) = circle(a + da, b + db);
                let apart = (c[0] - n[0]).hypot(c[1] - n[1]);
                assert!(
                    (apart - (r + rn)).abs() < 1e-9 * (r + rn),
                    "{case}: ({a}, {b}) and its neighbor ({da}, {db}) are {apart} apart, radii {r} and {rn}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 3000, "{checked}");
}

/// The second placement's sheet shows the period, from 0 to A, which crosses one row of each arm.
#[test]
fn the_period_sheet_draws_a_from_zero() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form};
    let composition = arm_colors_with(&["017-arm-colors/period.style"]);
    let grid = panel(&composition, "grid_view");
    let env = frame_env(grid, &arm_inputs(2.0, 7.0, 0)).unwrap();
    let Form::Arrow { from, to } = mark_form(grid, "period_arrow") else {
        panic!("the period is an arrow");
    };
    let at =
        |p: &[pencil_core::ir::Expr; 2]| [real(&p[0], &env).unwrap(), real(&p[1], &env).unwrap()];
    assert_eq!(at(from), [0.0, 0.0]);
    assert!(near(at(to), Doyle::grid(-2.0, 5.0), 1e-12));
    let shown = |composition: &pencil_core::Composition| {
        let grid = panel(composition, "grid_view");
        let i = grid
            .scene
            .marks
            .iter()
            .position(|m| m.id == "period_arrow")
            .unwrap();
        let env = frame_env(grid, &arm_inputs(2.0, 7.0, 0)).unwrap();
        real(grid.styles.marks[i].show.as_ref().unwrap(), &env).unwrap() > 0.0
    };
    assert!(shown(&composition));
    assert!(!shown(&arm_colors_with(&[])));
}

fn camera_log() -> pencil_core::Composition {
    pencil_core::compose(
        &square_read("018-camera-log/camera-log.pen"),
        &[
            &square_read("theme.style"),
            &square_read("018-camera-log/plain.style"),
        ],
    )
    .unwrap()
}

#[test]
fn camera_log_ir_matches_golden() {
    let composition = camera_log();
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/018-camera-log/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn camera_inputs(t: f64, path: usize) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![
            ("t".to_string(), t),
            ("path.index".to_string(), path as f64),
        ],
    }
}

/// Where the camera is in log space, from the arrow that shows how far it has gone.
fn camera_at(figure: &pencil_core::Figure, env: &pencil_core::eval::Env) -> C {
    use pencil_core::{eval::real, ir::Form};
    let Form::Arrow { to, .. } = mark_form(figure, "moved") else {
        panic!("`moved` is an arrow");
    };
    [real(&to[0], env).unwrap(), real(&to[1], env).unwrap()]
}

/// Along 1 + ω the camera moves t steps of the grid, log(c(1 + ω)), and a zoom moves as far
/// straight out, which scales the picture without turning it. The edge of what it shows, and the
/// region it bounds, are the log of its square screen: e^{−c} of each of their points is on the
/// square's edge, max(|x|, |y|) = H.
#[test]
fn the_cameras_view_is_the_log_of_its_square() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form, ir::Part};
    let composition = camera_log();
    let log = panel(&composition, "log_view");
    let region_arc = match mark_form(log, "seen_region") {
        Form::Region(parts) => parts
            .iter()
            .find_map(|part| match part {
                Part::Arc(arc) => Some(arc.clone()),
                Part::Point(_) => None,
            })
            .unwrap(),
        _ => panic!("`seen_region` is a region"),
    };
    for t in [0.0, 0.37, 1.0, 1.8, 2.5] {
        let step_env = frame_env(log, &camera_inputs(t, 0)).unwrap();
        let doyle = Doyle {
            p: 2.0,
            q: 7.0,
            mu: step_env.get("mu").unwrap(),
            nu: step_env.get("nu").unwrap(),
        };
        let step = doyle.log(Doyle::grid(1.0, 1.0));
        let along = camera_at(log, &step_env);
        assert!(near(along, [t * step[0], t * step[1]], 1e-12), "t = {t}");
        let zoom_env = frame_env(log, &camera_inputs(t, 1)).unwrap();
        let zoom = camera_at(log, &zoom_env);
        assert_eq!(zoom[1], 0.0, "t = {t}: a zoom doesn't turn");
        assert!(
            (zoom[0] - t * step[0].hypot(step[1])).abs() < 1e-12,
            "t = {t}"
        );
        for (env, c) in [(&step_env, along), (&zoom_env, zoom)] {
            for i in 0..=90 {
                let y = -4.5 + 9.0 * i as f64 / 90.0;
                for (id, at) in [("camera_edge", c), ("start_edge", [0.0, 0.0])] {
                    let u = arc_point(log, env, id, y);
                    assert_eq!(u[1], y);
                    let z = c_exp([u[0] - at[0], u[1] - at[1]]);
                    assert!(
                        (z[0].abs().max(z[1].abs()) - 1.6).abs() < 1e-12,
                        "{id}, t = {t}, y = {y}: {z:?}"
                    );
                }
                let mut env = env.clone();
                env.set(&region_arc.var, y);
                let bound = [
                    real(&region_arc.point[0], &env).unwrap(),
                    real(&region_arc.point[1], &env).unwrap(),
                ];
                assert_eq!(bound, arc_point(log, &env, "camera_edge", y));
            }
        }
    }
}

/// After whole steps along 1 + ω every circle the camera sees is one of the circles it started on,
/// and in an arm of the same color after p = 2 steps, the other color after one. A zoom by the same
/// amount puts no circle on one it started on.
#[test]
fn steps_line_the_circles_up_and_a_zoom_does_not() {
    use pencil_core::{eval::frame_env, stroke::Instance};
    let composition = camera_log();
    let view = panel(&composition, "camera_view");
    let circles = |env: &pencil_core::eval::Env, id: &str| -> Vec<(i64, i64, C, f64)> {
        drawn_pairs(view, env, id)
            .into_iter()
            .filter_map(|(a, b)| {
                match instance_of(view, env, id, &[("a", a as f64), ("b", b as f64)]).1 {
                    Some(Instance::Circle(c, r)) => Some((a, b, c, r)),
                    _ => None,
                }
            })
            // Big enough to matter, and on the screen.
            .filter(|(_, _, c, r)| *r > 0.01 && c[0].abs() - r < 1.6 && c[1].abs() - r < 1.6)
            .collect()
    };
    for (t, path) in [(1.0, 0), (2.0, 0), (1.0, 1), (0.5, 0), (2.0, 1)] {
        let env = frame_env(view, &camera_inputs(t, path)).unwrap();
        // The camera at c sees z as e^{−c}·z, with c worked out here: t steps of log c(1 + ω), or
        // as far straight out.
        let doyle = Doyle {
            p: 2.0,
            q: 7.0,
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        };
        let step = doyle.log(Doyle::grid(1.0, 1.0));
        let c = match path {
            0 => [t * step[0], t * step[1]],
            _ => [t * step[0].hypot(step[1]), 0.0],
        };
        let start = circles(&env, "start_circles");
        let seen = circles(&env, "seen_circles");
        assert!(
            seen.len() > 20 && start.len() > 20,
            "{} {}",
            seen.len(),
            start.len()
        );
        for &(a, b, z, r) in &seen {
            let u = doyle.log(Doyle::grid(a as f64, b as f64));
            let want = c_exp([u[0] - c[0], u[1] - c[1]]);
            let size = want[0].hypot(want[1]);
            assert!(
                near(z, want, 1e-9 * size.max(1.0)),
                "t = {t}, path {path}: ({a}, {b})"
            );
            assert!((r - doyle.k() * size).abs() < 1e-9 * size.max(1.0));
        }
        let lined = path == 0 && t.fract() == 0.0;
        for &(a, _, c, r) in &seen {
            let found = start
                .iter()
                .find(|(_, _, s, sr)| near(*s, c, 1e-9) && (sr - r).abs() < 1e-9);
            match (lined, found) {
                (true, Some((sa, _, _, _))) => {
                    let same = (a - sa).rem_euclid(2) == 0;
                    assert_eq!(same, t == 2.0, "t = {t}: arm of a = {a} against {sa}");
                }
                (true, None) => panic!("t = {t}: a circle at {c:?} isn't one it started on"),
                (false, Some(_)) => panic!("t = {t}, path {path}: {c:?} lines up"),
                (false, None) => {}
            }
        }
    }
}

/// Both panels' circles are one of each period, before the camera moves and after.
#[test]
fn the_camera_sees_one_circle_per_period() {
    use pencil_core::eval::frame_env;
    let composition = camera_log();
    let view = panel(&composition, "camera_view");
    for (t, path) in [(0.0, 0), (1.3, 0), (2.5, 0), (2.5, 1)] {
        let env = frame_env(view, &camera_inputs(t, path)).unwrap();
        let doyle = Doyle {
            p: 2.0,
            q: 7.0,
            mu: env.get("mu").unwrap(),
            nu: env.get("nu").unwrap(),
        };
        let k = doyle.k();
        let window = [(0.004 / k).ln(), (1.6 * 2f64.sqrt() / (1.0 - k)).ln()];
        let moved = camera_at(panel(&composition, "log_view"), &env)[0];
        let case = format!("t = {t}, path {path}");
        let start = drawn_pairs(view, &env, "start_circles");
        one_per_period(&start, &doyle, window, &case);
        let seen = drawn_pairs(view, &env, "seen_circles");
        one_per_period(&seen, &doyle, [window[0] + moved, window[1] + moved], &case);
        // As `migration.md` says.
        assert_eq!((start.len(), seen.len()), (43, 43), "{case}");
    }
}

fn floor_cell_with(more: &[&str]) -> pencil_core::Composition {
    let mut sheets = vec![
        square_read("theme.style"),
        square_read("019-floor-cell/plain.style"),
    ];
    sheets.extend(more.iter().map(|s| square_read(s)));
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(&square_read("019-floor-cell/floor-cell.pen"), &sheets).unwrap()
}

fn floor_cell() -> pencil_core::Figure {
    floor_cell_with(&[]).panels.remove(0).figure
}

#[test]
fn floor_cell_ir_matches_golden() {
    let actual = golden_text(&floor_cell().scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/019-floor-cell/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn floor_cell_inputs(x: f64, px: f64, py: f64) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![
            ("x".to_string(), x),
            ("px".to_string(), px),
            ("py".to_string(), py),
        ],
    }
}

/// Values across a range, its two ends included, and a few just inside them.
fn across_range(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let mut out: Vec<f64> = (0..=n)
        .map(|j| lo + (hi - lo) * j as f64 / n as f64)
        .collect();
    out.extend([lo + 1e-9, hi - 1e-9]);
    out
}

/// The grid's point a + bω, written here and not read from the figure.
fn eisenstein(a: f64, b: f64) -> C {
    [a - b / 2.0, b * 3f64.sqrt() / 2.0]
}

/// On the line, floor(x) is the gap x is in, its ends are the two highlighted dots, and the filled
/// one is the nearest whole number of all seven, found here by trying each. x is drawn on the
/// line at the same scale as its dots, which are whole numbers one step apart.
#[test]
fn the_line_marks_the_gap_x_is_in_and_its_nearest_end() {
    use pencil_core::eval::frame_env;
    let figure = floor_cell();
    let mut gaps = std::collections::BTreeSet::new();
    for x in across_range(0.05, 5.95, 2000)
        .into_iter()
        .chain([0.5, 1.0, 2.5, 3.0, 4.5, 5.0])
    {
        let env = frame_env(&figure, &floor_cell_inputs(x, 0.35, 0.3)).unwrap();
        let whole = |k: f64| dots_instance_of(&figure, &env, "whole", "k", k);
        let [lo, hi] = ["gap_lo", "gap_hi"].map(|id| dot_at(&figure, &env, id));
        let n = x.floor();
        gaps.insert(n as i64);
        assert!(near(lo, whole(n), 1e-12), "x = {x}");
        assert!(near(hi, whole(n + 1.0), 1e-12), "x = {x}");
        // x is drawn in its gap, in the dots' own scale.
        let at = dot_at(&figure, &env, "X");
        let zero = whole(0.0);
        let one = whole(1.0);
        assert!(
            near(at, [zero[0] + (one[0] - zero[0]) * x, zero[1]], 1e-12),
            "x = {x}"
        );
        assert!(lo[0] <= at[0] && at[0] < hi[0], "x = {x}");
        // The nearest whole number of all of them is one of the gap's ends, and it's filled.
        let nearest = (0..=6)
            .map(|k| k as f64)
            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
            .unwrap();
        let filled = dot_at(&figure, &env, "line_nearest");
        assert!(
            ((filled[0] - zero[0]) / (one[0] - zero[0]) - x).abs() <= (nearest - x).abs() + 1e-12,
            "x = {x}: the filled dot isn't the nearest"
        );
        assert!(
            near(filled, lo, 1e-12) || near(filled, hi, 1e-12),
            "x = {x}"
        );
        assert_eq!(env.get("n").unwrap(), n, "x = {x}");
    }
    // Every gap is reached across x's range.
    assert_eq!(gaps.into_iter().collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
}

fn dots_instance_of(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
    var: &str,
    value: f64,
) -> [f64; 2] {
    match instance_of(figure, env, id, &[(var, value)]).1 {
        Some(pencil_core::stroke::Instance::Dot(p)) => p,
        other => panic!("`{id}` {value} is {other:?}"),
    }
}

/// Twice the signed area of a, b, c: above 0 when they turn counterclockwise.
fn turn(a: C, b: C, c: C) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// On the grid, at points across the free point's whole rectangle, its edges and corners included:
/// the cell's corner is ⌊a⌋ + ⌊b⌋ω for P = a + bω, solved for here; the parallelogram and the
/// steps +1, +ω and +1 + ω are from it; the triangle is one of the cell's two halves and holds P;
/// and the filled corner is P's nearest point of the whole grid, found by trying every point near
/// it. Both halves and every corner are chosen somewhere.
#[test]
fn the_grid_marks_the_cell_the_half_and_the_nearest_point() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form, ir::Part};
    let figure = floor_cell();
    let half = 1.6;
    let (mut uppers, mut lowers) = (0, 0);
    let mut nearest_corner = [0; 3];
    for px in across_range(-2.6, 2.6, 60) {
        for py in across_range(-half, half, 40) {
            let env = frame_env(&figure, &floor_cell_inputs(3.7, px, py)).unwrap();
            let p = dot_at(&figure, &env, "P");
            assert!(near(p, [px, py], 1e-12));
            // P = a + bω, solved for directly.
            let b = 2.0 * py / 3f64.sqrt();
            let a = px + b / 2.0;
            let (fa, fb) = (a.floor(), b.floor());
            let cell = eisenstein(fa, fb);
            let at = |id: &str| dot_at(&figure, &env, id);
            assert!(near(at("cell"), cell, 1e-12), "({px}, {py})");
            let one = eisenstein(fa + 1.0, fb);
            let omega = eisenstein(fa, fb + 1.0);
            let across = eisenstein(fa + 1.0, fb + 1.0);
            assert!(near(at("across"), across, 1e-12), "({px}, {py})");
            let region = |id: &str| -> Vec<C> {
                let Form::Region(parts) = mark_form(&figure, id) else {
                    panic!("`{id}` is a region");
                };
                parts
                    .iter()
                    .map(|part| match part {
                        Part::Point(q) => [real(&q[0], &env).unwrap(), real(&q[1], &env).unwrap()],
                        Part::Arc(_) => panic!("only corners"),
                    })
                    .collect()
            };
            // The parallelogram's corners, in order.
            let corners = region("parallelogram");
            assert_eq!(corners.len(), 4);
            for (got, want) in corners.iter().zip([cell, one, across, omega]) {
                assert!(near(*got, want, 1e-12), "({px}, {py})");
            }
            // The steps, from the corner.
            for (id, to) in [("add_1", one), ("add_omega", omega), ("add_across", across)] {
                let Form::Arrow { from, to: tip } = mark_form(&figure, id) else {
                    panic!("an arrow");
                };
                let ends =
                    [from, tip].map(|q| [real(&q[0], &env).unwrap(), real(&q[1], &env).unwrap()]);
                assert!(
                    near(ends[0], cell, 1e-12) && near(ends[1], to, 1e-12),
                    "{id}"
                );
            }
            // The triangle: the cell, the third corner and the far one, a half of the cell that
            // holds P. The diagonal splits the cell where the fractions of a and b are equal.
            let third = at("third");
            let upper = b - fb > a - fa;
            assert!(
                near(third, if upper { omega } else { one }, 1e-12),
                "({px}, {py})"
            );
            let tri = [cell, third, across];
            let drawn = region("triangle");
            assert_eq!(drawn.len(), 3);
            for (got, want) in drawn.iter().zip(tri) {
                assert!(near(*got, want, 1e-12), "({px}, {py})");
            }
            let signs = [
                turn(tri[0], tri[1], p),
                turn(tri[1], tri[2], p),
                turn(tri[2], tri[0], p),
            ];
            let orientation = turn(tri[0], tri[1], tri[2]);
            assert!(
                signs.iter().all(|s| s * orientation.signum() >= -1e-12),
                "({px}, {py}): P outside its triangle"
            );
            if upper {
                uppers += 1;
            } else {
                lowers += 1;
            }
            // The filled corner is P's nearest point of the grid, of every point within three rows
            // and columns of its cell.
            let best = (-3..=3)
                .flat_map(|i| (-3..=3).map(move |j| eisenstein(fa + i as f64, fb + j as f64)))
                .map(|q| (q[0] - p[0]).hypot(q[1] - p[1]))
                .fold(f64::INFINITY, f64::min);
            let filled = at("grid_nearest");
            assert!(
                ((filled[0] - p[0]).hypot(filled[1] - p[1]) - best).abs() < 1e-12,
                "({px}, {py}): the filled corner isn't the nearest"
            );
            let which = tri.iter().position(|c| near(filled, *c, 1e-12));
            nearest_corner[which.expect("the filled dot is a corner")] += 1;
            // The readout's numbers.
            assert_eq!(env.get("a").unwrap().floor(), fa);
            assert_eq!(env.get("b").unwrap().floor(), fb);
        }
    }
    assert!(uppers > 100 && lowers > 100, "{uppers} {lowers}");
    assert!(nearest_corner.iter().all(|n| *n > 50), "{nearest_corner:?}");
}

/// The cell never reaches the line. Read from the figure, at every place the free point can go:
/// the line sits at `top`, its numbers settle under it, and the cell's four corners and the
/// "+ω+1" label, the highest things the cell draws, stay below the lowest of those numbers.
#[test]
fn the_cell_stays_under_the_line() {
    use pencil_core::{
        eval::frame_env, eval::real, frame::prepare, ir::Form, ir::Part, terms::Estimate,
    };
    let figure = floor_cell();
    let (w, h) = (560, 436);
    for px in across_range(-2.6, 2.6, 16) {
        for py in across_range(-1.6, 1.6, 16) {
            let inputs = floor_cell_inputs(3.7, px, py);
            let env = frame_env(&figure, &inputs).unwrap();
            let frame = prepare(&figure, &inputs, w, h, 1.0).unwrap();
            let view = &frame.view;
            let down = |y: f64| (view.y[1] - y) / (view.y[1] - view.y[0]) * h as f64;
            let line = down(env.get("top").unwrap());
            let label = |id: &str| {
                let l = frame
                    .labels
                    .iter()
                    .find(|l| l.id == id)
                    .unwrap_or_else(|| panic!("no label `{id}`"));
                let half = l.half(&Estimate)[1];
                (l.y - half, l.y + half)
            };
            // The numbers are under the line, and the lowest of them is as low as the line reaches.
            let mut numbers_bottom = f64::NEG_INFINITY;
            for k in 0..=6 {
                let (above, below) = label(&format!("name_{k}"));
                assert!(above > line, "({px}, {py}): `name_{k}` over the line");
                numbers_bottom = numbers_bottom.max(below);
            }
            let Form::Region(parts) = mark_form(&figure, "parallelogram") else {
                panic!("a region");
            };
            for part in parts {
                let Part::Point(q) = part else {
                    panic!("only corners")
                };
                let y = down(real(&q[1], &env).unwrap());
                assert!(
                    y > numbers_bottom,
                    "({px}, {py}): a corner reaches the numbers"
                );
            }
            let (above, _) = label("name_add_across");
            assert!(
                above > numbers_bottom,
                "({px}, {py}): +ω+1 reaches the numbers"
            );
        }
    }
}

/// Where two candidates are as near, the filled one is the first in the order the figure lists
/// them, as the site's `reduce` keeps the first: on the line the gap's start, and on the grid the
/// cell's corner, then the third corner, then the far one. The third and the far one are as near
/// only on the cell's edge between them, which is the next cell's, where they're its corner and
/// another, so every tie inside a cell is the corner's. A point on the diagonal, where the cross
/// product is 0, is in the +1 half, as the shader's `d < 0.0` test puts it. A point on a grid point
/// fills that point.
#[test]
fn floor_cell_ties_go_to_the_first() {
    use pencil_core::eval::frame_env;
    let figure = floor_cell();
    for x in [0.5, 2.5, 4.5] {
        let env = frame_env(&figure, &floor_cell_inputs(x, 0.35, 0.3)).unwrap();
        let n = dots_instance_of(&figure, &env, "whole", "k", x.floor());
        assert!(
            near(dot_at(&figure, &env, "line_nearest"), n, 1e-12),
            "x = {x} fills n"
        );
    }
    let s3 = 3f64.sqrt();
    let one = [1.0, 0.0];
    let across = [0.5, s3 / 2.0];
    // (P, the third corner, the corner filled), all in the cell at 0.
    let cases: [(&str, C, C, C); 5] = [
        // On the edge from the cell's corner to +1: the corner.
        ("edge 0 to 1", [0.5, 0.0], one, [0.0, 0.0]),
        // On the edge from the cell's corner to +ω: the corner, over the third, +ω.
        (
            "edge 0 to ω",
            [-0.25, s3 / 4.0],
            [-0.5, s3 / 2.0],
            [0.0, 0.0],
        ),
        // On the diagonal: the +1 half, and of the corner and the far one, the corner.
        ("diagonal", [0.25, s3 / 4.0], one, [0.0, 0.0]),
        // The centroids of both halves, as near all three: the corner.
        ("centroid of the +1 half", [0.5, s3 / 6.0], one, [0.0, 0.0]),
        (
            "centroid of the +ω half",
            [0.0, s3 / 3.0],
            [-0.5, s3 / 2.0],
            [0.0, 0.0],
        ),
    ];
    for (what, p, third, filled) in cases {
        let env = frame_env(&figure, &floor_cell_inputs(3.7, p[0], p[1])).unwrap();
        assert!(
            near(dot_at(&figure, &env, "cell"), [0.0, 0.0], 1e-12),
            "{what}: cell"
        );
        assert!(
            near(dot_at(&figure, &env, "across"), across, 1e-12),
            "{what}: across"
        );
        assert!(
            near(dot_at(&figure, &env, "third"), third, 1e-12),
            "{what}: half"
        );
        assert!(
            near(dot_at(&figure, &env, "grid_nearest"), filled, 1e-12),
            "{what}: filled {:?}",
            dot_at(&figure, &env, "grid_nearest")
        );
    }
    let env = frame_env(&figure, &floor_cell_inputs(3.7, 0.25, s3 / 4.0)).unwrap();
    assert_eq!(
        env.get("side").unwrap(),
        0.0,
        "the diagonal's cross product"
    );
    // On a grid point: that point is filled, and it's a corner of the triangle drawn.
    for (what, p) in [
        ("0", [0.0, 0.0]),
        ("1", one),
        ("ω", [-0.5, s3 / 2.0]),
        ("1 + ω", across),
    ] {
        let env = frame_env(&figure, &floor_cell_inputs(3.7, p[0], p[1])).unwrap();
        let filled = dot_at(&figure, &env, "grid_nearest");
        assert!(near(filled, p, 1e-12), "{what}: filled {filled:?}");
        assert!(
            ["cell", "third", "across"]
                .iter()
                .any(|id| near(dot_at(&figure, &env, id), p, 1e-12)),
            "{what}: a corner"
        );
    }
    for (what, p) in [("0", [0.0, 0.0]), ("1", one)] {
        let env = frame_env(&figure, &floor_cell_inputs(3.7, p[0], p[1])).unwrap();
        assert!(
            near(dot_at(&figure, &env, "cell"), p, 1e-12),
            "{what}: its own cell"
        );
    }
}

/// The two handles: x drags along the line and stops at its ends, and the free point drags
/// anywhere in its rectangle and stops at its edges, each param at its own, past every corner.
/// Arrow keys move each the way they point, and at an edge a key that would leave it does nothing.
#[test]
fn floor_cells_handles_drag_and_key_within_their_ranges() {
    use pencil_core::frame::{drag_value, handle_places, nudge_value, view_for};
    let figure = floor_cell();
    let (w, h) = (560, 436);
    let held = floor_cell_inputs(3.7, 0.35, 0.3);
    let view = view_for(&figure, &held, w, h).unwrap();
    let device = |x: f64, y: f64| {
        (
            (x - view.x[0]) / (view.x[1] - view.x[0]) * w as f64,
            (view.y[1] - y) / (view.y[1] - view.y[0]) * h as f64,
        )
    };
    let get = |set: &[(String, f64)], name: &str| set.iter().find(|(n, _)| n == name).unwrap().1;
    // x, handle 0: the line's 0 is three steps left of the figure's.
    for (pointer, want) in [(-3.2, 0.05), (-1.0, 2.0), (0.7, 3.7), (3.2, 5.95)] {
        let (dx, dy) = device(pointer, 2.0);
        let set = drag_value(&figure, &held, 0, w, h, dx, dy).unwrap();
        assert!((get(&set, "x") - want).abs() < 1e-9, "{pointer}");
    }
    // The free point, handle 1, at and past each corner and edge of its rectangle.
    for (x, y) in [
        (-3.5, -2.1),
        (3.5, -2.1),
        (-3.5, 3.0),
        (3.5, 3.0),
        (0.0, 3.0),
        (3.5, 0.2),
        (1.25, -0.4),
    ] {
        let (dx, dy) = device(x, y);
        let set = drag_value(&figure, &held, 1, w, h, dx, dy).unwrap();
        assert!(
            (get(&set, "px") - x.clamp(-2.6, 2.6)).abs() < 1e-9,
            "({x}, {y})"
        );
        assert!(
            (get(&set, "py") - y.clamp(-1.6, 1.6)).abs() < 1e-9,
            "({x}, {y})"
        );
    }
    // Keys: in the middle every arrow moves its way; at a corner the two that would leave do
    // nothing, and the two that come back move.
    let ways = [(-5.0, 0.0), (5.0, 0.0), (0.0, -5.0), (0.0, 5.0)];
    let place = |inputs: &pencil_core::frame::Inputs| {
        handle_places(&figure, inputs, w, h).unwrap()[1].unwrap()
    };
    for (px, py, stuck) in [
        (0.35, 0.3, [false; 4]),
        (2.6, 1.6, [false, true, true, false]),
        (-2.6, -1.6, [true, false, false, true]),
    ] {
        let at = floor_cell_inputs(3.7, px, py);
        let from = place(&at);
        for ((dx, dy), stuck) in ways.into_iter().zip(stuck) {
            let set = nudge_value(&figure, &at, 1, w, h, dx, dy).unwrap().unwrap();
            if stuck {
                assert!(set.is_empty(), "({px}, {py}) by ({dx}, {dy}): {set:?}");
                continue;
            }
            let moved = floor_cell_inputs(3.7, get(&set, "px"), get(&set, "py"));
            let to = place(&moved);
            let along = ((to.0 - from.0) * dx + (to.1 - from.1) * dy) / 5.0;
            assert!(along > 4.0, "({px}, {py}) by ({dx}, {dy}): {along}");
        }
    }
    for (x, dx, moves) in [
        (3.7, 5.0, true),
        (3.7, -5.0, true),
        (5.95, 5.0, false),
        (0.05, -5.0, false),
    ] {
        let at = floor_cell_inputs(x, 0.35, 0.3);
        let set = nudge_value(&figure, &at, 0, w, h, dx, 0.0)
            .unwrap()
            .unwrap();
        let to = get(&set, "x");
        assert_eq!((to - x).abs() > 1e-6, moves, "x = {x} by {dx}: {to}");
    }
}

/// What the readout says: both floors, as the site's does.
#[test]
fn floor_cells_readout_says_both_floors() {
    use pencil_core::terms::Estimate;
    let composition = floor_cell_with(&[]);
    let said = composition
        .readouts(&floor_cell_inputs(3.7, 0.35, 0.3), &Estimate)
        .unwrap();
    let texts: Vec<&str> = said.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["floor(3.70) = 3", "floor(0.52, 0.35) = (0, 0)"]);
}

fn limacon_tangency_with(more: &[&str]) -> pencil_core::Composition {
    let mut sheets = vec![
        square_read("theme.style"),
        square_read("020-limacon-tangency/plain.style"),
    ];
    sheets.extend(more.iter().map(|s| square_read(s)));
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(
        &square_read("020-limacon-tangency/limacon-tangency.pen"),
        &sheets,
    )
    .unwrap()
}

fn limacon_tangency() -> pencil_core::Figure {
    limacon_tangency_with(&[]).panels.remove(0).figure
}

#[test]
fn limacon_tangency_ir_matches_golden() {
    let actual = golden_text(&limacon_tangency().scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/020-limacon-tangency/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn limacon_tangency_inputs(k: f64, angle: f64) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![("k".to_string(), k), ("angle".to_string(), angle)],
    }
}

/// k across the slider, its ends included, and the site's start.
const LIMACON_KS: [f64; 7] = [0.05, 0.2, 0.5, 0.665, 0.8, 0.9, 0.92];
/// z's angle about 1, round the curve, both axis crossings and both ends of the range included.
const LIMACON_ANGLES: [f64; 9] = [
    -std::f64::consts::PI,
    -2.6,
    -1.4,
    -0.3,
    0.0,
    0.7,
    1.2,
    2.2,
    std::f64::consts::PI,
];

/// How far z is from its circle touching the circle at 1: |z − 1| − k(|z| + 1), 0 on the limaçon.
fn tangency_gap(z: C, k: f64) -> f64 {
    (z[0] - 1.0).hypot(z[1]) - k * (z[0].hypot(z[1]) + 1.0)
}

/// The z at angle θ about 1 whose circle touches the circle at 1, found by bisection along the ray
/// from 1, and not from any formula for r(θ). Along the ray the gap is −2k at 1 and rises at least
/// 1 − k a unit, since |z| grows at most as fast as |z − 1|, so it has one root, short of
/// 2/(1 − k), where the gap is at least 2 − 2k.
fn limacon_by_bisection(k: f64, theta: f64) -> C {
    let at = |r: f64| [1.0 + r * theta.cos(), r * theta.sin()];
    let (mut lo, mut hi) = (0.0, 2.0 / (1.0 - k));
    for _ in 0..200 {
        let mid = (lo + hi) / 2.0;
        if tangency_gap(at(mid), k) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at((lo + hi) / 2.0)
}

/// Within a part in 10¹² of the figure's scale: the far crossing is 24 out at k = 0.92.
fn limacon_near(a: C, b: C) -> bool {
    near(a, b, 1e-12 * (1.0 + b[0].hypot(b[1])))
}

/// Every point the curve is drawn through has |z − 1| = k(|z| + 1), and is the point bisection
/// finds at its angle about 1, which is the curve's parameter; the line closes once round 1, and
/// between its points it stays within a tenth of a pixel of the curve. The curve crosses the
/// axis at (1 + k)/(1 − k) and its reciprocal, where its two dots are, and the far one is labeled.
#[test]
fn limacon_tangency_traces_where_the_circles_touch() {
    use pencil_core::{
        eval::frame_env, frame::prepare, frame::view_for, ir::Form, stroke::sample_arc,
    };
    use std::f64::consts::{PI, TAU};
    let figure = limacon_tangency();
    let Form::Parametric(arc) = mark_form(&figure, "limacon") else {
        panic!("the limaçon is a parametric curve");
    };
    let (w, h) = (520, 440);
    let mut worst_chord: f64 = 0.0;
    for k in LIMACON_KS {
        let inputs = limacon_tangency_inputs(k, 1.2);
        let env = frame_env(&figure, &inputs).unwrap();
        let view = view_for(&figure, &inputs, w, h).unwrap();
        let pixel = (view.x[1] - view.x[0]) / w as f64;
        let sampled = sample_arc(arc, &env, &view, w, h).unwrap();
        assert!(sampled.complete, "k = {k}");
        assert_eq!(sampled.pieces.len(), 1, "k = {k}: one line");
        let (line, params) = (&sampled.pieces[0], &sampled.params[0]);
        assert!(line.len() > 50, "k = {k}: {} points", line.len());
        assert_eq!(params[0], 0.0);
        assert!((params[params.len() - 1] - TAU).abs() < 1e-12);
        assert!(limacon_near(line[0], line[line.len() - 1]), "k = {k}");
        for (p, t) in line.iter().zip(params) {
            let gap = tangency_gap(*p, k);
            assert!(
                gap.abs() < 1e-12 * (1.0 + p[0].hypot(p[1])),
                "k = {k}, t = {t}: off by {gap}"
            );
            assert!(
                limacon_near(*p, limacon_by_bisection(k, *t)),
                "k = {k}, t = {t}"
            );
        }
        // Each chord's middle against the curve along the same ray from 1, which is no nearer
        // than the curve is.
        for pair in line.windows(2) {
            let mid = [
                (pair[0][0] + pair[1][0]) / 2.0,
                (pair[0][1] + pair[1][1]) / 2.0,
            ];
            let on = limacon_by_bisection(k, mid[1].atan2(mid[0] - 1.0));
            worst_chord = worst_chord.max((mid[0] - on[0]).hypot(mid[1] - on[1]) / pixel);
        }
        // The axis crossings, found by bisection, are (1 + k)/(1 − k) and its reciprocal.
        let far = limacon_by_bisection(k, 0.0);
        let near_crossing = limacon_by_bisection(k, PI);
        assert!(((far[0] - (1.0 + k) / (1.0 - k)) / far[0]).abs() < 1e-12);
        assert!((near_crossing[0] * far[0] - 1.0).abs() < 1e-12);
        assert!(limacon_near(dot_at(&figure, &env, "far_point"), far));
        assert!(limacon_near(
            dot_at(&figure, &env, "near_point"),
            near_crossing
        ));
        let frame = prepare(&figure, &inputs, w, h, 1.0).unwrap();
        let tick = frame.labels.iter().find(|l| l.id == "far_value").unwrap();
        let said = if (far[0] - far[0].round()).abs() < 1e-9 {
            format!("{}", far[0].round())
        } else {
            format!("{:.2}", far[0])
        };
        assert_eq!(tick.text, said, "k = {k}");
    }
    println!("a chord strays {worst_chord} px from the curve at most");
    assert!(worst_chord < 0.1, "a chord strays {worst_chord} px");
}

/// The circle at 1 has radius k and the circle at z radius k|z|, so each is k times its distance
/// from 0. They touch from outside: their centers are the two radii apart, and the touch point is
/// on both circles and on the side from 1 to z, which is drawn as the two radii end to end. z is on
/// the curve at its angle about 1.
#[test]
fn limacon_tangencys_circles_touch_on_the_side_from_z_to_one() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form};
    let figure = limacon_tangency();
    let ends = |id: &str, env: &pencil_core::eval::Env| -> [C; 2] {
        let Form::Polyline { points, closed } = mark_form(&figure, id) else {
            panic!("`{id}` is a segment");
        };
        assert!(!closed && points.len() == 2, "`{id}`");
        [0, 1].map(|i| {
            [
                real(&points[i][0], env).unwrap(),
                real(&points[i][1], env).unwrap(),
            ]
        })
    };
    let dist = |a: C, b: C| (a[0] - b[0]).hypot(a[1] - b[1]);
    for k in LIMACON_KS {
        for angle in LIMACON_ANGLES {
            let case = format!("k = {k}, angle = {angle}");
            let env = frame_env(&figure, &limacon_tangency_inputs(k, angle)).unwrap();
            let get = |name: &str| env.get(name).unwrap();
            let z = dot_at(&figure, &env, "z");
            assert!(limacon_near(z, limacon_by_bisection(k, angle)), "{case}");
            let scale = 1e-12 * (1.0 + z[0].hypot(z[1]));
            let (one, zero) = ([1.0, 0.0], [0.0, 0.0]);
            let (c1, r1) = ([get("circle_1.x"), get("circle_1.y")], get("circle_1.r"));
            let (cz, rz) = ([get("circle_z.x"), get("circle_z.y")], get("circle_z.r"));
            assert!(near(c1, one, 1e-15) && (r1 - k).abs() < 1e-15, "{case}");
            assert!(limacon_near(cz, z), "{case}");
            assert!((rz - k * dist(z, zero)).abs() < scale, "{case}");
            // Touching from outside: |z − 1| = k + k|z|.
            assert!((dist(c1, cz) - (r1 + rz)).abs() < scale, "{case}");
            let touch = [get("touch.x"), get("touch.y")];
            assert!((dist(touch, c1) - r1).abs() < scale, "{case}");
            assert!((dist(touch, cz) - rz).abs() < scale, "{case}");
            // On the segment from 1 to z: in line with them, and between.
            let (u, v) = ([z[0] - 1.0, z[1]], [touch[0] - 1.0, touch[1]]);
            let along = (u[0] * v[0] + u[1] * v[1]) / (u[0] * u[0] + u[1] * u[1]);
            let across = (u[0] * v[1] - u[1] * v[0]) / u[0].hypot(u[1]);
            assert!(across.abs() < scale && 0.0 < along && along < 1.0, "{case}");
            // The triangle 0, 1, z, its side from z to 1 the two radii.
            for (id, want) in [
                ("side_1", [zero, one]),
                ("side_z", [zero, z]),
                ("radius_z", [z, touch]),
                ("radius_1", [touch, one]),
            ] {
                let got = ends(id, &env);
                assert!(
                    limacon_near(got[0], want[0]) && limacon_near(got[1], want[1]),
                    "{case}: `{id}`"
                );
            }
        }
    }
}

/// The curve meets the unit circle at e^(±iφ) with φ = 2 asin k, where its two dots are. Found
/// on the figure's own curve, by bisection on its parameter for where |z| = 1. There, the
/// circle at z is as big as the circle at 1.
#[test]
fn limacon_tangency_meets_the_unit_circle_at_twice_asin_k() {
    use pencil_core::eval::frame_env;
    use std::f64::consts::PI;
    let figure = limacon_tangency();
    for k in LIMACON_KS {
        let env = frame_env(&figure, &limacon_tangency_inputs(k, 1.2)).unwrap();
        let phi = 2.0 * k.asin();
        // |z| is above 1 at the far crossing, t = 0, and below it at the near one, t = ±π.
        for (sign, index) in [(1.0, 0.0), (-1.0, 1.0)] {
            let (mut out, mut inside) = (0.0, sign * PI);
            for _ in 0..200 {
                let mid = (out + inside) / 2.0;
                let p = arc_point(&figure, &env, "limacon", mid);
                if p[0].hypot(p[1]) > 1.0 {
                    out = mid;
                } else {
                    inside = mid;
                }
            }
            let t = (out + inside) / 2.0;
            let p = arc_point(&figure, &env, "limacon", t);
            assert!(
                (p[1].atan2(p[0]) - sign * phi).abs() < 1e-12,
                "k = {k}: at {} for {}",
                p[1].atan2(p[0]),
                sign * phi
            );
            let dot = dots_instance_of(&figure, &env, "crossings", "self.sign.index", index);
            assert!(near(dot, p, 1e-12), "k = {k}: {dot:?} for {p:?}");
            // z there: the circle at z has the radius of the circle at 1.
            let there = frame_env(&figure, &limacon_tangency_inputs(k, t)).unwrap();
            assert!(
                (there.get("circle_z.r").unwrap() - k).abs() < 1e-12,
                "k = {k}"
            );
        }
    }
}

/// The handle sets only z's angle about 1, the blog's constraint: wherever the pointer is, z lands
/// on the curve at the pointer's angle about 1. Nothing else sets the angle, so as k changes z
/// keeps it and rides the curve. The view fits the curve, 0 and the circle at 1, so a drag leaves
/// it where it was, and a change of k refits it, as the site does.
#[test]
fn limacon_tangency_keeps_its_angle_as_k_changes() {
    use pencil_core::{eval::frame_env, frame::drag_value, frame::view_for};
    let composition = limacon_tangency_with(&[]);
    let figure = &composition.panels[0].figure;
    let (w, h) = (520, 440);
    // On a page: the handle on z sets the angle, so the angle has no slider and k has one. The
    // angle's binding, its default, reads no param, so setting k never hands it back to it.
    let info = composition.info();
    assert_eq!(
        info["handles"],
        serde_json::json!([{ "panel": 0, "mark": "z", "params": ["angle"] }])
    );
    let reads = |id: &str| {
        info["params"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["reads"]
            .clone()
    };
    assert_eq!(reads("angle"), serde_json::json!([]));
    assert_eq!(reads("k"), serde_json::json!([]));

    let start = limacon_tangency_inputs(0.665, 1.2);
    let view = view_for(figure, &start, w, h).unwrap();
    let device = |p: C| {
        (
            (p[0] - view.x[0]) / (view.x[1] - view.x[0]) * w as f64,
            (view.y[1] - p[1]) / (view.y[1] - view.y[0]) * h as f64,
        )
    };
    for pointer in [
        [2.5, 2.0],
        [-0.3, 0.4],
        [0.2, -0.6],
        [3.0, -1.5],
        [-0.5, 0.0],
    ] {
        let (dx, dy) = device(pointer);
        let set = drag_value(figure, &start, 0, w, h, dx, dy).unwrap();
        assert_eq!(set.len(), 1);
        assert_eq!(set[0].0, "angle");
        let angle = set[0].1;
        assert!(
            (angle - pointer[1].atan2(pointer[0] - 1.0)).abs() < 1e-9,
            "{pointer:?}: {angle}"
        );
        // The drag leaves the view as it was.
        let dragged = view_for(figure, &limacon_tangency_inputs(0.665, angle), w, h).unwrap();
        assert_eq!((dragged.x, dragged.y), (view.x, view.y), "{pointer:?}");
        // And as k changes, z keeps that angle about 1, on each k's curve.
        for k in LIMACON_KS {
            let env = frame_env(figure, &limacon_tangency_inputs(k, angle)).unwrap();
            let z = dot_at(figure, &env, "z");
            assert!(
                (z[1].atan2(z[0] - 1.0) - angle).abs() < 1e-12,
                "{pointer:?}, k = {k}"
            );
            assert!(limacon_near(z, limacon_by_bisection(k, angle)), "k = {k}");
        }
    }

    // The view for each k, whatever the angle: the curve, 0 and the circle at 1, with 7.5% of
    // their extent on each side, at the figure's shape, bounded here from 2000 points of the curve
    // found by bisection. The fit bounds the curve from 41 of its points, which can fall short of
    // its top and bottom, so the two agree to 0.2% of the width, and the whole curve is inside.
    let mut widths = Vec::new();
    let mut worst: f64 = 0.0;
    for k in LIMACON_KS {
        let views: Vec<_> = LIMACON_ANGLES
            .iter()
            .map(|a| view_for(figure, &limacon_tangency_inputs(k, *a), w, h).unwrap())
            .collect();
        assert!(
            views.iter().all(|v| (v.x, v.y) == (views[0].x, views[0].y)),
            "k = {k}"
        );
        let (mut x0, mut x1, mut y0, mut y1) = (0.0f64, 1.0 + k, -k, k);
        x0 = x0.min(1.0 - k);
        for j in 0..2000 {
            let p = limacon_by_bisection(k, j as f64 / 2000.0 * std::f64::consts::TAU);
            (x0, x1, y0, y1) = (x0.min(p[0]), x1.max(p[0]), y0.min(p[1]), y1.max(p[1]));
        }
        let (wide, tall) = ((x1 - x0) * 1.15, (y1 - y0) * 1.15);
        let aspect = h as f64 / w as f64;
        let (vw, vh) = if tall / wide > aspect {
            (tall / aspect, tall)
        } else {
            (wide, wide * aspect)
        };
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let want = [cx - vw / 2.0, cx + vw / 2.0, cy - vh / 2.0, cy + vh / 2.0];
        let got = [views[0].x[0], views[0].x[1], views[0].y[0], views[0].y[1]];
        assert!(
            x0 > got[0] && x1 < got[1] && y0 > got[2] && y1 < got[3],
            "k = {k}: {got:?} cuts off [{x0}, {x1}] × [{y0}, {y1}]"
        );
        for (g, want) in got.iter().zip(want) {
            worst = worst.max((g - want).abs() / vw);
        }
        widths.push(vw);
    }
    println!("the fit's window is off by {worst} of its width at most");
    assert!(worst < 2e-3, "off by {worst} of the width");
    // It widens as k grows and the far crossing goes out.
    assert!(widths.windows(2).all(|p| p[1] > p[0]), "{widths:?}");
}

/// Arrow keys move the pointer from z, and z goes to the curve at the pointer's new angle about 1,
/// as a drag would take it. At every place two or more of the four keys move it, and across the
/// range's seam at the near crossing, θ = ±π, where the angle wraps.
#[test]
fn limacon_tangencys_keys_move_z_along_the_curve() {
    use pencil_core::frame::{handle_places, nudge_value, view_for};
    use std::f64::consts::PI;
    let figure = limacon_tangency();
    let (w, h) = (520, 440);
    // A key moves a handle a hundredth of the figure's shorter side.
    let step = 4.4;
    let ways = [(-step, 0.0), (step, 0.0), (0.0, -step), (0.0, step)];
    let mut worst_against: f64 = 0.0;
    for k in [0.3, 0.665, 0.92] {
        for angle in LIMACON_ANGLES {
            let at = limacon_tangency_inputs(k, angle);
            let from = handle_places(&figure, &at, w, h).unwrap()[0].unwrap();
            let view = view_for(&figure, &at, w, h).unwrap();
            let world = |x: f64, y: f64| {
                [
                    view.x[0] + x / w as f64 * (view.x[1] - view.x[0]),
                    view.y[1] - y / h as f64 * (view.y[1] - view.y[0]),
                ]
            };
            let mut moved_any = 0;
            for (dx, dy) in ways {
                let case = format!("k = {k}, angle = {angle}, key ({dx}, {dy})");
                let set = nudge_value(&figure, &at, 0, w, h, dx, dy).unwrap().unwrap();
                assert_eq!(set[0].0, "angle", "{case}");
                let to_angle = set[0].1;
                // z goes to the curve at the angle about 1 of where the key moved the pointer to.
                let pointer = world(from.0 + dx, from.1 + dy);
                let want = pointer[1].atan2(pointer[0] - 1.0);
                assert!(
                    (to_angle - want).abs() < 1e-9,
                    "{case}: {to_angle} for {want}"
                );
                let to = handle_places(&figure, &limacon_tangency_inputs(k, to_angle), w, h)
                    .unwrap()[0]
                    .unwrap();
                let along = ((to.0 - from.0) * dx + (to.1 - from.1) * dy) / step;
                worst_against = worst_against.max(-along);
                if along > 0.5 {
                    moved_any += 1;
                }
            }
            // Some way is always along the curve.
            assert!(moved_any >= 2, "k = {k}, angle = {angle}: {moved_any}");
        }
        // At the near crossing, Down goes on below the axis, to an angle just over −π, and Up
        // back above it, just under π.
        for start in [PI, -PI] {
            let at = limacon_tangency_inputs(k, start);
            let down = nudge_value(&figure, &at, 0, w, h, 0.0, step)
                .unwrap()
                .unwrap()[0]
                .1;
            let up = nudge_value(&figure, &at, 0, w, h, 0.0, -step)
                .unwrap()
                .unwrap()[0]
                .1;
            assert!(
                -PI < down && down < -PI + 0.5,
                "k = {k}, from {start}: {down}"
            );
            assert!(PI - 0.5 < up && up < PI, "k = {k}, from {start}: {up}");
        }
    }
    // z goes by its angle about 1, not to the curve's nearest point, as on the site. Where the
    // curve runs nearly along the ray from 1, as near its dimple at k = 0.92, a key's small turn of
    // the angle carries z further along the curve than the key moved, and partly the other way:
    // 3.6 px against a 4.4 px key at most, here.
    println!("a key moves z against itself by {worst_against} px at most");
    assert!(worst_against < step, "{worst_against}");
}

/// What the readout says: (|z| + 1)/|z − 1| as its two numbers and their quotient, which is 1/k
/// wherever z is, to three places, as the site writes it, and a whole number whole.
#[test]
fn limacon_tangencys_readout_says_the_ratio_is_one_over_k() {
    use pencil_core::terms::Estimate;
    let composition = limacon_tangency_with(&[]);
    let written = |v: f64| {
        if (v - v.round()).abs() < 1e-9 {
            format!("{}", v.round())
        } else {
            format!("{v:.3}")
        }
    };
    for k in LIMACON_KS {
        for angle in LIMACON_ANGLES {
            let z = limacon_by_bisection(k, angle);
            let (sum, apart) = (z[0].hypot(z[1]) + 1.0, (z[0] - 1.0).hypot(z[1]));
            assert!((sum / apart - 1.0 / k).abs() < 1e-12 / k, "k = {k}");
            let said = composition
                .readouts(&limacon_tangency_inputs(k, angle), &Estimate)
                .unwrap();
            assert_eq!(said.len(), 1);
            assert_eq!(
                said[0].text,
                format!(
                    "$(|z| + 1)∕|z - 1| = {}∕{} = {} = 1∕k$",
                    written(sum),
                    written(apart),
                    written(1.0 / k)
                ),
                "k = {k}, angle = {angle}"
            );
        }
    }
    let start = composition
        .readouts(&limacon_tangency_inputs(0.665, 1.2), &Estimate)
        .unwrap();
    assert_eq!(
        start[0].text,
        "$(|z| + 1)∕|z - 1| = 4.450∕2.959 = 1.504 = 1∕k$"
    );
}

/// The four lengths sit clear of the triangle's lines, none touching one, each on the outside of
/// its own side, at 23 angles round the curve. Not where z is on the axis, at 0 or ±π, where the
/// triangle is flat, all its sides on one line, and has no outside.
#[test]
fn limacon_tangencys_lengths_sit_clear_of_the_lines() {
    use pencil_core::{eval::frame_env, frame::prepare, terms::Estimate};
    use std::f64::consts::PI;
    let figure = limacon_tangency();
    let (w, h) = (520, 440);
    let mut bad = Vec::new();
    let mut nearest = f64::INFINITY;
    let angles = (1..24)
        .filter(|j| *j != 12)
        .map(|j| j as f64 / 24.0 * 2.0 * PI - PI);
    for k in LIMACON_KS {
        for angle in angles.clone() {
            let inputs = limacon_tangency_inputs(k, angle);
            let env = frame_env(&figure, &inputs).unwrap();
            let frame = prepare(&figure, &inputs, w, h, 1.0).unwrap();
            let view = &frame.view;
            let device = |p: C| {
                [
                    (p[0] - view.x[0]) / (view.x[1] - view.x[0]) * w as f64,
                    (view.y[1] - p[1]) / (view.y[1] - view.y[0]) * h as f64,
                ]
            };
            let z = dot_at(&figure, &env, "z");
            let touch = [env.get("touch.x").unwrap(), env.get("touch.y").unwrap()];
            let (zero, one) = ([0.0, 0.0], [1.0, 0.0]);
            let lines = [[zero, one], [zero, z], [z, touch], [touch, one]].map(|l| l.map(device));
            for (id, side, opposite) in [
                ("length_k", [touch, one], zero),
                ("length_kz", [z, touch], zero),
                ("length_z", [zero, z], one),
                ("length_1", [zero, one], z),
            ] {
                let label = frame.labels.iter().find(|l| l.id == id).unwrap();
                let half = label.half(&Estimate);
                let center = [label.x, label.y];
                let clear = lines
                    .iter()
                    .map(|[a, b]| box_to_segment(center, half, *a, *b))
                    .fold(f64::INFINITY, f64::min);
                nearest = nearest.min(clear);
                let [a, b] = side.map(device);
                let outside = turn(a, b, center) * turn(a, b, device(opposite)) < 0.0;
                if clear <= 0.0 || !outside {
                    bad.push(format!(
                        "k = {k}, angle = {angle:.2}: `{id}` clear by {clear:.1}, outside: {outside}"
                    ));
                }
            }
        }
    }
    println!("the lengths are {nearest} px clear of the lines at least");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// How far a box, centered at `c` with these half sizes, is from the segment a–b: 0 if they meet.
fn box_to_segment(c: C, half: [f64; 2], a: C, b: C) -> f64 {
    // Sampled finely along the segment: the distance from each point to the box.
    (0..=400)
        .map(|i| {
            let t = i as f64 / 400.0;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let dx = ((p[0] - c[0]).abs() - half[0]).max(0.0);
            let dy = ((p[1] - c[1]).abs() - half[1]).max(0.0);
            dx.hypot(dy)
        })
        .fold(f64::INFINITY, f64::min)
}

fn power_views_with(more: &[&str]) -> pencil_core::Composition {
    let mut sheets = vec![
        square_read("theme.style"),
        square_read("022-power-views/plain.style"),
    ];
    sheets.extend(more.iter().map(|s| square_read(s)));
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(&square_read("022-power-views/power-views.pen"), &sheets).unwrap()
}

#[test]
fn power_views_ir_matches_golden() {
    let composition = power_views_with(&[]);
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/022-power-views/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

fn power_inputs(n: f64, z: C) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![
            ("n".to_string(), n),
            ("zx".to_string(), z[0]),
            ("zy".to_string(), z[1]),
        ],
    }
}

/// z across its rectangle: the site's start, each quadrant, |z| above 1 and below, the corner
/// where |z| is largest, the edge of the disk about 0 where it's smallest, the edge of the disk
/// about 1 where log z is shortest, on the unit circle, where log|z| is 0, and on and near the
/// negative real axis, where the angle is about a half turn and the most turns are in view.
const POWER_ZS: [C; 11] = [
    [0.94, 0.83],
    [1.6, 1.1],
    [-1.3, 0.4],
    [0.3, -0.75],
    [-0.5, -1.9],
    [2.4, 2.6 * (340.0 / 360.0) - 0.2],
    [0.25, 0.0],
    [1.0, 0.1],
    [0.0, 1.0],
    [-1.0, 0.05],
    [-1.0, 0.0],
];
/// n across its slider, both ends included.
const POWER_NS: [f64; 5] = [1.0, 2.0, 4.0, 7.0, 10.0];

/// zᵖ by repeated multiplication, or division for p below 0, apart from the figure's exp(p·log z).
fn power_of(z: C, p: i64) -> C {
    let mut w = [1.0, 0.0];
    for _ in 0..p.abs() {
        w = c_mul(w, z);
    }
    if p < 0 { c_div([1.0, 0.0], w) } else { w }
}

fn c_div(a: C, b: C) -> C {
    let d = b[0] * b[0] + b[1] * b[1];
    [
        (a[0] * b[0] + a[1] * b[1]) / d,
        (a[1] * b[0] - a[0] * b[1]) / d,
    ]
}

fn c_abs(a: C) -> f64 {
    a[0].hypot(a[1])
}

/// Within a part in 10¹² of how far the point is from 0, past 1: zᵖ reaches 10⁵ at n = 10.
fn power_near(a: C, b: C) -> bool {
    near(a, b, 1e-12 * (1.0 + c_abs(b)))
}

/// Every instance a collection draws this frame, each with its variables and `with` names set,
/// and what it makes.
fn instances(
    figure: &pencil_core::Figure,
    env: &pencil_core::eval::Env,
    id: &str,
) -> Vec<(
    pencil_core::eval::Env,
    Option<pencil_core::stroke::Instance>,
)> {
    use pencil_core::ir::Form;
    let Form::Many { vars, lets, shape } = mark_form(figure, id) else {
        panic!("`{id}` isn't a collection");
    };
    let mut out = Vec::new();
    let mut local = env.clone();
    let mut count = 0;
    pencil_core::stroke::for_each(vars, &mut local, &mut count, &mut |env| {
        let mut each = env.clone();
        let made = pencil_core::stroke::instance(lets, shape, &mut each)?;
        out.push((each, made));
        Ok(())
    })
    .unwrap();
    out
}

/// A curve's two ends, at its parameter's 0 and 1.
fn ends_of(figure: &pencil_core::Figure, env: &pencil_core::eval::Env, id: &str) -> [C; 2] {
    [0.0, 1.0].map(|t| arc_point(figure, env, id, t))
}

/// Each step is built from the last power, as the site builds it. Toward zⁿ, from w = zᵖ: an arrow
/// from 0 to a·w, a copies of w along it, then one from there to zᵖ⁺¹, b copies of i·w, square to
/// w. Toward z⁻ⁿ the same from 1/z = c + di: c·w, then on to zᵖ⁻¹. The first step, from 1, is drawn
/// stronger, and between them every power from z⁻ⁿ to zⁿ is reached from the one before, once.
/// The line joins the powers in order, and they're drawn in both views of the plane. All against
/// zᵖ by repeated multiplication, to a part in 10¹².
#[test]
fn power_views_steps_build_each_power_from_the_last() {
    use pencil_core::eval::frame_env;
    let composition = power_views_with(&[]);
    let steps = panel(&composition, "steps");
    let chain = panel(&composition, "chain");
    for z in POWER_ZS {
        for n in POWER_NS {
            let case = format!("z = {z:?}, n = {n}");
            let inputs = power_inputs(n, z);
            let env = frame_env(steps, &inputs).unwrap();
            let ni = n as i64;
            // The first step: a copies of 1, then b copies of i.
            let [from, corner] = ends_of(steps, &env, "first_real");
            assert!(near(from, [0.0, 0.0], 1e-15) && near(corner, [z[0], 0.0], 1e-15));
            let [corner_again, to] = ends_of(steps, &env, "first_imag");
            assert!(
                near(corner_again, corner, 1e-15) && near(to, z, 1e-15),
                "{case}"
            );
            // Each other step, its real part's arrow and its imaginary part's.
            let mut reached = vec![(0i64, 1i64)];
            let reals = instances(steps, &env, "real_steps");
            let imags = instances(steps, &env, "imag_steps");
            assert_eq!(reals.len(), imags.len(), "{case}");
            for ((real_env, _), (imag_env, _)) in reals.iter().zip(&imags) {
                let (s, j) = (real_env.get("s").unwrap(), real_env.get("j").unwrap());
                assert_eq!(
                    (s, j),
                    (imag_env.get("s").unwrap(), imag_env.get("j").unwrap())
                );
                let (s, p) = (s as i64, (s * j) as i64);
                let w = power_of(z, p);
                let m = if s > 0 { z } else { c_div([1.0, 0.0], z) };
                let [start, mid] = ends_of(steps, real_env, "real_steps");
                let [mid_again, end] = ends_of(steps, imag_env, "imag_steps");
                let want_mid = [m[0] * w[0], m[0] * w[1]];
                assert!(near(start, [0.0, 0.0], 1e-15), "{case}, p = {p}");
                assert!(power_near(mid, want_mid), "{case}, p = {p}: {mid:?}");
                assert!(power_near(mid_again, want_mid), "{case}, p = {p}");
                assert!(power_near(end, power_of(z, p + s)), "{case}, p = {p}");
                // The imaginary part is square to w and imag(m) times as long.
                let across = [end[0] - mid[0], end[1] - mid[1]];
                let scale = c_abs(w) * c_abs(w) * (1.0 + c_abs(m));
                assert!(
                    (across[0] * w[0] + across[1] * w[1]).abs() < 1e-12 * scale,
                    "{case}, p = {p}"
                );
                assert!(
                    (c_abs(across) - m[1].abs() * c_abs(w)).abs() < 1e-12 * (1.0 + c_abs(w)),
                    "{case}, p = {p}"
                );
                reached.push((p, s));
            }
            // Every step from 1 out to zⁿ and to z⁻ⁿ, once: 2n in all.
            reached.sort();
            let mut want: Vec<(i64, i64)> = (0..ni).map(|p| (p, 1)).collect();
            want.extend((0..ni).map(|j| (-j, -1)));
            want.sort();
            assert_eq!(reached, want, "{case}");
            // The line through the powers, in order.
            let joins = instances(steps, &env, "chain_line");
            assert_eq!(joins.len() as i64, 2 * ni, "{case}");
            for (each, _) in &joins {
                let p = each.get("p").unwrap() as i64;
                let [a, b] = ends_of(steps, each, "chain_line");
                assert!(power_near(a, power_of(z, p)), "{case}, p = {p}");
                assert!(power_near(b, power_of(z, p + 1)), "{case}, p = {p}");
            }
            // The powers, in both views of the plane.
            for figure in [steps, chain] {
                let env = frame_env(figure, &inputs).unwrap();
                let dots = instances(figure, &env, "power_dots");
                assert_eq!(dots.len() as i64, 2 * ni + 1, "{case}");
                for (each, made) in dots {
                    let p = each.get("p").unwrap() as i64;
                    let Some(pencil_core::stroke::Instance::Dot(at)) = made else {
                        panic!("{case}: a dot");
                    };
                    assert!(power_near(at, power_of(z, p)), "{case}, p = {p}");
                }
            }
        }
    }
}

/// The circle at zᵖ has radius k|zᵖ| with k = |z − 1|/(|z| + 1), so each touches the next: their
/// centers are |zᵖ|·|z − 1| apart, which is k|zᵖ| + k|zᵖ⁺¹|. Behind them, the faint circle about 0
/// through each power but 1, the blue dot at its length on the real axis, and the green one at its
/// direction on the unit circle. To a part in 10¹².
#[test]
fn power_views_circles_are_k_times_each_power_and_touch() {
    use pencil_core::{eval::frame_env, stroke::Instance};
    let composition = power_views_with(&[]);
    let chain = panel(&composition, "chain");
    for z in POWER_ZS {
        for n in POWER_NS {
            let case = format!("z = {z:?}, n = {n}");
            let env = frame_env(chain, &power_inputs(n, z)).unwrap();
            let ni = n as i64;
            let k = (z[0] - 1.0).hypot(z[1]) / (c_abs(z) + 1.0);
            let mut circles = Vec::new();
            for (each, made) in instances(chain, &env, "chain_circles") {
                let p = each.get("p").unwrap() as i64;
                let Some(Instance::Circle(center, r)) = made else {
                    panic!("{case}: a circle, not {made:?}");
                };
                let w = power_of(z, p);
                assert!(power_near(center, w), "{case}, p = {p}");
                assert!(
                    (r - k * c_abs(w)).abs() < 1e-12 * (1.0 + c_abs(w)),
                    "{case}, p = {p}"
                );
                circles.push((p, center, r));
            }
            assert_eq!(
                circles.iter().map(|c| c.0).collect::<Vec<_>>(),
                (-ni..=ni).collect::<Vec<_>>()
            );
            for pair in circles.windows(2) {
                let ((_, a, ra), (p, b, rb)) = (pair[0], pair[1]);
                let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
                assert!(
                    (apart - (ra + rb)).abs() < 1e-12 * (1.0 + c_abs(b)),
                    "{case}, p = {p}: {apart} for {}",
                    ra + rb
                );
            }
            // The faint circles about 0, through every power but 1.
            let mut radii: Vec<f64> = instances(chain, &env, "rings")
                .into_iter()
                .map(|(_, made)| match made {
                    Some(Instance::Circle(center, r)) => {
                        assert!(near(center, [0.0, 0.0], 1e-15), "{case}");
                        r
                    }
                    other => panic!("{case}: {other:?}"),
                })
                .collect();
            let mut want: Vec<f64> = (-ni..=ni)
                .filter(|p| *p != 0)
                .map(|p| c_abs(power_of(z, p)))
                .collect();
            radii.sort_by(f64::total_cmp);
            want.sort_by(f64::total_cmp);
            assert_eq!(radii.len(), want.len(), "{case}");
            for (got, want) in radii.iter().zip(&want) {
                assert!((got - want).abs() < 1e-12 * (1.0 + want), "{case}");
            }
            // Each power's length on the real axis, and its direction on the unit circle.
            let length = |w: C| [c_abs(w), 0.0];
            let direction = |w: C| [w[0] / c_abs(w), w[1] / c_abs(w)];
            for (id, of) in [
                ("lengths", &length as &dyn Fn(C) -> C),
                ("directions", &direction),
            ] {
                let dots = instances(chain, &env, id);
                assert_eq!(dots.len() as i64, 2 * ni + 1, "{case}");
                for (each, made) in dots {
                    let p = each.get("p").unwrap() as i64;
                    let Some(Instance::Dot(at)) = made else {
                        panic!("{case}: a dot");
                    };
                    assert!(power_near(at, of(power_of(z, p))), "{case}, `{id}` {p}");
                }
            }
        }
    }
}

/// The spiral zᵗ = exp(t·log z) runs from z⁻ⁿ to zⁿ through every power between, at its whole t,
/// and the line it's drawn as passes within a tenth of a pixel of each power in view. Every
/// point it's drawn through is zᵗ at its t: |z|ᵗ long, at t·arg z.
#[test]
fn power_views_spiral_runs_through_every_power() {
    use pencil_core::{eval::frame_env, frame::view_for, ir::Form, stroke::sample_arc};
    let composition = power_views_with(&[]);
    let chain = panel(&composition, "chain");
    let Form::Parametric(arc) = mark_form(chain, "spiral") else {
        panic!("the spiral is a parametric curve");
    };
    let (w, h) = (900, 850);
    let mut worst: f64 = 0.0;
    for z in POWER_ZS {
        for n in POWER_NS {
            let case = format!("z = {z:?}, n = {n}");
            let inputs = power_inputs(n, z);
            let env = frame_env(chain, &inputs).unwrap();
            let ni = n as i64;
            for p in -ni..=ni {
                let at = arc_point(chain, &env, "spiral", p as f64);
                assert!(power_near(at, power_of(z, p)), "{case}, p = {p}");
            }
            let view = view_for(chain, &inputs, w, h).unwrap();
            let device = |q: C| {
                [
                    (q[0] - view.x[0]) / (view.x[1] - view.x[0]) * w as f64,
                    (view.y[1] - q[1]) / (view.y[1] - view.y[0]) * h as f64,
                ]
            };
            let sampled = sample_arc(arc, &env, &view, w, h).unwrap();
            let (modulus, angle) = (c_abs(z).ln(), z[1].atan2(z[0]));
            for (line, params) in sampled.pieces.iter().zip(&sampled.params) {
                for (q, t) in line.iter().zip(params) {
                    assert!((-n..=n).contains(t), "{case}: t = {t}");
                    let want = [
                        (t * modulus).exp() * (t * angle).cos(),
                        (t * modulus).exp() * (t * angle).sin(),
                    ];
                    assert!(power_near(*q, want), "{case}, t = {t}");
                }
            }
            for p in -ni..=ni {
                let at = device(power_of(z, p));
                if !(0.0..=w as f64).contains(&at[0]) || !(0.0..=h as f64).contains(&at[1]) {
                    continue;
                }
                let nearest = sampled
                    .pieces
                    .iter()
                    .flat_map(|line| line.windows(2))
                    .map(|pair| {
                        let [a, b] = [device(pair[0]), device(pair[1])];
                        let d = [b[0] - a[0], b[1] - a[1]];
                        let along = (((at[0] - a[0]) * d[0] + (at[1] - a[1]) * d[1])
                            / (d[0] * d[0] + d[1] * d[1]).max(1e-300))
                        .clamp(0.0, 1.0);
                        (a[0] + along * d[0] - at[0]).hypot(a[1] + along * d[1] - at[1])
                    })
                    .fold(f64::INFINITY, f64::min);
                worst = worst.max(nearest);
            }
        }
    }
    println!("the spiral's line passes {worst} px from a power at most");
    assert!(worst < 0.1, "{worst} px");
}

/// zᵗ = exp(t·log z), so its velocity at t = 0, where it passes 1, is log z: the line through 1
/// along log z is its tangent there, and the arrow on it runs from 1 to 1 + log z. Found by a
/// central difference on the figure's own curve, to a part in 10⁸. And z as a length and an
/// angle: the arrow from 0 to z, and the arc from the real axis to arg z.
#[test]
fn power_views_log_z_is_the_spirals_tangent_at_one() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form};
    let composition = power_views_with(&[]);
    let chain = panel(&composition, "chain");
    for z in POWER_ZS {
        let case = format!("z = {z:?}");
        let env = frame_env(chain, &power_inputs(4.0, z)).unwrap();
        let log_z = [c_abs(z).ln(), z[1].atan2(z[0])];
        let h = 1e-5;
        let [ahead, behind] = [h, -h].map(|t| arc_point(chain, &env, "spiral", t));
        let velocity = [
            (ahead[0] - behind[0]) / (2.0 * h),
            (ahead[1] - behind[1]) / (2.0 * h),
        ];
        assert!(
            near(arc_point(chain, &env, "spiral", 0.0), [1.0, 0.0], 1e-15),
            "{case}"
        );
        assert!(
            near(velocity, log_z, 1e-8 * c_abs(log_z)),
            "{case}: {velocity:?}"
        );
        let [from, to] = ends_of(chain, &env, "log_step");
        assert!(near(from, [1.0, 0.0], 1e-15), "{case}");
        assert!(near(to, [1.0 + log_z[0], log_z[1]], 1e-14), "{case}");
        // The tangent line: both of its ends on the line through 1 along log z, either side of 1.
        let Form::Polyline { points, .. } = mark_form(chain, "tangent") else {
            panic!("the tangent is a line");
        };
        let ends: Vec<C> = points
            .iter()
            .map(|q| [real(&q[0], &env).unwrap() - 1.0, real(&q[1], &env).unwrap()])
            .collect();
        for e in &ends {
            let cross = e[0] * log_z[1] - e[1] * log_z[0];
            assert!(cross.abs() < 1e-12 * c_abs(*e) * c_abs(log_z), "{case}");
        }
        let along: Vec<f64> = ends
            .iter()
            .map(|e| e[0] * log_z[0] + e[1] * log_z[1])
            .collect();
        assert!(
            along[0] * along[1] < 0.0,
            "{case}: the line runs both ways from 1"
        );
        // z as a length and an angle.
        let [from, to] = ends_of(chain, &env, "modulus");
        assert!(
            near(from, [0.0, 0.0], 1e-15) && near(to, z, 1e-15),
            "{case}"
        );
        let Form::Parametric(arc) = mark_form(chain, "angle_arc") else {
            panic!("an arc");
        };
        let range = [0, 1].map(|i| real(&arc.range[i], &env).unwrap());
        assert_eq!(range[0], 0.0);
        assert!((range[1] - log_z[1]).abs() < 1e-15, "{case}");
        let radius = env.get("arc_radius").unwrap();
        for t in [0.0, 0.3, 0.5, 1.0].map(|f| f * log_z[1]) {
            let q = arc_point(chain, &env, "angle_arc", t);
            assert!(
                near(q, [radius * t.cos(), radius * t.sin()], 1e-15),
                "{case}"
            );
        }
        // 20 px of the site's 360 across 5.2.
        assert!((radius * 360.0 / 5.2 - 20.0).abs() < 1e-12);
    }
}

/// The log view is the log of the steps: each power zᵖ at p·log z, its angle counting on past
/// a half turn and not wrapped, and each step from it log|z| across, to the log of |z|·zᵖ, the
/// point on zᵖ's ray as far out as zᵖ⁺¹, then arg z up to (p + 1)·log z. The first step is the
/// stronger one. The blue dots are the logs of the plane's lengths, on the real axis, the green
/// ones its directions, on the imaginary axis, and each faint circle's log is a vertical line at
/// its log length. Against zᵖ by repeated multiplication, through exp, to a part in 10¹².
#[test]
fn power_views_log_space_is_the_log_of_the_steps() {
    use pencil_core::{eval::frame_env, eval::real, ir::Form, stroke::Instance};
    let composition = power_views_with(&[]);
    let logs = panel(&composition, "log_view");
    let chain = panel(&composition, "chain");
    for z in POWER_ZS {
        for n in POWER_NS {
            let case = format!("z = {z:?}, n = {n}");
            let env = frame_env(logs, &power_inputs(n, z)).unwrap();
            let ni = n as i64;
            let log_z = [c_abs(z).ln(), z[1].atan2(z[0])];
            let at = |p: f64| [p * log_z[0], p * log_z[1]];
            let log_near = |a: C, b: C| near(a, b, 1e-12 * (1.0 + c_abs(b)));
            for (each, made) in instances(logs, &env, "log_powers") {
                let p = each.get("p").unwrap();
                let Some(Instance::Dot(q)) = made else {
                    panic!("{case}: a dot")
                };
                assert!(log_near(q, at(p)), "{case}, p = {p}");
                assert!(
                    power_near(c_exp(q), power_of(z, p as i64)),
                    "{case}, p = {p}"
                );
            }
            let mut steps = vec![(
                0.0,
                ends_of(logs, &env, "log_first_run"),
                ends_of(logs, &env, "log_first_rise"),
            )];
            let runs = instances(logs, &env, "log_runs");
            let rises = instances(logs, &env, "log_rises");
            assert_eq!(runs.len(), rises.len());
            for ((run_env, _), (rise_env, _)) in runs.iter().zip(&rises) {
                let p = run_env.get("p").unwrap();
                assert_eq!(p, rise_env.get("p").unwrap());
                steps.push((
                    p,
                    ends_of(logs, run_env, "log_runs"),
                    ends_of(logs, rise_env, "log_rises"),
                ));
            }
            let mut reached = Vec::new();
            for (p, [from, corner], [corner_again, to]) in steps {
                let case = format!("{case}, p = {p}");
                assert!(log_near(from, at(p)), "{case}");
                assert!(log_near(corner, [at(p)[0] + log_z[0], at(p)[1]]), "{case}");
                assert!(log_near(corner_again, corner), "{case}");
                assert!(log_near(to, at(p + 1.0)), "{case}");
                // In the plane: |z|·zᵖ, on zᵖ's ray as far out as zᵖ⁺¹, then zᵖ⁺¹.
                let w = power_of(z, p as i64);
                assert!(
                    power_near(c_exp(corner), [c_abs(z) * w[0], c_abs(z) * w[1]]),
                    "{case}"
                );
                assert!(power_near(c_exp(to), power_of(z, p as i64 + 1)), "{case}");
                reached.push(p as i64);
            }
            reached.sort();
            assert_eq!(reached, (-ni..ni).collect::<Vec<_>>(), "{case}");
            let Form::Polyline { points, .. } = mark_form(logs, "log_line") else {
                panic!("a segment")
            };
            let [a, b] = [0, 1].map(|i| [0, 1].map(|j| real(&points[i][j], &env).unwrap()));
            assert!(log_near(a, at(-n)) && log_near(b, at(n)), "{case}");
            // The plane's lengths and directions, through log.
            let chain_env = frame_env(chain, &power_inputs(n, z)).unwrap();
            for (log_id, plane_id) in [("log_lengths", "lengths"), ("log_angles", "directions")] {
                let logged = instances(logs, &env, log_id);
                let plane = instances(chain, &chain_env, plane_id);
                assert_eq!(logged.len(), plane.len());
                for ((_, l), (_, q)) in logged.into_iter().zip(plane) {
                    let (Some(Instance::Dot(l)), Some(Instance::Dot(q))) = (l, q) else {
                        panic!("{case}: dots")
                    };
                    assert!(power_near(c_exp(l), q), "{case}, `{log_id}`");
                }
            }
            // The faint lines at each power's log length but 1's, ±j·log|z|, the view's height.
            let tall = env.get("tall").unwrap();
            let mut xs: Vec<f64> = instances(logs, &env, "log_rings")
                .iter()
                .map(|(each, _)| {
                    let [bottom, top] =
                        [-tall, tall].map(|t| arc_point(logs, each, "log_rings", t));
                    assert_eq!(bottom[0], top[0]);
                    assert_eq!((bottom[1], top[1]), (-tall, tall));
                    bottom[0]
                })
                .collect();
            xs.sort_by(f64::total_cmp);
            let mut want: Vec<f64> = (-ni..=ni)
                .filter(|p| *p != 0)
                .map(|p| c_abs(power_of(z, p)).ln())
                .collect();
            want.sort_by(f64::total_cmp);
            assert_eq!(xs.len(), want.len());
            for (x, want) in xs.iter().zip(want) {
                assert!((x - want).abs() < 1e-12 * (1.0 + want.abs()), "{case}");
            }
        }
    }
}

/// The log view refits to n and to z as the site's does: the line from z⁻ⁿ to zⁿ with a fifth of it
/// again around, and at least 0.36 either side of 0, at the panel's shape, 360 by 340. The dashed
/// lines across are at every whole turn in view and no others, as wide as the view, and each has
/// its label, at the view's left edge above it; every other label is hidden. There are six turns
/// at most each way, so the twelve labels written are enough: half the view is 1.2·n·|arg z| tall
/// at most, 12π at n = 10 and arg z = π, or 1.2·n·|log|z|| times the shape, which is less: 15.7 at
/// most, where |z| is 0.25.
#[test]
fn power_views_log_view_frames_the_line_and_marks_whole_turns() {
    use pencil_core::{eval::frame_env, frame::prepare, frame::view_for};
    use std::f64::consts::TAU;
    let composition = power_views_with(&[]);
    let logs = panel(&composition, "log_view");
    let (w, h) = (900, 850);
    let aspect = 340.0 / 360.0;
    let mut most = 0;
    let mut edge_labels = 0;
    for z in POWER_ZS {
        for n in POWER_NS {
            let case = format!("z = {z:?}, n = {n}");
            let inputs = power_inputs(n, z);
            let env = frame_env(logs, &inputs).unwrap();
            let (run, rise) = (c_abs(z).ln(), z[1].atan2(z[0]));
            // The site's frameLog.
            let half = (n * run).abs().max((n * rise).abs() / aspect).max(0.3) * 1.2;
            let hy = half * aspect;
            let view = view_for(logs, &inputs, w, h).unwrap();
            for (got, want) in [view.x[0], view.x[1], view.y[0], view.y[1]]
                .iter()
                .zip([-half, half, -hy, hy])
            {
                assert!((got - want).abs() < 1e-12 * half, "{case}: {view:?}");
            }
            // The whole turns in view, both ways.
            let turns: Vec<i64> = (1..=10).filter(|m| *m as f64 * TAU <= hy).collect();
            most = most.max(turns.len());
            let mut drawn: Vec<i64> = instances(logs, &env, "turn_lines")
                .iter()
                .map(|(each, _)| {
                    let [left, right] =
                        [-half, half].map(|t| arc_point(logs, each, "turn_lines", t));
                    assert!((left[1] - right[1]).abs() < 1e-12, "{case}");
                    assert!((left[0] - view.x[0]).abs() < 1e-12 * half, "{case}");
                    assert!((right[0] - view.x[1]).abs() < 1e-12 * half, "{case}");
                    let m = left[1] / TAU;
                    assert!((m - m.round()).abs() < 1e-12, "{case}: {m}");
                    m.round() as i64
                })
                .collect();
            drawn.sort();
            let mut want: Vec<i64> = turns.iter().flat_map(|m| [-m, *m]).collect();
            want.sort();
            assert_eq!(drawn, want, "{case}");
            // Their labels, by the left edge, above their lines.
            let frame = prepare(logs, &inputs, w, h, 1.0).unwrap();
            let scale = w as f64 / (view.x[1] - view.x[0]);
            for m in 1..=6i64 {
                for (way, sign, sign_text) in [("up", 1, "+"), ("down", -1, "−")] {
                    let id = format!("turn_{way}_{m}");
                    let Some(label) = frame.labels.iter().find(|l| l.id == id) else {
                        assert!(!turns.contains(&m), "{case}: `{id}` hidden");
                        continue;
                    };
                    assert!(turns.contains(&m), "{case}: `{id}` shown");
                    let plural = if m == 1 { "" } else { "s" };
                    assert_eq!(label.text, format!("{sign_text}{m} turn{plural}"));
                    let line = (view.y[1] - (sign * m) as f64 * TAU) * scale;
                    assert!(
                        label.x > 0.0 && label.x < 0.1 * w as f64,
                        "{case}: `{id}` at {}",
                        label.x
                    );
                    // Above its line, but for a line at the top of the view, where the label
                    // stays in the panel, under it. The site's is cut off there.
                    let room = line > 0.06 * h as f64;
                    assert!(
                        (label.y - line).abs() < 0.06 * h as f64 && (label.y < line || !room),
                        "{case}: `{id}` at {} for {line}",
                        label.y
                    );
                    edge_labels += usize::from(!room);
                }
            }
        }
    }
    // Five turns each way at z = −1 + 0.05i and n = 10, the most a case here reaches. Only z = 0.25
    // at n = 4 puts a turn right at the view's edge.
    assert_eq!(most, 5);
    println!("{edge_labels} labels with a line at the view's edge");
    // Where the most can be, as far left as z goes, at the most steps: never a seventh.
    let y_top = 2.6 * aspect - 0.2;
    for z in [
        [-1.0, 0.0],
        [-2.4, 0.0],
        [-0.25, 0.0],
        [0.25, 0.0],
        [2.4, y_top],
        [-2.4, -y_top],
    ] {
        let env = frame_env(logs, &power_inputs(10.0, z)).unwrap();
        let turns = env.get("turns").unwrap();
        assert!(turns <= 6.0, "z = {z:?}: {turns}");
    }
}

/// The site's clampZ: into the rectangle, then out of the disk about 0 of radius 0.25 and the disk
/// about 1 of radius 0.1, along the radius. Written from the site, apart from the figure.
fn site_clamp(p: C) -> C {
    let (x_max, y_max) = (2.6 - 0.2, 2.6 * (340.0 / 360.0) - 0.2);
    let mut q = [p[0].clamp(-x_max, x_max), p[1].clamp(-y_max, y_max)];
    let r = q[0].hypot(q[1]);
    if r < 0.25 {
        let r = if r == 0.0 { 1.0 } else { r };
        q = [q[0] / r * 0.25, q[1] / r * 0.25];
    }
    let d = (q[0] - 1.0).hypot(q[1]);
    if d < 0.1 {
        let d = if d == 0.0 { 1.0 } else { d };
        q = [1.0 + (q[0] - 1.0) / d * 0.1, q[1] / d * 0.1];
    }
    q
}

/// Each view of the plane, with its handle, at 2.5 times its design size.
fn plane_views(composition: &pencil_core::Composition) -> [(&pencil_core::Figure, u32, u32); 2] {
    [
        (panel(composition, "steps"), 1830, 732),
        (panel(composition, "chain"), 900, 850),
    ]
}

/// Pointers across the plane and past the rectangle, inside each disk and on its edge.
fn drag_pointers() -> Vec<C> {
    let mut out = Vec::new();
    for i in 0..=24 {
        for j in 0..=20 {
            out.push([-3.0 + 6.0 * i as f64 / 24.0, -2.8 + 5.6 * j as f64 / 20.0]);
        }
    }
    for k in 0..16 {
        let a = k as f64 / 16.0 * std::f64::consts::TAU + 0.1;
        for r in [0.01, 0.12, 0.2499, 0.25] {
            out.push([r * a.cos(), r * a.sin()]);
        }
        for r in [0.01, 0.05, 0.0999, 0.1] {
            out.push([1.0 + r * a.cos(), r * a.sin()]);
        }
    }
    out
}

/// A drag in either view sets z to the site's clampZ of the pointer: kept in the rectangle 0.2
/// inside the plane's view, and out of both disks, pushed along the radius, but for a pointer
/// right on either center. To 1e-9, from device pixels and back. The pointers include both
/// centers exactly, and the site's order, the rectangle before the disks, agrees with the
/// figure's, the disks before the ranges, since the disks are clear of the rectangle's edges.
#[test]
fn power_views_drag_keeps_z_in_its_rectangle_and_out_of_both_disks() {
    use pencil_core::frame::{drag_value, view_for};
    let composition = power_views_with(&[]);
    let start = power_inputs(4.0, [0.94, 0.83]);
    let y_top = 2.6 * (340.0 / 360.0) - 0.2;
    let get = |set: &[(String, f64)], name: &str| set.iter().find(|(n, _)| n == name).unwrap().1;
    for (figure, w, h) in plane_views(&composition) {
        let view = view_for(figure, &start, w, h).unwrap();
        for pointer in drag_pointers() {
            let dx = (pointer[0] - view.x[0]) / (view.x[1] - view.x[0]) * w as f64;
            let dy = (view.y[1] - pointer[1]) / (view.y[1] - view.y[0]) * h as f64;
            let set = drag_value(figure, &start, 0, w, h, dx, dy).unwrap();
            assert_eq!(set.len(), 2);
            let z = [get(&set, "zx"), get(&set, "zy")];
            // The site leaves a pointer right on 0 at 0, where z has no log, and one right on 1
            // at 1, where k is 0 and log z is 0. The figure takes each out along 1.
            let want = match pointer {
                [0.0, 0.0] => [0.25, 0.0],
                [1.0, 0.0] => [1.1, 0.0],
                _ => site_clamp(pointer),
            };
            assert!(near(z, want, 1e-9), "{pointer:?}: {z:?} for {want:?}");
            assert!(
                z[0].abs() <= 2.4 + 1e-12 && z[1].abs() <= y_top + 1e-12,
                "{pointer:?}"
            );
            assert!(c_abs(z) >= 0.25 - 1e-12, "{pointer:?}: {z:?}");
            assert!(
                (z[0] - 1.0).hypot(z[1]) >= 0.1 - 1e-12,
                "{pointer:?}: {z:?}"
            );
        }
    }
}

/// z is dragged in either view of the plane, a handle in each, and a pointer at the same point of
/// the plane in either sets the same z, to 1e-9. Neither view moves with z, and the log view,
/// which has no handle, refits to it, as the site's does on every drag. The views of the plane
/// are the site's: 2.6 either side of 0 across the pair's, and the strip as tall, 2.5 times as wide.
#[test]
fn power_views_a_drag_in_either_plane_sets_the_same_z() {
    use pencil_core::frame::{drag_value, view_for};
    let composition = power_views_with(&[]);
    let info = composition.info();
    assert_eq!(
        info["handles"],
        serde_json::json!([
            { "panel": 0, "mark": "z", "params": ["zx", "zy"] },
            { "panel": 1, "mark": "z", "params": ["zx", "zy"] },
        ])
    );
    let start = power_inputs(4.0, [0.94, 0.83]);
    let views = plane_views(&composition);
    let logs = panel(&composition, "log_view");
    for pointer in drag_pointers().into_iter().step_by(7) {
        let set: Vec<Vec<(String, f64)>> = views
            .iter()
            .map(|(figure, w, h)| {
                let view = view_for(figure, &start, *w, *h).unwrap();
                let dx = (pointer[0] - view.x[0]) / (view.x[1] - view.x[0]) * *w as f64;
                let dy = (view.y[1] - pointer[1]) / (view.y[1] - view.y[0]) * *h as f64;
                drag_value(figure, &start, 0, *w, *h, dx, dy).unwrap()
            })
            .collect();
        for ((a, x), (b, y)) in set[0].iter().zip(&set[1]) {
            assert_eq!(a, b);
            assert!((x - y).abs() < 1e-9, "{pointer:?}: {a} is {x} and {y}");
        }
        let z = [set[0][0].1, set[0][1].1];
        let moved = power_inputs(4.0, z);
        for (figure, w, h) in &views {
            let before = view_for(figure, &start, *w, *h).unwrap();
            let after = view_for(figure, &moved, *w, *h).unwrap();
            assert_eq!((before.x, before.y), (after.x, after.y));
        }
        let (run, rise) = (c_abs(z).ln(), z[1].atan2(z[0]));
        let half = (4.0 * run)
            .abs()
            .max((4.0 * rise).abs() / (340.0 / 360.0))
            .max(0.3)
            * 1.2;
        let view = view_for(logs, &moved, 900, 850).unwrap();
        assert!((view.x[1] - half).abs() < 1e-12 * half, "{pointer:?}");
    }
    let y = 2.6 * (340.0 / 360.0);
    for ((figure, w, h), want) in views
        .iter()
        .zip([[-2.5 * y, 2.5 * y, -y, y], [-2.6, 2.6, -y, y]])
    {
        let view = view_for(figure, &start, *w, *h).unwrap();
        let got = [view.x[0], view.x[1], view.y[0], view.y[1]];
        for (got, want) in got.iter().zip(want) {
            assert!((got - want).abs() < 1e-12, "{view:?}");
        }
    }
}

/// Arrow keys move z the way they point in either view, through the same handle, and at the
/// rectangle's corners the two that would leave it do nothing. Next to the disk about 0, a key
/// toward it stops z on its edge.
#[test]
fn power_views_keys_move_z_their_way() {
    use pencil_core::frame::{handle_places, nudge_value};
    let composition = power_views_with(&[]);
    let y_top = 2.6 * (340.0 / 360.0) - 0.2;
    let get = |set: &[(String, f64)], name: &str| set.iter().find(|(n, _)| n == name).unwrap().1;
    for (figure, w, h) in plane_views(&composition) {
        // A hundredth of the panel's shorter side.
        let step = h.min(w) as f64 / 100.0;
        let ways = [(-step, 0.0), (step, 0.0), (0.0, -step), (0.0, step)];
        for (z, stuck) in [
            ([0.94, 0.83], [false; 4]),
            ([-1.3, 0.4], [false; 4]),
            ([2.4, y_top], [false, true, true, false]),
            ([-2.4, -y_top], [true, false, false, true]),
        ] {
            let at = power_inputs(4.0, z);
            let from = handle_places(figure, &at, w, h).unwrap()[0].unwrap();
            for ((dx, dy), stuck) in ways.into_iter().zip(stuck) {
                let case = format!("z = {z:?} by ({dx}, {dy}), {w}×{h}");
                let set = nudge_value(figure, &at, 0, w, h, dx, dy).unwrap().unwrap();
                if stuck {
                    assert!(set.is_empty(), "{case}: {set:?}");
                    continue;
                }
                let moved = power_inputs(4.0, [get(&set, "zx"), get(&set, "zy")]);
                let to = handle_places(figure, &moved, w, h).unwrap()[0].unwrap();
                let along = ((to.0 - from.0) * dx + (to.1 - from.1) * dy) / step;
                let across = ((to.0 - from.0) * dy - (to.1 - from.1) * dx).abs() / step;
                assert!(
                    (along - step).abs() < 1e-6 && across < 1e-6,
                    "{case}: {along}, {across}"
                );
            }
        }
        // Just right of the disk about 0, Left stops z on its edge.
        let at = power_inputs(4.0, [0.27, 0.0]);
        let set = nudge_value(figure, &at, 0, w, h, -step, 0.0)
            .unwrap()
            .unwrap();
        let z = [get(&set, "zx"), get(&set, "zy")];
        assert!(near(z, [0.25, 0.0], 1e-12), "{w}×{h}: {z:?}");
    }
}

/// The readout says z, |z|, arg z in degrees and in radians, and the line's slope in the log
/// view, arg z / log|z|, each to two places as the site writes them, worked out here from z.
/// Where |z| is 1 the line is upright and has no slope, and the readout is `—`, where the site
/// says Infinity.
#[test]
fn power_views_readout_says_z_its_length_angle_and_slope() {
    use pencil_core::terms::Estimate;
    let composition = power_views_with(&[]);
    let two = |v: f64| {
        let text = if (v - v.round()).abs() < 1e-9 {
            // 0, not −0.
            format!("{}", v.round() + 0.0)
        } else {
            format!("{v:.2}")
        };
        text.replace('-', "−")
    };
    for z in POWER_ZS {
        let said = composition
            .readouts(&power_inputs(4.0, z), &Estimate)
            .unwrap();
        let texts: Vec<&str> = said.iter().map(|r| r.text.as_str()).collect();
        let (length, angle) = (c_abs(z), z[1].atan2(z[0]));
        let complex = match (z[0], z[1]) {
            (x, y) if y.abs() < 0.005 => two(x),
            (x, 1.0) if x.abs() < 0.005 => "i".to_string(),
            (x, y) if x.abs() < 0.005 => format!("{}i", two(y)),
            (x, y) if y < 0.0 => format!("{} − {}i", two(x), two(-y)),
            (x, y) => format!("{} + {}i", two(x), two(y)),
        };
        let slope = angle / length.ln();
        let slope = if slope.is_finite() {
            format!("slope $= arg z∕log|z| = {}$", two(slope))
        } else {
            "—".to_string()
        };
        assert_eq!(
            texts,
            [
                format!("$z = {complex}$"),
                format!("$|z| = {}$", two(length)),
                format!(
                    "$arg z = {}° = {}$",
                    two(angle.to_degrees().round()),
                    two(angle)
                ),
                slope,
            ],
            "z = {z:?}"
        );
    }
}

fn follow_pixel_with(more: &[&str]) -> pencil_core::Composition {
    let mut sheets = vec![
        square_read("theme.style"),
        square_read("021-follow-pixel/plain.style"),
    ];
    sheets.extend(more.iter().map(|s| square_read(s)));
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(&square_read("021-follow-pixel/follow-pixel.pen"), &sheets).unwrap()
}

#[test]
fn follow_pixel_ir_matches_golden() {
    let composition = follow_pixel_with(&[]);
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/021-follow-pixel/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// Panels of different sizes: the spiral and the grid side by side, and the close-up under both,
/// across the two columns and the gap, at the site's 2.5 to 1, under either sheet. Each place is
/// `x y width height` in design pixels.
#[test]
fn follow_pixels_close_up_spans_both_panels_under_them() {
    let places = |composition: &pencil_core::Composition| -> Vec<(String, [f64; 4])> {
        let [w, h] = composition.size;
        composition
            .panels
            .iter()
            .map(|p| {
                let [x, y, pw, ph] = p.rect;
                let at = [x * w, y * h, pw * w, ph * h].map(|v| (v * 1e9).round() / 1e9);
                (p.id.clone(), at)
            })
            .collect()
    };
    let wide = follow_pixel_with(&[]);
    assert_eq!(wide.size, [812.0, 768.8]);
    assert_eq!(
        places(&wide),
        [
            ("spiral".to_string(), [0.0, 26.0, 400.0, 380.0]),
            ("grid".to_string(), [412.0, 26.0, 400.0, 380.0]),
            ("close".to_string(), [0.0, 444.0, 812.0, 324.8]),
        ]
    );
    let narrow = follow_pixel_with(&["021-follow-pixel/narrow.style"]);
    assert_eq!(narrow.size, [344.0, 345.6]);
    assert_eq!(
        places(&narrow),
        [
            ("spiral".to_string(), [0.0, 20.0, 168.0, 160.0]),
            ("grid".to_string(), [176.0, 20.0, 168.0, 160.0]),
            ("close".to_string(), [0.0, 208.0, 344.0, 137.6]),
        ]
    );
}

fn follow_inputs(w: C) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![("wx".to_string(), w[0]), ("wy".to_string(), w[1])],
    }
}

/// The window w moves in, the site's: half its width and half its height.
const FOLLOW_WINDOW: C = [1.25, 1.1];

/// Each panel's design size, at five times it, so the close-up keeps its 2.5 to 1 exactly.
const FOLLOW_SCALE: f64 = 5.0;
fn follow_size(composition: &pencil_core::Composition, id: &str) -> (u32, u32) {
    let p = composition.panels.iter().find(|p| p.id == id).unwrap();
    let [w, h] = composition.size;
    (
        (p.rect[2] * w * FOLLOW_SCALE).round() as u32,
        (p.rect[3] * h * FOLLOW_SCALE).round() as u32,
    )
}

/// The site's solver for the skew, `solveDoyleSkew` in its `doyle.ts`, ported: Newton's method on
/// the two equations that say the neighbors along 1, ω and 1 + ω touch the circle at 1 alike, with
/// its Jacobian by central differences, from no shear and near-correct growth.
fn site_skew(p: f64, q: f64) -> (f64, f64, f64) {
    use std::f64::consts::PI;
    let s3 = 3f64.sqrt();
    let n2 = p * p - p * q + q * q;
    let re = move |x: f64, y: f64| ((p + q) * y + s3 * (q - p) * x) * PI / n2;
    let im = move |x: f64, y: f64| -(s3 * (p - q) * y + (p + q) * x) * PI / n2;
    let k2 = move |x: f64, y: f64, mu: f64, nu: f64| {
        let r = re(x, y);
        let s = 1.0 / (mu * mu + 1.0);
        let rho = (nu * s * r).exp();
        let theta = nu * mu * s * r + im(x, y);
        (rho * rho - 2.0 * rho * theta.cos() + 1.0) / (rho + 1.0).powi(2)
    };
    let (w, w1) = ([-0.5, s3 / 2.0], [0.5, s3 / 2.0]);
    let f = move |mu: f64, nu: f64| {
        let kw1 = k2(w1[0], w1[1], mu, nu);
        [k2(w[0], w[1], mu, nu) - kw1, k2(1.0, 0.0, mu, nu) - kw1]
    };
    let (mut mu, mut nu) = (0.0, (PI * PI / (6.0 * n2)).exp());
    for _ in 0..30 {
        let h = 1e-7 * nu.abs().max(1.0);
        let [fv, gv] = f(mu, nu);
        let ([fm1, gm1], [fm0, gm0]) = (f(mu + h, nu), f(mu - h, nu));
        let ([fn1, gn1], [fn0, gn0]) = (f(mu, nu + h), f(mu, nu - h));
        let (fx, fy) = ((fm1 - fm0) / (2.0 * h), (fn1 - fn0) / (2.0 * h));
        let (gx, gy) = ((gm1 - gm0) / (2.0 * h), (gn1 - gn0) / (2.0 * h));
        let det = fx * gy - fy * gx;
        let next = (
            mu - (fv * gy - fy * gv) / det,
            nu - (fx * gv - fv * gx) / det,
        );
        if !(next.0.is_finite() && next.1.is_finite()) {
            break;
        }
        let step = (next.0 - mu).hypot(next.1 - nu);
        (mu, nu) = next;
        if step < 1e-14 {
            break;
        }
    }
    (mu, nu, k2(w[0], w[1], mu, nu).sqrt())
}

/// FollowPixel's map, worked out here from the site's skew and not read from the figure: c(w) for a
/// point w of the plane, the radius k|c(w)| of the circle there, and back from the spiral.
struct FollowMap {
    doyle: Doyle,
    k: f64,
}

impl FollowMap {
    fn new() -> Self {
        let (mu, nu, k) = site_skew(4.0, 12.0);
        FollowMap {
            doyle: Doyle {
                p: 4.0,
                q: 12.0,
                mu,
                nu,
            },
            k,
        }
    }
    fn center(&self, w: C) -> C {
        self.doyle.center(w)
    }
    fn radius(&self, w: C) -> f64 {
        let c = self.center(w);
        self.k * c[0].hypot(c[1])
    }
    /// How far z is from the edge of the circle at c(w), below 0 inside it.
    fn edge(&self, z: C, w: C) -> f64 {
        let c = self.center(w);
        (z[0] - c[0]).hypot(z[1] - c[1]) - self.radius(w)
    }
    /// Back from the spiral to the plane of the grid. log c(w) is linear in w, so this undoes
    /// that linear map, as a 2 × 2 matrix, on log z with its angle between −π and π.
    fn to_grid(&self, z: C) -> C {
        let (a, b) = (self.doyle.log([1.0, 0.0]), self.doyle.log([0.0, 1.0]));
        let u = [z[0].hypot(z[1]).ln(), z[1].atan2(z[0])];
        let det = a[0] * b[1] - b[0] * a[1];
        [
            (u[0] * b[1] - b[0] * u[1]) / det,
            (a[0] * u[1] - u[0] * a[1]) / det,
        ]
    }
}

/// The triangle of the grid that w is in, as the shader finds it: w's cell, from the floors of its
/// coefficients along 1 and ω, then the half of the cell across its diagonal, 1 + ω, that holds
/// w, the + 1 half on the diagonal. Its corners in the order the site lists them: the cell's, the
/// third, the far one.
fn follow_triangle(w: C) -> [C; 3] {
    let (a, b) = (w[0] + w[1] / 3f64.sqrt(), 2.0 * w[1] / 3f64.sqrt());
    let (fa, fb) = (a.floor(), b.floor());
    let third = match b - fb > a - fa {
        true => eisenstein(fa, fb + 1.0),
        false => eisenstein(fa + 1.0, fb),
    };
    [eisenstein(fa, fb), third, eisenstein(fa + 1.0, fb + 1.0)]
}

/// Which of three is least, the first of any that tie, as the site's `reduce` keeps the first.
fn least_of(m: [f64; 3]) -> usize {
    (1..3).fold(0, |best, i| if m[i] < m[best] { i } else { best })
}

/// Whether two of three are as near the least as rounding can tell, so that either could be
/// picked: a tie, which is checked for what it is rather than for which one won.
fn near_tie(m: [f64; 3]) -> bool {
    let i = least_of(m);
    (0..3).any(|j| j != i && (m[j] - m[i]).abs() < 1e-9)
}

/// Where w is put: across the window, its edges and corners included, and places the method has
/// to get right: the site's start, a cell's edges and its diagonal, grid points, w just off a
/// circle's edge, and places where the grid's pick loses.
fn follow_points() -> Vec<C> {
    let s3 = 3f64.sqrt();
    let [wx, wy] = FOLLOW_WINDOW;
    let mut out = Vec::new();
    for x in across_range(-wx, wx, 40) {
        for y in across_range(-wy, wy, 36) {
            out.push([x, y]);
        }
    }
    out.extend([
        [0.55, 0.42],
        // A cell's edges, from its corner to + 1 and to + ω, and its diagonal.
        [0.5, 0.0],
        [-0.25, s3 / 4.0],
        [0.25, s3 / 4.0],
        // Grid points.
        [0.0, 0.0],
        [1.0, 0.0],
        [-0.5, s3 / 2.0],
        [0.5, s3 / 2.0],
        // Where the grid's pick loses, one of them by a hair off a circle's edge.
        [-1.2, 0.45],
        [-1.0, 0.7],
        [-0.85, -0.5],
        [-1.25, -0.5],
    ]);
    out
}

/// Whether a mark of a panel is drawn this frame, as a frame decides it.
fn follow_shown(figure: &pencil_core::Figure, env: &pencil_core::eval::Env, id: &str) -> bool {
    let mut env = env.clone();
    pencil_core::frame::set_units(&mut env, 1.0, 1.0, 1.0);
    let i = figure
        .scene
        .marks
        .iter()
        .position(|m| m.id == id)
        .unwrap_or_else(|| panic!("no `{id}`"));
    pencil_core::presence::present(&figure.scene.marks[i], &figure.styles.marks[i], &env).unwrap()
}

/// The skew is the site's, from its own Newton's method ported, and the map makes a Doyle spiral:
/// every circle the spiral and the close-up draw touches its six neighbors, which says more than
/// agreeing with the site does.
#[test]
fn follow_pixels_spiral_is_the_sites_and_its_circles_touch() {
    use pencil_core::eval::frame_env;
    let composition = follow_pixel_with(&[]);
    let spiral = panel(&composition, "spiral");
    let env = frame_env(spiral, &follow_inputs([0.55, 0.42])).unwrap();
    let (mu, nu, k) = site_skew(4.0, 12.0);
    for (name, want) in [("mu", mu), ("nu", nu), ("k", k)] {
        let got = env.get(name).unwrap();
        assert!((got - want).abs() < 1e-12, "{name}: {got} for {want}");
    }
    let map = FollowMap::new();
    let mut checked = 0;
    for b in -6..=6 {
        for a in (b as f64 / 2.0 - 5.6).ceil() as i64..=(b as f64 / 2.0 + 5.6).floor() as i64 {
            let (a, b) = (a as f64, b as f64);
            let (_, made) = instance_of(spiral, &env, "spiral_circles", &[("m", a), ("n", b)]);
            let Some(pencil_core::stroke::Instance::Circle(c, r)) = made else {
                panic!("({a}, {b}) has no circle");
            };
            let w = eisenstein(a, b);
            let size = map.radius(w);
            assert!(near(c, map.center(w), 1e-12 * size / map.k), "({a}, {b})");
            assert!((r - size).abs() < 1e-12 * size, "({a}, {b})");
            for (da, db) in [
                (1.0, 0.0),
                (0.0, 1.0),
                (1.0, 1.0),
                (-1.0, 0.0),
                (0.0, -1.0),
                (-1.0, -1.0),
            ] {
                let n = eisenstein(a + da, b + db);
                let apart = (c[0] - map.center(n)[0]).hypot(c[1] - map.center(n)[1]);
                let gap = apart - (r + map.radius(n));
                assert!(gap.abs() < 1e-12 * (r + map.radius(n)), "({a}, {b}): {gap}");
                checked += 1;
            }
        }
    }
    // The site's 149 circles: rows −6 to 6, each out to 5.6 either side of the grid's middle.
    assert_eq!(checked, 149 * 6);
}

/// At every w: w is where the grid draws it and z = c(w) where the spiral does; the triangle is
/// the one the shader finds and holds w; the three candidates are the map's circles at its corners,
/// which touch each other; the filled one is the least of the three by |z − c| − k|c|, the first
/// of any that tie, and no circle about the cell has an edge nearer; the circle about z reaches
/// just to it, touching it; the solid line toward its center is drawn exactly when z is outside
/// it, and runs from z to its edge; and the red ring is drawn exactly when the grid's nearest
/// corner isn't it, around that corner. Each case comes up.
#[test]
fn follow_pixel_measures_three_candidates_and_fills_the_nearest() {
    use pencil_core::{eval::frame_env, ir::Form, stroke::Instance};
    let composition = follow_pixel_with(&[]);
    let (spiral, grid) = (panel(&composition, "spiral"), panel(&composition, "grid"));
    let map = FollowMap::new();
    let dist = |a: C, b: C| (a[0] - b[0]).hypot(a[1] - b[1]);
    let circle = |figure: &pencil_core::Figure, env: &pencil_core::eval::Env, id: &str| {
        let get = |part: &str| env.get(&format!("{id}.{part}")).unwrap();
        let _ = mark_form(figure, id);
        ([get("x"), get("y")], get("r"))
    };
    let (mut won, mut inside, mut outside, mut loses) = ([0; 3], 0, 0, 0);
    let (mut ties, mut grid_ties) = (0, 0);
    for w in follow_points() {
        let case = format!("w = ({}, {})", w[0], w[1]);
        let inputs = follow_inputs(w);
        let env = frame_env(spiral, &inputs).unwrap();
        let on_grid = frame_env(grid, &inputs).unwrap();
        assert!(near(dot_at(grid, &on_grid, "w"), w, 1e-15), "{case}");
        let z = map.center(w);
        let size = z[0].hypot(z[1]);
        let tolerance = 1e-12 * size;
        assert!(near(dot_at(spiral, &env, "z"), z, tolerance), "{case}");

        // The triangle, on the grid, and w in it.
        let corners = follow_triangle(w);
        for (id, want) in ["cell", "third", "across"].iter().zip(corners) {
            assert!(
                near(dot_at(grid, &on_grid, id), want, 1e-12),
                "{case}: `{id}`"
            );
        }
        let orientation = turn(corners[0], corners[1], corners[2]).signum();
        for i in 0..3 {
            let s = turn(corners[i], corners[(i + 1) % 3], w) * orientation;
            assert!(s >= -1e-12, "{case}: w outside its triangle");
        }

        // The candidates are the map's circles at the corners, and touch each other.
        let mut drawn = Vec::new();
        for (j, corner) in corners.iter().enumerate() {
            let (_, made) = instance_of(
                spiral,
                &env,
                "candidate_circles",
                &[("corner.index", j as f64)],
            );
            let Some(Instance::Circle(c, r)) = made else {
                panic!("{case}: candidate {j}");
            };
            assert!(
                near(c, map.center(*corner), tolerance),
                "{case}: candidate {j}"
            );
            assert!(
                (r - map.radius(*corner)).abs() < tolerance,
                "{case}: candidate {j}"
            );
            let (_, center) = instance_of(
                spiral,
                &env,
                "candidate_centers",
                &[("corner.index", j as f64)],
            );
            assert!(
                matches!(center, Some(Instance::Dot(at)) if near(at, c, tolerance)),
                "{case}: center {j}"
            );
            drawn.push((c, r));
        }
        for (i, j) in [(0, 1), (1, 2), (0, 2)] {
            let ((ci, ri), (cj, rj)) = (drawn[i], drawn[j]);
            assert!(
                (dist(ci, cj) - (ri + rj)).abs() < tolerance,
                "{case}: {i} and {j} apart"
            );
        }

        // The nearest, by the edge, and no nearer edge among the 49 circles about the cell.
        let edges = corners.map(|c| map.edge(z, c));
        let nearest = least_of(edges);
        let tie = near_tie(edges);
        ties += usize::from(tie);
        let (fc, fr) = circle(spiral, &env, "nearest_circle");
        let picked = drawn
            .iter()
            .position(|(c, _)| near(*c, fc, tolerance))
            .expect("the filled circle is a candidate");
        assert!((fr - drawn[picked].1).abs() < tolerance, "{case}");
        match tie {
            false => assert_eq!(picked, nearest, "{case}: {edges:?}"),
            true => assert!((edges[picked] - edges[nearest]).abs() < 1e-9, "{case}"),
        }
        let d = edges[nearest];
        assert!(
            (env.get("nearest_distance").unwrap() - d).abs() < tolerance,
            "{case}"
        );
        let cell = corners[0];
        let b = (2.0 * cell[1] / 3f64.sqrt()).round();
        let a = (cell[0] + b / 2.0).round();
        for i in -3..=3 {
            for j in -3..=3 {
                let other = map.edge(z, eisenstein(a + i as f64, b + j as f64));
                assert!(other >= d - 1e-12, "{case}: ({i}, {j}) is nearer");
            }
        }
        won[nearest] += 1;
        // On the grid, the nearest corner is filled.
        assert!(
            near(
                dot_at(grid, &on_grid, "nearest_corner"),
                corners[picked],
                1e-12
            ),
            "{case}"
        );

        // The circle about z reaches just to the nearest's edge: it touches it, from inside it
        // when z is inside, and from outside when it's out.
        let (rc, rr) = circle(spiral, &env, "reach");
        assert!(
            near(rc, z, tolerance) && (rr - d.abs()).abs() < tolerance,
            "{case}"
        );
        let (c, r) = (fc, fr);
        let touch = match d < 0.0 {
            true => dist(c, z) - (r - rr),
            false => dist(c, z) - (r + rr),
        };
        assert!(touch.abs() < tolerance, "{case}: {touch}");

        // The solid line: drawn exactly when z is outside, from z to the nearest's edge, toward
        // its center, as long as the distance.
        let gap_drawn = follow_shown(spiral, &env, "gap");
        assert_eq!(gap_drawn, d > 0.0, "{case}: d = {d}");
        if gap_drawn {
            outside += 1;
            let end = [
                env.get("edge_point.x").unwrap(),
                env.get("edge_point.y").unwrap(),
            ];
            assert!((dist(end, c) - r).abs() < tolerance, "{case}");
            assert!((dist(end, z) - d).abs() < tolerance, "{case}");
            assert!(
                (dist(z, end) + dist(end, c) - dist(z, c)).abs() < tolerance,
                "{case}"
            );
        } else {
            inside += 1;
        }
        let Form::Polyline { points, .. } = mark_form(spiral, "toward") else {
            panic!("a segment");
        };
        let ends = [0, 1].map(|i| {
            [
                pencil_core::eval::real(&points[i][0], &env).unwrap(),
                pencil_core::eval::real(&points[i][1], &env).unwrap(),
            ]
        });
        assert!(
            near(ends[0], z, tolerance) && near(ends[1], c, tolerance),
            "{case}"
        );

        // The red ring: around the corner nearest w on the flat grid, or one of two as near as
        // rounding can tell, the first of them where they tie exactly, and drawn exactly when
        // that corner isn't the filled one.
        let to_w = corners.map(|c| dist(c, w));
        let pick = least_of(to_w);
        let (gc, gr) = circle(grid, &on_grid, "grid_pick");
        assert!((gr - 0.22).abs() < 1e-12, "{case}");
        let ringed = corners
            .iter()
            .position(|c| near(*c, gc, 1e-12))
            .expect("the ring is around a corner");
        assert!(to_w[ringed] - to_w[pick] < 1e-12, "{case}: {to_w:?}");
        match near_tie(to_w) {
            false => assert_eq!(ringed, pick, "{case}"),
            true => grid_ties += 1,
        }
        let ring = follow_shown(grid, &on_grid, "grid_pick");
        assert_eq!(
            ring,
            ringed != picked,
            "{case}: the grid picks {ringed}, the spiral {picked}"
        );
        loses += usize::from(ring);
    }
    println!(
        "won by corner {won:?}, inside {inside}, outside {outside}, the grid's pick loses {loses}, \
         ties {ties}, on the grid {grid_ties}"
    );
    assert!(won.iter().all(|n| *n > 100), "{won:?}");
    assert!(inside > 100 && outside > 100, "{inside} {outside}");
    assert!(loses > 50, "{loses}");
    assert!(grid_ties > 0, "{grid_ties}");
    // Where the grid's corners tie exactly, the first is its pick, as the site's `reduce` keeps
    // it: midway along the edge from the cell's corner to + 1, and on a grid point, that point.
    for (w, at) in [([0.5, 0.0], [0.0, 0.0]), ([1.0, 0.0], [1.0, 0.0])] {
        let on_grid = frame_env(grid, &follow_inputs(w)).unwrap();
        let (gc, _) = circle(grid, &on_grid, "grid_pick");
        assert!(near(gc, at, 1e-15), "{w:?}: around {gc:?}");
    }
}

/// The cell and the triangle in the spiral are the grid's, carried through the map: every point
/// each edge is drawn through goes back, by the inverse worked out here, to its edge on the grid,
/// edge by edge in the grid's order, each from its corner's image to the next's, and a chord
/// between two of them strays a small part of a pixel from the curve. The diagonal is the image of
/// the grid's. On the grid they're its corners.
#[test]
fn follow_pixels_curved_cell_is_the_grid_cells_image() {
    use pencil_core::{
        eval::frame_env,
        eval::real,
        frame::view_for,
        ir::{Form, Part},
        stroke::sample_arc,
    };
    let composition = follow_pixel_with(&[]);
    let map = FollowMap::new();
    let mut worst_chord: f64 = 0.0;
    let mut worst_back: f64 = 0.0;
    let s3 = 3f64.sqrt();
    let points = follow_points();
    let some = points
        .iter()
        .step_by(37)
        .chain(&points[points.len() - 12..])
        .copied();
    for w in some {
        let case = format!("w = ({}, {})", w[0], w[1]);
        let inputs = follow_inputs(w);
        let [cell, third, across] = follow_triangle(w);
        let one = [cell[0] + 1.0, cell[1]];
        let omega = [cell[0] - 0.5, cell[1] + s3 / 2.0];
        // On the grid, the corners themselves.
        let grid = panel(&composition, "grid");
        let env = frame_env(grid, &inputs).unwrap();
        for (id, want) in [
            ("cell_shape", vec![cell, one, across, omega]),
            ("triangle", vec![cell, third, across]),
        ] {
            let Form::Region(parts) = mark_form(grid, id) else {
                panic!("a region");
            };
            let got: Vec<C> = parts
                .iter()
                .map(|part| match part {
                    Part::Point(q) => [real(&q[0], &env).unwrap(), real(&q[1], &env).unwrap()],
                    Part::Arc(_) => panic!("corners on the grid"),
                })
                .collect();
            assert_eq!(got.len(), want.len());
            for (g, want) in got.iter().zip(&want) {
                assert!(near(*g, *want, 1e-12), "{case}: `{id}`");
            }
        }
        for id in ["spiral", "close"] {
            let figure = panel(&composition, id);
            let (width, height) = follow_size(&composition, id);
            let env = frame_env(figure, &inputs).unwrap();
            let view = view_for(figure, &inputs, width, height).unwrap();
            let pixel = (view.x[1] - view.x[0]) / width as f64;
            let mut shapes = vec![("cell_shape", vec![cell, one, across, omega])];
            if id == "spiral" {
                shapes.push(("triangle", vec![cell, third, across]));
            }
            for (shape, corners) in shapes {
                let Form::Region(parts) = mark_form(figure, shape) else {
                    panic!("a region");
                };
                assert_eq!(parts.len(), corners.len(), "{case}: `{shape}`");
                for (k, part) in parts.iter().enumerate() {
                    let Part::Arc(arc) = part else {
                        panic!("`{shape}` is curved");
                    };
                    let (from, to) = (corners[k], corners[(k + 1) % corners.len()]);
                    let sampled = sample_arc(arc, &env, &view, width, height).unwrap();
                    assert!(sampled.complete && sampled.pieces.len() == 1, "{case}");
                    let (line, params) = (&sampled.pieces[0], &sampled.params[0]);
                    assert!(near(line[0], map.center(from), 1e-12 * 3.0), "{case}");
                    assert!(
                        near(line[line.len() - 1], map.center(to), 1e-12 * 3.0),
                        "{case}"
                    );
                    for (p, t) in line.iter().zip(params) {
                        // Back on the grid, on the edge from `from` to `to`, at t along it.
                        let back = map.to_grid(*p);
                        let on = [
                            from[0] + (to[0] - from[0]) * t,
                            from[1] + (to[1] - from[1]) * t,
                        ];
                        worst_back = worst_back.max(dist2(back, on));
                        assert!(near(back, on, 1e-12), "{case}: `{shape}` edge {k} at {t}");
                    }
                    for (pair, ts) in line.windows(2).zip(params.windows(2)) {
                        let mid = [
                            (pair[0][0] + pair[1][0]) / 2.0,
                            (pair[0][1] + pair[1][1]) / 2.0,
                        ];
                        let t = (ts[0] + ts[1]) / 2.0;
                        let on = map.center([
                            from[0] + (to[0] - from[0]) * t,
                            from[1] + (to[1] - from[1]) * t,
                        ]);
                        worst_chord = worst_chord.max(dist2(mid, on) / pixel);
                    }
                }
            }
            if id == "spiral" {
                for t in [0.0, 0.3, 0.5, 0.9, 1.0] {
                    let p = arc_point(figure, &env, "diagonal", t);
                    let on = [
                        cell[0] + (across[0] - cell[0]) * t,
                        cell[1] + (across[1] - cell[1]) * t,
                    ];
                    assert!(
                        near(map.to_grid(p), on, 1e-12),
                        "{case}: the diagonal at {t}"
                    );
                }
            }
        }
    }
    println!("back on the grid within {worst_back}, chords within {worst_chord} px");
    assert!(worst_chord < 0.25, "a chord strays {worst_chord} px");
}

fn dist2(a: C, b: C) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The two handles set w. On the grid, w goes where the pointer is, within the window. In the
/// spiral, z sets w through the inverse map: a pointer at c(w) gives back w, and one outside the
/// window's image gives the inverse kept within the window, a coordinate at a time, as the site's
/// clamp does. Neither panel's view moves with w, and the close-up's follows z: centered on it,
/// three distances from it up and down, held between 0.15 and 1.3 of k|z|, and the circle about z
/// is always inside it.
#[test]
fn follow_pixels_handles_set_w_and_the_close_up_follows_z() {
    use pencil_core::{eval::frame_env, frame::drag_value, frame::view_for};
    let composition = follow_pixel_with(&[]);
    let info = composition.info();
    assert_eq!(
        info["handles"],
        serde_json::json!([
            { "panel": 0, "mark": "z", "params": ["wx", "wy"] },
            { "panel": 1, "mark": "w", "params": ["wx", "wy"] },
        ])
    );
    let map = FollowMap::new();
    let start = follow_inputs([0.55, 0.42]);
    let get = |set: &[(String, f64)], name: &str| set.iter().find(|(n, _)| n == name).unwrap().1;
    let clamp = |w: C| {
        [
            w[0].clamp(-FOLLOW_WINDOW[0], FOLLOW_WINDOW[0]),
            w[1].clamp(-FOLLOW_WINDOW[1], FOLLOW_WINDOW[1]),
        ]
    };
    let views: Vec<_> = ["spiral", "grid", "close"]
        .iter()
        .map(|id| {
            let (w, h) = follow_size(&composition, id);
            (
                panel(&composition, id),
                w,
                h,
                view_for(panel(&composition, id), &start, w, h).unwrap(),
            )
        })
        .collect();
    let device = |view: &pencil_core::ir::Viewport, w: u32, h: u32, p: C| {
        (
            (p[0] - view.x[0]) / (view.x[1] - view.x[0]) * w as f64,
            (view.y[1] - p[1]) / (view.y[1] - view.y[0]) * h as f64,
        )
    };

    // w on the grid, at and past every edge and corner of the window.
    let (grid, gw, gh, gview) = &views[1];
    for pointer in [
        [0.1, -0.3],
        [-2.0, 0.5],
        [2.0, 0.5],
        [0.3, -2.0],
        [0.3, 2.0],
        [-2.4, -2.2],
        [2.4, 2.2],
    ] {
        let (dx, dy) = device(gview, *gw, *gh, pointer);
        let set = drag_value(grid, &start, 0, *gw, *gh, dx, dy).unwrap();
        let want = clamp(pointer);
        assert!((get(&set, "wx") - want[0]).abs() < 1e-9, "{pointer:?}");
        assert!((get(&set, "wy") - want[1]).abs() < 1e-9, "{pointer:?}");
    }

    // z in the spiral: back through the inverse.
    let (spiral, sw, sh, sview) = &views[0];
    let mut worst: f64 = 0.0;
    for w in follow_points().into_iter().step_by(11) {
        let (dx, dy) = device(sview, *sw, *sh, map.center(w));
        let set = drag_value(spiral, &start, 0, *sw, *sh, dx, dy).unwrap();
        let got = [get(&set, "wx"), get(&set, "wy")];
        worst = worst.max(dist2(got, w));
        assert!(near(got, w, 1e-9), "{w:?}: {got:?}");
    }
    println!("a drag at c(w) gives back w within {worst}");
    // Past the window's image, at the panel's corners and edges: the inverse, kept in the window.
    for pointer in [
        [sview.x[0], sview.y[0]],
        [sview.x[1], sview.y[1]],
        [sview.x[0], sview.y[1]],
        [sview.x[1], sview.y[0]],
        [(sview.x[0] + sview.x[1]) / 2.0, sview.y[1]],
        [sview.x[1], 0.0],
        [0.3, 0.0],
    ] {
        let (dx, dy) = device(sview, *sw, *sh, pointer);
        let set = drag_value(spiral, &start, 0, *sw, *sh, dx, dy).unwrap();
        let want = clamp(map.to_grid(pointer));
        let got = [get(&set, "wx"), get(&set, "wy")];
        assert!(near(got, want, 1e-9), "{pointer:?}: {got:?} for {want:?}");
    }

    // The views as w moves.
    let mut tightest: f64 = f64::INFINITY;
    for w in follow_points().into_iter().step_by(7) {
        let case = format!("w = ({}, {})", w[0], w[1]);
        let inputs = follow_inputs(w);
        for (figure, width, height, view) in &views[..2] {
            let now = view_for(figure, &inputs, *width, *height).unwrap();
            assert_eq!((now.x, now.y), (view.x, view.y), "{case}");
        }
        let (close, cw, ch, _) = &views[2];
        let view = view_for(close, &inputs, *cw, *ch).unwrap();
        let z = map.center(w);
        let r = map.k * z[0].hypot(z[1]);
        let edges = follow_triangle(w).map(|c| map.edge(z, c));
        let d = edges[least_of(edges)];
        let half = (3.0 * d.abs()).clamp(0.15 * r, 1.3 * r);
        let tolerance = 1e-12 * z[0].hypot(z[1]);
        assert!(
            ((view.x[0] + view.x[1]) / 2.0 - z[0]).abs() < tolerance,
            "{case}"
        );
        assert!(
            ((view.y[0] + view.y[1]) / 2.0 - z[1]).abs() < tolerance,
            "{case}"
        );
        assert!(
            ((view.y[1] - view.y[0]) / 2.0 - half).abs() < tolerance,
            "{case}"
        );
        assert!(
            ((view.x[1] - view.x[0]) / (view.y[1] - view.y[0]) - 2.5).abs() < 1e-12,
            "{case}"
        );
        // The circle about z, inside, with this much of the view's height to spare.
        let spare = (half - d.abs()) / (2.0 * half);
        tightest = tightest.min(spare);
        assert!(spare > 0.0, "{case}: {half} for {d}");
        let env = frame_env(close, &inputs).unwrap();
        assert!(near(dot_at(close, &env, "z"), z, tolerance), "{case}");
    }
    println!("the circle about z leaves {tightest} of the close-up's height at least");

    // The spiral's view: the window's image, 2000 points to a side, with 4% of its size around it,
    // at the panel's shape, as the site's `fitView` frames it from 61 points to a side.
    let (_, sw, sh, sview) = &views[0];
    let [mx, my] = FOLLOW_WINDOW;
    let edge = |n: usize| -> Vec<C> {
        (0..=n)
            .flat_map(|i| {
                let t = -1.0 + 2.0 * i as f64 / n as f64;
                [[t * mx, -my], [t * mx, my], [-mx, t * my], [mx, t * my]]
            })
            .map(|w| map.center(w))
            .collect()
    };
    let bounds = |points: &[C]| {
        points.iter().fold(
            [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, p| {
                [
                    b[0].min(p[0]),
                    b[1].max(p[0]),
                    b[2].min(p[1]),
                    b[3].max(p[1]),
                ]
            },
        )
    };
    let fit = |b: [f64; 4]| {
        let (wide, tall) = ((b[1] - b[0]) * 1.08, (b[3] - b[2]) * 1.08);
        let aspect = *sh as f64 / *sw as f64;
        let (vw, vh) = if tall / wide > aspect {
            (tall / aspect, tall)
        } else {
            (wide, wide * aspect)
        };
        let (cx, cy) = ((b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0);
        [cx - vw / 2.0, cx + vw / 2.0, cy - vh / 2.0, cy + vh / 2.0]
    };
    let whole = bounds(&edge(2000));
    let got = [sview.x[0], sview.x[1], sview.y[0], sview.y[1]];
    assert!(
        whole[0] > got[0] && whole[1] < got[1] && whole[2] > got[2] && whole[3] < got[3],
        "{got:?} cuts off {whole:?}"
    );
    let width = got[1] - got[0];
    let off = |want: [f64; 4]| {
        got.iter()
            .zip(want)
            .map(|(g, w)| (g - w).abs() / width)
            .fold(0.0, f64::max)
    };
    let (to_whole, to_site) = (off(fit(whole)), off(fit(bounds(&edge(60)))));
    println!(
        "the spiral's view is off by {to_whole} of its width from the whole image's, {to_site} from the site's"
    );
    assert!(to_whole < 1e-3 && to_site < 1e-3, "{to_whole} {to_site}");
}

/// Arrow keys move both handles the way they point, on the page: w on the grid by its two params,
/// and z in the spiral through the inverse. At a corner of the window, a key that would take w out
/// of it does nothing: on the grid the two that point out, and in the spiral, where the corner's
/// image is turned, one or two. The rest move w within the window.
#[test]
fn follow_pixels_keys_move_both_handles() {
    use pencil_core::frame::{handle_places, nudge_value};
    let composition = follow_pixel_with(&[]);
    let step = 4.0;
    let ways = [(-step, 0.0), (step, 0.0), (0.0, -step), (0.0, step)];
    let get = |set: &[(String, f64)], name: &str| set.iter().find(|(n, _)| n == name).unwrap().1;
    let [mx, my] = FOLLOW_WINDOW;
    for id in ["spiral", "grid"] {
        let figure = panel(&composition, id);
        let (width, height) = follow_size(&composition, id);
        let (width, height) = (width / 5, height / 5);
        let place =
            |w: C| handle_places(figure, &follow_inputs(w), width, height).unwrap()[0].unwrap();
        for w in [[0.55, 0.42], [-0.9, -0.3], [0.2, 0.9], [-1.0, 0.7]] {
            let from = place(w);
            for (dx, dy) in ways {
                let set = nudge_value(figure, &follow_inputs(w), 0, width, height, dx, dy)
                    .unwrap()
                    .unwrap();
                let to = place([get(&set, "wx"), get(&set, "wy")]);
                let (mx_, my_) = (to.0 - from.0, to.1 - from.1);
                let along = (mx_ * dx + my_ * dy) / step;
                assert!(
                    along > 0.5 * step && along > mx_.hypot(my_) * std::f64::consts::FRAC_1_SQRT_2,
                    "{id}, w = {w:?} by ({dx}, {dy}): moved ({mx_}, {my_})"
                );
            }
        }
        // At the window's corners, a key that would take w out of it does nothing, and the rest
        // move w within the window, the way they point. On the grid the two that point out do
        // nothing. In the spiral the corner's image is turned and its edges curve, so one or two
        // do, and the keys that move take z within 45° of their way.
        for (corner, out) in [
            ([mx, my], [false, true, true, false]),
            ([-mx, -my], [true, false, false, true]),
            ([mx, -my], [false, true, false, true]),
            ([-mx, my], [true, false, true, false]),
        ] {
            let from = place(corner);
            let mut stuck = [false; 4];
            for (k, (dx, dy)) in ways.into_iter().enumerate() {
                let set = nudge_value(figure, &follow_inputs(corner), 0, width, height, dx, dy)
                    .unwrap()
                    .unwrap();
                if set.is_empty() {
                    stuck[k] = true;
                    continue;
                }
                let w = [get(&set, "wx"), get(&set, "wy")];
                assert!(w[0].abs() <= mx && w[1].abs() <= my, "{id}: {w:?}");
                let to = place(w);
                let (mx_, my_) = (to.0 - from.0, to.1 - from.1);
                let along = (mx_ * dx + my_ * dy) / step;
                assert!(
                    along > 1e-6 && along > mx_.hypot(my_) * std::f64::consts::FRAC_1_SQRT_2,
                    "{id}, {corner:?} by ({dx}, {dy}): moved ({mx_}, {my_})"
                );
            }
            let count = stuck.iter().filter(|s| **s).count();
            println!("{id}, at {corner:?}: left, right, up, down stuck {stuck:?}");
            match id {
                "grid" => assert_eq!(stuck, out, "{id}, {corner:?}"),
                _ => assert!((1..=2).contains(&count), "{id}, {corner:?}: {stuck:?}"),
            }
        }
    }
}

/// What the readout says: the three distances from z to the candidates' edges, least first, and
/// the distance of the corner nearest w on the flat grid, to two places, which is the least
/// exactly when the grid's pick wins.
#[test]
fn follow_pixels_readout_says_the_three_distances() {
    use pencil_core::terms::Estimate;
    let composition = follow_pixel_with(&[]);
    let map = FollowMap::new();
    let written = |v: f64| {
        let s = format!("{v:.2}");
        let s = if s
            .trim_start_matches('-')
            .chars()
            .all(|c| c == '0' || c == '.')
        {
            s.trim_start_matches('-').to_string()
        } else {
            s
        };
        s.replace('-', "−")
    };
    for w in follow_points().into_iter().step_by(5) {
        let z = map.center(w);
        let corners = follow_triangle(w);
        let mut edges = corners.map(|c| map.edge(z, c));
        let to_w = corners.map(|c| dist2(c, w));
        let pick = edges[least_of(to_w)];
        if near_tie(to_w) {
            continue;
        }
        edges.sort_by(f64::total_cmp);
        let said = composition.readouts(&follow_inputs(w), &Estimate).unwrap();
        assert_eq!(said.len(), 1);
        assert_eq!(
            said[0].text,
            format!(
                "${}, {}, {}$ · grid’s pick ${}$",
                written(edges[0]),
                written(edges[1]),
                written(edges[2]),
                written(pick)
            ),
            "w = {w:?}"
        );
    }
    let start = composition
        .readouts(&follow_inputs([0.55, 0.42]), &Estimate)
        .unwrap();
    // The site's, `−0.09 (in), 0.11, 0.22 · grid’s pick wins`, in numbers.
    assert_eq!(start[0].text, "$−0.09, 0.11, 0.22$ · grid’s pick $−0.09$");
}

/// Wherever the pixel is, every panel is drawn at up to three times its design size. Zoomed in, the
/// close-up's curved cell is a region that sampled as finely as its stroke needed 517 vertices, past
/// the 512 a frame's regions have, so a page at twice the size couldn't draw it. Its fill is
/// sampled coarser to fit, and its outline is drawn from its own lines, as fine as before.
#[test]
fn follow_pixels_panels_are_drawn_wherever_the_pixel_is() {
    use pencil_core::frame::prepare;
    let composition = follow_pixel_with(&[]);
    let [w, h] = composition.size;
    let points = follow_points();
    for id in ["spiral", "grid", "close"] {
        let p = composition.panels.iter().find(|p| p.id == id).unwrap();
        for dpr in [1.0, 2.0, 3.0] {
            let width = (p.rect[2] * w * dpr).round() as u32;
            let height = (p.rect[3] * h * dpr).round() as u32;
            for at in points.iter().step_by(11) {
                let prepared = prepare(&p.figure, &follow_inputs(*at), width, height, dpr);
                if let Err(e) = prepared {
                    panic!(
                        "{id} at {width}×{height}, w = ({}, {}): {}",
                        at[0], at[1], e.message
                    );
                }
            }
        }
    }
}

fn zoom_loop() -> pencil_core::Composition {
    let sheets = [
        square_read("theme.style"),
        square_read("023-zoom-loop/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(&square_read("023-zoom-loop/zoom-loop.pen"), &sheets).unwrap()
}

#[test]
fn zoom_loop_ir_matches_golden() {
    let composition = zoom_loop();
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    assert!(composition.panels[0].figure.scene.endless);
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/023-zoom-loop/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

#[test]
fn a_step_along_one_plus_omega_is_a_pure_zoom_so_the_loop_has_no_seam() {
    use pencil_core::{eval::frame_env, frame::Inputs, stroke::Instance};
    let composition = zoom_loop();
    let figure = &composition.panels[0].figure;
    let circle = |time: f64, a: f64, n: f64| {
        let env = frame_env(figure, &Inputs::at(time)).unwrap();
        match instance_of(figure, &env, "spiral_circles", &[("a", a), ("n", n)]).1 {
            Some(Instance::Circle(c, r)) => (c, r),
            other => panic!("circle {a}, {n} is {other:?}"),
        }
    };
    let env = frame_env(figure, &Inputs::at(0.0)).unwrap();
    let zoom = env.get("zoom").unwrap();
    assert!((zoom - 2.558831).abs() < 1e-6, "a step zooms by {zoom}");
    // Just before the zoom wraps, each circle is where the next one out along 1 + ω is at the
    // start, at its size, so the picture it wraps to is the one it was about to be.
    let end = 2.5 * (1.0 - 1e-12);
    for a in 0..8 {
        for n in -9..=0 {
            let (a, n) = (a as f64, n as f64);
            let (c, r) = circle(end, a, n);
            let (d, s) = circle(0.0, a, n + 1.0);
            assert!(
                near(c, d, 1e-9 * (1.0 + d[0].hypot(d[1]))),
                "{a}, {n}: {c:?} and {d:?}"
            );
            assert!((r - s).abs() < 1e-9 * (1.0 + s), "{a}, {n}: {r} and {s}");
        }
    }
}

#[test]
fn the_charts_axis_doubles_whenever_now_reaches_its_end() {
    use pencil_core::{eval::frame_env, frame::Inputs};
    let composition = zoom_loop();
    let figure = &composition.panels[1].figure;
    let at = |time: f64, name: &str| {
        frame_env(figure, &Inputs::at(time))
            .unwrap()
            .get(name)
            .unwrap()
    };
    // With no reset, the zoom passes 2⁶⁴ when a float32's squares run out.
    let limit_time = at(0.0, "limit_time");
    let zoom = at(0.0, "zoom");
    assert!((zoom.powf(limit_time / 2.5) - 2f64.powi(64)).abs() < 1e-6 * 2f64.powi(64));
    assert!((limit_time - 118.04).abs() < 0.01, "{limit_time}");
    // The axis starts a little past that, on a half minute, and its ticks stay five or fewer.
    for (time, axis, every) in [
        (0.0, 150.0, 1.0),
        (150.0, 150.0, 1.0),
        (151.0, 300.0, 1.0),
        (301.0, 600.0, 2.0),
        (1300.0, 2400.0, 10.0),
        (5000.0, 9600.0, 60.0),
    ] {
        assert_eq!(at(time, "axis"), axis, "at {time}");
        assert_eq!(at(time, "every"), every, "at {time}");
        assert!(axis / 60.0 / every <= 5.0);
    }
    // Now sits on the line with no reset until it's gone black, and on the sawtooth always.
    let now = at(61.0, "reset_now.y");
    assert!((now - 0.4 * zoom.log2() / 64.0).abs() < 1e-12, "{now}");
    assert!((at(400.0, "no_reset_now.y") - 1.0).abs() < 1e-12);
}

fn level_curve_with(more: &str) -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("024-level-curve/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(
        &(square_read("024-level-curve/level-curve.pen") + more),
        &sheets,
    )
    .unwrap()
}

fn level_curve_at(params: &[(&str, f64)]) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: params.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
    }
}

/// The height the figure is about, worked out apart from it.
fn tangency_ratio(z: C) -> f64 {
    (z[0] - 1.0).hypot(z[1]) / (z[0].hypot(z[1]) + 1.0)
}

/// The patch's half-width, and how much taller a height is drawn than it is.
const LEVEL_R: f64 = 4.0;
const LEVEL_LIFT: f64 = 5.75;

#[test]
fn level_curve_ir_matches_golden() {
    let figure = level_curve_with("");
    // The reader turns the view, and its one slider is the height.
    let [handle] = &figure.scene.handles[..] else {
        panic!("one handle, the view's");
    };
    assert!(handle.view);
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/024-level-curve/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// What the figure says: every point of the level curve is at exactly height k on the surface,
/// so it's where the plane at k meets it, and it's the limaçon |z − 1| = k(|z| + 1).
#[test]
fn the_level_curve_is_where_the_plane_meets_the_surface() {
    use pencil_core::eval::frame_env;
    use std::f64::consts::TAU;
    for theta in [0.0, 0.4, 1.3, 2.0, TAU / 2.0, 4.1, 5.9] {
        let figure = level_curve_with(&format!(
            "\nlet probe = limacon({theta})\nlet lifted = surface(probe)\nlet level_at = at_height(probe, k)"
        ));
        // The slider's steps, with the last before the curve reaches the patch's edge.
        for k in [0.05, 0.3, 0.5, 0.66, 0.8] {
            let env = frame_env(&figure, &level_curve_at(&[("k", k)])).unwrap();
            let get = |name: &str| env.get(name).unwrap();
            assert_eq!(get("k"), k);
            let w = [get("probe.x"), get("probe.y")];
            // The limaçon around 1, in polar form, by hand.
            let r = 2.0 * k * (1.0 + k * theta.cos()) / (1.0 - k * k);
            assert!(
                near(w, [1.0 + r * theta.cos(), r * theta.sin()], 1e-12),
                "k = {k}, θ = {theta}: {w:?}"
            );
            // It's at height k, so the surface over it is in the plane at k.
            assert!(
                (tangency_ratio(w) - k).abs() < 1e-12,
                "k = {k}, θ = {theta}"
            );
            for part in ["x", "y", "z"] {
                let (on_surface, on_plane) = (
                    get(&format!("lifted.{part}")),
                    get(&format!("level_at.{part}")),
                );
                assert!(
                    (on_surface - on_plane).abs() < 1e-12,
                    "k = {k}, θ = {theta}, {part}: {on_surface} and {on_plane}"
                );
            }
            assert!((get("level_at.z") - get("plane_z")).abs() < 1e-12);
            assert!((get("plane_z") - LEVEL_LIFT * (k - 0.5)).abs() < 1e-12);
        }
    }
    // It crosses the real axis at (1 + k)/(1 − k) and at its reciprocal.
    let figure = level_curve_with("\nlet right = limacon(0)\nlet left = limacon(π)");
    let env = frame_env(&figure, &level_curve_at(&[("k", 0.5)])).unwrap();
    assert!((env.get("right.x").unwrap() - 3.0).abs() < 1e-12);
    assert!((env.get("left.x").unwrap() - 1.0 / 3.0).abs() < 1e-12);
}

/// The surface is a cone at 1, where it touches the floor, and is at its highest, exactly 1,
/// along the real axis from 0 leftward. The patch is centered, so the view turns about its middle.
#[test]
fn the_level_curves_surface_touches_the_floor_at_one_and_is_highest_left_of_zero() {
    use pencil_core::eval::frame_env;
    let figure = level_curve_with(
        "\nlet tip = surface(1)\nlet ridge = surface(-2)\nlet at_zero = surface(0)
         let off = surface(2 + 3·i)\nlet floor_corner = at_height(corner_0, 0)
         let plane_corner = at_height(corner_2, k)",
    );
    let env = frame_env(&figure, &level_curve_at(&[])).unwrap();
    let at = |name: &str| ["x", "y", "z"].map(|f| env.get(&format!("{name}.{f}")).unwrap());
    let floor = -LEVEL_LIFT / 2.0;
    assert_eq!(at("tip"), [0.0, 0.0, floor]);
    assert_eq!(at("one"), at("tip"));
    assert_eq!(at("zero"), [-1.0, 0.0, floor]);
    assert_eq!(at("ridge"), [-3.0, 0.0, LEVEL_LIFT / 2.0]);
    assert_eq!(at("at_zero"), [-1.0, 0.0, LEVEL_LIFT / 2.0]);
    let [x, y, z] = at("off");
    assert_eq!([x, y], [1.0, 3.0]);
    assert!((z - LEVEL_LIFT * (tangency_ratio([2.0, 3.0]) - 0.5)).abs() < 1e-12);
    // Nowhere on the patch is higher than 1 or lower than 0.
    for i in 0..=40 {
        for j in 0..=40 {
            let z = [-3.0 + 0.2 * i as f64, -4.0 + 0.2 * j as f64];
            let h = tangency_ratio(z);
            assert!((0.0..=1.0 + 1e-15).contains(&h), "{z:?}: {h}");
        }
    }
    assert_eq!(at("floor_corner"), [-LEVEL_R, -LEVEL_R, floor]);
    assert_eq!(at("plane_corner"), [LEVEL_R, LEVEL_R, 0.0]);
}

/// Past k = 2/3 the limaçon reaches beyond the patch, and is drawn only over it: each piece of
/// the line starts and ends where the curve crosses the patch's edge, found here by walking the
/// curve by hand. Around k = 0.76 it comes back across the patch's two right corners.
#[test]
fn the_level_curve_stops_at_the_patchs_edge() {
    use pencil_core::{eval::frame_env, frame::view_for, ir::Form, stroke::sample_arc};
    use std::f64::consts::TAU;
    let figure = level_curve_with("");
    let (w, h) = (520, 420);
    let mut most = 0;
    for step in 5..=80 {
        let k = step as f64 / 100.0;
        // The stretches of θ where the limaçon is over the patch.
        let inside = |theta: f64| {
            let r = 2.0 * k * (1.0 + k * theta.cos()) / (1.0 - k * k);
            (r * theta.cos()).abs() <= LEVEL_R && (r * theta.sin()).abs() <= LEVEL_R
        };
        let n = 400_000;
        let mut runs: Vec<[f64; 2]> = Vec::new();
        let mut open = None;
        for i in 0..=n {
            let theta = TAU * i as f64 / n as f64;
            match (inside(theta), open) {
                (true, None) => open = Some(theta),
                (false, Some(start)) => {
                    runs.push([start, TAU * (i - 1) as f64 / n as f64]);
                    open = None;
                }
                _ => {}
            }
        }
        if let Some(start) = open {
            runs.push([start, TAU]);
        }
        assert_eq!(
            runs.len() == 1 && runs[0] == [0.0, TAU],
            k <= 2.0 / 3.0,
            "k = {k}"
        );
        most = most.max(runs.len());

        let inputs = level_curve_at(&[("k", k)]);
        let env = frame_env(&figure, &inputs).unwrap();
        let view = view_for(&figure, &inputs, w, h).unwrap();
        for name in ["level", "shadow"] {
            let Form::Parametric(arc) = mark_form(&figure, name) else {
                panic!("{name} is a parametric curve");
            };
            let sampled = sample_arc(arc, &env, &view, w, h).unwrap();
            assert_eq!(sampled.complete, k <= 2.0 / 3.0, "k = {k}");
            // A sliver narrower than the sampler looks, a 256th of the way round, can be missed.
            // Nothing else is, and nothing is drawn that isn't one of them.
            let found: Vec<[f64; 2]> = sampled
                .params
                .iter()
                .map(|p| [p[0], p[p.len() - 1]])
                .collect();
            for piece in &found {
                assert!(
                    runs.iter().any(|run| near(*piece, *run, 1e-4)),
                    "k = {k}, {name}: {piece:?} isn't one of {runs:?}"
                );
            }
            for run in runs.iter().filter(|run| run[1] - run[0] > TAU / 256.0) {
                assert!(
                    found.iter().any(|piece| near(*piece, *run, 1e-4)),
                    "k = {k}, {name}: {run:?} isn't drawn, of {found:?}"
                );
            }
        }
    }
    assert_eq!(
        most, 3,
        "the corner pieces come and go within the slider's range"
    );
}

/// The view is the one the site's `wire3d.ts` draws: z up, turned about it, the far side tilted
/// up. And the plane's name stays at whichever corner is furthest right as it turns.
#[test]
fn the_level_curves_view_turns_about_the_height() {
    use pencil_core::{eval::frame_env, ir::Form};
    let figure = level_curve_with("");
    let project = |p: [f64; 3], yaw: f64, pitch: f64| -> C {
        let across = p[0] * yaw.cos() - p[1] * yaw.sin();
        let away = p[0] * yaw.sin() + p[1] * yaw.cos();
        [across, p[2] * pitch.cos() + away * pitch.sin()]
    };
    let floor = -LEVEL_LIFT / 2.0;
    for (turn, tilt) in [
        (-0.5, 0.55),
        (0.2, 0.1),
        (2.4, 1.45),
        (-2.9, 0.9),
        (1.0, 0.3),
    ] {
        let inputs = level_curve_at(&[("turn", turn), ("tilt", tilt)]);
        let env = frame_env(&figure, &inputs).unwrap();
        let drawn = |name: &str| {
            let Form::Dot(at) = mark_form(&figure, name) else {
                panic!("{name} is a dot");
            };
            [
                pencil_core::eval::real(&at[0], &env).unwrap(),
                pencil_core::eval::real(&at[1], &env).unwrap(),
            ]
        };
        assert!(near(
            drawn("one"),
            project([0.0, 0.0, floor], turn, tilt),
            1e-12
        ));
        assert!(near(
            drawn("zero"),
            project([-1.0, 0.0, floor], turn, tilt),
            1e-12
        ));
        // The corner of the plane furthest right on the page, by trying all four.
        let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .map(|[x, y]| [LEVEL_R * x, LEVEL_R * y]);
        let right = corners
            .iter()
            .copied()
            .max_by(|a, b| {
                let across = |c: &C| project([c[0], c[1], 0.0], turn, tilt)[0];
                across(a).total_cmp(&across(b))
            })
            .unwrap();
        let named = [
            env.get("rightmost.x").unwrap() - 1.0,
            env.get("rightmost.y").unwrap(),
        ];
        assert_eq!(named, right, "turned {turn}");
    }
    // Square on, two corners are as far right as each other, and the name is between them.
    let env = frame_env(&figure, &level_curve_at(&[("turn", 0.0)])).unwrap();
    assert_eq!(env.get("rightmost.x"), Some(1.0 + LEVEL_R));
    assert_eq!(env.get("rightmost.y").map(f64::abs), Some(0.0));
}

/// A drag anywhere turns it: across goes round and round, and up and down stops at the tilt's
/// limits. Keys do the same from how it stands.
#[test]
fn the_level_curves_view_is_turned_by_a_drag_and_by_keys() {
    use pencil_core::frame::{handle_at, nudge_value, turn_value, view_turn};
    use std::f64::consts::PI;
    let figure = level_curve_with("");
    let (w, h) = (520, 420);
    let start = level_curve_at(&[]);
    // No mark has a handle, so a press anywhere takes hold of the view.
    for (px, py) in [(10.0, 10.0), (260.0, 210.0), (500.0, 400.0)] {
        assert_eq!(
            handle_at(&figure, &start, w, h, px, py, 24.0).unwrap(),
            Some(0)
        );
    }
    let from = view_turn(&figure, &start).unwrap();
    assert_eq!(from, (-0.5, 0.55));
    let value =
        |values: &[(String, f64)], name: &str| values.iter().find(|(n, _)| n == name).unwrap().1;
    // Half the panel's shorter side is a radian.
    let turned = turn_value(&figure, &start, 0, w, h, from, 105.0, -42.0).unwrap();
    assert!((value(&turned.values, "turn") - 0.0).abs() < 1e-12);
    assert!((value(&turned.values, "tilt") - 0.35).abs() < 1e-12);
    assert_eq!(turned.stopped, (false, false));
    // Right round, and on: the turn is kept within a turn, and never stops.
    let turned = turn_value(&figure, &start, 0, w, h, from, 210.0 * 7.0, 0.0).unwrap();
    let wrapped = (-0.5 + 7.0 + PI).rem_euclid(2.0 * PI) - PI;
    assert!((value(&turned.values, "turn") - wrapped).abs() < 1e-12);
    assert_eq!(turned.stopped, (false, false));
    // Tilted as far as it goes either way, it stops between side-on and straight down.
    let turned = turn_value(&figure, &start, 0, w, h, from, 0.0, 900.0).unwrap();
    assert_eq!(value(&turned.values, "tilt"), 1.45);
    assert_eq!(turned.stopped, (false, true));
    let turned = turn_value(&figure, &start, 0, w, h, from, 0.0, -900.0).unwrap();
    assert_eq!(value(&turned.values, "tilt"), 0.1);

    // A key is a short drag: right turns it, and up tilts it toward side-on.
    let key = |dx: f64, dy: f64| {
        nudge_value(&figure, &start, 0, w, h, dx, dy)
            .unwrap()
            .unwrap()
    };
    assert!((value(&key(4.2, 0.0), "turn") + 0.48).abs() < 1e-12);
    assert!((value(&key(0.0, -42.0), "tilt") - 0.35).abs() < 1e-12);
}

fn newton_steps() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("025-newton-steps/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("025-newton-steps/newton-steps.pen"), &sheets).unwrap()
}

/// One step of Newton's method for x² + y² = 4 and x·y = 1, worked out apart from the figure:
/// the Jacobian [[2x, 2y], [y, x]] inverted by hand.
fn newton_step([x, y]: C) -> C {
    let (f, g) = (x * x + y * y - 4.0, x * y - 1.0);
    let det = 2.0 * x * x - 2.0 * y * y;
    [
        x - (x * f - 2.0 * y * g) / det,
        y - (-y * f + 2.0 * x * g) / det,
    ]
}

#[test]
fn newton_steps_ir_matches_golden() {
    let figure = newton_steps();
    // The start is dragged, and two buttons set it.
    let [handle] = &figure.scene.handles[..] else {
        panic!("one handle, the start's");
    };
    assert_eq!(handle.mark, "start");
    let actions: Vec<&str> = figure.scene.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(actions, ["step", "back"]);
    let actual = golden_text(&figure.scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/025-newton-steps/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

#[test]
fn newton_steps_terms_are_newtons_method_from_the_start() {
    let figure = newton_steps();
    for start in [[2.7, 2.1], [-1.0, 2.2], [0.4, -2.0], [-2.9, -0.3]] {
        let env = pencil_core::eval::frame_env(
            &figure,
            &level_curve_at(&[("a", start[0]), ("b", start[1])]),
        )
        .unwrap();
        let mut at = start;
        for n in 0..=6 {
            let term = [
                env.get(&format!("v_{n}.x")).unwrap(),
                env.get(&format!("v_{n}.y")).unwrap(),
            ];
            assert!(
                (term[0] - at[0]).abs() < 1e-9 && (term[1] - at[1]).abs() < 1e-9,
                "v_{n} from {start:?}: {term:?}, and Newton's method gives {at:?}"
            );
            at = newton_step(at);
        }
    }
    // From the figure's own start, six steps land on both curves.
    let env = pencil_core::eval::frame_env(&figure, &level_curve_at(&[])).unwrap();
    let (x, y) = (env.get("v_6.x").unwrap(), env.get("v_6.y").unwrap());
    assert!((x * x + y * y - 4.0).abs() < 1e-9 && (x * y - 1.0).abs() < 1e-9);
    // The step the slider picks is that term, at each of its stops.
    for k in 0..=6 {
        let env =
            pencil_core::eval::frame_env(&figure, &level_curve_at(&[("k", k as f64)])).unwrap();
        assert_eq!(env.get("now.x"), env.get(&format!("v_{k}.x")), "k = {k}");
        assert_eq!(env.get("now.y"), env.get(&format!("v_{k}.y")), "k = {k}");
    }
}

#[test]
fn newton_steps_button_takes_the_sequences_next_step() {
    use pencil_core::frame::act;
    let figure = newton_steps();
    let value =
        |values: &[(String, f64)], name: &str| values.iter().find(|(n, _)| n == name).unwrap().1;
    let named = |name: &str| {
        figure
            .scene
            .actions
            .iter()
            .position(|a| a.id == name)
            .unwrap()
    };
    // Each press moves the start one of Newton's steps, so n presses stand where the nth term was.
    let first = pencil_core::eval::frame_env(&figure, &level_curve_at(&[])).unwrap();
    let mut at = [2.7, 2.1];
    for n in 1..=6 {
        let pressed = act(
            &figure,
            &level_curve_at(&[("a", at[0]), ("b", at[1])]),
            named("step"),
        )
        .unwrap();
        let want = newton_step(at);
        at = [value(&pressed, "a"), value(&pressed, "b")];
        assert!(
            (at[0] - want[0]).abs() < 1e-12 && (at[1] - want[1]).abs() < 1e-12,
            "press {n}"
        );
        assert!(
            (at[0] - first.get(&format!("v_{n}.x")).unwrap()).abs() < 1e-9,
            "press {n}"
        );
        assert!(
            (at[1] - first.get(&format!("v_{n}.y")).unwrap()).abs() < 1e-9,
            "press {n}"
        );
    }
    // The way back is to where the figure starts.
    let pressed = act(
        &figure,
        &level_curve_at(&[("a", at[0]), ("b", at[1])]),
        named("back"),
    )
    .unwrap();
    assert_eq!((value(&pressed, "a"), value(&pressed, "b")), (2.7, 2.1));
    // A step that would leave the window stops at the params' ranges.
    let pressed = act(
        &figure,
        &level_curve_at(&[("a", 0.31), ("b", 0.3)]),
        named("step"),
    )
    .unwrap();
    let want = newton_step([0.31, 0.3]);
    assert!(want[0].abs() > 3.0 && want[1].abs() > 2.4, "{want:?}");
    assert_eq!(value(&pressed, "a"), 3.0_f64.copysign(want[0]));
    assert_eq!(value(&pressed, "b"), 2.4_f64.copysign(want[1]));
    // On y = x there's no step, and the start stays.
    let pressed = act(
        &figure,
        &level_curve_at(&[("a", 1.5), ("b", 1.5)]),
        named("step"),
    )
    .unwrap();
    assert_eq!((value(&pressed, "a"), value(&pressed, "b")), (1.5, 1.5));
}

fn skew_sliders() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("027-skew-sliders/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("027-skew-sliders/skew-sliders.pen"), &sheets).unwrap()
}

/// The Doyle system for (p, q), worked out apart from a figure, in real numbers: K for a grid
/// direction, F and G, and their slopes in μ and ν by the chain rule, written out by hand.
/// With ρ = e^(ax) and θ = bx + y, where T(w) = x + iy, a = ν/(1 + μ²) and b = νμ/(1 + μ²):
///   K = (ρ² − 2ρ cos θ + 1)/(ρ + 1)²,
///   ∂K/∂ρ = 2(ρ − 1)(1 + cos θ)/(ρ + 1)³,  ∂K/∂θ = 2ρ sin θ/(ρ + 1)².
struct DoyleSystem {
    p: f64,
    q: f64,
}

impl DoyleSystem {
    /// The grid directions 1, ω and 1 + ω.
    const DIRECTIONS: [C; 3] = [
        [1.0, 0.0],
        [-0.5, 0.866_025_403_784_438_6],
        [0.5, 0.866_025_403_784_438_6],
    ];

    /// T(w) = 2πi·w/A, as x + iy.
    fn turn(&self, [wr, wi]: C) -> C {
        let (ar, ai) = (
            -self.p - (self.q - self.p) / 2.0,
            (self.q - self.p) * 0.866_025_403_784_438_6,
        );
        let n2 = ar * ar + ai * ai;
        let tau = 2.0 * std::f64::consts::PI;
        [
            -tau * (wi * ar - wr * ai) / n2,
            tau * (wr * ar + wi * ai) / n2,
        ]
    }

    /// Where the grid point w lands.
    fn center(&self, w: C, [mu, nu]: C) -> C {
        let [x, y] = self.turn(w);
        let s = 1.0 / (1.0 + mu * mu);
        let (rho, theta) = ((nu * s * x).exp(), nu * mu * s * x + y);
        [rho * theta.cos(), rho * theta.sin()]
    }

    /// K for a direction, and its slopes in μ and ν.
    fn k2(&self, w: C, [mu, nu]: C) -> (f64, C) {
        let [x, y] = self.turn(w);
        let s = 1.0 / (1.0 + mu * mu);
        let (rho, theta) = ((nu * s * x).exp(), nu * mu * s * x + y);
        let value = (rho * rho - 2.0 * rho * theta.cos() + 1.0) / (rho + 1.0).powi(2);
        let by_rho = 2.0 * (rho - 1.0) * (1.0 + theta.cos()) / (rho + 1.0).powi(3);
        let by_theta = 2.0 * rho * theta.sin() / (rho + 1.0).powi(2);
        let (rho_mu, theta_mu) = (
            rho * x * (-2.0 * mu * nu * s * s),
            x * nu * s * s * (1.0 - mu * mu),
        );
        let (rho_nu, theta_nu) = (rho * x * s, mu * s * x);
        (
            value,
            [
                by_rho * rho_mu + by_theta * theta_mu,
                by_rho * rho_nu + by_theta * theta_nu,
            ],
        )
    }

    /// F = K(ω) − K(1 + ω) and G = K(1) − K(1 + ω), each with its slopes.
    fn system(&self, v: C) -> [(f64, C); 2] {
        let [one, omega, sum] = Self::DIRECTIONS.map(|w| self.k2(w, v));
        let less = |a: (f64, C), b: (f64, C)| (a.0 - b.0, [a.1[0] - b.1[0], a.1[1] - b.1[1]]);
        [less(omega, sum), less(one, sum)]
    }

    /// One step of Newton's method, by Cramer's rule.
    fn step(&self, v: C) -> C {
        let [(f, [fm, fn_]), (g, [gm, gn])] = self.system(v);
        let det = fm * gn - fn_ * gm;
        [
            v[0] - (f * gn - fn_ * g) / det,
            v[1] - (fm * g - f * gm) / det,
        ]
    }
}

#[test]
fn skew_sliders_ir_matches_golden() {
    let figure = skew_sliders();
    assert!(figure.scene.handles.is_empty());
    let actions: Vec<&str> = figure.scene.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(actions, ["step", "plain"]);
    let actual = golden_text(&figure.scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/027-skew-sliders/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

#[test]
fn skew_sliders_equations_and_circles_are_the_doyle_systems() {
    let figure = skew_sliders();
    let doyle = DoyleSystem { p: 2.0, q: 7.0 };
    for v in [[0.0, 1.0], [0.04, 0.9], [-0.06, 1.25], [0.013, 1.07]] {
        let env =
            pencil_core::eval::frame_env(&figure, &level_curve_at(&[("mu", v[0]), ("nu", v[1])]))
                .unwrap();
        let get = |name: &str| env.get(name).unwrap();
        // What the readouts say.
        let [(f, _), (g, _)] = doyle.system(v);
        let knobs = [get("knobs.x"), get("knobs.y")];
        assert_eq!(knobs, v);
        // The step the button would take is Newton's, with slopes worked out by hand.
        let want = doyle.step(v);
        let stepped = [get("stepped.x"), get("stepped.y")];
        assert!(
            (stepped[0] - want[0]).abs() < 1e-11 && (stepped[1] - want[1]).abs() < 1e-11,
            "from {v:?}: {stepped:?}, and by hand {want:?}"
        );
        // k is the 1 + ω neighbor's, so that pair touches the circle at 1 whatever the knobs say,
        // and each of the other pairs misses by what its equation reads.
        let k = get("k");
        let ratio = |w: C| {
            let [x, y] = doyle.center(w, v);
            ((x - 1.0).hypot(y) / (x.hypot(y) + 1.0)).powi(2)
        };
        let [one, omega, sum] = DoyleSystem::DIRECTIONS.map(ratio);
        assert!((k * k - sum).abs() < 1e-12, "{v:?}");
        assert!((omega - sum - f).abs() < 1e-12 && (one - sum - g).abs() < 1e-12);
    }
}

#[test]
fn skew_sliders_button_is_newtons_step_and_lands_on_the_sites_skew() {
    use pencil_core::frame::act;
    let figure = skew_sliders();
    let doyle = DoyleSystem { p: 2.0, q: 7.0 };
    let value =
        |values: &[(String, f64)], name: &str| values.iter().find(|(n, _)| n == name).unwrap().1;
    let named = |name: &str| {
        figure
            .scene
            .actions
            .iter()
            .position(|a| a.id == name)
            .unwrap()
    };
    // From the plain grid, where the figure starts.
    let mut at = [0.0, 1.0];
    for press in 1..=6 {
        let pressed = act(
            &figure,
            &level_curve_at(&[("mu", at[0]), ("nu", at[1])]),
            named("step"),
        )
        .unwrap();
        let want = doyle.step(at);
        at = [value(&pressed, "mu"), value(&pressed, "nu")];
        assert!(
            (at[0] - want[0]).abs() < 1e-11 && (at[1] - want[1]).abs() < 1e-11,
            "press {press}: {at:?}, and by hand {want:?}"
        );
    }
    // The site's own solver's numbers for (2, 7), which `007-lattice` is checked against too.
    assert!((at[0] - -0.00018454203190822107).abs() < 1e-9, "{at:?}");
    assert!((at[1] - 1.0450243194841884).abs() < 1e-9, "{at:?}");
    let env =
        pencil_core::eval::frame_env(&figure, &level_curve_at(&[("mu", at[0]), ("nu", at[1])]))
            .unwrap();
    assert!((env.get("k").unwrap() - 0.48205844419983157).abs() < 1e-9);
    // There, all six neighbors are on the limaçon: |z − 1| = k(|z| + 1) for each.
    let k = env.get("k").unwrap();
    for w in DoyleSystem::DIRECTIONS {
        for sign in [1.0, -1.0] {
            let [x, y] = doyle.center([sign * w[0], sign * w[1]], at);
            assert!(((x - 1.0).hypot(y) - k * (x.hypot(y) + 1.0)).abs() < 1e-9);
        }
    }
    // The way back is the plain grid.
    let pressed = act(
        &figure,
        &level_curve_at(&[("mu", at[0]), ("nu", at[1])]),
        named("plain"),
    )
    .unwrap();
    assert_eq!((value(&pressed, "mu"), value(&pressed, "nu")), (0.0, 1.0));
}

fn doyle_flower() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("028-doyle-flower/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("028-doyle-flower/doyle-flower.pen"), &sheets).unwrap()
}

#[test]
fn doyle_flower_ir_matches_golden() {
    let figure = doyle_flower();
    assert!(figure.scene.handles.is_empty() && figure.scene.actions.is_empty());
    let actual = golden_text(&figure.scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/028-doyle-flower/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

#[test]
fn doyle_flower_steps_are_newtons_method_from_the_plain_grid() {
    let figure = doyle_flower();
    for (p, q) in [(3.0, 4.0), (1.0, 3.0), (2.0, 7.0), (9.0, 25.0), (0.0, 30.0)] {
        let doyle = DoyleSystem { p, q };
        let at = |n: f64| {
            pencil_core::eval::frame_env(&figure, &level_curve_at(&[("q", q), ("p", p), ("n", n)]))
                .unwrap()
        };
        let env = at(0.0);
        // Each term is Newton's step from the one before, with slopes worked out by hand.
        let mut want = [0.0, 1.0];
        for j in 0..=5 {
            let term = [
                env.get(&format!("v_{j}.x")).unwrap(),
                env.get(&format!("v_{j}.y")).unwrap(),
            ];
            assert!(
                (term[0] - want[0]).abs() < 1e-10 && (term[1] - want[1]).abs() < 1e-10,
                "v_{j} for ({p}, {q}): {term:?}, and by hand {want:?}"
            );
            // The slider's step is that term, and the flower's k and miss are its.
            let here = at(j as f64);
            assert_eq!(here.get("v.x"), Some(term[0]), "n = {j}");
            assert_eq!(here.get("v.y"), Some(term[1]), "n = {j}");
            let [(f, _), (g, _)] = doyle.system(want);
            assert!((here.get("residual").unwrap() - f.hypot(g)).abs() < 1e-10);
            let (k2, _) = doyle.k2(DoyleSystem::DIRECTIONS[1], want);
            assert!((here.get("k").unwrap() - k2.sqrt()).abs() < 1e-10);
            want = doyle.step(want);
        }
        // Five steps are where `solve` lands, which the view is sized from.
        let last = [env.get("v_5.x").unwrap(), env.get("v_5.y").unwrap()];
        let solved = [env.get("mu").unwrap(), env.get("nu").unwrap()];
        assert!(
            (last[0] - solved[0]).abs() < 1e-9 && (last[1] - solved[1]).abs() < 1e-9,
            "({p}, {q}): {last:?} after five steps, and solved {solved:?}"
        );
        // There all six neighbors touch the circle at 1: |z − 1| = k(|z| + 1).
        let k = env.get("k_solved").unwrap();
        for w in DoyleSystem::DIRECTIONS {
            for sign in [1.0, -1.0] {
                let [x, y] = doyle.center([sign * w[0], sign * w[1]], solved);
                assert!(
                    ((x - 1.0).hypot(y) - k * (x.hypot(y) + 1.0)).abs() < 1e-9,
                    "({p}, {q})"
                );
            }
        }
    }
}

#[test]
fn doyle_flower_angles_are_the_tangents_and_add_to_a_half_turn() {
    use std::f64::consts::PI;
    let figure = doyle_flower();
    for (p, q) in [
        (3.0, 4.0),
        (1.0, 3.0),
        (2.0, 7.0),
        (9.0, 25.0),
        (0.0, 30.0),
        (30.0, 30.0),
    ] {
        let doyle = DoyleSystem { p, q };
        for n in 0..=5 {
            let env = pencil_core::eval::frame_env(
                &figure,
                &level_curve_at(&[("q", q), ("p", p), ("n", n as f64)]),
            )
            .unwrap();
            let get = |name: &str| env.get(name).unwrap();
            let angles = [get("first"), get("second"), get("third")];
            assert!(
                (angles.iter().sum::<f64>() - PI).abs() < 1e-12,
                "({p}, {q})"
            );
            assert!(angles.iter().all(|a| *a > 0.0 && *a < PI), "{angles:?}");
            // On the plain grid, every one is a sixth of a turn.
            if n == 0 {
                assert!(angles.iter().all(|a| (a - PI / 3.0).abs() < 1e-12));
            }
            // Each is the turn from one arm's direction at 1 to the next's: log z's direction,
            // from the skew written out in real numbers.
            let v = [get("v.x"), get("v.y")];
            let s = 1.0 / (1.0 + v[0] * v[0]);
            let direction = |w: C| {
                let [x, y] = doyle.turn(w);
                (v[1] * v[0] * s * x + y).atan2(v[1] * s * x)
            };
            let [one, omega, sum] = DoyleSystem::DIRECTIONS.map(direction);
            let turn = |a: f64, b: f64| (b - a).rem_euclid(2.0 * PI);
            let want = [turn(one, sum), turn(sum, omega), turn(omega, one + PI)];
            for (got, want) in angles.iter().zip(want) {
                assert!((got - want).abs() < 1e-12, "({p}, {q}) at step {n}");
            }
        }
    }
}

fn digits_chart() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("029-digits-chart/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("029-digits-chart/digits-chart.pen"), &sheets).unwrap()
}

#[test]
fn digits_chart_ir_matches_golden() {
    let figure = digits_chart();
    assert!(figure.scene.handles.is_empty() && figure.scene.actions.is_empty());
    let actual = golden_text(&figure.scene.to_json());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/029-digits-chart/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The bars are what the site's loop gives, run apart from the figure with slopes worked out by
/// hand: from the plain grid, how far off each step is, until one is as exact as it gets.
#[test]
fn digits_chart_bars_are_newtons_digits_until_it_is_exact() {
    let figure = digits_chart();
    for (choice, (p, q)) in [(1.0, 3.0), (2.0, 7.0), (9.0, 25.0)]
        .into_iter()
        .enumerate()
    {
        let doyle = DoyleSystem { p, q };
        let mut v = [0.0, 1.0];
        let mut errors = Vec::new();
        for _ in 0..7 {
            let [(f, _), (g, _)] = doyle.system(v);
            errors.push(f.hypot(g).max(1e-16));
            if *errors.last().unwrap() < 1e-14 {
                break;
            }
            v = doyle.step(v);
        }
        let env = pencil_core::eval::frame_env(
            &figure,
            &level_curve_at(&[("spiral.index", choice as f64)]),
        )
        .unwrap();
        let get = |name: &str| env.get(name).unwrap();
        assert_eq!((get("p"), get("q")), (p, q));
        // It gets there in under seven steps, and the figure counts as many.
        assert!(errors.len() < 7, "({p}, {q}): {errors:?}");
        assert_eq!(get("last"), (errors.len() - 1) as f64, "({p}, {q})");
        for (j, error) in errors.iter().enumerate() {
            let digits = (-error.log10()).min(16.0);
            let got = get(&format!("digits_{j}"));
            // A digit count is the logarithm of how far off a step is. Near 1e-15 that's a few
            // rounding errors, which two ways of working it out don't share, so the last bar
            // agrees to within half a digit, the ones before it to what a label shows, and the
            // early ones to much more.
            let slack = match *error {
                e if e > 1e-9 => 1e-6,
                e if e > 1e-13 => 0.06,
                _ => 0.5,
            };
            assert!(
                (got - digits).abs() < slack,
                "({p}, {q}) step {j}: {got}, and by hand {digits}"
            );
            // A step that was taken has every step before it short of exact.
            assert!(get(&format!("before_{j}")) >= 1e-14, "({p}, {q}) step {j}");
        }
        // And the steps after the last weren't: something before each was already exact.
        for j in errors.len()..7 {
            assert!(get(&format!("before_{j}")) < 1e-14, "({p}, {q}) step {j}");
        }
        // The digits about double from one step to the next once it's close.
        let last = errors.len() - 1;
        assert!(get(&format!("digits_{}", last - 1)) > 1.6 * get(&format!("digits_{}", last - 2)));
        // A pick past the last step reads as the last.
        for pick in 0..7 {
            let env = pencil_core::eval::frame_env(
                &figure,
                &level_curve_at(&[("spiral.index", choice as f64), ("pick", pick as f64)]),
            )
            .unwrap();
            assert_eq!(env.get("shown"), Some(pick.min(last) as f64));
        }
    }
}

fn newton_line() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("030-newton-line/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("030-newton-line/newton-line.pen"), &sheets).unwrap()
}

#[test]
fn newton_line_ir_matches_golden() {
    let figure = newton_line();
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/030-newton-line/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The guesses are Newton's for x² − 2 from 2.8, which is the old rule of averaging a guess with 2
/// over it, and each tangent's moving end stays on the tangent line the whole way down, however
/// tall the figure draws y.
#[test]
fn newton_line_follows_each_tangent_to_the_next_guess() {
    let figure = newton_line();
    let at = |time: f64| {
        pencil_core::eval::frame_env(
            &figure,
            &pencil_core::frame::Inputs {
                time,
                params: Vec::new(),
            },
        )
        .unwrap()
    };
    let held = at(7.8);
    let get = |name: &str| held.get(name).unwrap();
    let tall = get("tall");
    let mut x = 2.8_f64;
    let mut guesses = vec![x];
    for _ in 0..4 {
        x = (x + 2.0 / x) / 2.0;
        guesses.push(x);
    }
    for (j, guess) in guesses.iter().enumerate() {
        assert!((get(&format!("x_{j}")) - guess).abs() < 1e-14, "x_{j}");
    }
    // Four steps are within a millionth of √2, and each is closer than the one before.
    assert!((guesses[4] - 2.0_f64.sqrt()).abs() < 1e-6);
    assert!(
        guesses
            .windows(2)
            .all(|w| w[1] < w[0] && w[1] > 2.0_f64.sqrt())
    );
    assert_eq!(get("root_at.x"), 2.0_f64.sqrt());

    // Each step's beat starts 1.8 s after the last, 0.2 s in, and runs a second.
    for (step, name) in ["first", "second", "third", "fourth"].iter().enumerate() {
        let (a, b) = (guesses[step], guesses[step + 1]);
        let start = 0.2 + 1.8 * step as f64;
        for part in [0.0, 0.13, 0.5, 0.9, 1.0] {
            let env = at(start + part);
            let (px, py) = (
                env.get(&format!("{name}_landed.x")).unwrap(),
                env.get(&format!("{name}_landed.y")).unwrap() / tall,
            );
            // On the line through (a, f(a)) with the curve's slope there, 2a.
            let line = (a * a - 2.0) + 2.0 * a * (px - a);
            assert!(
                (py - line).abs() < 1e-12,
                "{name} at {part}: {py} and {line}"
            );
            // It starts on the curve and ends on the axis at the next guess.
            if part == 0.0 {
                assert!((px - a).abs() < 1e-12, "{name}");
            }
            if part == 1.0 {
                assert!((px - b).abs() < 1e-12 && py.abs() < 1e-12, "{name}");
            }
        }
        // By then the dot on the curve over the guess it left is all the way up.
        let env = at(start);
        let high = env.get(&format!("{name}_high.y")).unwrap() / tall;
        assert!((high - (a * a - 2.0)).abs() < 1e-12, "{name}");
    }
}

fn taut_string() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("026-taut-string/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("026-taut-string/taut-string.pen"), &sheets).unwrap()
}

#[test]
fn taut_string_ir_matches_golden() {
    let figure = taut_string();
    // One mark from end to end: two points with an arc between them, and open.
    let pencil_core::ir::Form::Path(parts) = mark_form(&figure, "string") else {
        panic!("the string is a path");
    };
    assert!(matches!(
        parts[..],
        [
            pencil_core::ir::Part::Point(_),
            pencil_core::ir::Part::Arc(_),
            pencil_core::ir::Part::Point(_)
        ]
    ));
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/026-taut-string/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The string is taut, tested without the angles the figure finds its arc by: it starts at A and
/// ends at B, each straight part touches the disk only where the arc takes over, which is what
/// a tangent is, and between them it stays on the disk's edge, going one way round, over the top.
#[test]
fn taut_string_is_two_tangents_and_the_arc_between_them() {
    let figure = taut_string();
    let b = [2.6, -0.7];
    for a in [
        [-2.5, -0.9],
        [-3.0, 0.8],
        [-1.4, -1.2],
        [-1.4, 0.8],
        [-2.2, 0.1],
    ] {
        let env =
            pencil_core::eval::frame_env(&figure, &level_curve_at(&[("ax", a[0]), ("ay", a[1])]))
                .unwrap();
        let lines = pencil_core::stroke::lines(
            mark_form(&figure, "string"),
            &env,
            &figure.scene.viewport,
            560,
            280,
            false,
            0.0,
        )
        .unwrap();
        let [line] = &lines[..] else {
            panic!("one line from A to B, found {}", lines.len());
        };
        assert!(!line.closed);
        let points = &line.points;
        let last = points.len() - 1;
        assert_eq!((points[0], points[last]), (a, b), "from {a:?}");
        // All but its ends is on the circle of radius 1 about the origin.
        let arc = &points[1..last];
        assert!(arc.len() > 8, "{} points on the arc", arc.len());
        for p in arc {
            assert!((p[0].hypot(p[1]) - 1.0).abs() < 1e-12, "{p:?} from {a:?}");
        }
        // A tangent from an end meets the radius to where it touches at a right angle.
        for (end, touch) in [(a, arc[0]), (b, arc[arc.len() - 1])] {
            let along = [touch[0] - end[0], touch[1] - end[1]];
            let dot = along[0] * touch[0] + along[1] * touch[1];
            assert!(dot.abs() < 1e-12, "{dot} at {touch:?} from {a:?}");
            // So its length is what Pythagoras says, with the radius and the way to the center.
            let want = (end[0] * end[0] + end[1] * end[1] - 1.0).sqrt();
            assert!((along[0].hypot(along[1]) - want).abs() < 1e-12);
        }
        // Clockwise all the way, and over the top: it's above the center's height where it
        // crosses over the center.
        for pair in arc.windows(2) {
            let turn = pair[0][0] * pair[1][1] - pair[0][1] * pair[1][0];
            assert!(turn < 0.0, "{pair:?} from {a:?}");
        }
        let over = arc
            .iter()
            .min_by(|p, q| p[0].abs().total_cmp(&q[0].abs()))
            .unwrap();
        assert!(over[1] > 0.9, "{over:?} from {a:?}");
        // The shortest way over: no longer than going by the top of the disk through any other
        // pair of points on it, tried on a grid. A straight part can't go through the disk, so
        // its end is on the outer side of the tangent where it lands.
        let length: f64 = points
            .windows(2)
            .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
            .sum();
        let rim = |t: f64| [t.cos(), t.sin()];
        let far = |p: [f64; 2], q: [f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
        let clear =
            |end: [f64; 2], q: [f64; 2]| (end[0] - q[0]) * q[0] + (end[1] - q[1]) * q[1] >= 0.0;
        let steps = 400;
        let mut best = f64::INFINITY;
        for i in 0..=steps {
            // Where it meets the disk, from the far left round to the top.
            let meet = std::f64::consts::PI * (1.0 - 0.5 * i as f64 / steps as f64);
            for j in 0..=steps {
                let leave = std::f64::consts::FRAC_PI_2 * (1.0 - j as f64 / steps as f64);
                if clear(a, rim(meet)) && clear(b, rim(leave)) {
                    let way = far(a, rim(meet)) + (meet - leave) + far(rim(leave), b);
                    best = best.min(way);
                }
            }
        }
        // The grid's best is a little long, since it misses the exact points, and the sampled
        // arc a little short, since chords cut corners.
        assert!(length <= best + 1e-9, "{length} against {best} from {a:?}");
        assert!(best - length < 1e-3, "{length} against {best} from {a:?}");
    }
}

fn newton_zoom() -> pencil_core::Figure {
    let sheets = [
        square_read("theme.style"),
        square_read("031-newton-zoom/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    build(&square_read("031-newton-zoom/newton-zoom.pen"), &sheets).unwrap()
}

#[test]
fn newton_zoom_ir_matches_golden() {
    let figure = newton_zoom();
    let actual = golden_text(&figure.scene.to_json());
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/031-newton-zoom/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The guesses are Newton's for x² − 2 from 2.8, the old rule of averaging a guess with 2 over
/// it. While the figure holds, its view is the step's triangle with its room around it. Between two
/// steps it's as far along the way as `s` is, so it never jumps, and the way back is the same frames.
#[test]
fn newton_zoom_moves_its_view_from_each_step_to_the_next() {
    use pencil_core::frame::{Inputs, view_for, window};
    let figure = newton_zoom();
    let (w, h) = (480, 320);
    let shown = |time: f64| window(&view_for(&figure, &Inputs::at(time), w, h).unwrap());
    let mut x = 2.8f64;
    // The window that holds a step's triangle with 0.3 of its size around it, at the frame's shape.
    let mut steps = Vec::new();
    for _ in 0..5 {
        let next = (x + 2.0 / x) / 2.0;
        let (a, b) = (x, next);
        let height = (a * a - 2.0) / 4.0;
        let (wide, tall) = ((a - b) * 1.6, height * 1.6);
        let width = wide.max(tall * w as f64 / h as f64);
        steps.push([(a + b) / 2.0, height / 2.0, width]);
        x = next;
    }
    let near = |a: [f64; 3], b: [f64; 3]| {
        ((a[0] - b[0]).hypot(a[1] - b[1]) / b[2]).max((a[2] / b[2]).ln().abs()) < 1e-6
    };
    assert!(steps[0][2] / steps[4][2] > 1e7, "{steps:?}");
    // Held: before the first beat, and at the end of each.
    for (time, step) in [
        (0.0, 0),
        (0.6, 0),
        (2.2, 1),
        (4.6, 2),
        (7.0, 3),
        (10.0, 4),
        (11.2, 4),
    ] {
        assert!(near(shown(time), steps[step]), "{time}: {:?}", shown(time));
    }
    // Between them the view is `s` of the way, whatever drives it: here the beats, eased.
    let step_at = |time: f64| {
        let env = pencil_core::eval::frame_env(&figure, &Inputs::at(time)).unwrap();
        env.get("s").unwrap()
    };
    let on_the_way = |s: f64| {
        let from = (s.floor() as usize).min(3);
        pencil_core::zoom::Path::new(steps[from], steps[from + 1]).at(s - from as f64)
    };
    let mut between = 0;
    for i in 0..=1240 {
        let time = i as f64 / 100.0;
        let s = step_at(time);
        assert!(near(shown(time), on_the_way(s)), "{time}, step {s}");
        between += usize::from(s.fract() > 0.01 && s.fract() < 0.99);
    }
    assert!(between > 100, "only {between} frames between steps");
    // No jump as a beat starts, in or out.
    for start in [0.6, 3.0, 5.4, 7.8, 11.2] {
        let (before, after) = (shown(start - 1e-5), shown(start + 1e-5));
        let apart = ((before[0] - after[0]).hypot(before[1] - after[1]) / before[2])
            .max((before[2] / after[2]).ln().abs());
        assert!(apart < 1e-2, "{start}: {before:?} then {after:?}");
    }
    // The last beat goes all the way back, through every step.
    assert!(near(shown(12.0), steps[0]));
    // A reader who holds the step gets its view from the frame: the move from what was on
    // screen is their page's.
    for (k, step) in steps.iter().enumerate() {
        let held = Inputs {
            time: 6.0,
            params: vec![("s".to_string(), k as f64)],
        };
        assert!(near(
            window(&view_for(&figure, &held, w, h).unwrap()),
            *step
        ));
    }
}

/// At the last step the view is about 5×10⁻⁸ wide, around √2, where a single-precision number
/// can't tell one side of the frame from the other. What's handed to the renderers is still where
/// the mathematics puts it: each dot's center, the tangent's line through both of its dots, and the
/// curve, which is traced through the frame and lies on (x² − 2) / 4 there.
#[test]
fn newton_zoom_keeps_its_marks_in_place_at_its_deepest() {
    use pencil_core::frame::{Inputs, device, dot_slot, prepare, view_for};
    use pencil_core::stroke::FLOATS_PER_SEGMENT;
    let figure = newton_zoom();
    let (w, h) = (960, 640);
    let at = Inputs::at(10.5);
    let view = view_for(&figure, &at, w, h).unwrap();
    assert!(view.x[1] - view.x[0] < 1e-7, "{view:?}");
    let prepared = prepare(&figure, &at, w, h, 2.0).unwrap();
    // The guesses, worked out here by averaging.
    let mut x = vec![2.8f64];
    for k in 0..5 {
        x.push((x[k] + 2.0 / x[k]) / 2.0);
    }
    let f = |x: f64| (x * x - 2.0) / 4.0;
    let px = |x: f64, y: f64| device(x, y, &view, w, h);
    let marks = &figure.scene.marks;
    let dot = |id: &str| {
        let k = marks
            .iter()
            .filter(|m| matches!(m.form, pencil_core::ir::Form::Dot(_)))
            .position(|m| m.id == id)
            .unwrap();
        let slot = dot_slot(k) * 4;
        (
            prepared.geometry[slot] as f64,
            prepared.geometry[slot + 1] as f64,
        )
    };
    let close = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 0.05;
    let (high, next) = (px(x[4], f(x[4])), px(x[5], 0.0));
    assert!(
        close(dot("fifth_high"), high),
        "{:?} for {high:?}",
        dot("fifth_high")
    );
    assert!(
        close(dot("fifth_next"), next),
        "{:?} for {next:?}",
        dot("fifth_next")
    );
    assert!(close(dot("root_at"), px(2f64.sqrt(), 0.0)));
    // Both are in the frame, well apart.
    assert!((high.0 - next.0).abs() > 300.0 && high.0 < w as f64 && next.0 > 0.0);
    let layer_of = |id: &str| {
        marks
            .iter()
            .zip(&figure.styles.marks)
            .take_while(|(mark, _)| mark.id != id)
            .filter(|(mark, style)| style.stroke_is_line(&mark.form))
            .count()
    };
    // How far a point is from the nearest of a stroke's segments, in device pixels.
    let from = |id: &str, p: (f64, f64)| {
        prepared.strokes[layer_of(id)]
            .chunks(FLOATS_PER_SEGMENT)
            .map(|s| {
                let (ax, ay, bx, by) = (s[0] as f64, s[1] as f64, s[2] as f64, s[3] as f64);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (p.0 - ax - t * dx).hypot(p.1 - ay - t * dy)
            })
            .fold(f64::INFINITY, f64::min)
    };
    assert!(
        from("fifth_tangent", high) < 0.1,
        "{}",
        from("fifth_tangent", high)
    );
    assert!(
        from("fifth_tangent", next) < 0.1,
        "{}",
        from("fifth_tangent", next)
    );
    assert!(from("fifth_rise", px(x[4], f(x[4]) / 2.0)) < 0.1);
    // The curve, across the frame.
    for part in [0.02, 0.25, 0.5, 0.75, 0.98] {
        let at = view.x[0] + part * (view.x[1] - view.x[0]);
        let off = from("graph", px(at, f(at)));
        assert!(off < 0.1, "{part}: {off} px from the curve");
    }
    // The fourth step's tangent ends at this step's guess, coming from 4×10⁶ pixels away.
    assert!(from("fourth_tangent", px(x[4], 0.0)) < 0.1);
    let far = px(x[3], f(x[3]));
    let toward = (far.0 - px(x[4], 0.0).0, far.1 - px(x[4], 0.0).1);
    let along = 200.0 / toward.0.hypot(toward.1);
    let on_it = (
        px(x[4], 0.0).0 + toward.0 * along,
        px(x[4], 0.0).1 + toward.1 * along,
    );
    let off = from("fourth_tangent", on_it);
    assert!(off < 0.25, "{off} px off a line from far outside the frame");
}

fn newton_doyle() -> pencil_core::Composition {
    let sheets = [
        square_read("theme.style"),
        square_read("032-newton-doyle/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    pencil_core::compose(&square_read("032-newton-doyle/newton-doyle.pen"), &sheets).unwrap()
}

/// The figure with time taking it through its steps, as `031-newton-zoom` has it. Its steps are a
/// reader's to take, and a figure can be both.
fn newton_doyle_played() -> pencil_core::Composition {
    let sheets = [
        square_read("theme.style"),
        square_read("032-newton-doyle/plain.style"),
    ];
    let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
    let document = square_read("032-newton-doyle/newton-doyle.pen");
    let turn = "param turn =";
    assert!(document.contains(turn));
    let played = "pause 1.5\n\
         beat first for 0.8\n\
         pause 1.8\n\
         beat second for 1\n\
         pause 1.8\n\
         beat third for 1.6\n\
         pause 1.8\n\
         beat fourth for 2.2\n\
         pause 2.4\n\
         beat back for 0.8\n\
         pause 0.4\n\
         bind k = mod(ceil(beat), 5)\n";
    pencil_core::compose(
        &document.replacen(turn, &format!("{played}{turn}"), 1),
        &sheets,
    )
    .unwrap()
}

#[test]
fn newton_doyle_ir_matches_golden() {
    let composition = newton_doyle();
    let scenes: Vec<_> = composition
        .panels
        .iter()
        .map(|p| p.figure.scene.to_json())
        .collect();
    let actual = golden_text(&serde_json::Value::Array(scenes));
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/032-newton-doyle/expected.ir.json");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(golden).unwrap());
}

/// The Doyle system for p = 1 and q = 3 as the site's `doyle.ts` writes it, in real numbers, and
/// not as the figure does, through `exp` of a complex number: F and G at a skew (μ, ν).
fn doyle_f(v: C) -> C {
    use std::f64::consts::PI;
    let (p, q) = (1.0, 3.0);
    let n2 = p * p - p * q + q * q;
    let root3 = 3f64.sqrt();
    let k2 = |re: f64, im: f64| {
        let x = ((p + q) * im + root3 * (q - p) * re) * PI / n2;
        let y = -(root3 * (p - q) * im + (p + q) * re) * PI / n2;
        let s = 1.0 / (v[0] * v[0] + 1.0);
        let rho = (v[1] * s * x).exp();
        let theta = v[1] * v[0] * s * x + y;
        (rho * rho - 2.0 * rho * theta.cos() + 1.0) / (rho + 1.0).powi(2)
    };
    let (k1, kw, kw1) = (k2(1.0, 0.0), k2(-0.5, root3 / 2.0), k2(0.5, root3 / 2.0));
    [kw - kw1, k1 - kw1]
}

/// Its gradients, ∇F and ∇G, by central differences, as the site takes them.
fn doyle_grads(v: C) -> [C; 2] {
    let h = 1e-6;
    let (xp, xm) = (doyle_f([v[0] + h, v[1]]), doyle_f([v[0] - h, v[1]]));
    let (yp, ym) = (doyle_f([v[0], v[1] + h]), doyle_f([v[0], v[1] - h]));
    [
        [(xp[0] - xm[0]) / (2.0 * h), (yp[0] - ym[0]) / (2.0 * h)],
        [(xp[1] - xm[1]) / (2.0 * h), (yp[1] - ym[1]) / (2.0 * h)],
    ]
}

/// A step's two ends, as the figure has them: the point it leaves and the one it lands on.
fn doyle_ends(env: &pencil_core::eval::Env) -> [C; 2] {
    let at = |name: &str| {
        [
            env.get(&format!("{name}.x")).unwrap(),
            env.get(&format!("{name}.y")).unwrap(),
        ]
    };
    [at("from"), at("to")]
}

fn doyle_step(k: f64) -> pencil_core::frame::Inputs {
    pencil_core::frame::Inputs {
        time: 0.0,
        params: vec![("k".to_string(), k)],
    }
}

/// A frame's values in a view this size, with the view that's shown among what they read: which
/// step is drawn depends on it.
fn doyle_env(
    figure: &pencil_core::Figure,
    inputs: &pencil_core::frame::Inputs,
    [w, h]: [u32; 2],
) -> pencil_core::eval::Env {
    let seen = pencil_core::frame::seen(figure, inputs, w, h).unwrap();
    pencil_core::eval::frame_env(figure, &seen).unwrap()
}

/// The figure's points are Newton's for the site's system, each step solved by Cramer's rule
/// from gradients taken another way, and they land on a point where both equations hold.
#[test]
fn newton_doyle_steps_are_newtons_and_land_on_the_spiral() {
    let composition = newton_doyle();
    let plane = panel(&composition, "plane");
    let mut v = [0.0, 1.0];
    let mut misses = Vec::new();
    for k in 0..5 {
        let env = doyle_env(plane, &doyle_step(k as f64), [1600, 840]);
        let [from, to] = doyle_ends(&env);
        assert!(near(from, v, 1e-12), "step {k} leaves {from:?}, not {v:?}");
        let [f, g] = doyle_f(from);
        let [df, dg] = doyle_grads(from);
        let det = df[0] * dg[1] - df[1] * dg[0];
        let next = [
            from[0] - (f * dg[1] - df[1] * g) / det,
            from[1] - (df[0] * g - f * dg[0]) / det,
        ];
        // The site's differences are good to about 1e-9 of a gradient, and a step is that much
        // of its own length off.
        let length = (next[0] - from[0]).hypot(next[1] - from[1]);
        assert!(
            near(to, next, 1e-7 * length + 1e-15),
            "step {k} lands {to:?}, not {next:?}"
        );
        misses.push(f.hypot(g));
        v = to;
    }
    // The misses fall faster each step, from 0.17 to 2e-8 at the last point a step leaves, and
    // the point it lands on is the spiral's as near as these numbers go.
    assert!(misses[0] > 0.1 && misses[4] < 1e-7, "{misses:?}");
    assert!(misses.windows(2).all(|m| m[1] < m[0] / 4.0), "{misses:?}");
    let [f, g] = doyle_f(v);
    assert!(f.hypot(g) < 1e-14, "{f} {g}");
    // The answer the views are sized around is that point.
    let env = doyle_env(plane, &doyle_step(4.0), [1600, 840]);
    let root = [env.get("mu").unwrap(), env.get("nu").unwrap()];
    assert!(near(root, v, 1e-13), "{root:?} {v:?}");
}

/// What a step draws, in the plane and on each surface, is where the mathematics puts it, at
/// the first step and at the last, which is a view some 10⁻⁹ across, and with the surfaces
/// turned by a reader.
/// A figure keeps work from one frame to the next: its values, each curve's first samples, each
/// traced field as it was resolved. None of it may show: whatever came before, a frame is what
/// a figure that has drawn nothing makes of the same inputs, to the bit.
#[test]
fn newton_doyle_keeps_nothing_a_frame_can_see() {
    use pencil_core::frame::Inputs;
    let kept = newton_doyle_played();
    let at = |params: &[(&str, f64)]| {
        let mut inputs = Inputs::at(0.0);
        inputs.params = params.iter().map(|(n, v)| (n.to_string(), *v)).collect();
        inputs
    };
    // A step, the views on their way to the next step's, the next step turned, back again, and
    // the first once more.
    let mut moments: Vec<(Inputs, [Option<pencil_core::zoom::Window>; 3])> = vec![
        (at(&[("k", 0.0)]), [None; 3]),
        (
            at(&[("k", 1.0)]),
            [Some([0.2, 0.9, 0.8]), Some([0.2, 0.3, 0.9]), None],
        ),
        (
            at(&[("k", 1.0)]),
            [Some([0.25, 0.85, 0.4]), Some([0.25, 0.3, 0.5]), None],
        ),
        (at(&[("k", 1.0)]), [None; 3]),
        (at(&[("k", 4.0), ("turn", 1.2), ("tilt", 0.5)]), [None; 3]),
        (at(&[("k", 1.0)]), [None; 3]),
        (at(&[("k", 0.0)]), [None; 3]),
    ];
    // And playing: in a move, just after its beat, in the pauses, on the way back out and round
    // to the start, and stepped or turned by a reader while it plays.
    for time in [
        1.6, 1.62, 2.4, 2.9, 4.2, 7.0, 7.1, 12.0, 13.2, 14.9, 15.2, 0.1,
    ] {
        moments.push((Inputs::at(time), [None; 3]));
        if time > 7.0 {
            let mut inputs = at(&[("k", 2.0), ("turn", 0.4)]);
            inputs.time = time;
            moments.push((inputs, [None; 3]));
        }
    }
    for (i, (inputs, shown)) in moments.iter().enumerate() {
        let draw = |composition: &pencil_core::Composition| {
            composition
                .prepare_showing(
                    inputs,
                    shown,
                    812,
                    810,
                    1.0,
                    None,
                    &pencil_core::terms::Estimate,
                )
                .unwrap()
        };
        let (again, fresh) = (draw(&kept), draw(&newton_doyle_played()));
        for (panel, (a, b)) in again.iter().zip(&fresh).enumerate() {
            let case = format!("moment {i}, panel {panel}");
            let bits = |strokes: &[Vec<f32>]| -> Vec<Vec<u32>> {
                strokes
                    .iter()
                    .map(|s| s.iter().map(|v| v.to_bits()).collect())
                    .collect()
            };
            assert_eq!(
                bits(&a.prepared.strokes),
                bits(&b.prepared.strokes),
                "{case}: strokes"
            );
            assert_eq!(
                bits(&a.prepared.inks),
                bits(&b.prepared.inks),
                "{case}: inks"
            );
            assert_eq!(a.prepared.geometry, b.prepared.geometry, "{case}: geometry");
            assert_eq!(a.prepared.labels, b.prepared.labels, "{case}: labels");
        }
    }
    // And the grids are there to be kept: a frame of this figure draws lines of them.
    let frames = kept
        .prepare(
            &moments[0].0,
            812,
            810,
            1.0,
            None,
            &pencil_core::terms::Estimate,
        )
        .unwrap();
    assert!(
        frames
            .iter()
            .all(|f| f.prepared.strokes.iter().any(|s| !s.is_empty()))
    );
}

#[test]
fn newton_doyle_draws_each_step_in_place() {
    use pencil_core::frame::{Inputs, device, dot_slot, prepare, view_for};
    use pencil_core::stroke::FLOATS_PER_SEGMENT;
    let composition = newton_doyle();
    let layer_of = |figure: &pencil_core::Figure, id: &str| {
        figure
            .scene
            .marks
            .iter()
            .zip(&figure.styles.marks)
            .take_while(|(mark, _)| mark.id != id)
            .filter(|(mark, style)| style.stroke_is_line(&mark.form))
            .count()
    };
    // How far a place is from the nearest of a stroke's segments, in device pixels.
    let off = |stroke: &[f32], p: (f64, f64)| {
        stroke
            .chunks(FLOATS_PER_SEGMENT)
            .map(|s| {
                let (ax, ay, bx, by) = (s[0] as f64, s[1] as f64, s[2] as f64, s[3] as f64);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (p.0 - ax - t * dx).hypot(p.1 - ay - t * dy)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (turn, tilt) = (1.2, 0.5);
    for k in [0, 4] {
        let case = format!("step {k}");
        // The plane.
        let plane = panel(&composition, "plane");
        let at = doyle_step(k as f64);
        let env = doyle_env(plane, &at, [1600, 840]);
        let [from, to] = doyle_ends(&env);
        let root = [env.get("mu").unwrap(), env.get("nu").unwrap()];
        let (w, h) = (1600, 840);
        let view = view_for(plane, &at, w, h).unwrap();
        let wide = view.x[1] - view.x[0];
        // The view is the step and the answer, with as much again each side of them.
        let spread = |i: usize| {
            let all = [from[i], to[i], root[i]];
            all.iter().cloned().fold(f64::MIN, f64::max)
                - all.iter().cloned().fold(f64::MAX, f64::min)
        };
        let fitted = (3.0 * spread(0)).max(3.0 * spread(1) * w as f64 / h as f64);
        assert!(
            (wide / fitted - 1.0).abs() < 1e-9,
            "{case}: {wide} for {fitted}"
        );
        if k == 4 {
            assert!(wide < 1e-6, "{wide}");
        }
        let prepared = prepare(plane, &at, w, h, 2.0).unwrap();
        let px = |p: C| device(p[0], p[1], &view, w, h);
        let pixel = wide / w as f64;
        // Each tangent plane's line goes through the next point, and along it the plane is at
        // height 0: f + ∇f·d = 0, to a twentieth of a pixel's worth of height.
        let [f, g] = doyle_f(from);
        let [df, dg] = doyle_grads(from);
        for (id, value, grad) in [("line_F", f, df), ("line_G", g, dg)] {
            let stroke = &prepared.strokes[layer_of(plane, id)];
            assert!(
                off(stroke, px(to)) < 0.05,
                "{case} {id}: {}",
                off(stroke, px(to))
            );
            let steep = grad[0].hypot(grad[1]);
            let mut checked = 0;
            for s in stroke.chunks(FLOATS_PER_SEGMENT) {
                for end in [[s[0], s[1]], [s[2], s[3]]] {
                    let x = view.x[0] + end[0] as f64 / w as f64 * wide;
                    let y = view.y[1] - end[1] as f64 / h as f64 * (view.y[1] - view.y[0]);
                    let height = value + grad[0] * (x - from[0]) + grad[1] * (y - from[1]);
                    // A stroke's ends are single precision, which is a few hundredths of a
                    // pixel in a frame this size.
                    assert!(
                        height.abs() < 0.1 * steep * pixel + 1e-6 * steep * wide,
                        "{case} {id}: {height} at ({x}, {y})"
                    );
                    checked += 1;
                }
            }
            assert!(checked >= 2, "{case} {id}");
        }
        // Each zero curve is where its function is zero, to a quarter of a pixel, and at the
        // last step both go through the answer.
        for (id, which) in [("zero_F", 0), ("zero_G", 1)] {
            let stroke = &prepared.strokes[layer_of(plane, id)];
            assert!(stroke.len() >= FLOATS_PER_SEGMENT, "{case} {id}");
            for s in stroke.chunks(FLOATS_PER_SEGMENT) {
                let x = view.x[0] + s[0] as f64 / w as f64 * wide;
                let y = view.y[1] - s[1] as f64 / h as f64 * (view.y[1] - view.y[0]);
                let grad = doyle_grads([x, y])[which];
                let away = doyle_f([x, y])[which].abs() / grad[0].hypot(grad[1]) / pixel;
                assert!(away < 0.3, "{case} {id}: {away} px at ({x}, {y})");
            }
            if k == 4 {
                assert!(off(stroke, px(root)) < 0.3, "{case} {id}");
            }
        }

        // Each surface, turned.
        for (name, which) in [("height_F", 0), ("height_G", 1)] {
            let surface = panel(&composition, name);
            let turned = Inputs {
                time: 0.0,
                params: vec![
                    ("k".to_string(), k as f64),
                    ("turn".to_string(), turn),
                    ("tilt".to_string(), tilt),
                ],
            };
            let env = doyle_env(surface, &turned, [800, 660]);
            let lift = env.get(["lift_F", "lift_G"][which]).unwrap();
            // The scale of heights: the surface climbs 0.6 for each 1 across at the answer.
            let steep = doyle_grads(root)[which];
            assert!(
                (lift * steep[0].hypot(steep[1]) - 0.6).abs() < 1e-6,
                "{lift}"
            );
            let (w, h) = (800, 660);
            let view = view_for(surface, &turned, w, h).unwrap();
            let prepared = prepare(surface, &turned, w, h, 2.0).unwrap();
            // Where a view with z up draws a point, as the site's `wire3d.ts` has it.
            let px = |p: [f64; 3]| {
                let across = p[0] * turn.cos() - p[1] * turn.sin();
                let away = p[0] * turn.sin() + p[1] * turn.cos();
                device(across, p[2] * tilt.cos() + away * tilt.sin(), &view, w, h)
            };
            let dot = |id: &str| {
                let n = surface
                    .scene
                    .marks
                    .iter()
                    .filter(|m| matches!(m.form, pencil_core::ir::Form::Dot(_)))
                    .position(|m| m.id == id)
                    .unwrap_or_else(|| panic!("no dot `{id}`"));
                let slot = dot_slot(n) * 4;
                (
                    prepared.geometry[slot] as f64,
                    prepared.geometry[slot + 1] as f64,
                )
            };
            let height = lift * doyle_f(from)[which];
            for (id, place) in [
                ("base", [from[0], from[1], 0.0]),
                ("landing", [to[0], to[1], 0.0]),
                ("top", [from[0], from[1], height]),
            ] {
                let (got, want) = (dot(id), px(place));
                // In the frame, and where the point is.
                assert!(
                    want.0 > 0.0 && want.0 < w as f64 && want.1 > 0.0 && want.1 < h as f64,
                    "{case} {name} {id}: {want:?} is out of the frame"
                );
                assert!(
                    (got.0 - want.0).hypot(got.1 - want.1) < 0.05,
                    "{case} {name} {id}: {got:?} for {want:?}"
                );
            }
            // The zero curve is on the floor: at the last step it goes through the answer, and
            // the plane's line through the next point.
            let zero = &prepared.strokes[layer_of(surface, ["zero_F", "zero_G"][which])];
            assert!(zero.len() >= FLOATS_PER_SEGMENT, "{case} {name}");
            if k == 4 {
                let miss = off(zero, px([root[0], root[1], 0.0]));
                assert!(miss < 0.3, "{case} {name}: {miss}");
            }
            let line = &prepared.strokes[layer_of(surface, ["line_F", "line_G"][which])];
            let miss = off(line, px([to[0], to[1], 0.0]));
            assert!(miss < 0.05, "{case} {name}: {miss}");
        }
    }
}

/// The step that's drawn is the slider's with the views at rest, and on a view's way out to an
/// earlier step it's the first one, from that step on, that's in sight. Through it all the two
/// equations are named at places on their curves, in the frame.
#[test]
fn newton_doyle_holds_a_step_in_sight() {
    use pencil_core::frame::{showing, view_for, window};
    use pencil_core::zoom::Window;
    let composition = newton_doyle();
    for (name, w, h) in [
        ("plane", 1600, 840),
        ("plane", 686, 540),
        ("height_F", 800, 660),
        ("height_G", 686, 540),
    ] {
        let figure = panel(&composition, name);
        let rest: Vec<Window> = (0..5)
            .map(|k| window(&view_for(figure, &doyle_step(k as f64), w, h).unwrap()))
            .collect();
        for (k, shown) in rest.iter().enumerate() {
            let env = doyle_env(
                figure,
                &showing(&doyle_step(k as f64), Some(*shown)),
                [w, h],
            );
            assert_eq!(env.get("n"), Some(k as f64), "{name}, at rest at step {k}");
        }
        // Out from the last step to each earlier one, the way straight between the two views.
        for k in 0..4 {
            let mut last = 4.0;
            for i in 0..=400 {
                let part = i as f64 / 400.0;
                let wide = rest[4][2] * (rest[k][2] / rest[4][2]).powf(part);
                let along = (wide - rest[4][2]) / (rest[k][2] - rest[4][2]);
                let shown = [
                    rest[4][0] + along * (rest[k][0] - rest[4][0]),
                    rest[4][1] + along * (rest[k][1] - rest[4][1]),
                    wide,
                ];
                let env = doyle_env(figure, &showing(&doyle_step(k as f64), Some(shown)), [w, h]);
                let case = format!("{name}, {part} of the way from step 4 to {k}");
                let n = env.get("n").unwrap();
                assert!(n >= k as f64 && n <= last, "{case}: {n} after {last}");
                last = n;
                let mid = [env.get("mid.x").unwrap(), env.get("mid.y").unwrap()];
                for end in doyle_ends(&env) {
                    let off = (end[0] - mid[0]).abs().max((end[1] - mid[1]).abs());
                    assert!(off < 0.3 * wide, "{case}: {end:?} is off the floor");
                }
                if name != "plane" {
                    continue;
                }
                for (id, which) in [("on_zero_F", 0), ("on_zero_G", 1)] {
                    let at = [
                        env.get(&format!("{id}.x")).unwrap(),
                        env.get(&format!("{id}.y")).unwrap(),
                    ];
                    let grad = doyle_grads(at)[which];
                    let away = doyle_f(at)[which].abs() / grad[0].hypot(grad[1]);
                    assert!(away < 1e-3 * wide, "{case}: {id} is {away} off, of {wide}");
                    let tall = wide * h as f64 / w as f64;
                    assert!(
                        (at[0] - shown[0]).abs() < 0.45 * wide
                            && (at[1] - shown[1]).abs() < 0.45 * tall,
                        "{case}: {id} is out of the frame, at {at:?}"
                    );
                }
            }
            assert_eq!(last, k as f64, "{name}, arrived at step {k}");
        }
    }
}

/// A trace works its field out only where a block of its grid might hold a zero, which it tells
/// from the field's range over the block. That changes nothing a frame draws: every figure
/// here, at several moments and both sizes, is what it is with every corner of every grid
/// worked out, to the bit.
#[test]
fn telling_blocks_apart_changes_no_figure() {
    use pencil_core::frame::Inputs;
    let mut figures = 0;
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut dirs: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        let ends = |path: &std::path::Path, with: &str| path.extension().is_some_and(|e| e == with);
        // The theme, and the figure's plain sheet or else its first.
        let sheet = files
            .iter()
            .find(|f| f.ends_with("plain.style"))
            .or_else(|| files.iter().find(|f| ends(f, "style")));
        let mut sheets = vec![std::fs::read_to_string(corpus.join("theme.style")).unwrap()];
        sheets.extend(sheet.map(|f| std::fs::read_to_string(f).unwrap()));
        let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
        for pen in files.iter().filter(|f| ends(f, "pen")) {
            let source = std::fs::read_to_string(pen).unwrap();
            let Ok(composition) = pencil_core::compose(&source, &sheets) else {
                continue;
            };
            figures += 1;
            for (t, [width, height]) in [(0.0, [812, 810]), (1.7, [375, 812]), (4.3, [812, 810])] {
                let draw = || {
                    // A figure that has drawn nothing, so that nothing is kept between the two.
                    pencil_core::compose(&source, &sheets)
                        .unwrap()
                        .prepare(
                            &Inputs::at(t),
                            width,
                            height,
                            1.0,
                            None,
                            &pencil_core::terms::Estimate,
                        )
                        .unwrap()
                };
                // Every corner of a trace, and every curve of a collection.
                let whole = || pencil_core::stroke::with_every_curve(draw);
                let (blocks, whole) = (draw(), pencil_core::trace::with_whole_grid(whole));
                for (panel, (a, b)) in blocks.iter().zip(&whole).enumerate() {
                    let case = format!("{} at {t}, {width} wide, panel {panel}", pen.display());
                    let bits = |strokes: &[Vec<f32>]| -> Vec<Vec<u32>> {
                        strokes
                            .iter()
                            .map(|s| s.iter().map(|v| v.to_bits()).collect())
                            .collect()
                    };
                    assert_eq!(
                        bits(&a.prepared.strokes),
                        bits(&b.prepared.strokes),
                        "{case}: strokes"
                    );
                    assert_eq!(
                        bits(&a.prepared.inks),
                        bits(&b.prepared.inks),
                        "{case}: inks"
                    );
                    assert_eq!(a.prepared.geometry, b.prepared.geometry, "{case}: geometry");
                    assert_eq!(a.prepared.labels, b.prepared.labels, "{case}: labels");
                }
            }
            drop(composition);
        }
    }
    assert!(figures >= 30, "only {figures} figures were drawn");
}

/// What a figure keeps from one frame for the next changes nothing it draws: its values that read
/// nothing an input moved, a curve's trace while nothing it reads changes, a collection's first
/// points. And a collection leaves out only curves that would have drawn nothing. Every figure
/// here, with each of its params at its least, its middle and its most, drawn after another
/// frame, is what a figure that has drawn nothing draws with every curve sampled.
#[test]
fn what_a_figure_keeps_changes_no_frame() {
    use pencil_core::frame::Inputs;
    let mut figures = 0;
    let mut moved = 0;
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut dirs: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        let ends = |path: &std::path::Path, with: &str| path.extension().is_some_and(|e| e == with);
        let sheet = files
            .iter()
            .find(|f| f.ends_with("plain.style"))
            .or_else(|| files.iter().find(|f| ends(f, "style")));
        let mut sheets = vec![std::fs::read_to_string(corpus.join("theme.style")).unwrap()];
        sheets.extend(sheet.map(|f| std::fs::read_to_string(f).unwrap()));
        let sheets: Vec<&str> = sheets.iter().map(String::as_str).collect();
        for pen in files.iter().filter(|f| ends(f, "pen")) {
            let source = std::fs::read_to_string(pen).unwrap();
            let Ok(kept) = pencil_core::compose(&source, &sheets) else {
                continue;
            };
            figures += 1;
            // Each param's id and range, wherever the figure's description lists one.
            fn found(value: &serde_json::Value, params: &mut Vec<(String, [f64; 2])>) {
                match value {
                    serde_json::Value::Object(map) => {
                        for (key, value) in map {
                            let listed = value.as_array().filter(|_| key == "params");
                            for p in listed.into_iter().flatten() {
                                let range = [p["min"].as_f64(), p["max"].as_f64()];
                                if let (Some(id), [Some(lo), Some(hi)]) = (p["id"].as_str(), range)
                                    && !params.iter().any(|(known, _)| known == id)
                                {
                                    params.push((id.to_string(), [lo, hi]));
                                }
                            }
                            found(value, params);
                        }
                    }
                    serde_json::Value::Array(values) => {
                        values.iter().for_each(|value| found(value, params));
                    }
                    _ => {}
                }
            }
            let mut params = Vec::new();
            found(&kept.info(), &mut params);
            // A frame with no param set, and then each param at three values, the rest left.
            let mut frames = vec![Inputs::at(0.7)];
            for (id, [lo, hi]) in params.iter().take(4) {
                for value in [*lo, (lo + hi) / 2.0, *hi] {
                    let mut inputs = Inputs::at(0.7);
                    inputs.params.push((id.clone(), value));
                    frames.push(inputs);
                }
            }
            let draw = |composition: &pencil_core::Composition, inputs: &Inputs| {
                composition.prepare(inputs, 640, 600, 2.0, None, &pencil_core::terms::Estimate)
            };
            for inputs in &frames {
                let fresh = pencil_core::trace::with_whole_grid(|| {
                    pencil_core::stroke::with_every_curve(|| {
                        draw(&pencil_core::compose(&source, &sheets).unwrap(), inputs)
                    })
                });
                let after = draw(&kept, inputs);
                let case = format!("{} with {:?}", pen.display(), inputs.params);
                let (fresh, after) = match (fresh, after) {
                    (Ok(fresh), Ok(after)) => (fresh, after),
                    // A value a figure can't be drawn at is one it can't be drawn at either way.
                    (Err(a), Err(b)) => {
                        assert_eq!(a.to_string(), b.to_string(), "{case}");
                        continue;
                    }
                    (a, b) => panic!("{case}: {:?} and {:?}", a.err(), b.err()),
                };
                moved += usize::from(!inputs.params.is_empty());
                for (panel, (a, b)) in after.iter().zip(&fresh).enumerate() {
                    let case = format!("{case}, panel {panel}");
                    let bits = |strokes: &[Vec<f32>]| -> Vec<Vec<u32>> {
                        strokes
                            .iter()
                            .map(|s| s.iter().map(|v| v.to_bits()).collect())
                            .collect()
                    };
                    assert_eq!(
                        bits(&a.prepared.strokes),
                        bits(&b.prepared.strokes),
                        "{case}: strokes"
                    );
                    assert_eq!(
                        bits(&a.prepared.inks),
                        bits(&b.prepared.inks),
                        "{case}: inks"
                    );
                    assert_eq!(a.prepared.geometry, b.prepared.geometry, "{case}: geometry");
                    assert_eq!(a.prepared.values, b.prepared.values, "{case}: values");
                    assert_eq!(a.prepared.labels, b.prepared.labels, "{case}: labels");
                }
            }
        }
    }
    assert!(figures >= 30, "only {figures} figures were drawn");
    assert!(moved >= 60, "only {moved} frames had a param set");
}
