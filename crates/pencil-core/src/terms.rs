//! Expressions whose parts move. An expression is a list of states, and identity is
//! declared rather than found: a term is what's written, so the same term in the next
//! state moves to its new spot, and nothing is diffed or searched for.
//!
//! - A new term fades in, and a term that's gone fades out, riding along with its
//!   neighbors so it isn't left behind. A new one that rides a neighbor that's travelling is
//!   solid within the first few frames, so it's seen riding: a fade as long as the move would
//!   hide the move. One that stays where it is fades in with the step.
//! - A copy is written `z.1`. It prints as `z`, and when it's new it starts on `z`.
//! - When a copy goes, it moves into a term of the same name at the same place: factoring.
//!
//! Which term is where is decided here, and how wide text is comes from the renderer, since
//! only it knows the font. What comes out is ordinary labels. `lab/expressions` is where
//! this was chosen, next to the blog's hand-timed version.

use std::collections::HashMap;

use crate::Figure;
use crate::error::Error;
use crate::eval::{self, Env, snap};
use crate::formula;
use crate::frame::{self, DEFAULT_LABEL_SIZE, Label};
use crate::ir::{Expression, Form, Hang, Piece, Viewport};
use crate::style::{Font, Place};

/// A term's clear space on each side, in ems, if it's an operator.
const OPERATOR_PAD: f64 = 0.23;
const OPERATORS: [&str; 3] = ["+", "=", "−"];

/// How wide text is, in device pixels at a size in device pixels. A renderer answers with
/// its own font.
pub trait TextWidths {
    fn width(&self, text: &str, size: f64, font: Font) -> f64;
}

/// A width that doesn't depend on any font. Good enough for where labels settle, since the
/// bumps are soft, and for anything that isn't drawing text.
pub struct Estimate;

pub const EM_PER_CHAR: f64 = 0.55;

impl TextWidths for Estimate {
    fn width(&self, text: &str, size: f64, _font: Font) -> f64 {
        text.chars().count() as f64 * EM_PER_CHAR * size
    }
}

/// How wide a term is. A term is mathematics, laid out as it whatever its font, so its width is
/// the layout's.
fn term_width(text: &str, size: f64) -> f64 {
    formula::lay_math(text, size).width
}

/// What a term prints as: `z.1` is a copy of `z`.
pub fn base(key: &str) -> &str {
    match key.rsplit_once('.') {
        Some((name, copy))
            if !copy.is_empty()
                && copy.chars().all(|c| c.is_ascii_digit())
                && !name.chars().all(|c| c.is_ascii_digit()) =>
        {
            name
        }
        _ => key,
    }
}

fn is_copy(key: &str) -> bool {
    base(key) != key
}

/// A term's spot in one state, in device pixels: the center of its text.
#[derive(Clone)]
struct Laid {
    at: [f64; 2],
    spot: usize,
    /// The expression it's written in, and its place there, to find its neighbors.
    keys: Vec<String>,
    index: usize,
}

struct Scope<'a> {
    figure: &'a Figure,
    env: &'a Env,
    view: &'a Viewport,
    width: u32,
    height: u32,
    dpr: f64,
    /// The mark for each term of this expression.
    marks: HashMap<&'a str, usize>,
}

