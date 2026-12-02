//! Moves labels out of the way without jumping or wiggling.
//!
//! Each label with `place: settle` is tied to its home by a spring, and pushed by smooth
//! bumps around what's drawn and around other labels. It starts from home every frame and
//! takes a fixed number of steps, so it has no memory. That alone still leaps when a home
//! crosses a line, so a second spring smooths the result: a critically damped spring is a
//! filter over the past, which `spring` computes from earlier times alone, keeping a frame
//! a pure function of its inputs. A page has a clock and a reader's history instead, so it
//! runs the same spring itself. `lab/labels` has the comparison that chose this.
//!
//! Being tried in its place (#53): `place: sides`, where a label takes the first clear side of its
//! point, from the one `away` names, and nothing pushes it. See `sides`, and `lab/labels`, where
//! it's the fifth way and placed on two figures.

use std::collections::HashMap;

use crate::Figure;
use crate::error::Error;
use crate::eval::{self, Env, MIN_GRADIENT};
use crate::frame::{self, Inputs, Label, Prepared};
use crate::ir::{Form, Shape, Viewport};
use crate::nearest;
use crate::stroke::{self, FLOATS_PER_SEGMENT, Instance};
use crate::style::{Place, SELF_DIST, SELF_PIXEL};
use crate::terms::TextWidths;

/// How far a bump reaches, in multiples of a label's size.
const REACH: f64 = 2.4;
const PAIR_REACH: f64 = 1.3;
/// How strongly bumps push against the spring home. Above 1 a label can clear a line, and
/// below about 1 it can't: this is the value Kris chose by eye in `lab/labels`.
const FIRMNESS: f64 = 1.8;
const PAIR_FIRMNESS: f64 = 3.0 * FIRMNESS;
const ITERATIONS: usize = 32;
const STEP: f64 = 0.22;
/// Clear space around a label's text, in style pixels.
const MARGIN: f64 = 3.0;
const WALL: f64 = 2.0;
/// How near its own point a label's home is to count as on it, in style pixels, and how far
/// up and to the right it starts from there.
const ON_POINT: f64 = 0.5;
/// Being soft, the bumps don't need a font's real widths, so a page and a video place labels
/// alike.
use crate::terms::EM_PER_CHAR;
const LINE_PER_EM: f64 = 1.25;

/// The second spring's rate, per second, as in `lab/labels`.
pub const SPRING_RATE: f64 = 12.0;
const SPRING_SAMPLES_PER_SECOND: f64 = 60.0;
const SPRING_WINDOW: usize = 48;

/// Something drawn that labels avoid, in style pixels.
enum Obstacle {
    /// One mark's stroke: `x0 y0 x1 y1` per segment, and its bounds.
    Line {
        segments: Vec<[f64; 4]>,
        bounds: [f64; 4],
    },
    /// A dot, and its radius.
    Point([f64; 2], f64),
    /// A circle's stroke, by its center and radius. Only taking a side counts collections.
    Ring([f64; 2], f64),
    /// A curve drawn per pixel, which is only known by its distance. An index among them.
    Field(usize),
}

/// A curve near a label, taken as its tangent there. Evaluating a field is the slow part
/// of settling, so it's done every few steps, and always at the same ones.
#[derive(Clone, Copy)]
struct Edge {
    at: [f64; 2],
    distance: f64,
    normal: [f64; 2],
}
const EDGE_EVERY: usize = 8;

/// A field's curve near `at`, in a frame `frame` style pixels across, as its tangent there.
fn edge_at(
    figure: &Figure,
    env: &mut Env,
    mark: usize,
    view: &Viewport,
    frame: [f64; 2],
    at: [f64; 2],
) -> Result<Option<Edge>, Error> {
    let Form::Field {
        vars, field, grad, ..
    } = &figure.scene.marks[mark].form
    else {
        return Ok(None);
    };
    let (sx, sy) = (view.x[1] - view.x[0], view.y[1] - view.y[0]);
    let pixel = (sx / frame[0] + sy / frame[1]) / 2.0;
    env.set(&vars[0], view.x[0] + at[0] / frame[0] * sx);
    env.set(&vars[1], view.y[1] - at[1] / frame[1] * sy);
    let (gx, gy) = (eval::real(&grad[0], env)?, eval::real(&grad[1], env)?);
    let glen = gx.hypot(gy);
    if glen < MIN_GRADIENT {
        return Ok(None);
    }
    // Distance in style pixels, along a normal with y pointing down.
    Ok(Some(Edge {
        at,
        distance: eval::real(field, env)? / glen / pixel,
        normal: [gx / glen, -gy / glen],
    }))
}