impl Scope<'_> {
    /// What a term prints: its own text, which a named one carries, or what it copies.
    fn text<'k>(&'k self, key: &'k str) -> &'k str {
        match self
            .marks
            .get(key)
            .map(|&i| &self.figure.scene.marks[i].form)
        {
            Some(Form::Term { text, .. }) => text,
            _ => base(key),
        }
    }

    fn size(&self, key: &str) -> Result<f64, Error> {
        self.size_in(key, self.env)
    }

    fn size_in(&self, key: &str, env: &Env) -> Result<f64, Error> {
        let style = self.marks.get(key).map(|&i| &self.figure.styles.marks[i]);
        frame::length_or_em(&style.and_then(|s| s.size.clone()), DEFAULT_LABEL_SIZE, env)
    }

    fn layout(&self, pieces: &[Piece]) -> Result<HashMap<String, Laid>, Error> {
        self.layout_in(pieces, self.env)
    }

    /// A state laid out with `env`'s values, which may be another moment's than this frame's.
    fn layout_in(&self, pieces: &[Piece], env: &Env) -> Result<HashMap<String, Laid>, Error> {
        let mut laid = HashMap::new();
        for piece in pieces {
            let spot = &self.figure.scene.spots[piece.spot];
            // What sits at a point that doesn't exist isn't anywhere.
            let at = |e: &crate::ir::Expr| match eval::real(e, env) {
                Ok(v) => Ok(Some(v)),
                Err(e) if e.absent => Ok(None),
                Err(e) => Err(e),
            };
            let (Some(x), Some(y), Some(ox), Some(oy)) = (
                at(&spot.at[0])?,
                at(&spot.at[1])?,
                at(&spot.offset[0])?,
                at(&spot.offset[1])?,
            ) else {
                continue;
            };
            let (dx, dy) = frame::device(x, y, self.view, self.width, self.height);
            let mut advances = Vec::with_capacity(piece.keys.len());
            for key in &piece.keys {
                let size = self.size_in(key, env)?;
                let text = self.text(key);
                let pad = if OPERATORS.contains(&text) {
                    OPERATOR_PAD * size
                } else {
                    0.0
                };
                advances.push((term_width(text, size), pad));
            }
            let total: f64 = advances.iter().map(|(w, pad)| w + 2.0 * pad).sum();
            let mut left = dx + ox * self.dpr
                - match spot.hang {
                    Hang::Start => 0.0,
                    Hang::Middle => total / 2.0,
                    Hang::End => total,
                };
            for (index, (key, (w, pad))) in piece.keys.iter().zip(advances).enumerate() {
                laid.insert(
                    key.clone(),
                    Laid {
                        at: [left + pad + w / 2.0, dy + oy * self.dpr],
                        spot: piece.spot,
                        keys: piece.keys.clone(),
                        index,
                    },
                );
                left += w + 2.0 * pad;
            }
        }
        Ok(laid)
    }
}

/// How far a term's nearest neighbor that's travelling has come. `travel` says so for a key.
fn ride(term: &Laid, travel: impl Fn(&str) -> Option<[f64; 2]>) -> [f64; 2] {
    let keys = &term.keys;
    for distance in 1..keys.len() {
        let before = term.index.checked_sub(distance).map(|i| &keys[i]);
        let after = keys.get(term.index + distance);
        for key in [before, after].into_iter().flatten() {
            if let Some(moved) = travel(key) {
                return moved;
            }
        }
    }
    [0.0, 0.0]
}

/// How many times faster than its move a new term that rides one becomes solid. The move runs
/// on `snap`, which is most of the way in the first third, so a term that took the whole move to
/// appear would be seen only once it had arrived. At 8 it's nine tenths there a twentieth of the
/// way in, which softens the cut and no more.
const ARRIVAL: f64 = 8.0;

/// How solid a new term that's riding is, `moved` of the way through the move, from 0 to 1.
fn arrived(moved: f64) -> f64 {
    snap(ARRIVAL * moved, None)
}

/// Less travel than this, in device pixels, is a term that stays where it is.
const STILL: f64 = 1e-6;

/// How far back, in seconds, a frame looks to see how fast its steps are going.
pub const LOOK_BACK: f64 = 1e-3;

/// A place that has gone less than this since its step began, in CSS pixels, is standing still.
const MOVES: f64 = 1.0;

/// Where each term is between two states, `s` of the way: `(key, position, strength)`. `new`
/// is the strength of a term the second state adds beside a neighbor that travels. With nothing
/// to ride it's a fade and nothing else, and it takes the step's `s`, as a term that goes does.
fn between(
    was: &HashMap<String, Laid>,
    now: &HashMap<String, Laid>,
    s: f64,
    new: f64,
    moving: &[String],
) -> HashMap<String, ([f64; 2], f64)> {
    let lerp = |a: [f64; 2], b: [f64; 2]| [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s];
    let source = |key: &str| {
        was.get(key)
            .or_else(|| is_copy(key).then(|| was.get(base(key))).flatten())
    };
    let target = |key: &str, from: &Laid| {
        now.get(key).or_else(|| {
            is_copy(key)
                .then(|| {
                    // The same order every frame, whichever way the map iterates.
                    let mut same: Vec<_> = now
                        .iter()
                        .filter(|(k, t)| base(k) == base(key) && t.spot == from.spot)
                        .collect();
                    same.sort_by_key(|(k, _)| k.as_str());
                    same.first().map(|(_, t)| *t)
                })
                .flatten()
        })
    };
    let mut out = HashMap::new();
    for (key, to) in now {
        if let Some(from) = source(key) {
            out.insert(key.clone(), (lerp(from.at, to.at), 1.0));
        } else {
            // How far behind its place the neighbor it rides starts.
            let behind = ride(to, |other| {
                let (o, t) = (source(other)?, now.get(other)?);
                Some([o.at[0] - t.at[0], o.at[1] - t.at[1]])
            });
            // A term rides a neighbor that travels within the expression, or its place, when
            // the place itself is going somewhere, as a tip that turns with a copy does.
            let rides = behind[0].hypot(behind[1]) > STILL || moving.contains(key);
            let at = [
                to.at[0] + behind[0] * (1.0 - s),
                to.at[1] + behind[1] * (1.0 - s),
            ];
            out.insert(key.clone(), (at, if rides { new } else { s }));
        }
    }
    for (key, from) in was {
        if now.contains_key(key) {
            continue;
        }
        if let Some(into) = target(key, from) {
            out.insert(key.clone(), (lerp(from.at, into.at), 1.0));
        } else {
            let moved = ride(from, |other| {
                let f = was.get(other)?;
                let t = target(other, f)?;
                Some([(t.at[0] - f.at[0]) * s, (t.at[1] - f.at[1]) * s])
            });
            out.insert(
                key.clone(),
                ([from.at[0] + moved[0], from.at[1] + moved[1]], 1.0 - s),
            );
        }
    }
    out
}

/// One frame's terms, as labels, in mark order.
#[allow(clippy::too_many_arguments)]
pub fn labels(
    figure: &Figure,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    dpr: f64,
    shown: &[bool],
    before: &mut Before,
) -> Result<Vec<Label>, Error> {
    let mut out = Vec::new();
    for (index, expression) in figure.scene.expressions.iter().enumerate() {
        let marks: HashMap<&str, usize> = figure
            .scene
            .marks
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match &m.form {
                Form::Term {
                    expression: e, key, ..
                } if *e == index => Some((key.as_str(), i)),
                _ => None,
            })
            .collect();
        let scope = Scope {
            figure,
            env,
            view,
            width,
            height,
            dpr,
            marks,
        };
        let terms = frame_terms(&scope, expression, before)?;
        for (i, mark) in figure.scene.marks.iter().enumerate() {
            let Form::Term {
                expression: e,
                key,
                text,
            } = &mark.form
            else {
                continue;
            };
            let Some((at, strength)) = terms.get(key) else {
                continue;
            };
            let style = &figure.styles.marks[i];
            if *e != index || !shown[i] || *strength <= 0.0 || style.no_fill {
                continue;
            }
            let opacity = match &style.opacity {
                Some(o) => eval::real(o, env)?.clamp(0.0, 1.0),
                None => 1.0,
            };
            let size = scope.size(key)?;
            out.push(Label {
                id: mark.id.clone(),
                laid: Some(formula::lay_math(text, size)),
                // Marked as the mathematics it is, as a label's own would be.
                text: format!("${text}$"),
                x: at[0],
                y: at[1],
                size,
                color: match &style.negative {
                    Some(c) => eval::color(c, env)?,
                    None => [0.0; 3],
                },
                halo: frame::length_or(&style.halo, 0.0, env)?,
                opacity: opacity * strength,
                font: style.font,
                anchor: *at,
                place: Place::Fixed,
                toward: [0.0; 2],
                gap: 0.0,
                leader: None,
            });
        }
    }
    Ok(out)
}

fn frame_terms(
    scope: &Scope,
    expression: &Expression,
    before: &mut Before,
) -> Result<HashMap<String, ([f64; 2], f64)>, Error> {
    let step = match eval::real(&expression.by, scope.env) {
        Ok(v) => v,
        Err(e) if e.absent => return Ok(HashMap::new()),
        Err(e) => return Err(e),
    };
    // State 0 is the empty one before the first that's written.
    let last = expression.states.len();
    let state = |k: usize| -> &[Piece] {
        if k == 0 {
            &[]
        } else {
            &expression.states[k - 1]
        }
    };
    let step = step.clamp(0.0, last as f64);
    let k = (step.floor() as usize).min(last);
    let was = scope.layout(state(k))?;
    // On a whole number it holds, and what's drawn is that state alone. The next state's copies
    // start on what they copy, at full strength, so they'd be drawn over it for the whole hold.
    let moved = step - k as f64;
    if k == last || moved == 0.0 {
        return Ok(between(&was, &was, 1.0, 1.0, &[]));
    }
    let now = scope.layout(state(k + 1))?;
    let moving = moving(scope, expression, &was, &now, step, state(k + 1), before);
    Ok(between(
        &was,
        &now,
        snap(moved, None),
        arrived(moved),
        &moving,
    ))
}