/// How opaque a mark is where it's drawn. One whose stroke is drawn per pixel can fade with its
/// distance, as a glow does, and a drawn frame gives it `self.pixel` and `self.dist` there: the
/// same pixel, on the curve itself, at its middle.
fn opacity_of(style: &crate::style::MarkStyle, env: &Env, pixel: f64) -> Result<f64, Error> {
    match &style.opacity {
        // One that varies along a stroke has no single value: the stroke is there.
        Some(_) if style.ink().is_some() => Ok(1.0),
        Some(o) => {
            let mut env = env.clone();
            env.set(SELF_PIXEL, pixel);
            env.set(SELF_DIST, 0.0);
            eval::real(o, &env)
        }
        None => Ok(1.0),
    }
}

/// One stroke as a line of segments, in style pixels, if it has any.
fn line(segments: impl Iterator<Item = [f64; 4]>) -> Option<Obstacle> {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let segments: Vec<[f64; 4]> = segments
        .inspect(|at| {
            bounds[0] = bounds[0].min(at[0]).min(at[2]);
            bounds[1] = bounds[1].min(at[1]).min(at[3]);
            bounds[2] = bounds[2].max(at[0]).max(at[2]);
            bounds[3] = bounds[3].max(at[1]).max(at[3]);
        })
        .collect();
    (!segments.is_empty()).then_some(Obstacle::Line { segments, bounds })
}

fn obstacles(
    figure: &Figure,
    env: &Env,
    prepared: &Prepared,
    width: u32,
    height: u32,
    collections: bool,
) -> Result<(Vec<Obstacle>, Vec<usize>), Error> {
    let dpr = prepared.dpr;
    let mut out = Vec::new();
    let mut fields = Vec::new();
    let (mut layer, mut measured) = (0, 0);
    for (i, (mark, style)) in figure
        .scene
        .marks
        .iter()
        .zip(&figure.styles.marks)
        .enumerate()
    {
        let is_line = style.stroke_is_line(&mark.form);
        let this_layer = layer;
        layer += usize::from(is_line);
        let this_trace = measured;
        measured += usize::from(nearest::measures(mark, style));
        if !prepared.shown[i]
            // To settling, a collection is a backdrop, as lattice points and a spiral's circles
            // are, and pushing against thousands of pieces of it would be slow and look
            // unsettled. Taking a side, a label only checks it.
            || matches!(
                mark.form,
                Form::Label { .. } | Form::Term { .. } | Form::Outline { .. }
            )
            || (!collections && matches!(mark.form, Form::Many { .. }))
            || opacity_of(style, env, prepared.pixel)? < 0.01
        {
            continue;
        }
        // Each dot of a collection, which is drawn as a line of points, and each circle that
        // isn't.
        if let Form::Many {
            vars,
            lets,
            shape: shape @ (Shape::Dots(_) | Shape::Circles { .. }),
        } = &mark.form
            && (matches!(shape, Shape::Dots(_)) || !is_line)
        {
            let per_px = width as f64 / (prepared.view.x[1] - prepared.view.x[0]) / dpr;
            let mut local = env.clone();
            let mut count = 0;
            let mut found = Vec::new();
            stroke::for_each(vars, &mut local, &mut count, &mut |env| {
                let Some(instance) = stroke::instance(lets, shape, env)? else {
                    return Ok(());
                };
                let at = |p: [f64; 2]| {
                    let (x, y) = frame::device(p[0], p[1], &prepared.view, width, height);
                    [x / dpr, y / dpr]
                };
                match instance {
                    Instance::Dot(p) => {
                        found.push(Obstacle::Point(at(p), frame::dot_radius(style, env)? / dpr))
                    }
                    Instance::Circle(c, r) if style.stroke.is_some() => {
                        found.push(Obstacle::Ring(at(c), r * per_px))
                    }
                    _ => {}
                }
                Ok(())
            })?;
            out.extend(found);
            continue;
        }
        if is_line {
            let segments = prepared.strokes[this_layer]
                .chunks(FLOATS_PER_SEGMENT)
                .map(|s| [s[0], s[1], s[2], s[3]].map(|v| v as f64 / dpr));
            out.extend(line(segments));
            continue;
        }
        match &mark.form {
            Form::Dot(at) => {
                let (x, y) = frame::device(
                    eval::real(&at[0], env)?,
                    eval::real(&at[1], env)?,
                    &prepared.view,
                    width,
                    height,
                );
                let radius = frame::dot_radius(style, env)?;
                out.push(Obstacle::Point([x / dpr, y / dpr], radius / dpr));
            }

            // A curve whose stroke is drawn per pixel, from its trace: the same segments the
            // frame measures its distance to.
            Form::Parametric(_) if style.stroke.is_some() => {
                let segments = prepared.traced[this_trace]
                    .iter()
                    .map(|s| s.map(|v| v as f64 / dpr));
                out.extend(line(segments));
            }
            Form::Field { .. } if style.stroke.is_some() => {
                out.push(Obstacle::Field(fields.len()));
                fields.push(i);
            }
            _ => {}
        }
    }
    Ok((out, fields))
}