/// The new terms whose places move as the step runs. Both states are laid out with this
/// frame's values, so a place that moves takes both with it and nothing in the expression seems
/// to travel. So the step's rate is read from a moment before, which says when the step began,
/// and a new term whose spot has gone far enough since then is moving. That holds through the
/// step, so a term doesn't flick between riding and fading as its place slows. A step a reader
/// sets doesn't change with time, and its terms fade as they did. This only decides how a term
/// arrives, so a moment that can't be worked out is one where nothing moves.
fn moving(
    scope: &Scope,
    expression: &Expression,
    was: &HashMap<String, Laid>,
    now: &HashMap<String, Laid>,
    step: f64,
    next: &[Piece],
    before: &mut Before,
) -> Vec<String> {
    // What has nothing to come from in the last state, as `between` decides.
    let comes = |key: &str| was.contains_key(key) || (is_copy(key) && was.contains_key(base(key)));
    let new: Vec<&String> = now.keys().filter(|key| !comes(key)).collect();
    if new.is_empty() {
        return Vec::new();
    }
    let last = expression.states.len() as f64;
    let step_at = |env: &Env| {
        eval::real(&expression.by, env)
            .ok()
            .map(|v| v.clamp(0.0, last))
    };
    let Some(earlier) = before.at(LOOK_BACK).and_then(step_at) else {
        return Vec::new();
    };
    let rate = (step - earlier) / LOOK_BACK;
    if rate <= 0.0 {
        return Vec::new();
    }
    // When this step began, if it went on at the rate it's going.
    let since = (step - step.floor()) / rate;
    let Some(then) = before
        .at(since)
        .and_then(|env| scope.layout_in(next, env).ok())
    else {
        return Vec::new();
    };
    new.into_iter()
        .filter(|key| {
            then.get(*key).is_some_and(|t| {
                let to = &now[*key];
                (to.at[0] - t.at[0]).hypot(to.at[1] - t.at[1]) / scope.dpr > MOVES
            })
        })
        .cloned()
        .collect()
}

/// This frame's values some seconds before, worked out only if a term asks. Nothing comes
/// before 0, and a moment whose values can't be worked out is `None`.
pub struct Before<'a> {
    make: &'a dyn Fn(f64) -> Option<Env>,
    kept: Vec<(f64, Option<Env>)>,
}

impl<'a> Before<'a> {
    pub fn new(make: &'a dyn Fn(f64) -> Option<Env>) -> Self {
        Self {
            make,
            kept: Vec::new(),
        }
    }

    fn at(&mut self, ago: f64) -> Option<&Env> {
        let i = match self.kept.iter().position(|(a, _)| *a == ago) {
            Some(i) => i,
            None => {
                self.kept.push((ago, (self.make)(ago)));
                self.kept.len() - 1
            }
        };
        self.kept[i].1.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build;
    use crate::frame::{Inputs, prepare};

    const DOC: &str = "
        viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
        param step = 0 in 0..9
        place left = (100, 200)
        place right = (300, 200)
        expression e by step {
          \"a\" at left
          \"a + b\" at left
          \"a + b\" at right
          \"z.1 a + z.2 b\" at right
          \"z.1 ( a + b )\" at right
          empty
        }
        let P = (10, 10)
        expression copies by step {
          \"z\" at left
          \"z, unused\" at left
          \"z\" at left
          \"z z.1\" at left
          \"z\" at left
          empty
        }";

    /// How wide a term is laid out, as mathematics.
    fn w(text: &str, size: f64) -> f64 {
        formula::lay_math(text, size).width
    }

    /// A fixed width for words, which a term never uses: its width is its layout's.
    struct Ten;
    impl TextWidths for Ten {
        fn width(&self, text: &str, _size: f64, _font: Font) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    fn at(step: f64) -> Vec<Label> {
        let f = build(DOC, &["style term { size: 10px }"]).unwrap();
        let inputs = Inputs {
            time: 0.0,
            params: vec![("step".to_string(), step)],
        };
        frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
            .unwrap()
            .labels
    }

    fn find<'a>(labels: &'a [Label], id: &str) -> &'a Label {
        labels.iter().find(|l| l.id == id).unwrap_or_else(|| {
            panic!(
                "no `{id}` in {:?}",
                labels.iter().map(|l| &l.id).collect::<Vec<_>>()
            )
        })
    }

    fn has(labels: &[Label], id: &str) -> bool {
        labels.iter().any(|l| l.id == id)
    }