/// Where each settling label comes to rest. Others stay put, but still get avoided.
pub fn settle(
    figure: &Figure,
    env: &Env,
    prepared: &mut Prepared,
    width: u32,
    height: u32,
    widths: &dyn TextWidths,
) -> Result<(), Error> {
    sides(figure, env, prepared, width, height, widths)?;
    if !prepared.labels.iter().any(|l| l.place == Place::Settle) {
        return Ok(());
    }
    let dpr = prepared.dpr;
    let (found, fields) = obstacles(figure, env, prepared, width, height, false)?;
    let view = prepared.view.clone();
    let (frame_w, frame_h) = (width as f64 / dpr, height as f64 / dpr);
    let frame = [frame_w, frame_h];
    let extent = |l: &Label| {
        let size = l.size / dpr;
        let line = size * LINE_PER_EM / 2.0;
        match &l.laid {
            // What was laid out has its own size, and can be taller than a line.
            Some(laid) => (
                laid.width / dpr / 2.0,
                line.max(laid.above / dpr).max(laid.below / dpr),
            ),
            None => (
                l.text.chars().count() as f64 * EM_PER_CHAR * size / 2.0,
                line,
            ),
        }
    };
    let home: Vec<[f64; 2]> = prepared
        .labels
        .iter()
        .map(|l| [l.x / dpr, l.y / dpr])
        .collect();
    let extents: Vec<(f64, f64)> = prepared.labels.iter().map(extent).collect();
    let moves: Vec<bool> = prepared
        .labels
        .iter()
        .map(|l| l.place == Place::Settle)
        .collect();
    // A bump pushes nowhere at its own center, so a label written on its own point, as
    // `label z at z` is, would stay on it. It starts a little up and to the right instead, where
    // labels usually go, and the bump does the rest.
    let mut at: Vec<[f64; 2]> = home
        .iter()
        .zip(&moves)
        .map(|(&[x, y], &moves)| {
            let on_point = found.iter().any(
                |o| matches!(o, Obstacle::Point(p, _) if (p[0] - x).hypot(p[1] - y) < ON_POINT),
            );
            match moves && on_point {
                true => [x + ON_POINT, y - ON_POINT],
                false => [x, y],
            }
        })
        .collect();
    let mut env = env.clone();
    let mut edges: Vec<Vec<Option<Edge>>> = vec![vec![None; fields.len()]; at.len()];
    for step in 0..ITERATIONS {
        if step % EDGE_EVERY == 0 {
            for i in 0..at.len() {
                if !moves[i] {
                    continue;
                }
                for (k, mark) in fields.iter().enumerate() {
                    edges[i][k] = edge_at(figure, &mut env, *mark, &view, frame, at[i])?;
                }
            }
        }
        let mut next = at.clone();
        for i in 0..at.len() {
            if !moves[i] {
                continue;
            }
            let [x, y] = at[i];
            let (half_w, half_h) = extents[i];
            let (a, b) = (half_w + MARGIN, half_h + MARGIN);
            let weight = FIRMNESS * (REACH * a.min(b)).powi(2) / 4.0;
            let mut force = [home[i][0] - x, home[i][1] - y];
            let (qx, qy) = (x / a, y / b);
            // A bump's push in the label's own units, where it's a unit circle: smooth
            // through zero, so crossing an obstacle needs no direction.
            let mut push = |vx: f64, vy: f64| {
                let s2 = (vx * vx + vy * vy) / (REACH * REACH);
                if s2 < 1.0 {
                    let m = weight * 4.0 * (1.0 - s2) / (REACH * REACH);
                    force[0] += m * vx / a;
                    force[1] += m * vy / b;
                }
            };
            for obstacle in &found {
                match obstacle {
                    Obstacle::Point(p, _) => push(qx - p[0] / a, qy - p[1] / b),
                    Obstacle::Ring(..) => {}
                    // One curve is one obstacle: its nearest point pushes, not every piece.
                    Obstacle::Line { segments, bounds } => {
                        let (rx, ry) = (REACH * a, REACH * b);
                        if bounds[2] < x - rx
                            || bounds[0] > x + rx
                            || bounds[3] < y - ry
                            || bounds[1] > y + ry
                        {
                            continue;
                        }
                        let mut best = (f64::INFINITY, 0.0, 0.0);
                        for s in segments {
                            let (px, py) = (s[0] / a, s[1] / b);
                            let (ex, ey) = (s[2] / a - px, s[3] / b - py);
                            let len2 = ex * ex + ey * ey;
                            let t = if len2 > 0.0 {
                                (((qx - px) * ex + (qy - py) * ey) / len2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let (vx, vy) = (qx - (px + ex * t), qy - (py + ey * t));
                            let d = vx * vx + vy * vy;
                            if d < best.0 {
                                best = (d, vx, vy);
                            }
                        }
                        push(best.1, best.2);
                    }
                    Obstacle::Field(k) => {
                        // A straight edge, as seen in the label's own units.
                        let Some(edge) = edges[i][*k] else { continue };
                        let s = edge.distance
                            + (x - edge.at[0]) * edge.normal[0]
                            + (y - edge.at[1]) * edge.normal[1];
                        let [nx, ny] = edge.normal;
                        let h2 = (nx * a).powi(2) + (ny * b).powi(2);
                        push(s * nx * a / h2, s * ny * b / h2);
                    }
                }
            }
            for j in 0..at.len() {
                if j == i {
                    continue;
                }
                let (sx, sy) = (a + extents[j].0 + MARGIN, b + extents[j].1 + MARGIN);
                let (vx, vy) = ((x - at[j][0]) / sx, (y - at[j][1]) / sy);
                let s2 = (vx * vx + vy * vy) / (PAIR_REACH * PAIR_REACH);
                if s2 < 1.0 {
                    let m = PAIR_FIRMNESS * (1.0 - s2) / (PAIR_REACH * PAIR_REACH);
                    force[0] += m * vx * sx * 0.5;
                    force[1] += m * vy * sy * 0.5;
                }
            }
            force[0] += WALL * (MARGIN + half_w - x).max(0.0);
            force[0] -= WALL * (x + half_w + MARGIN - frame_w).max(0.0);
            force[1] += WALL * (MARGIN + half_h - y).max(0.0);
            force[1] -= WALL * (y + half_h + MARGIN - frame_h).max(0.0);
            next[i] = [x + STEP * force[0], y + STEP * force[1]];
        }
        at = next;
    }
    for (i, (label, p)) in prepared.labels.iter_mut().zip(at).enumerate() {
        if !moves[i] {
            continue;
        }
        // The wall is soft, so a clamp makes it certain. A clamp can't make a jump.
        let (half_w, half_h) = extents[i];
        label.x = p[0].clamp(
            half_w.min(frame_w / 2.0),
            (frame_w - half_w).max(frame_w / 2.0),
        ) * dpr;
        label.y = p[1].clamp(
            half_h.min(frame_h / 2.0),
            (frame_h - half_h).max(frame_h / 2.0),
        ) * dpr;
    }
    Ok(())
}

/// The sides a label tries, as turns of 45° from the one it prefers: that one, then each way
/// in turn, nearest first and clockwise first.
const TURNS: [f64; 8] = [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0];
/// Room a label's text keeps from a stroke or a dot, in style pixels.
const CLEAR: f64 = 2.0;
/// How near another point can come to a label's text, as a share of its own point's gap, before
/// the label reads as that point's. Under 1, so that a point about as near as its own, which
/// still reads as its own, doesn't flip it to another side.
const NEARER: f64 = 0.75;

/// A box `[x0, y0, x1, y1]` around `at`, `half` its size each way and `grow` more.
fn around(at: [f64; 2], half: [f64; 2], grow: f64) -> [f64; 4] {
    [
        at[0] - half[0] - grow,
        at[1] - half[1] - grow,
        at[0] + half[0] + grow,
        at[1] + half[1] + grow,
    ]
}

/// How far a point is from a box, 0 inside it.
fn to_box(p: [f64; 2], b: [f64; 4]) -> f64 {
    let dx = (b[0] - p[0]).max(p[0] - b[2]).max(0.0);
    let dy = (b[1] - p[1]).max(p[1] - b[3]).max(0.0);
    dx.hypot(dy)
}

/// Whether a segment `x0 y0 x1 y1` crosses a box.
fn crosses(s: [f64; 4], b: [f64; 4]) -> bool {
    if s[0].max(s[2]) < b[0]
        || s[0].min(s[2]) > b[2]
        || s[1].max(s[3]) < b[1]
        || s[1].min(s[3]) > b[3]
    {
        return false;
    }
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, s[0] - b[0]),
        (dx, b[2] - s[0]),
        (-dy, s[1] - b[1]),
        (dy, b[3] - s[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 <= t1
}

/// How far along `u` a box `half` its size each way goes from a point, for its nearest edge or
/// corner to be `gap` from it.
fn reach(u: [f64; 2], half: [f64; 2], gap: f64) -> f64 {
    let (ux, uy) = (u[0].abs(), u[1].abs());
    let [w, h] = half;
    let mut t = f64::INFINITY;
    if ux > 0.0 {
        t = t.min((w + gap) / ux);
    }
    if uy > 0.0 {
        t = t.min((h + gap) / uy);
    }
    // Off a corner: both edges are past the point.
    let along = ux * w + uy * h;
    let room = along * along - (w * w + h * h - gap * gap);
    if room >= 0.0 {
        let c = along + room.sqrt();
        if ux * c >= w && uy * c >= h {
            t = t.min(c);
        }
    }
    t
}

/// Each label with `place: sides` goes on the side of its point that `away` names, if that's
/// clear, or else on the first side that is, turning 45° at a time, nearer turns first. A side
/// is clear when the text, `gap` from its dot's edge, is in the frame, keeps clear of what's
/// drawn and of the labels placed before it, and is nearer its own point than any other dot or
/// labeled point. With none clear, it takes the side with the fewest things in the way. In
/// document order, so an earlier label keeps its side.
fn sides(
    figure: &Figure,
    env: &Env,
    prepared: &mut Prepared,
    width: u32,
    height: u32,
    widths: &dyn TextWidths,
) -> Result<(), Error> {
    if !prepared.labels.iter().any(|l| l.place == Place::Sides) {
        return Ok(());
    }
    let dpr = prepared.dpr;
    let (found, fields) = obstacles(figure, env, prepared, width, height, true)?;
    let view = prepared.view.clone();
    let frame = [width as f64 / dpr, height as f64 / dpr];
    let half: Vec<[f64; 2]> = prepared
        .labels
        .iter()
        .map(|l| l.half(widths).map(|v| v / dpr))
        .collect();
    let anchors: Vec<[f64; 2]> = prepared
        .labels
        .iter()
        .map(|l| l.anchor.map(|v| v / dpr))
        .collect();
    // The text of each label that doesn't take a side, where it is.
    let mut taken: Vec<[f64; 4]> = prepared
        .labels
        .iter()
        .zip(&half)
        .filter(|(l, _)| l.place != Place::Sides)
        .map(|(l, h)| around([l.x / dpr, l.y / dpr], *h, 0.0))
        .collect();
    let mut env = env.clone();
    for i in 0..prepared.labels.len() {
        if prepared.labels[i].place != Place::Sides {
            continue;
        }
        let p = anchors[i];
        let on = |q: &[f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) < ON_POINT;
        let own = found
            .iter()
            .filter_map(|o| match o {
                Obstacle::Point(q, r) if on(q) => Some(*r),
                _ => None,
            })
            .fold(0.0, f64::max);
        let gap = own + prepared.labels[i].gap / dpr;
        let apart = |q: &[f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) >= gap;
        let toward = prepared.labels[i].toward;
        let [w, h] = half[i];
        let mut best: Option<([usize; 3], [f64; 2])> = None;
        for turn in TURNS {
            let (sin, cos) = (turn * std::f64::consts::FRAC_PI_4).sin_cos();
            let u = [
                toward[0] * cos - toward[1] * sin,
                toward[0] * sin + toward[1] * cos,
            ];
            let t = reach(u, half[i], gap);
            let c = [p[0] + u[0] * t, p[1] + u[1] * t];
            let text = around(c, half[i], 0.0);
            let near = around(c, half[i], CLEAR);
            // What's in the way, worst first: another label or the frame's edge, then a dot or
            // a point it would read as labeling, then a stroke.
            let mut blocked = [0usize; 3];
            blocked[0] += usize::from(
                text[0] < MARGIN
                    || text[1] < MARGIN
                    || text[2] > frame[0] - MARGIN
                    || text[3] > frame[1] - MARGIN,
            );
            let spaced = around(c, half[i], MARGIN);
            blocked[0] += taken
                .iter()
                .filter(|o| {
                    spaced[0] < o[2] && spaced[2] > o[0] && spaced[1] < o[3] && spaced[3] > o[1]
                })
                .count();
            for obstacle in &found {
                let (tier, hit) = match obstacle {
                    Obstacle::Line { segments, bounds } => (
                        2,
                        !(bounds[2] < near[0]
                            || bounds[0] > near[2]
                            || bounds[3] < near[1]
                            || bounds[1] > near[3])
                            && segments.iter().any(|s| crosses(*s, near)),
                    ),
                    // A dot under the text, or one that the text would be nearer than its own.
                    // One nearer than its gap to its own point can't be told apart from it.
                    Obstacle::Point(q, r) => {
                        let d = to_box(*q, text);
                        (
                            1,
                            !on(q) && (d < r + CLEAR || (apart(q) && d < NEARER * gap)),
                        )
                    }
                    Obstacle::Ring(q, r) => {
                        let far = ((q[0] - c[0]).abs() + w).hypot((q[1] - c[1]).abs() + h);
                        (2, to_box(*q, text) < r + CLEAR && far > r - CLEAR)
                    }
                    Obstacle::Field(k) => (
                        2,
                        match edge_at(figure, &mut env, fields[*k], &view, frame, c)? {
                            Some(edge) => {
                                let [nx, ny] = edge.normal;
                                edge.distance.abs()
                                    < nx.abs() * (w + CLEAR) + ny.abs() * (h + CLEAR)
                            }
                            None => false,
                        },
                    ),
                };
                blocked[tier] += usize::from(hit);
            }
            // A labeled point that the text would be nearer than its own, dot or not.
            blocked[1] += anchors
                .iter()
                .enumerate()
                .filter(|(j, q)| *j != i && apart(q) && to_box(**q, text) < NEARER * gap)
                .count();
            if best.is_none_or(|(n, _)| blocked < n) {
                best = Some((blocked, c));
            }
            if blocked == [0; 3] {
                break;
            }
        }
        let Some((_, c)) = best else { continue };
        let label = &mut prepared.labels[i];
        label.x = c[0] * dpr;
        label.y = c[1] * dpr;
        // A point out of view takes its label with it, fading over an em past its dot's edge,
        // as CSS's `position-visibility: anchors-visible` hides a box whose anchor is gone.
        let out = (-p[0]).max(p[0] - frame[0]).max(-p[1]).max(p[1] - frame[1]) - own;
        label.opacity *= (1.0 - out / (label.size / dpr)).clamp(0.0, 1.0);
        taken.push(around(c, half[i], 0.0));
    }
    Ok(())
}

/// Each settling label's offset from its point at a past time, by label id. A figure's
/// past doesn't change, so a caller may keep these for as long as the inputs hold.
pub type SpringCache = HashMap<i64, Vec<(String, [f64; 2])>>;

/// Puts the second spring on a frame's settling labels: a weighted average over a window of
/// earlier times, on a fixed grid so that it needs no history and any order of frames gives
/// the same result. Time starts at 0, so a figure starts at rest, as does a label that has
/// just appeared.
pub fn spring(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
    prepared: &mut Prepared,
    cache: &mut SpringCache,
) -> Result<(), Error> {
    if !prepared.labels.iter().any(|l| l.place.moves()) {
        return Ok(());
    }
    let now = (inputs.time * SPRING_SAMPLES_PER_SECOND).floor() as i64;
    let indices: Vec<i64> = (0..SPRING_WINDOW)
        .map(|j| (now - j as i64).max(0))
        .collect();
    for index in &indices {
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(*index) {
            let past = Inputs {
                time: *index as f64 / SPRING_SAMPLES_PER_SECOND,
                params: inputs.params.clone(),
            };
            let settled = frame::prepare_with(
                figure,
                &past,
                width,
                height,
                prepared.dpr,
                prepared.em,
                &crate::terms::Estimate,
            )?;
            slot.insert(
                settled
                    .labels
                    .iter()
                    .map(|l| (l.id.clone(), [l.x - l.anchor[0], l.y - l.anchor[1]]))
                    .collect(),
            );
        }
    }
    for label in &mut prepared.labels {
        if !label.place.moves() {
            continue;
        }
        // Back through time until the label didn't exist. It appeared at rest, so all the
        // time before that counts as being where it first was, as on a page.
        let mut held = [label.x - label.anchor[0], label.y - label.anchor[1]];
        let mut here = true;
        let mut sum = [0.0; 2];
        let mut total = 0.0;
        for (j, index) in indices.iter().enumerate() {
            let found = cache[index].iter().find(|(id, _)| *id == label.id);
            here = here && found.is_some();
            if let (true, Some((_, offset))) = (here, found) {
                held = *offset;
            }
            let tau = j as f64 / SPRING_SAMPLES_PER_SECOND;
            let weight = tau * (-SPRING_RATE * tau).exp();
            sum[0] += weight * held[0];
            sum[1] += weight * held[1];
            total += weight;
        }
        if total > 0.0 {
            label.x = label.anchor[0] + sum[0] / total;
            label.y = label.anchor[1] + sum[1] / total;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build;
    use crate::frame::prepare;

    /// A line sweeps across a label's home as `a` goes from −1 to 1.
    const SWEEP: &str = "
        viewport { x: -2..2, y: -2..2 } style figure { width: 400px; height: 400px }
        param a = 0 in -2..2
        bind a = time - 2
        let P = (0, 0)
        segment s = (a, -2), (a, 2)
        label n = \"P\" at P";
    const SETTLE: &str = "
        style s { stroke: black; width: 2px }
        style n { place: settle; size: 16px }";

    fn with(a: f64) -> Inputs {
        Inputs {
            time: 0.0,
            params: vec![("a".to_string(), a)],
        }
    }

    fn label_x(f: &Figure, a: f64) -> f64 {
        prepare(f, &with(a), 400, 400, 1.0).unwrap().labels[0].x
    }

    /// A dot at 0 with a label, in a frame 100 px to a unit.
    fn side_of(extra: &str, away: &str, sheet: &str) -> (Label, [f64; 2]) {
        let doc = format!(
            "viewport {{ x: -2..2, y: -2..2 }} style figure {{ width: 400px; height: 400px }}
             let P = (0, 0)
             dot P
             {extra}
             label n = \"P\" at P away {away}"
        );
        let sheet = format!(
            "style P {{ fill: black; radius: 4px }}
             style n {{ place: sides; size: 16px; distance: 5px }}
             {sheet}"
        );
        let f = build(&doc, &[&sheet]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
        let label = p.labels[0].clone();
        let half = label.half(&crate::terms::Estimate);
        (label, half)
    }

    #[test]
    fn a_label_with_nothing_in_the_way_takes_its_side_at_its_gap() {
        // Its gap is from the dot's edge to the text's nearest edge, however wide the text.
        let (l, [w, _]) = side_of("", "(1, 0)", "");
        assert!((l.x - (200.0 + 4.0 + 5.0 + w)).abs() < 1e-9, "{}", l.x);
        assert!((l.y - 200.0).abs() < 1e-9, "{}", l.y);
        // Off a corner, the text's center is along `away`, and its corner is that far.
        let (l, [w, h]) = side_of("", "(1, 1)", "");
        assert!(
            ((l.x - 200.0) - (200.0 - l.y)).abs() < 1e-9,
            "{} {}",
            l.x,
            l.y
        );
        let corner = [l.x - w - 200.0, 200.0 - (l.y + h)];
        assert!(
            (corner[0].hypot(corner[1]) - 9.0).abs() < 1e-9,
            "{corner:?}"
        );
    }

    #[test]
    fn a_label_takes_the_next_clear_side() {
        // A line 12 px to the right is in the way of the right and both sides next to it, so the
        // label goes below, clockwise first.
        let (l, _) = side_of(
            "segment s = (0.12, -2), (0.12, 2)",
            "(1, 0)",
            "style s { stroke: black; width: 2px }",
        );
        assert!((l.x - 200.0).abs() < 1e-9, "{}", l.x);
        assert!(l.y > 200.0, "{}", l.y);
    }

    #[test]
    fn a_label_stays_nearer_its_own_point_than_another() {
        // Q is 24 px right of P, nearer the right side than P is, so P's label goes elsewhere.
        let (l, [w, h]) = side_of(
            "let Q = (0.24, 0)\ndot Q",
            "(1, 0)",
            "style Q { fill: black; radius: 4px }",
        );
        let text = around([l.x, l.y], [w, h], 0.0);
        assert!(
            to_box([224.0, 200.0], text) > to_box([200.0, 200.0], text),
            "{text:?}"
        );
    }

    #[test]
    fn a_label_fades_with_its_point_out_of_view() {
        let opacity = |x: f64| {
            let doc = format!(
                "viewport {{ x: -2..2, y: -2..2 }} style figure {{ width: 400px; height: 400px }}
                 let P = ({x}, 0)
                 dot P
                 label n = \"P\" at P away (-1, 0)"
            );
            let f = build(
                &doc,
                &["style P { fill: black; radius: 4px }
                   style n { place: sides; size: 16px; distance: 5px }"],
            )
            .unwrap();
            prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap().labels[0].opacity
        };
        assert_eq!(opacity(1.9), 1.0);
        // Its dot's edge is 4 px past the frame's, half an em.
        assert!((opacity(2.12) - 0.5).abs() < 1e-9, "{}", opacity(2.12));
        assert_eq!(opacity(2.3), 0.0);
    }

    #[test]
    fn a_fixed_label_stays_at_its_offset() {
        let f = build(
            SWEEP,
            &["style s { stroke: black; width: 2px }\nstyle label { place: fixed }"],
        )
        .unwrap();
        assert_eq!(label_x(&f, 0.05), 200.0);
    }

    #[test]
    fn a_settling_label_moves_away_from_a_line() {
        let f = build(SWEEP, &[SETTLE]).unwrap();
        // World x = 0.05 is 5 px right of the label, so it goes left.
        assert!(label_x(&f, 0.05) < 195.0, "{}", label_x(&f, 0.05));
        assert!(label_x(&f, -0.05) > 205.0, "{}", label_x(&f, -0.05));
        // Far away, it's at home.
        assert_eq!(label_x(&f, 1.5), 200.0);
    }

    #[test]
    fn labels_avoid_each_other_and_do_not_depend_on_their_order() {
        let doc = |first: &str, second: &str| {
            format!(
                "viewport {{ x: -2..2, y: -2..2 }} style figure {{ width: 400px; height: 400px }}
                 let P = (0, 0)
                 label {first} = \"A\" at P offset (-1, 0)
                 label {second} = \"B\" at P offset (1, 0)"
            )
        };
        let sheet = "style label { place: settle; size: 16px }";
        let f = build(&doc("u", "v"), &[sheet]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
        let gap = p.labels[1].x - p.labels[0].x;
        assert!(gap > 12.0, "{gap}");
        // Pushed apart equally: nothing favors the one placed first.
        let mean = (p.labels[0].x + p.labels[1].x) / 2.0;
        assert!((mean - 200.0).abs() < 1e-9, "{mean}");
    }

    #[test]
    fn a_label_stays_in_frame() {
        let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px; height: 400px }
                   let P = (1.99, 0)
                   label n = \"Long\" at P";
        let f = build(doc, &["style n { place: settle; size: 16px }"]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
        assert!(p.labels[0].x <= 400.0 - 17.6 + 1e-9, "{}", p.labels[0].x);
    }

    #[test]
    fn it_avoids_a_curve_drawn_per_pixel() {
        let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px; height: 400px }
                   let P = (1, 0)
                   curve c = circle((0, 0), (1, 0))
                   label n = \"P\" at P offset (3, 0)";
        let f = build(
            doc,
            &["style c { stroke: black; width: 2px }
               style n { place: settle; size: 16px }"],
        )
        .unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
        assert!(p.labels[0].x > 303.0 + 3.0, "{}", p.labels[0].x);
    }

    /// A curve drawn per pixel that glows by its distance, as `008-hearts`' glow look draws its
    /// hearts: its opacity reads `self.pixel` and `self.dist`, which settling has as a frame does.
    #[test]
    fn it_avoids_a_glowing_curve_drawn_per_pixel() {
        let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px; height: 400px }
                   param a = 0 in -2..2
                   let P = (0, 0)
                   curve c = parametric (t): (a, t) for t in -2..2
                   label n = \"P\" at P";
        let glow = |fade: &str| {
            format!(
                "fn glow(d, w) = tanh(w·self.pixel / abs(d))
                 style c {{ draw: field; stroke: black; width: 8px; opacity: {fade}·glow(self.dist, 2) }}
                 style n {{ place: settle; size: 16px }}"
            )
        };
        let f = build(doc, &[&glow("1")]).unwrap();
        // World x = 0.05 is 5 px right of the label, so it goes left, and the other way round.
        assert!(label_x(&f, 0.05) < 195.0, "{}", label_x(&f, 0.05));
        assert!(label_x(&f, -0.05) > 205.0, "{}", label_x(&f, -0.05));
        assert_eq!(label_x(&f, 1.5), 200.0);
        // Faded out, it's drawn nowhere, so it isn't in the way.
        let f = build(doc, &[&glow("0")]).unwrap();
        assert_eq!(label_x(&f, 0.05), 200.0);
    }

    #[test]
    fn a_hidden_mark_is_not_in_the_way() {
        let f = build(
            SWEEP,
            &["style s { stroke: black; width: 2px; opacity: 0 }
               style n { place: settle; size: 16px }"],
        )
        .unwrap();
        assert_eq!(label_x(&f, 0.05), 200.0);
    }

    /// Kris's test: a label moves only smoothly, even as a line crosses its home.
    #[test]
    fn the_spring_removes_the_leap_and_needs_no_history() {
        let f = build(SWEEP, &[SETTLE]).unwrap();
        let at = |t: f64, cache: &mut SpringCache| {
            let inputs = Inputs::at(t);
            let mut p = prepare(&f, &inputs, 400, 400, 1.0).unwrap();
            spring(&f, &inputs, 400, 400, &mut p, cache).unwrap();
            p.labels[0].x
        };
        let settled = |t: f64| prepare(&f, &Inputs::at(t), 400, 400, 1.0).unwrap().labels[0].x;
        let mut cache = SpringCache::new();
        let (mut leap, mut smooth) = (0.0f64, 0.0f64);
        let (mut was_settled, mut was) = (settled(1.5), at(1.5, &mut cache));
        for i in 1..=60 {
            let t = 1.5 + i as f64 / 60.0;
            let (now_settled, now) = (settled(t), at(t, &mut cache));
            leap = leap.max((now_settled - was_settled).abs());
            smooth = smooth.max((now - was).abs());
            was_settled = now_settled;
            was = now;
        }
        assert!(leap > 8.0, "the crossing leaps without it: {leap}");
        assert!(smooth < 3.0, "and glides with it: {smooth}");
        // Seeking straight to a time gives what playing up to it gave.
        let played = at(2.0, &mut cache);
        let sought = at(2.0, &mut SpringCache::new());
        assert_eq!(played, sought);
    }
}