    #[test]
    fn a_state_lays_out_left_to_right_and_holds_at_whole_steps() {
        let two = at(2.0);
        let (a, plus, b) = (find(&two, "e.a"), find(&two, "e.+"), find(&two, "e.b"));
        // a starts at 100. + has a 2.3 pad each side, then b.
        let (wa, wp, wb) = (w("a", 10.0), w("+", 10.0), w("b", 10.0));
        assert!((a.x - (100.0 + wa / 2.0)).abs() < 1e-9, "{}", a.x);
        let at_plus = 100.0 + wa + 2.3 + wp / 2.0;
        assert!((plus.x - at_plus).abs() < 1e-9, "{}", plus.x);
        let at_b = 100.0 + wa + 2.3 + wp + 2.3 + wb / 2.0;
        assert!((b.x - at_b).abs() < 1e-9, "{}", b.x);
        assert_eq!((a.opacity, plus.opacity, b.opacity), (1.0, 1.0, 1.0));
        assert_eq!(a.y, 200.0);
    }

    #[test]
    fn what_matches_moves_and_stays_solid() {
        let start = find(&at(2.0), "e.a").x;
        let end = find(&at(3.0), "e.a").x;
        assert_eq!(end - start, 200.0);
        let mid = at(2.5);
        let a = find(&mid, "e.a");
        assert_eq!(a.opacity, 1.0);
        let s = snap(0.5, None);
        assert!((a.x - (start + 200.0 * s)).abs() < 1e-9, "{}", a.x);
    }

    #[test]
    fn only_what_does_not_match_fades() {
        // `a` stays where it is, so what joins it only fades, and takes the step to do it.
        let mid = at(1.5);
        let s = snap(0.5, None);
        assert_eq!(find(&mid, "e.a").opacity, 1.0);
        assert!((find(&mid, "e.b").opacity - s).abs() < 1e-9);
        assert!((find(&mid, "e.+").opacity - s).abs() < 1e-9);
        // Nothing left over at either end.
        assert!(!has(&at(1.0), "e.b"));
        assert!(!has(&at(0.0), "e.a"));
    }

    /// A new term beside one that travels is solid while the move is still young, so it's seen
    /// riding. Faded in as long as the move takes, it would show only once it had arrived.
    #[test]
    fn a_new_term_that_rides_a_move_is_solid_early() {
        // From `a + b` to `z.1 a + z.2 b`: `a` makes room, and the first `z` rides it.
        let (from, to) = (find(&at(3.0), "e.a").x, find(&at(4.0), "e.a").x);
        assert!(to - from > 1.0, "{from} to {to}");
        let early = at(3.05);
        let (travelled, solid) = (snap(0.05, None), snap(8.0 * 0.05, None));
        assert!(travelled < 0.23 && solid > 0.92, "{travelled} {solid}");
        assert!((find(&early, "e.a").x - (from + (to - from) * travelled)).abs() < 1e-9);
        assert!((find(&early, "e.z.1").opacity - solid).abs() < 1e-9);
        assert_eq!(find(&at(3.2), "e.z.1").opacity, 1.0);
        assert!(!has(&at(3.0), "e.z.1"));
    }

    /// A new term at a place that moves through the step rides the place, as the `i` that joins
    /// `z.2 b` at the tip of a copy turning with it does. Nothing travels within the
    /// expression, since the place takes both states with it.
    #[test]
    fn a_new_term_at_a_place_that_moves_is_solid_early() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            let step = time
            place still = (100, 100)
            place going = (100 + 200·snap(clamp(step - 1, 0, 1)), 200)
            expression e by step {
              \"a\" at going
              \"a b\" at going
            }
            expression f by step {
              \"a\" at still
              \"a b\" at still
            }";
        let f = build(doc, &["style term { size: 10px }"]).unwrap();
        let labels = |time: f64| {
            frame::prepare_with(
                &f,
                &Inputs::at(time),
                400,
                400,
                1.0,
                crate::ir::DEFAULT_EM,
                &Ten,
            )
            .unwrap()
            .labels
        };
        let early = labels(1.05);
        let (s, solid) = (snap(0.05, None), arrived(0.05));
        assert!(s < 0.23 && solid > 0.92, "{s} {solid}");
        let (a, b) = (find(&early, "e.a"), find(&early, "e.b"));
        assert!((b.opacity - solid).abs() < 1e-9, "{}", b.opacity);
        // It's with its neighbor, wherever the place has got to.
        let apart = (w("a", 10.0) + w("b", 10.0)) / 2.0;
        assert!((b.x - a.x - apart).abs() < 1e-9 && a.x > 100.0 + 200.0 * s - 1.0);
        // A place that stands still still fades its new term with the step.
        assert!((find(&early, "f.b").opacity - s).abs() < 1e-9);
        // Before the step it isn't there at all.
        assert!(!has(&labels(1.0), "e.b"));
    }

    /// A place that stops halfway through its step leaves its term solid: it rode the place,
    /// and doesn't go back to fading once the place is still.
    #[test]
    fn a_new_term_stays_solid_when_its_place_stops() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            let step = time
            place going = (100 + 200·snap(clamp(2·(step - 1), 0, 1)), 200)
            expression e by step {
              \"a\" at going
              \"a b\" at going
            }";
        let f = build(doc, &["style term { size: 10px }"]).unwrap();
        let strength = |time: f64| {
            let labels = frame::prepare_with(
                &f,
                &Inputs::at(time),
                400,
                400,
                1.0,
                crate::ir::DEFAULT_EM,
                &Ten,
            )
            .unwrap()
            .labels;
            find(&labels, "e.b").opacity
        };
        let mut last = 0.0;
        for n in 1..60 {
            let now = strength(1.0 + n as f64 / 60.0);
            assert!(now >= last, "{now} after {last} at frame {n}");
            last = now;
        }
        assert_eq!(strength(1.6), 1.0);
    }

    /// A step a reader sets doesn't change with time, so a new term at a place it moves fades in
    /// with the step, as one that stands still does.
    #[test]
    fn a_step_a_reader_sets_fades_its_new_terms() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 0 in 0..2
            place going = (100 + 200·snap(clamp(step - 1, 0, 1)), 200)
            expression e by step {
              \"a\" at going
              \"a b\" at going
            }";
        let f = build(doc, &["style term { size: 10px }"]).unwrap();
        let inputs = Inputs {
            time: 5.0,
            params: vec![("step".to_string(), 1.05)],
        };
        let labels = frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
            .unwrap()
            .labels;
        assert!((find(&labels, "e.b").opacity - snap(0.05, None)).abs() < 1e-9);
    }

    /// A term fading in travels with the rest, not ahead of it at its final spot.
    /// A term is mathematics, so core lays it out and knows its width, whatever its font.
    #[test]
    fn a_term_is_laid_out_as_mathematics_in_any_font() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 1 in 0..1
            place one = (100, 100)
            expression e by step {
              \"x^2 + 1\" at one
            }";
        let inputs = Inputs {
            time: 0.0,
            params: vec![("step".to_string(), 1.0)],
        };
        let labels = |sheet: &str| {
            let f = build(doc, &[sheet]).unwrap();
            frame::prepare(&f, &inputs, 400, 400, 1.0).unwrap().labels
        };
        let math = labels("style term { font: math; size: 20px }");
        let square = find(&math, "e.x^2");
        assert_eq!(
            (square.text.as_str(), square.words().as_str()),
            ("$x^2$", "x^2")
        );
        let laid = square.laid.as_ref().expect("laid out");
        assert!(laid.runs[1].size < laid.runs[0].size);
        // Its neighbor starts where its layout ends, plus the operator's own clear space.
        let plus = find(&math, "e.+");
        let plus_left = plus.x - plus.laid.as_ref().unwrap().width / 2.0;
        let apart = plus_left - (square.x + laid.width / 2.0);
        assert!((apart - OPERATOR_PAD * 20.0).abs() < 1e-9, "{apart}");
        let sans = labels("style term { font: sans; size: 20px }");
        let in_sans = find(&sans, "e.x^2");
        assert_eq!((&in_sans.text, &in_sans.laid), (&square.text, &square.laid));
    }

    #[test]
    fn a_new_term_rides_with_its_neighbors() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 0 in 0..3
            place one = (100, 100)
            place two = (300, 300)
            expression e by step {
              \"a\" at one
              \"a b\" at two
            }";
        let f = build(doc, &[]).unwrap();
        let inputs = Inputs {
            time: 0.0,
            params: vec![("step".to_string(), 1.3)],
        };
        let labels = frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
            .unwrap()
            .labels;
        let (a, b) = (find(&labels, "e.a"), find(&labels, "e.b"));
        // Always as far apart as at rest, wherever they are on the way.
        let apart = (w("a", a.size) + w("b", b.size)) / 2.0;
        assert!((b.x - a.x - apart).abs() < 1e-9, "{} and {}", a.x, b.x);
        assert_eq!(a.y, b.y);
    }

    #[test]
    fn a_new_copy_starts_on_what_it_copies() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 0 in 0..3
            place one = (100, 100)
            place two = (300, 300)
            expression e by step {
              \"z\" at one
              \"z\" at one, \"z.1\" at two
            }";
        let f = build(doc, &[]).unwrap();
        let labels = |step: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("step".to_string(), step)],
            };
            frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
                .unwrap()
                .labels
        };
        let start = labels(1.0001);
        let (z, copy) = (find(&start, "e.z"), find(&start, "e.z.1"));
        assert!((copy.x - z.x).abs() < 1.0 && (copy.y - z.y).abs() < 1.0);
        assert_eq!(copy.opacity, 1.0);
        assert_eq!(copy.words(), "z");
        // While the state before it holds, the copy isn't drawn over what it copies.
        assert!(has(&labels(1.0), "e.z") && !has(&labels(1.0), "e.z.1"));
        let end = labels(2.0);
        let half = w("z", copy.size) / 2.0;
        assert!((find(&end, "e.z.1").x - (300.0 + half)).abs() < 1e-9);
        assert!((find(&end, "e.z").x - (100.0 + half)).abs() < 1e-9);
    }

    /// Factoring: z.2 moves into z.1, and z at another place has nothing to do with it.
    #[test]
    fn a_copy_that_goes_moves_into_its_namesake_at_that_place() {
        let doc = "viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 0 in 0..3
            place far = (50, 50)
            place sum = (200, 200)
            expression e by step {
              \"z\" at far, \"z.1 a + z.2 b\" at sum
              \"z\" at far, \"z.1 ( a + b )\" at sum
            }";
        let f = build(doc, &[]).unwrap();
        let labels = |step: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("step".to_string(), step)],
            };
            frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
                .unwrap()
                .labels
        };
        let near_end = labels(1.9999);
        let (two, one) = (find(&near_end, "e.z.2"), find(&near_end, "e.z.1"));
        assert!((two.x - one.x).abs() < 0.01, "{} into {}", two.x, one.x);
        assert_eq!(two.opacity, 1.0);
        assert!(!has(&labels(2.0), "e.z.2"));
        // Parens fade in, riding with what they enclose.
        assert_eq!(find(&near_end, "e.(").words(), "(");
        assert!(find(&near_end, "e.(").opacity > 0.99);
    }

    #[test]
    fn past_the_last_state_it_holds() {
        let doc = "viewport { x: 0..400, y: 0..400 }
            param step = 5 in 0..9
            place p = (100, 100)
            expression e by step { \"a\" at p }";
        let f = build(doc, &[]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
        assert_eq!(p.labels.len(), 1);
        assert_eq!(p.labels[0].opacity, 1.0);
    }

    #[test]
    fn terms_can_be_styled_by_name_and_as_a_whole() {
        let f = build(
            DOC,
            &["style term { size: 10px }
               style term.a { fill: white }
               style e { halo: 2px }"],
        )
        .unwrap();
        let inputs = Inputs {
            time: 0.0,
            params: vec![("step".to_string(), 2.0)],
        };
        let labels = frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
            .unwrap()
            .labels;
        assert_eq!(find(&labels, "e.a").color, [1.0; 3]);
        assert_eq!(find(&labels, "e.b").color, [0.0; 3]);
        assert_eq!(find(&labels, "e.b").halo, 2.0);
    }

    #[test]
    fn a_term_at_a_point_that_does_not_exist_fades() {
        let doc = "viewport { x: -2..2, y: -2..2 }
            param step = 2 in 0..2
            param r = 1 in 0..3
            curve c = circle((0, 0), (1, 0))
            let P = intersect(c, line((-2, r), (2, r)))
            place near = P
            expression e by step {
              \"a\" at near
              \"a\" at near
            }";
        let f = build(doc, &[]).unwrap();
        let with = |r: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("r".to_string(), r)],
            };
            prepare(&f, &inputs, 100, 100, 1.0).unwrap().labels.len()
        };
        assert_eq!(with(0.5), 1);
        assert_eq!(with(2.0), 0);
    }

    #[test]
    fn places_must_be_declared_first() {
        let err = build(
            "param step in 0..1\nexpression e by step { \"a\" at nowhere }",
            &[],
        )
        .unwrap_err();
        assert!(err.message.contains("no place named `nowhere`"), "{err}");
    }

    #[test]
    fn a_term_written_twice_in_a_state_is_an_error() {
        // The second `+` would take the first's place, and the sum would lose a sign.
        let doc = |state: &str| {
            build(
                &format!(
                    "param step in 0..1\nplace p = (0, 0)\nplace q = (1, 0)\nexpression e by step {{\n  {state}\n}}"
                ),
                &[],
            )
        };
        let err = doc("\"a + b + c\" at p").unwrap_err();
        assert!(err.message.contains("`+` is written twice"), "{err}");
        assert!(err.message.contains("Write the second as `+.1`"), "{err}");
        // At the state's own line, not the expression's.
        assert_eq!(err.line, 5);
        // Across the pieces of one state, too, and the suggestion skips copies already written.
        let err = doc("\"z +.1\" at p, \"+ z\" at q").unwrap_err();
        assert!(err.message.contains("`z` is written twice"), "{err}");
        let err = doc("\"a + b +.1 c + d\" at p").unwrap_err();
        assert!(err.message.contains("as `+.2`"), "{err}");
        // A number can't have a copy, since `2.1` is a number.
        let err = doc("\"2 + 2\" at p").unwrap_err();
        assert!(err.message.contains("a number can't have a copy"), "{err}");
        // With a copy, both signs are drawn, in order.
        let f = doc("\"a + b +.1 c\" at p\n  \"a + b\" at p").unwrap();
        let inputs = Inputs {
            time: 0.0,
            params: vec![("step".to_string(), 1.0)],
        };
        let labels = frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
            .unwrap()
            .labels;
        let (first, second) = (find(&labels, "e.+"), find(&labels, "e.+.1"));
        assert_eq!((first.words(), second.words()), ("+".into(), "+".into()));
        assert!(first.x < second.x);
        assert_eq!((first.opacity, second.opacity), (1.0, 1.0));
    }

    #[test]
    fn a_named_term_prints_its_text_and_answers_to_its_name() {
        let doc = "
            viewport { x: 0..400, y: 0..400 } style figure { width: 400px }
            param step = 0 in 0..2
            place left = (100, 200)
            place right = (300, 200)
            expression e by step {
              \"hub:a² + slow:2ab\" at left
              \"slow:2ab + hub:a² slow.1:2ab\" at right
            }";
        let f = build(
            doc,
            &["style term { size: 10px }\nstyle term.slow { fill: white }"],
        )
        .unwrap();
        let labels = |step: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("step".to_string(), step)],
            };
            frame::prepare_with(&f, &inputs, 400, 400, 1.0, crate::ir::DEFAULT_EM, &Ten)
                .unwrap()
                .labels
        };
        let one = labels(1.0);
        let (hub, slow) = (find(&one, "e.hub"), find(&one, "e.slow"));
        assert_eq!((hub.words(), slow.words()), ("a²".into(), "2ab".into()));
        // Measured by what it prints: `a²`, not `hub`.
        let plus = find(&one, "e.+");
        let apart = (w("a²", 10.0) + w("+", 10.0)) / 2.0 + 2.3;
        assert!(
            (plus.x - hub.x - apart).abs() < 1e-9,
            "{} {}",
            plus.x,
            hub.x
        );
        assert_eq!(slow.color, [1.0; 3]);
        // The name is its identity, so it moves to the other side, and its copy starts on it.
        let half = labels(1.5);
        assert_eq!(find(&half, "e.slow").opacity, 1.0);
        let two = labels(2.0);
        assert!(find(&two, "e.slow").x < find(&two, "e.hub").x);
        assert_eq!(find(&two, "e.slow.1").words(), "2ab");
        // Its name is a tag, so a beat can focus it with what it names.
        let mark = f.scene.marks.iter().find(|m| m.id == "e.slow").unwrap();
        assert!(mark.tags.contains(&"slow".to_string()) && mark.tags.contains(&"2ab".to_string()));
        // A colon on its own is still a term.
        assert!(
            build(
                "param step in 0..1\nplace p = (0, 0)\nexpression e by step {\n  \"a : b\" at p\n}",
                &[]
            )
            .is_ok()
        );
        let err = build(
            "param step in 0..2\nplace p = (0, 0)\nexpression e by step {\n  \"slow:2ab\" at p\n  \"slow:2ba\" at p\n}",
            &[],
        )
        .unwrap_err();
        assert!(err.message.contains("prints `2ab` in one state"), "{err}");
    }

    #[test]
    fn copies_print_as_what_they_copy() {
        assert_eq!(base("z.1"), "z");
        assert_eq!(base("z"), "z");
        assert_eq!(base("2.5"), "2.5");
        assert_eq!(base("a.b"), "a.b");
    }
}
