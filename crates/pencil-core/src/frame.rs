//! Everything a frame needs that's computed on the CPU: bindings, region boundaries,
//! stroke segments and label positions. The GPU and the oracle both consume this.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Mutex;

use crate::Figure;
use crate::error::Error;
use crate::eval::{self, Env};
use crate::fast;
use crate::formula;
use crate::ir::{Expr, Form, Part, Scene, Shown, Subject, Viewport};
use crate::nearest;
use crate::place;
use crate::presence;
use crate::stroke;
use crate::style::{Font, MarkStyle, Place, TextPart};
use crate::terms;

/// Where the `k`th dot's center is in a frame's `geometry`, counting the dots in mark order.
pub fn dot_slot(k: usize) -> usize {
    GEOMETRY_VEC4S - 1 - k
}

/// Sizes of the uniform arrays in `wgsl.rs`.
pub const VALUE_VEC4S: usize = 64;
pub const GEOMETRY_VEC4S: usize = 512;
/// The coarsest a region's vertices are sampled to fit `GEOMETRY_VEC4S`: how far, in device
/// pixels, the edge of its fill may stray from its outline, which is drawn from finer lines.
/// Each step from `stroke::FLATNESS_PX` is four times coarser, which about halves the vertices.
const MAX_REGION_FLATNESS_PX: f64 = 0.8;

/// A label's size and distance when its style doesn't say, in ems: the reader's text size.
pub const DEFAULT_LABEL_SIZE: f64 = 1.0;
const DEFAULT_LABEL_DISTANCE: f64 = 16.0 / 17.0;
/// With `place: sides`, the gap from its dot's edge to its text's nearest edge, in `em`.
const DEFAULT_SIDE_GAP: f64 = 0.3;
/// Where a label goes with no side said: up and to the right, where labels usually go.
const UP_RIGHT: [f64; 2] = [
    std::f64::consts::FRAC_1_SQRT_2,
    -std::f64::consts::FRAC_1_SQRT_2,
];
pub const DEFAULT_DOT_RADIUS: f64 = 3.0;
pub const DEFAULT_STROKE_WIDTH: f64 = 1.0;
/// How many pieces a curve is cut into to fit a view around it.
const FIT_SAMPLES: usize = 40;
/// How wide the view is in world units, which `show` can read: the zoom level.
pub const VIEW_WIDTH: &str = "view.width";
/// The window a host shows in place of the one a frame works out, as three inputs: its center and
/// its width. A host sets them while the view is on its way to where the frame says it belongs
/// (see `zoom`), and at no other time. They aren't names a figure can write, so none can take them.
pub const SHOWN_VIEW: [&str; 3] = ["view:x", "view:y", "view:width"];

/// What drives a frame: the clock, and any params a reader has taken over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    pub time: f64,
    pub params: Vec<(String, f64)>,
}

impl Inputs {
    pub fn at(time: f64) -> Self {
        Self {
            time,
            params: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub id: String,
    pub text: String,
    /// The label's center in device pixels.
    pub x: f64,
    pub y: f64,
    pub size: f64,
    /// Linear color.
    pub color: [f64; 3],
    pub halo: f64,
    pub opacity: f64,
    pub font: Font,
    /// The point it labels, in device pixels. `x` and `y` are its offset from this.
    pub anchor: [f64; 2],
    pub place: Place,
    /// The side it prefers, as a unit direction in device pixels with y down, and how far its
    /// text's nearest edge is from its point's dot, in device pixels. `place: sides` reads them.
    pub toward: [f64; 2],
    pub gap: f64,
    /// A line from near its point to near its text, in its color, where it finally sits.
    pub leader: Option<Leader>,
    /// Its text laid out, if it has mathematics in it. `text` then still has the `$` around
    /// each span, and `words` is how it reads.
    pub laid: Option<formula::Laid>,
}

impl Label {
    /// Half the width and height of its text's box: what was laid out, or a line of text as
    /// wide as the renderer's font sets it.
    pub fn half(&self, widths: &dyn terms::TextWidths) -> [f64; 2] {
        let line = self.size * TEXT_HALF_HEIGHT;
        match &self.laid {
            Some(laid) => [laid.width / 2.0, line.max(laid.above).max(laid.below)],
            None => [widths.width(&self.text, self.size, self.font) / 2.0, line],
        }
    }

    /// Its text as it reads, without the marks around its mathematics.
    pub fn words(&self) -> String {
        words(&self.text)
    }
}

/// A label's leader, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leader {
    pub width: f64,
    /// How far from the point it stops, so it can meet a ring around it.
    pub gap: f64,
}

/// Where a label's leader runs, given where the label ended up and half its text's width and
/// height: from `gap` off its point to a little short of the text's box, along the line between
/// them. None if there's no room for one.
pub fn leader_ends(label: &Label, half: [f64; 2]) -> Option<[[f64; 2]; 2]> {
    let leader = label.leader?;
    let (dx, dy) = (label.x - label.anchor[0], label.y - label.anchor[1]);
    let apart = dx.hypot(dy);
    if apart <= 0.0 || !apart.is_finite() {
        return None;
    }
    let (ux, uy) = (dx / apart, dy / apart);
    // How far from the text's center its box reaches, back toward the point.
    let to_edge = (half[0] / ux.abs().max(1e-9)).min(half[1] / uy.abs().max(1e-9));
    let end = apart - to_edge - LEADER_MARGIN * label.size;
    if end <= leader.gap {
        return None;
    }
    let at = |d: f64| [label.anchor[0] + ux * d, label.anchor[1] + uy * d];
    Some([at(leader.gap), at(end)])
}

/// How far short of a label's text its leader stops, as a fraction of the text's size.
pub const LEADER_MARGIN: f64 = 0.25;
/// Half a line of text's height, for its box, as a fraction of its size: about half a capital.
pub const TEXT_HALF_HEIGHT: f64 = 0.35;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prepared {
    /// Texels, four floats each, for each collection of `Figure::sided`, at its fixed place.
    /// Empty if there are none.
    pub sides: Vec<f32>,
    /// One per binding, in order, with an absent one as zero, then one per
    /// `Figure::presence_slots`: 1 if that mark exists this frame.
    pub values: Vec<f32>,
    /// One per mark: whether it exists this frame.
    pub shown: Vec<bool>,
    /// A table of `start count _ _` per region, then their vertices in device pixels.
    /// Each dot's center, in device pixels, from the end: see `dot_slot`.
    pub geometry: Vec<f32>,
    /// One segment list per line stroke, in mark order.
    pub strokes: Vec<Vec<f32>>,
    /// Per line stroke, which of `colors` each segment is, plus one, for a collection whose lines
    /// each have their own color (`style::inked`). Empty for every other.
    pub inks: Vec<Vec<f32>>,
    /// The linear color of each line those name, four floats each, the last unused.
    pub colors: Vec<f32>,
    /// The traced curve of each mark whose distance is measured to it, as `nearest::measures`
    /// says, in mark order: segments `x0 y0 x1 y1` in device pixels, empty if it's absent.
    pub traced: Vec<Vec<[f32; 4]>>,
    /// The same, tiled for the GPU, as `nearest::texture`.
    pub nearest: Vec<f32>,
    pub labels: Vec<Label>,
    pub paper: [f64; 3],
    /// The paper as the panel shows it, through its `tone`: what a video or a card lays the canvas
    /// on, so what's around the panels is the panels' own ground.
    pub ground: [f64; 3],
    /// The panel's corners and frame. Its paper fills it, and what's outside it is clear.
    pub edge: Edge,
    /// Device pixels per `px`, a design pixel.
    pub dpr: f64,
    /// Device pixels per `em`, the reader's text size.
    pub em: f64,
    /// World units per device pixel.
    pub pixel: f64,
    /// This frame's world window, which a `fit` viewport computes.
    pub view: Viewport,
    /// The view that's shown as the figure read it, if it does: the point of its plane at the
    /// view's middle, and the view's width. See `shown_view`.
    pub seen: Option<[f64; 3]>,
}

/// How many circles in a collection can have colored sides. At 1080² on an M1 Pro, a circle
/// costs about 0.09 ms a frame, so this many is about 23 ms.
pub const MAX_SIDED_CIRCLES: usize = 256;
/// The data texture's width, in texels.
pub const SIDE_TEXTURE_WIDTH: usize = 256;
/// The width of the texture of lines' own colors, a color to a texel, and how many rows it can
/// grow to, which WebGL2 guarantees.
pub const INK_TEXTURE_WIDTH: usize = 256;
pub const INK_TEXTURE_ROWS: usize = 2048;

/// The data texture's height, at least one, so that there's always a texture to bind.
pub fn side_rows(sided: &[crate::Sided]) -> usize {
    let texels: usize = sided
        .iter()
        .map(|group| group.stride * MAX_SIDED_CIRCLES)
        .sum();
    texels.div_ceil(SIDE_TEXTURE_WIDTH).max(1)
}

/// Device pixels per style pixel, for a figure that declares a design width.
pub fn design_scale(figure: &Figure, width: u32) -> Option<f64> {
    figure
        .scene
        .viewport
        .design_width
        .map(|design| width as f64 / design)
}

pub fn device(x: f64, y: f64, view: &Viewport, width: u32, height: u32) -> (f64, f64) {
    (
        (x - view.x[0]) / (view.x[1] - view.x[0]) * width as f64,
        (view.y[1] - y) / (view.y[1] - view.y[0]) * height as f64,
    )
}

/// Puts a frame's units in an env, so that a style's lengths can be worked out there: world
/// units per device pixel, and so per `px` and per `em` as well.
pub fn set_units(env: &mut Env, pixel: f64, dpr: f64, em: f64) {
    env.set(eval::UNIT_DEVICE, pixel);
    env.set(eval::UNIT_PX, pixel * dpr);
    env.set(eval::UNIT_EM, pixel * em);
}

/// A panel's corners and its frame, in device pixels, as `style panel` gives them. A figure without
/// panels is one panel for this.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    /// How round its corners are. Outside them is clear.
    pub radius: f64,
    /// How wide its frame is, inside its edge as a CSS border is: 0 for no frame.
    pub border: f64,
    /// The frame's linear color.
    pub stroke: [f64; 3],
}

impl Edge {
    /// The edge a panel's sheets give it, in an env with this frame's units. A frame needs both a
    /// color and a width.
    pub fn of(style: &crate::style::PanelStyle, env: &Env) -> Result<Self, Error> {
        let radius = match &style.radius {
            Some(r) => length(r, env)?.max(0.0),
            None => 0.0,
        };
        let (border, stroke) = match (&style.stroke, &style.border) {
            (Some(stroke), Some(border)) => {
                (length(border, env)?.max(0.0), eval::color(stroke, env)?)
            }
            _ => (0.0, [0.0; 3]),
        };
        Ok(Self {
            radius,
            border,
            stroke,
        })
    }

    /// How much of the pixel at `px py` the panel covers, and how much is inside its frame, for a
    /// panel `width` by `height`: a rounded box, measured as every other edge is, by the exact
    /// box filter across its distance. The shader's `panel_edge` is the same.
    pub fn coverage(&self, width: f64, height: f64, px: f64, py: f64) -> [f64; 2] {
        let (hx, hy) = (width / 2.0, height / 2.0);
        let r = self.radius.min(hx).min(hy);
        let (qx, qy) = ((px - hx).abs() - hx + r, (py - hy).abs() - hy + r);
        let (ox, oy) = (qx.max(0.0), qy.max(0.0));
        let outside = ox.hypot(oy);
        let d = outside + qx.max(qy).min(0.0) - r;
        // Across a corner, toward its center, and along an axis anywhere else.
        let n = if outside > 1e-6 && qx > 0.0 && qy > 0.0 {
            (ox / outside, oy / outside)
        } else if qx >= qy {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        };
        let panel = stroke::box_coverage(-d, n.0, n.1);
        let inside = match self.border > 0.0 {
            true => stroke::box_coverage(-d - self.border, n.0, n.1),
            false => panel,
        };
        [panel, inside]
    }

    /// A pixel as it goes on the canvas: its color in display values, `shown`, inside the frame,
    /// the frame's over the rest of the panel, and nothing outside it, premultiplied by how much
    /// the panel covers. The shader ends the same way.
    pub fn over(&self, shown: [f64; 3], [panel, inside]: [f64; 2]) -> [f64; 4] {
        let rim = self.stroke.map(eval::srgb_encode);
        let ring = panel - inside;
        [
            shown[0] * inside + rim[0] * ring,
            shown[1] * inside + rim[1] * ring,
            shown[2] * inside + rim[2] * ring,
            panel,
        ]
    }
}

/// Lays a canvas of premultiplied RGBA8 on its paper, for what has no page behind it, as a video
/// and a card don't: what's clear around the panels is the paper, and every pixel is opaque. The
/// paper is given as the panels show it, `Prepared::ground`, so a toned one matches them.
pub fn on_paper(rgba: &mut [u8], paper: [f64; 3]) {
    let paper = paper.map(|c| eval::srgb_encode(c) * 255.0);
    for pixel in rgba.chunks_exact_mut(4) {
        let clear = 1.0 - f64::from(pixel[3]) / 255.0;
        for (channel, under) in pixel.iter_mut().zip(paper) {
            *channel = (f64::from(*channel) + under * clear).round().min(255.0) as u8;
        }
        pixel[3] = 255;
    }
}

/// Premultiplied RGBA8, as a canvas holds it, as straight RGBA8, as a PNG or a WebP does.
pub fn straight(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        let alpha = f64::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = match alpha > 0.0 {
                true => (f64::from(*channel) * 255.0 / alpha).round().min(255.0) as u8,
                false => 0,
            };
        }
    }
    out
}

impl Prepared {
    /// These inputs with the view this frame showed, for a figure that reads it: what the
    /// frame's marks were worked out from.
    pub fn seen<'a>(&self, inputs: &'a Inputs) -> Cow<'a, Inputs> {
        with_seen(inputs, self.seen)
    }

    /// Puts this frame's units in an env, as `set_units`.
    pub fn units(&self, env: &mut Env) {
        set_units(env, self.pixel, self.dpr, self.em);
    }
}

/// A style's length, in device pixels. It's worked out in world units, as a bare number is in
/// the figure's own, and `px` and `em` convert.
pub fn length(e: &Expr, env: &Env) -> Result<f64, Error> {
    let pixel = env
        .get(eval::UNIT_DEVICE)
        .ok_or_else(|| Error::new("a length needs a frame to be measured in"))?;
    Ok(eval::real(e, env)? / pixel)
}

/// A style's length, or a default in design pixels, in device pixels.
pub fn length_or(e: &Option<Expr>, px: f64, env: &Env) -> Result<f64, Error> {
    match e {
        Some(e) => length(e, env),
        None => length(&Expr::app("Pixels", vec![Expr::Num(px)]), env),
    }
}

/// A style's length, or a default in ems, in device pixels.
pub fn length_or_em(e: &Option<Expr>, ems: f64, env: &Env) -> Result<f64, Error> {
    match e {
        Some(e) => length(e, env),
        None => length(&Expr::app("Ems", vec![Expr::Num(ems)]), env),
    }
}

/// A dot's radius, in device pixels.
pub fn dot_radius(style: &MarkStyle, env: &Env) -> Result<f64, Error> {
    length_or(&style.radius, DEFAULT_DOT_RADIUS, env)
}

/// A stroke's width, in device pixels.
pub fn stroke_width(style: &MarkStyle, env: &Env) -> Result<f64, Error> {
    length_or(&style.width, DEFAULT_STROKE_WIDTH, env)
}

fn pair(p: &[Expr; 2], env: &Env) -> Result<(f64, f64), Error> {
    Ok((eval::real(&p[0], env)?, eval::real(&p[1], env)?))
}

/// The signed distance from a device pixel to a region's boundary, in pixels, negative
/// inside by nonzero winding, and the direction it grows in.
pub fn polygon_distance(geometry: &[f32], region: usize, px: f64, py: f64) -> (f64, (f64, f64)) {
    let at = |i: usize, k: usize| geometry[i * 4 + k] as f64;
    let start = at(region, 0) as usize;
    let count = at(region, 1) as usize;
    if count < 3 {
        return (1e9, (1.0, 0.0));
    }
    let vertex = |i: usize| (at(start + i, 0), at(start + i, 1));
    let mut best = f64::INFINITY;
    let mut toward = (1.0, 0.0);
    let mut winding = 0;
    let mut a = vertex(count - 1);
    for i in 0..count {
        let b = vertex(i);
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let (wx, wy) = (px - a.0, py - a.1);
        let len2 = ex * ex + ey * ey;
        let h = if len2 > 0.0 {
            ((wx * ex + wy * ey) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (vx, vy) = (wx - ex * h, wy - ey * h);
        let d2 = vx * vx + vy * vy;
        if d2 < best {
            best = d2;
            toward = (vx, vy);
        }
        let cross = ex * wy - ey * wx;
        if a.1 <= py {
            if b.1 > py && cross > 0.0 {
                winding += 1;
            }
        } else if b.1 <= py && cross < 0.0 {
            winding -= 1;
        }
        a = b;
    }
    let rho = best.sqrt();
    let sign = if winding != 0 { -1.0 } else { 1.0 };
    let n = if rho > 1e-6 {
        (sign * toward.0 / rho, sign * toward.1 / rho)
    } else {
        (1.0, 0.0)
    };
    (sign * rho, n)
}

/// The world window for a frame. A `fit` viewport bounds its marks at the values they'd
/// have with no handle dragged, so dragging a point doesn't rescale the figure under the
/// pointer, while other params, such as a slider's, still can. A reader's turn of the view
/// moves the window with the middle of what it fits, and leaves its size.
pub fn view_for(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
) -> Result<Viewport, Error> {
    let aspect = height as f64 / width as f64;
    let view = unturned(figure, inputs, width, height)?;
    let [dx, dy] = turned_by(figure, inputs, aspect)?;
    Ok(Viewport {
        x: [view.x[0] + dx, view.x[1] + dx],
        y: [view.y[0] + dy, view.y[1] + dy],
        ..view
    })
}

/// The window a frame shows before a reader's turn of the view moves it: what's asked for, or
/// where a move has got to. A host that shows a view on its way gives and takes this one, so a
/// turn neither starts a move nor is lost during one.
pub fn unturned(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
) -> Result<Viewport, Error> {
    unturned_at(figure, inputs, height as f64 / width as f64)
}

/// `unturned`, for a frame this many times as tall as it's wide.
fn unturned_at(figure: &Figure, inputs: &Inputs, aspect: f64) -> Result<Viewport, Error> {
    let view = &figure.scene.viewport;
    let held = |id: &str| inputs.params.iter().find(|(name, _)| name == id);
    if let [Some((_, x)), Some((_, y)), Some((_, w))] = SHOWN_VIEW.map(held) {
        return Ok(Viewport {
            x: [x - w / 2.0, x + w / 2.0],
            y: [y - w * aspect / 2.0, y + w * aspect / 2.0],
            ..view.clone()
        });
    }
    let own = own_view(figure, inputs, aspect)?;
    let Some(transition) = &view.transition else {
        return Ok(own);
    };
    match moved(figure, inputs, aspect, transition, window(&own))? {
        Some([x, y, w]) => Ok(Viewport {
            x: [x - w / 2.0, x + w / 2.0],
            y: [y - w * aspect / 2.0, y + w * aspect / 2.0],
            ..own
        }),
        None => Ok(own),
    }
}

/// Whether a figure reads the view that's shown: its scene has `compile::SEEN`'s bindings.
fn reads_view(figure: &Figure) -> bool {
    figure.scene.bindings.iter().any(|b| b.id == VIEW_WIDTH)
}

/// These inputs with the view that's shown, for a figure that reads it: what its marks are
/// worked out from at this size. The view is found first, from what it fits, and nothing it's
/// found from reads it (`compile`'s check), so this doesn't go round.
pub fn seen<'a>(
    figure: &Figure,
    inputs: &'a Inputs,
    width: u32,
    height: u32,
) -> Result<Cow<'a, Inputs>, Error> {
    let aspect = height as f64 / width as f64;
    Ok(with_seen(inputs, shown_view(figure, inputs, aspect)?))
}

/// These inputs with a view that's shown, or without one if there's none to read.
fn with_seen(inputs: &Inputs, seen: Option<[f64; 3]>) -> Cow<'_, Inputs> {
    let Some(seen) = seen else {
        return Cow::Borrowed(inputs);
    };
    let mut inputs = inputs.clone();
    let ids = crate::compile::SEEN;
    inputs.params.retain(|(id, _)| !ids.contains(&id.as_str()));
    let seen = ids.iter().zip(seen);
    inputs
        .params
        .extend(seen.map(|(id, value)| (id.to_string(), value)));
    Cow::Owned(inputs)
}

/// The view that's shown, as a figure reads it: the point of its plane at the view's middle,
/// and the view's width. None for a figure that doesn't read it, or whose plane is edge on,
/// which has no such point: what reads one is then absent.
///
/// The point is the one at the middle of the view as it's asked for, moved by how far the
/// view that's shown is from there. A reader's turn of the view is about that point, so it
/// leaves the point where it was to the last bit, and what's laid out from it isn't worked
/// out again for a turn.
fn shown_view(figure: &Figure, inputs: &Inputs, aspect: f64) -> Result<Option<[f64; 3]>, Error> {
    if !reads_view(figure) {
        return Ok(None);
    }
    let level = unheld(figure, inputs, false);
    let [asked_x, asked_y, _] = window(&own_view(figure, inputs, aspect)?);
    let [x, y, width] = window(&unturned_at(figure, inputs, aspect)?);
    let up_z = figure.scene.viewport.up_z;
    let (yaw, pitch) = view_turn(figure, &level)?;
    let asked = on_the_plane([asked_x, asked_y], yaw, pitch, up_z);
    let (yaw, pitch) = view_turn(figure, inputs)?;
    let off = on_the_plane([x - asked_x, y - asked_y], yaw, pitch, up_z);
    Ok(asked
        .zip(off)
        .map(|(asked, off)| [asked[0] + off[0], asked[1] + off[1], width]))
}

/// The point of the plane z = 0 that a view turned by `yaw` and `pitch` draws at `at`: the
/// inverse of `compile`'s `projected`, on the plane. None if the plane is edge on.
pub fn on_the_plane(at: [f64; 2], yaw: f64, pitch: f64, up_z: bool) -> Option<[f64; 2]> {
    /// How near edge on a plane can be seen and still have its points told apart.
    const EDGE_ON: f64 = 1e-9;
    let ((sin_yaw, cos_yaw), (sin_pitch, cos_pitch)) = (yaw.sin_cos(), pitch.sin_cos());
    if up_z {
        // across = x cos − y sin, and up = (x sin + y cos) sin pitch.
        if sin_pitch.abs() < EDGE_ON {
            return None;
        }
        let away = at[1] / sin_pitch;
        Some([
            at[0] * cos_yaw + away * sin_yaw,
            away * cos_yaw - at[0] * sin_yaw,
        ])
    } else {
        // across = x cos, and up = y cos pitch + x sin sin pitch.
        if cos_yaw.abs() < EDGE_ON || cos_pitch.abs() < EDGE_ON {
            return None;
        }
        let x = at[0] / cos_yaw;
        Some([x, (at[1] - x * sin_yaw * sin_pitch) / cos_pitch])
    }
}

/// Whether a view fits anything.
fn fits(view: &Viewport) -> bool {
    !(view.fit.is_empty() && view.fit_curves.is_empty() && view.fit_families.is_empty())
}

/// These inputs without the params a handle has taken over, or only those a mark's handle has.
fn unheld(figure: &Figure, inputs: &Inputs, keep_turn: bool) -> Inputs {
    let handles = &figure.scene.handles;
    Inputs {
        time: inputs.time,
        params: inputs
            .params
            .iter()
            .filter(|(id, _)| !handles.iter().any(|h| h.sets(id) && !(keep_turn && h.view)))
            .cloned()
            .collect(),
    }
}

/// How far a reader's turn of the view has carried the middle of what a `fit` view fits, across
/// and up the page. A fitted view is sized as if nothing were dragged, and a view turns about
/// the origin, which what's fitted can be far from: without this a turn would swing the figure
/// out of its frame. With it the figure turns about its own middle.
fn turned_by(figure: &Figure, inputs: &Inputs, aspect: f64) -> Result<[f64; 2], Error> {
    let view = &figure.scene.viewport;
    if !fits(view) || !figure.scene.handles.iter().any(|h| h.view) {
        return Ok([0.0, 0.0]);
    }
    let (level, turned) = (unheld(figure, inputs, false), unheld(figure, inputs, true));
    if level.params == turned.params {
        return Ok([0.0, 0.0]);
    }
    let middle = |inputs: &Inputs| -> Result<[f64; 2], Error> {
        let env = eval::frame_env(figure, inputs)?;
        let [x, y, _] = window(&fit_window(view, &env, aspect)?);
        Ok([x, y])
    };
    let (was, is) = (middle(&level)?, middle(&turned)?);
    Ok([is[0] - was[0], is[1] - was[1]])
}

/// The window a figure asks for at a moment: its viewport's, or what that fits.
fn own_view(figure: &Figure, inputs: &Inputs, aspect: f64) -> Result<Viewport, Error> {
    let view = &figure.scene.viewport;
    if !fits(view) {
        return Ok(equal_scales(view, aspect));
    }
    let env = eval::frame_env(figure, &unheld(figure, inputs, false))?;
    fit_window(view, &env, aspect)
}

/// How near a beat's edge the view is asked for on each side of it, in seconds, to see whether it
/// jumps there.
const BESIDE: f64 = 1e-6;

/// Where a view with a `transition` is on its way to `to`, if a beat made it jump and it isn't
/// there yet. A move starts where a beat starts or ends, which is a time the figure knows, so
/// the view at any time is worked out from that time alone, and seeking into a move shows what
/// playing to it does. A jump anywhere else isn't looked for.
fn moved(
    figure: &Figure,
    inputs: &Inputs,
    aspect: f64,
    transition: &crate::zoom::Transition,
    to: crate::zoom::Window,
) -> Result<Option<crate::zoom::Window>, Error> {
    use crate::compile::BEAT_PARAM;
    use crate::zoom::{Flight, differ};
    // A reader who holds `beat` steps it, and that move is the host's, from what's on screen.
    let scene = &figure.scene;
    if inputs.params.iter().any(|(id, _)| id == BEAT_PARAM) {
        return Ok(None);
    }
    let Some(Expr::App(head, windows)) = scene
        .bindings
        .iter()
        .find(|b| b.id == BEAT_PARAM)
        .map(|b| &b.expr)
    else {
        return Ok(None);
    };
    if head != "Timeline" {
        return Ok(None);
    }
    let mut edges: Vec<f64> = windows[1..]
        .iter()
        .filter_map(|e| match e {
            Expr::Num(at) if *at <= inputs.time => Some(*at),
            _ => None,
        })
        .collect();
    edges.dedup();
    // Only as far back as a move could still be under way, one into the next.
    let mut first = edges.len();
    let mut later = inputs.time;
    while first > 0 && later - edges[first - 1] < transition.longest {
        first -= 1;
        later = edges[first];
    }
    let asked = |time: f64| -> Result<crate::zoom::Window, Error> {
        let at = Inputs {
            time: time.max(0.0),
            params: inputs.params.clone(),
        };
        // The same for as long as nothing but the time moves, and a beat has two of these.
        let mut key = eval::env_key(figure, &unheld(figure, &at, false));
        key.push(aspect.to_bits());
        figure
            .kept
            .asked(key, || Ok(window(&own_view(figure, &at, aspect)?)))
    };
    let mut flight: Option<Flight> = None;
    for &edge in &edges[first..] {
        let (before, after) = (asked(edge - BESIDE)?, asked(edge + BESIDE)?);
        if !differ(before, after) {
            continue;
        }
        // From where the view is: on its way still, or where it was asked to be.
        let from = flight.and_then(|f| f.at(edge, before)).unwrap_or(before);
        flight = Some(Flight::new(from, after, edge, transition));
    }
    Ok(flight.and_then(|f| f.at(inputs.time, to)))
}

/// These inputs with a window for the frame to show in place of its own, as a host does while a
/// view is on its way somewhere.
pub fn showing(inputs: &Inputs, window: Option<crate::zoom::Window>) -> Inputs {
    let mut inputs = inputs.clone();
    if let Some(window) = window {
        inputs
            .params
            .retain(|(id, _)| !SHOWN_VIEW.contains(&id.as_str()));
        inputs.params.extend(
            SHOWN_VIEW
                .iter()
                .zip(window)
                .map(|(id, v)| (id.to_string(), v)),
        );
    }
    inputs
}

/// A view as a window: its center and its width.
pub fn window(view: &Viewport) -> crate::zoom::Window {
    [
        (view.x[0] + view.x[1]) / 2.0,
        (view.y[0] + view.y[1]) / 2.0,
        view.x[1] - view.x[0],
    ]
}

/// A view at this shape, showing what it asks for and more, with one scale for both axes. A figure
/// is never stretched to fit its canvas: distortion is a lot to ask of a reader, and a small one
/// still moves a huge circle by many pixels, since its center and its radius are both scaled.
fn equal_scales(view: &Viewport, aspect: f64) -> Viewport {
    let (wide, tall) = (view.x[1] - view.x[0], view.y[1] - view.y[0]);
    if (tall / wide / aspect - 1.0).abs() < 1e-12 {
        return view.clone();
    }
    let (vw, vh) = if tall / wide > aspect {
        (tall / aspect, tall)
    } else {
        (wide, wide * aspect)
    };
    let (cx, cy) = ((view.x[0] + view.x[1]) / 2.0, (view.y[0] + view.y[1]) / 2.0);
    Viewport {
        x: [cx - vw / 2.0, cx + vw / 2.0],
        y: [cy - vh / 2.0, cy + vh / 2.0],
        ..view.clone()
    }
}

/// The window a `fit` viewport finds, with these bindings, at this shape.
pub fn fit_window(view: &Viewport, env: &Env, aspect: f64) -> Result<Viewport, Error> {
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for [x, y, r] in &view.fit {
        // What doesn't exist has no bounds.
        let bounds = (|| {
            Ok::<_, Error>((
                eval::real(x, env)?,
                eval::real(y, env)?,
                eval::real(r, env)?,
            ))
        })();
        let (x, y, r) = match bounds {
            Ok(values) => values,
            Err(e) if e.absent => continue,
            Err(e) => return Err(e),
        };
        x0 = x0.min(x - r);
        x1 = x1.max(x + r);
        y0 = y0.min(y - r);
        y1 = y1.max(y + r);
    }
    let mut bound_arc = |arc: &crate::ir::Arc, env: &Env| {
        let (Ok(lo), Ok(hi)) = (
            eval::real(&arc.range[0], env),
            eval::real(&arc.range[1], env),
        ) else {
            return;
        };
        let mut slots = fast::Slots::new();
        let var = slots.variable(&arc.var);
        let x = fast::compile(&arc.point[0], &mut slots, env);
        let y = fast::compile(&arc.point[1], &mut slots, env);
        let (Some(nx), Some(ny)) = (x, y) else {
            return;
        };
        for i in 0..=FIT_SAMPLES {
            slots.set(var, lo + (hi - lo) * i as f64 / FIT_SAMPLES as f64);
            // What doesn't exist has no bounds.
            if let (Ok(x), Ok(y)) = (fast::run(&nx, &slots), fast::run(&ny, &slots)) {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    };
    for arc in &view.fit_curves {
        bound_arc(arc, env);
    }
    for family in &view.fit_families {
        let mut local = env.clone();
        let mut count = 0;
        stroke::for_each(&family.vars, &mut local, &mut count, &mut |env| {
            for (name, e) in &family.lets {
                match eval::real(e, env) {
                    Ok(value) => env.set(name, value),
                    Err(e) if e.absent => return Ok(()),
                    Err(e) => return Err(e),
                }
            }
            bound_arc(&family.arc, env);
            Ok(())
        })?;
    }
    // With nothing to fit, the declared window stands.
    if x0 > x1 {
        return Ok(equal_scales(view, aspect));
    }
    let wide = (x1 - x0) * (1.0 + 2.0 * view.pad);
    let tall = (y1 - y0) * (1.0 + 2.0 * view.pad);
    let (vw, vh) = if tall / wide.max(1e-12) > aspect {
        (tall / aspect, tall)
    } else {
        (wide, wide * aspect)
    };
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    Ok(Viewport {
        x: [cx - vw / 2.0, cx + vw / 2.0],
        y: [cy - vh / 2.0, cy + vh / 2.0],
        ..view.clone()
    })
}

/// The handle whose mark is nearest a device pixel, within `reach` device pixels. Where none
/// is, the view's own handle takes the press, if the figure has one: a drag anywhere turns it.
pub fn handle_at(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
    px: f64,
    py: f64,
    reach: f64,
) -> Result<Option<usize>, Error> {
    let view = view_for(figure, inputs, width, height)?;
    let env = eval::frame_env(figure, &*seen(figure, inputs, width, height)?)?;
    let mut best = None;
    let mut nearest = reach;
    for (i, handle) in figure.scene.handles.iter().enumerate() {
        if handle.view {
            continue;
        }
        // A handle whose mark doesn't exist can't be grabbed.
        let (x, y) = match pair(&handle.at, &env) {
            Ok(p) => p,
            Err(e) if e.absent => continue,
            Err(e) => return Err(e),
        };
        let (dx, dy) = device(x, y, &view, width, height);
        let d = (dx - px).hypot(dy - py);
        if d <= nearest {
            nearest = d;
            best = Some(i);
        }
    }
    Ok(best.or_else(|| figure.scene.handles.iter().position(|handle| handle.view)))
}

/// Where each handle's mark is, in device pixels, for a page to put something a reader can focus
/// there. A handle whose mark doesn't exist this frame has no place. The view's own handle is
/// the whole panel, and its place is the middle of it.
pub fn handle_places(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
) -> Result<Vec<Option<(f64, f64)>>, Error> {
    if figure.scene.handles.is_empty() {
        return Ok(Vec::new());
    }
    let view = view_for(figure, inputs, width, height)?;
    let env = eval::frame_env(figure, &*seen(figure, inputs, width, height)?)?;
    figure
        .scene
        .handles
        .iter()
        .map(|handle| {
            if handle.view {
                return Ok(Some((width as f64 / 2.0, height as f64 / 2.0)));
            }
            match pair(&handle.at, &env) {
                Ok((x, y)) => Ok(Some(device(x, y, &view, width, height))),
                Err(e) if e.absent => Ok(None),
                Err(e) => Err(e),
            }
        })
        .collect()
}

/// What a key sets a handle's params to: its inverses at where the mark is, moved by this many
/// device pixels, as a drag from the mark's own place would. `None` for a handle whose mark
/// doesn't exist this frame.
///
/// A param with steps might not reach its next value in one move, and a key that did nothing
/// would leave a reader stuck. So the move is doubled until it's one the key can make, or until
/// it has gone as far as the canvas is wide, where the direction has no next value.
///
/// A handle that sets one param moves its mark along one path, so any move with some of the
/// key's direction in it will do, or a stepped param reaching its next value. A handle that sets
/// two can go any way on the screen, and its move has to be nearer the key's direction than any
/// other arrow's, within 45° of it, whatever its steps: otherwise a lattice whose second vector
/// leans far over would take Up for mostly Left. If no move that far is, the key does nothing,
/// and the result is empty.
pub fn nudge_value(
    figure: &Figure,
    inputs: &Inputs,
    handle: usize,
    width: u32,
    height: u32,
    dx: f64,
    dy: f64,
) -> Result<Option<Vec<(String, f64)>>, Error> {
    if figure.scene.handles[handle].view {
        return turn_nudge(figure, inputs, handle, width, height, dx, dy).map(Some);
    }
    let Some(place) = handle_places(figure, inputs, width, height)?
        .get(handle)
        .copied()
        .flatten()
    else {
        return Ok(None);
    };
    let env = eval::frame_env(figure, inputs)?;
    let params: Vec<&str> = figure.scene.handles[handle].params().collect();
    let now: Vec<Option<f64>> = params.iter().map(|param| env.get(param)).collect();
    let steps: Vec<bool> = params
        .iter()
        .map(|name| {
            figure
                .scene
                .params
                .iter()
                .any(|p| p.id == *name && p.step.is_some())
        })
        .collect();
    let stepped = steps.iter().any(|s| *s);
    let far = width.max(height) as f64;
    let mut reach = 1.0;
    loop {
        let values = drag_value(
            figure,
            inputs,
            handle,
            width,
            height,
            place.0 + dx * reach,
            place.1 + dy * reach,
        )?;
        let stepped_changed = values
            .iter()
            .zip(&now)
            .zip(&steps)
            .filter(|(_, stepped)| **stepped)
            .any(|(((_, value), now), _)| now.is_none_or(|now| (value - now).abs() > 1e-9));
        // How far the mark would move, and how far of that is the way the key points.
        let moved = || -> Result<Option<(f64, f64)>, Error> {
            let mut moved = inputs.clone();
            moved
                .params
                .retain(|(id, _)| !params.contains(&id.as_str()));
            moved.params.extend(values.iter().cloned());
            Ok(
                handle_places(figure, &moved, width, height)?[handle].map(|(x, y)| {
                    let (mx, my) = (x - place.0, y - place.1);
                    (mx.hypot(my), (mx * dx + my * dy) / dx.hypot(dy))
                }),
            )
        };
        let toward = || Ok::<_, Error>(moved()?.is_some_and(|(_, along)| along > 1e-6));
        let within = || {
            Ok::<_, Error>(moved()?.is_some_and(|(length, along)| {
                along > 1e-6 && along > length * std::f64::consts::FRAC_1_SQRT_2
            }))
        };
        reach *= 2.0;
        let done = if params.len() > 1 {
            within()?
        } else {
            // With no steps, the first move is the move.
            !stepped || stepped_changed || toward()?
        };
        if done {
            return Ok(Some(values));
        }
        if dx.hypot(dy) * reach > far {
            return Ok(Some(if params.len() > 1 { Vec::new() } else { values }));
        }
    }
}

/// What a drag sets a handle's params to: each one's explicit inverse at the pointer, kept
/// within that param's range, which is what constrains the drag. Every inverse reads the
/// pointer and the params as they were before the drag, so a handle that sets two sets them
/// together, and each stops at its own range while the other goes on. The values are then
/// settled as a frame settles them, in dependency order, so a range that follows the other
/// param is the one it has after the drag, and what's held is what's drawn.
pub fn drag_value(
    figure: &Figure,
    inputs: &Inputs,
    handle: usize,
    width: u32,
    height: u32,
    px: f64,
    py: f64,
) -> Result<Vec<(String, f64)>, Error> {
    let handle = &figure.scene.handles[handle];
    let mut env = eval::frame_env(figure, inputs)?;
    let view = view_for(figure, inputs, width, height)?;
    env.set(
        "pointer.x",
        view.x[0] + px / width as f64 * (view.x[1] - view.x[0]),
    );
    env.set(
        "pointer.y",
        view.y[1] - py / height as f64 * (view.y[1] - view.y[0]),
    );
    set_through(figure, inputs, &handle.sets, &env)
}

/// How far the view is turned this frame, its yaw and pitch, which is where a drag of it starts
/// from. An angle the viewport doesn't state is 0, and nothing reads it.
pub fn view_turn(figure: &Figure, inputs: &Inputs) -> Result<(f64, f64), Error> {
    let env = eval::frame_env(figure, inputs)?;
    let angle = |id: &str| env.get(id).unwrap_or(0.0);
    Ok((
        angle(crate::compile::VIEW_YAW),
        angle(crate::compile::VIEW_PITCH),
    ))
}

/// What a drag of the view came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    /// The params its handle set, and what to.
    pub values: Vec<(String, f64)>,
    /// Whether the drag asked for more yaw, or more pitch, than a param's range has: an inverse
    /// that reads that angle gave a value past the end of its param's range. A drag starts
    /// again from there, so the pointer coming back turns the view back at once.
    pub stopped: (bool, bool),
}

/// What a drag sets the view's handle's params to, having come this many device pixels since it
/// took hold, when the view was turned `from`. A drag turns the view as if it held it: across by
/// half the panel's shorter side is one radian of yaw, which moves what's that far in front of
/// the axis as far as the pointer went, and down by as much is a radian of pitch. Each inverse
/// reads the turn that asks for, `pointer.yaw` and `pointer.pitch`. It's measured from where the
/// drag took hold, as a mark's handle reads where the pointer is, so a param with steps takes the
/// nearest however slowly the pointer moves, and a view that time turns stays in the hand.
#[allow(clippy::too_many_arguments)]
pub fn turn_value(
    figure: &Figure,
    inputs: &Inputs,
    handle: usize,
    width: u32,
    height: u32,
    from: (f64, f64),
    dx: f64,
    dy: f64,
) -> Result<Turned, Error> {
    use crate::compile::{POINTER_PITCH, POINTER_YAW};
    let handle = &figure.scene.handles[handle];
    let mut env = eval::frame_env(figure, inputs)?;
    let radian = width.min(height) as f64 / 2.0;
    env.set(POINTER_YAW, from.0 + dx / radian);
    env.set(POINTER_PITCH, from.1 + dy / radian);
    let mut stopped = (false, false);
    for (name, inverse) in &handle.sets {
        let Some(param) = figure.scene.params.iter().find(|p| p.id == *name) else {
            continue;
        };
        let (Ok(asked), Ok([lo, hi])) = (eval::real(inverse, &env), eval::param_range(param, &env))
        else {
            continue;
        };
        if asked < lo || asked > hi {
            inverse.visit_syms(&mut |s| {
                stopped.0 |= s == POINTER_YAW;
                stopped.1 |= s == POINTER_PITCH;
            });
        }
    }
    Ok(Turned {
        values: set_through(figure, inputs, &handle.sets, &env)?,
        stopped,
    })
}

/// What a key sets the view's handle's params to: a drag of this many device pixels from how the
/// view stands, doubled until a param with steps reaches its next value, or until it has gone as
/// far as the panel is wide, as a key on a mark's handle does.
fn turn_nudge(
    figure: &Figure,
    inputs: &Inputs,
    handle: usize,
    width: u32,
    height: u32,
    dx: f64,
    dy: f64,
) -> Result<Vec<(String, f64)>, Error> {
    let env = eval::frame_env(figure, inputs)?;
    let from = view_turn(figure, inputs)?;
    let far = width.max(height) as f64;
    let mut reach = 1.0;
    loop {
        let (dx, dy) = (dx * reach, dy * reach);
        let values = turn_value(figure, inputs, handle, width, height, from, dx, dy)?.values;
        let changed = values
            .iter()
            .any(|(name, value)| env.get(name).is_none_or(|now| (value - now).abs() > 1e-9));
        reach *= 2.0;
        if changed || dx.hypot(dy) * 2.0 > far {
            return Ok(values);
        }
    }
}

/// Sets a handle's params through its inverses, in an environment that holds what they read of
/// the pointer, and settles them as a frame does.
fn set_through(
    figure: &Figure,
    inputs: &Inputs,
    sets: &[(String, Expr)],
    env: &Env,
) -> Result<Vec<(String, f64)>, Error> {
    let raw = sets
        .iter()
        .map(|(name, inverse)| {
            let value = match eval::real(inverse, env) {
                // A value that isn't a number, as a step that divides by nothing gives, is no
                // value to hold a param at.
                Ok(value) if !value.is_finite() => match env.get(name) {
                    Some(value) => value,
                    None => value,
                },
                Ok(value) => value,
                // The pointer is somewhere this inverse has no answer, or an action's next value
                // doesn't exist from here, so its param stays put.
                Err(e) if e.absent => match env.get(name) {
                    Some(value) => value,
                    None => return Err(e),
                },
                Err(e) => return Err(e),
            };
            Ok((name.clone(), value))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    // Held at those values, the frame keeps each in its range as it stands, in order.
    let mut held = inputs.clone();
    held.params
        .retain(|(id, _)| !raw.iter().any(|(name, _)| name == id));
    held.params.extend(raw.iter().cloned());
    let settled = eval::frame_env(figure, &held)?;
    Ok(raw
        .into_iter()
        .map(|(name, value)| {
            let value = settled.get(&name).unwrap_or(value);
            (name, value)
        })
        .collect())
}

/// What pressing an action sets: each of its params and its next value, every one worked out from
/// the figure as it stands, so none reads another's new value. Each is then kept to its param's
/// range and steps, as a handle's is.
pub fn act(figure: &Figure, inputs: &Inputs, action: usize) -> Result<Vec<(String, f64)>, Error> {
    let env = eval::frame_env(figure, inputs)?;
    set_through(figure, inputs, &figure.scene.actions[action].sets, &env)
}

/// A readout: a label with no place, said beside the figure as text and not drawn in it. What it
/// says is worked out as a label's is, and laid out at one em, so a page sets it at the size of
/// the text around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Readout {
    pub id: String,
    /// What it says, with `$` around its mathematics, as a label's text. A dash when it doesn't
    /// exist this frame.
    pub text: String,
    pub font: Font,
    /// Its text laid out at one em, if it has mathematics in it, from the middle of its line.
    pub laid: Option<formula::Laid>,
    /// How wide it is, in ems.
    pub width: f64,
}

impl Readout {
    /// Its text as it's said, with its mathematics in words, for a screen reader: `z squared = 1`.
    pub fn words(&self) -> String {
        formula::spoken(&self.text)
    }

    /// How tall its line is, in ems: a line of text, or what's laid out, from the middle.
    pub fn height(&self) -> f64 {
        let half = match &self.laid {
            Some(laid) => TEXT_HALF_HEIGHT.max(laid.above).max(laid.below),
            None => TEXT_HALF_HEIGHT,
        };
        (2.0 * half).max(READOUT_LINE)
    }
}

/// How tall a readout's line is at least, in ems.
pub const READOUT_LINE: f64 = 1.4;

/// Text as it reads, without the marks around its mathematics.
pub fn words(text: &str) -> String {
    match formula::has_math(text) {
        true => text
            .replace("$$", "\u{0}")
            .replace('$', "")
            .replace('\u{0}', "$"),
        false => text.to_string(),
    }
}

/// Whether a mark is a readout: a label with no place.
pub fn is_readout(mark: &crate::ir::Mark) -> bool {
    matches!(mark.form, Form::Label { at: None, .. })
}

/// What a figure's readouts say at this moment, in the order they're written. A readout says what
/// a label would, and with no `text` in its style, its name and value, `k = 0.62` or `q − 1 = 2`
/// for `"{q - 1}"`, or its own words with its value: beside the figure, nothing else says which
/// value it is. One that doesn't exist this frame says `—`.
///
/// `padded` writes every number to its `digits`, a whole one too, as the most room it can take:
/// what a page's box for it is sized from.
pub fn readouts(
    figure: &Figure,
    inputs: &Inputs,
    widths: &dyn terms::TextWidths,
    padded: bool,
) -> Result<Vec<Readout>, Error> {
    let scene = &figure.scene;
    if !scene.marks.iter().any(is_readout) {
        return Ok(Vec::new());
    }
    let mut env = eval::frame_env(figure, inputs)?;
    // A length in a readout's style has no frame to be measured in, and changes nothing it says.
    set_units(&mut env, 1.0, 1.0, 1.0);
    // A figure that reads the view that's shown has no view here to read: its width is absent,
    // as everything laid out from it is, and a readout of it says so.
    if !reads_view(figure) {
        env.set(VIEW_WIDTH, scene.viewport.x[1] - scene.viewport.x[0]);
    }
    let mut out = Vec::new();
    for ((mark, style), conditional) in scene
        .marks
        .iter()
        .zip(&figure.styles.marks)
        .zip(&figure.conditional)
    {
        let Form::Label {
            text,
            values,
            subject,
            at: None,
            ..
        } = &mark.form
        else {
            continue;
        };
        let present = !conditional || presence::present(mark, style, &env)?;
        let said = match present {
            true => {
                let mut style = style.clone();
                // A value with no words of its own is said by its name, which for `"{q - 1}"` is
                // what's between the braces.
                let only_a_value = subject.is_some() && (text.is_empty() || text == "{}");
                style.text.get_or_insert_with(|| match only_a_value {
                    true => vec![TextPart::Name, TextPart::Value],
                    false => vec![TextPart::Caption, TextPart::Value],
                });
                label_text(text, values, subject.as_ref(), &style, &env, padded)?
            }
            false => "—".to_string(),
        };
        out.push(Readout {
            id: mark.id.clone(),
            laid: formula::lay(&said, 1.0, style.font, widths),
            width: formula::width(&said, 1.0, style.font, widths),
            text: said,
            font: style.font,
        });
    }
    Ok(out)
}

/// What a label says: its caption, or what its style's `text` makes of the value it's about,
/// as `expr = value`. A label with no words of its own shows its value. Parts that come out
/// the same aren't said twice, so a param's `name = expr = value` is `q = 3`.
///
/// A value's name, its expression and the value are mathematics, so they're marked as it and
/// laid out as a label's own `$…$` is, whatever the label's font. The font is for its words.
fn label_text(
    text: &str,
    values: &[Shown],
    subject: Option<&Subject>,
    style: &MarkStyle,
    env: &Env,
    padded: bool,
) -> Result<String, Error> {
    let digits = Places {
        digits: match &style.digits {
            Some(d) => eval::real(d, env)?.round().clamp(0.0, 10.0) as usize,
            None => 2,
        },
        padded,
    };
    let caption = |subject: Option<&Subject>| -> Result<String, Error> {
        match subject {
            Some(subject) if text.is_empty() => Ok(subject.name.clone()),
            _ => filled(text, values, style, digits, env),
        }
    };
    // With no words of its own, a label says where its point is: its image, which is its value
    // unless a group is drawn through a map.
    let default = [if text.is_empty() {
        TextPart::Image
    } else {
        TextPart::Caption
    }];
    let parts = style.text.as_deref().unwrap_or(&default);
    // An equation with the image holds only through the map, so what's beside it is written
    // through it: `twice(val) = 2`, where `val = 1`.
    let maps = subject
        .and_then(|s| s.image.as_ref())
        .filter(|_| parts.contains(&TextPart::Image))
        .map_or(&[][..], |image| &image.maps[..]);
    let through = |piece: String| {
        maps.iter()
            .fold(piece, |piece, map| format!("{map}({piece})"))
    };
    // Each part, and whether it's mathematics rather than the label's own words.
    let mut said: Vec<(String, bool)> = Vec::new();
    for part in parts {
        let piece = match (part, subject) {
            (TextPart::Caption, Some(subject)) if text.is_empty() => (subject.name.clone(), true),
            (TextPart::Caption, _) => (caption(subject)?, false),
            // A label that isn't about a value just says what it says.
            (_, None) => (caption(None)?, false),
            (TextPart::Name, Some(subject)) => (through(subject.name.replace('-', "−")), true),
            (TextPart::Expr, Some(subject)) => (through(subject.expr.replace('-', "−")), true),
            (TextPart::Value, Some(subject)) => {
                (through(written(&subject.value, style, digits, env)?), true)
            }
            (TextPart::Image, Some(subject)) => {
                let value = subject.image.as_ref().map_or(&subject.value, |i| &i.value);
                (written(value, style, digits, env)?, true)
            }
        };
        if said.last().map(|(last, _)| last) != Some(&piece.0) {
            said.push(piece);
        }
    }
    let mut out = String::new();
    // Whether a span of mathematics is open. An equals sign between two pieces of it is in it.
    let mut open = false;
    for (i, (piece, is_math)) in said.iter().enumerate() {
        let marked = *is_math;
        if open && !marked {
            out.push('$');
        }
        if i > 0 {
            out.push_str(" = ");
        }
        if marked && !open {
            out.push('$');
        }
        out.push_str(piece);
        open = marked;
    }
    if open {
        out.push('$');
    }
    Ok(out)
}

/// How many decimal places a label writes a number to, and whether a whole one is written to them
/// too, as the most room it can take.
#[derive(Clone, Copy, Debug)]
struct Places {
    digits: usize,
    padded: bool,
}

impl Places {
    #[cfg(test)]
    fn of(digits: usize) -> Places {
        Places {
            digits,
            padded: false,
        }
    }
}

/// A value as a label writes it: to `digits` places, and a point in the style's `format`.
fn written(value: &Shown, style: &MarkStyle, digits: Places, env: &Env) -> Result<String, Error> {
    let printed = match value {
        Shown::Number(v) => number(eval::real(v, env)?, digits),
        Shown::Point([x, y]) => {
            let (x, y) = (eval::real(x, env)?, eval::real(y, env)?);
            written_point(x, y, style.format, digits)
        }
    };
    Ok(printed.replace('-', "−"))
}

/// A label's own words, with its values in them.
fn filled(
    text: &str,
    values: &[Shown],
    style: &MarkStyle,
    digits: Places,
    env: &Env,
) -> Result<String, Error> {
    let mut out = String::new();
    let mut pieces = text.split("{}");
    out.push_str(pieces.next().unwrap_or(""));
    for (value, piece) in values.iter().zip(pieces) {
        out.push_str(&written(value, style, digits, env)?);
        out.push_str(piece);
    }
    Ok(out)
}

/// A number to `digits` places, or whole if it's a whole number and not padded.
fn number(v: f64, places: Places) -> String {
    let digits = places.digits;
    let printed = if (v - v.round()).abs() < 1e-9 && !places.padded {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.digits$}")
    };
    // Rounding can leave a sign on nothing.
    if printed
        .trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        printed.trim_start_matches('-').to_string()
    } else {
        printed
    }
}

/// A point as a label writes it, with ASCII minus signs, which the caller turns into `−`.
fn written_point(x: f64, y: f64, format: crate::style::Format, digits: Places) -> String {
    use crate::style::Format;
    // A part that would print as zero is left out of a sum, as `i` rather than `0 + 1i`.
    let zero = |v: f64| {
        number(
            v,
            Places {
                padded: false,
                ..digits
            },
        )
        .chars()
        .all(|c| c == '0' || c == '.' || c == '-')
    };
    let imaginary = |v: f64| match number(v, digits).as_str() {
        "1" => "i".to_string(),
        "-1" => "-i".to_string(),
        n => format!("{n}i"),
    };
    match format {
        Format::Point => format!("({}, {})", number(x, digits), number(y, digits)),
        Format::Complex => match (zero(x), zero(y)) {
            (_, true) => number(x, digits),
            (true, false) => imaginary(y),
            (false, false) => {
                let sign = if y < 0.0 { '-' } else { '+' };
                format!("{} {sign} {}", number(x, digits), imaginary(y.abs()))
            }
        },
        Format::Polar => {
            let r = x.hypot(y);
            if zero(r) {
                return "0".into();
            }
            let modulus = match number(r, digits).as_str() {
                "1" => String::new(),
                n => n.to_string(),
            };
            let angle = y.atan2(x);
            // A fraction of π with a small denominator is written as one: e^(2πi/3).
            let turn = (1..=12).find_map(|q| {
                let p = angle / std::f64::consts::PI * q as f64;
                ((p - p.round()).abs() < 1e-9).then(|| (p.round() as i64, q))
            });
            let exponent = match turn {
                Some((0, _)) => return number(r, digits),
                Some((p, q)) => {
                    let p = match p {
                        1 => String::new(),
                        -1 => "-".into(),
                        p => p.to_string(),
                    };
                    if q == 1 {
                        format!("{p}πi")
                    } else {
                        format!("{p}πi/{q}")
                    }
                }
                None => format!("{}i", number(angle, digits)),
            };
            format!("{modulus}e^({exponent})")
        }
    }
}

/// Computes a frame's CPU side, with labels where they settle. For motion that doesn't
/// jump, a caller then applies a spring: `place::spring`, or a page's own over its clock.
/// `dpr` is device pixels per `px`, and an `em` is the sheet's, as in a video.
pub fn prepare(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
    dpr: f64,
) -> Result<Prepared, Error> {
    let em = figure.scene.viewport.em * dpr;
    prepare_with(figure, inputs, width, height, dpr, em, &terms::Estimate)
}

/// `prepare`, with a renderer's own text widths, for laying out expressions.
/// What a figure's last frame worked out for a mark, and every value that depended on, kept as
/// `eval::Solved` keeps a system's answer. Tracing an implicit curve and working out a
/// collection's circles cost the same every frame whether or not anything they read has changed,
/// and in most figures most of them haven't: a grid stays where it is while a point moves over
/// it. The key is everything the work reads, so keeping it can't change what a frame shows.
#[derive(Debug, Default)]
pub struct Kept {
    traces: Memo<Vec<crate::trace::Polyline>>,
    sides: Memo<Vec<f32>>,
    /// The traced curves the last distance texture was tiled from, at what size, and the texture.
    nearest: Mutex<Option<(Tiled, Vec<f32>)>>,
    /// A frame's values, under the inputs they were worked out from. A frame asks for them more
    /// than once, a host asks again for its labels and its views, and while a view moves nothing
    /// they read changes. The last few, since a view that's held asks without its handle too.
    envs: Mutex<Vec<(Vec<u64>, Env)>>,
    /// The windows a view asks for on each side of the beats behind a moment, for `moved`. Every
    /// frame of a figure that plays asks for the same ones, some for each beat that a move could
    /// have carried on from.
    asked: Mutex<Vec<(Vec<u64>, crate::zoom::Window)>>,
    /// For each collection of curves, the first points sampled on each of its curves, under all
    /// they depend on. A collection can be thousands of curves, as a grid at every scale is, and
    /// which of them a view shows is found from these points, so they're most of its cost.
    firsts: Memo<Firsts>,
    /// Each traced mark's field and gradient, resolved. They're the mark's own expressions, so
    /// only the values they read change from one frame to the next.
    fields: Mutex<HashMap<(usize, usize), fast::Program>>,
    /// Each collection of curves' point, resolved: for one curve, and for a run of them.
    points: Mutex<HashMap<usize, [Option<fast::Program>; 2]>>,
    /// The names a mark's expressions read, for `key`.
    names: Mutex<HashMap<usize, Vec<String>>>,
    /// The names each binding reads, for `reads`.
    reads: std::sync::OnceLock<Vec<Vec<String>>>,
}

/// How many inputs' values are kept.
const ENVS_KEPT: usize = 4;

/// How many beats' sides have their windows kept: both sides of 32 beats' starts and ends.
const ASKED_KEPT: usize = 64;

impl Kept {
    /// A mark's resolved fields, taken out to be used: the one it's traced as, or each of its
    /// branches.
    pub(crate) fn take_fields(&self, mark: usize, count: usize) -> Vec<Option<fast::Program>> {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        (0..count)
            .map(|branch| fields.remove(&(mark, branch)))
            .collect()
    }

    pub(crate) fn keep_fields(&self, mark: usize, programs: Vec<Option<fast::Program>>) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        for (branch, program) in programs.into_iter().enumerate() {
            if let Some(program) = program {
                fields.insert((mark, branch), program);
            }
        }
    }

    /// A collection's resolved points, taken out to be used.
    pub(crate) fn take_points(&self, mark: usize) -> [Option<fast::Program>; 2] {
        let mut points = self.points.lock().unwrap_or_else(|e| e.into_inner());
        points.remove(&mark).unwrap_or([None, None])
    }

    pub(crate) fn keep_points(&self, mark: usize, programs: [Option<fast::Program>; 2]) {
        let mut points = self.points.lock().unwrap_or_else(|e| e.into_inner());
        points.insert(mark, programs);
    }

    /// `kept_key` for a mark's own expressions, which are the same every frame: a field or a
    /// surface's line is thousands of terms that read a few names, so which names is found once.
    pub(crate) fn key<'a>(
        &self,
        mark: usize,
        exprs: impl IntoIterator<Item = &'a Expr>,
        env: &Env,
        also: &[f64],
    ) -> Vec<u64> {
        let mut key: Vec<u64> = also.iter().map(|v| v.to_bits()).collect();
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        let names = names.entry(mark).or_insert_with(|| {
            let mut found = Vec::new();
            for e in exprs {
                e.visit_syms(&mut |name| {
                    if !found.iter().any(|known| known == name) {
                        found.push(name.to_string());
                    }
                });
            }
            found
        });
        key.extend(
            names
                .iter()
                .map(|name| env.get(name).map_or(u64::MAX, f64::to_bits)),
        );
        key
    }

    /// A mark's traced lines under `key`, or `work`'s, which are then kept: a curve that's only
    /// stroked, which is traced where its stroke is built.
    pub(crate) fn trace(
        &self,
        mark: usize,
        key: Vec<u64>,
        work: impl FnOnce() -> Result<Vec<crate::trace::Polyline>, Error>,
    ) -> Result<Vec<crate::trace::Polyline>, Error> {
        kept(&self.traces, mark, key, work)
    }

    /// `key`, and with it the same key without the values of the names in `but`, where the
    /// expressions read one of them: what's worked out before those names are read is the same
    /// while that second key is.
    pub(crate) fn key_but<'a>(
        &self,
        mark: usize,
        exprs: impl IntoIterator<Item = &'a Expr>,
        env: &Env,
        but: &[&str],
    ) -> (Vec<u64>, Option<Vec<u64>>) {
        let key = self.key(mark, exprs, env, &[]);
        let names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        let names = &names[&mark];
        let left = |name: &String| but.contains(&name.as_str());
        let before = names.iter().any(left).then(|| {
            let kept = names.iter().zip(&key).filter(|(name, _)| !left(name));
            kept.map(|(_, value)| *value).collect()
        });
        (key, before)
    }

    /// What's kept for a mark's curves, taken out to be added to: all of it under `key`, and
    /// under `before` alone what each point was worked out from, with the points still to find.
    pub(crate) fn take_firsts(&self, mark: usize, key: &[u64], before: Option<&[u64]>) -> Firsts {
        let mut firsts = self.firsts.lock().unwrap_or_else(|e| e.into_inner());
        let mut kept = match firsts.remove(&mark) {
            Some((known, kept)) if known == key => return kept,
            Some((_, kept)) if before.is_some_and(|key| kept.key == key) => kept,
            _ => Firsts::default(),
        };
        kept.points.clear();
        if let Some(key) = before {
            kept.key = key.to_vec();
        } else {
            kept.before.clear();
        }
        kept
    }

    /// Keeps a mark's curves' points for the next frame.
    pub(crate) fn keep_firsts(&self, mark: usize, key: Vec<u64>, kept: Firsts) {
        let mut firsts = self.firsts.lock().unwrap_or_else(|e| e.into_inner());
        firsts.insert(mark, (key, kept));
    }

    /// The window kept under `key`, or `work`'s, which is then kept.
    fn asked(
        &self,
        key: Vec<u64>,
        work: impl FnOnce() -> Result<crate::zoom::Window, Error>,
    ) -> Result<crate::zoom::Window, Error> {
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, window)) = asked.iter().find(|(known, _)| *known == key) {
            return Ok(*window);
        }
        let window = work()?;
        if asked.len() == ASKED_KEPT {
            asked.remove(0);
        }
        asked.push((key, window));
        Ok(window)
    }

    /// The values kept under `key`, or `work`'s, which are then kept. `work` is given the values
    /// kept last for the same inputs with other values or at another time, if any were, and what
    /// differs: whether the time does, and which of the inputs, as their places in the key. Most
    /// of a frame's values read none of those, and are what they were.
    pub(crate) fn env(
        &self,
        key: Vec<u64>,
        work: impl FnOnce(Option<(&Env, bool, Vec<u64>)>) -> Result<Env, Error>,
    ) -> Result<Env, Error> {
        let mut envs = self.envs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, env)) = envs.iter().find(|(known, _)| *known == key) {
            return Ok(env.clone());
        }
        // A key is the time, and then each input's binding and its value.
        let alike = |known: &[u64]| {
            known.len() == key.len()
                && known[1..]
                    .chunks(2)
                    .zip(key[1..].chunks(2))
                    .all(|(a, b)| a[0] == b[0])
        };
        let nearest = |same: bool| {
            let alike = |known: &[u64]| alike(known) && (!same || known[0] == key[0]);
            envs.iter().rev().find(|(known, _)| alike(known))
        };
        let near = nearest(true).or_else(|| nearest(false));
        let near = near.map(|(known, env)| {
            let pairs = known[1..].chunks(2).zip(key[1..].chunks(2));
            let moved = pairs.filter(|(a, b)| a[1] != b[1]).map(|(a, _)| a[0]);
            (env, known[0] != key[0], moved.collect())
        });
        let env = work(near)?;
        if envs.len() == ENVS_KEPT {
            // The oldest that this one can stand in for goes first: a view on its way gives a
            // frame new inputs every time, and they shouldn't push out what stays the same.
            let stale = envs.iter().position(|(known, _)| alike(known));
            envs.remove(stale.unwrap_or(0));
        }
        envs.push((key, env.clone()));
        Ok(env)
    }

    /// The names each of a scene's bindings reads, found once.
    pub(crate) fn reads(&self, scene: &Scene) -> &[Vec<String>] {
        self.reads.get_or_init(|| {
            let names = |binding: &crate::ir::Binding| {
                let mut found = Vec::new();
                binding.expr.visit_syms(&mut |name| {
                    if !found.iter().any(|known| known == name) {
                        found.push(name.to_string());
                    }
                });
                found
            };
            scene.bindings.iter().map(names).collect()
        })
    }
}

/// The first points sampled on each curve of a collection, and for a collection of curves in
/// space, what each point was worked out from before the view's turn was read. Turning the view
/// moves every point and none of those numbers: a surface's lines are where they were, and only
/// the last few steps of each point are worked out again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Firsts {
    /// `stroke::FIRSTS` points a curve, as drawn.
    pub points: Vec<[f64; 2]>,
    /// For each of those points a row of `row` numbers: whether the rest are there, and then
    /// what `fast::Tape::early` kept of the point.
    pub before: Vec<f64>,
    pub row: usize,
    /// The layout of the tape the rows are for, as `fast::Tape::shape` has it.
    pub shape: u64,
    /// What `before` was worked out under: everything the collection reads but the view's turn.
    key: Vec<u64>,
}

/// What `nearest::texture` reads: each measured mark's segments, and the frame's size.
type Tiled = (Vec<Vec<[f32; 4]>>, u32, u32);

/// For each mark, the key its answer was worked out under, and the answer.
type Memo<T> = Mutex<HashMap<usize, (Vec<u64>, T)>>;

/// The values these expressions read, and `also`, as a key: the same key means the same answer.
pub(crate) fn kept_key<'a>(
    exprs: impl IntoIterator<Item = &'a Expr>,
    env: &Env,
    also: &[f64],
) -> Vec<u64> {
    let mut key: Vec<u64> = also.iter().map(|v| v.to_bits()).collect();
    for e in exprs {
        e.visit_syms(&mut |name| key.push(env.get(name).map_or(u64::MAX, f64::to_bits)));
    }
    key
}

/// The answer kept under `key` for this mark, or `work`'s, which is then kept.
fn kept<T: Clone>(
    memo: &Memo<T>,
    mark: usize,
    key: Vec<u64>,
    work: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    let mut entries = memo.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((known, answer)) = entries.get(&mark)
        && *known == key
    {
        return Ok(answer.clone());
    }
    let answer = work()?;
    entries.insert(mark, (key, answer.clone()));
    Ok(answer)
}

/// Each region's vertices in device pixels, with chords that stray up to `flatness` from its
/// arcs. A region that isn't shown has none, and one whose boundary has a gap stops being shown.
fn region_vertices(
    scene: &Scene,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    flatness: f64,
    shown: &mut [bool],
) -> Result<Vec<Vec<[f64; 2]>>, Error> {
    let mut regions = Vec::new();
    for (i, mark) in scene.marks.iter().enumerate() {
        if let Form::Region(parts) = &mark.form {
            let mut vertices = Vec::new();
            if shown[i] {
                for part in parts {
                    match part {
                        Part::Point(p) => {
                            let (x, y) = pair(p, env)?;
                            let (dx, dy) = device(x, y, view, width, height);
                            vertices.push([dx, dy]);
                        }
                        Part::Arc(arc) => {
                            let sampled =
                                stroke::sample_arc_within(arc, env, view, width, height, flatness)?;
                            // A boundary with a gap in it doesn't enclose anything.
                            shown[i] &= sampled.complete;
                            for p in sampled.pieces.into_iter().flatten() {
                                let (dx, dy) = device(p[0], p[1], view, width, height);
                                vertices.push([dx, dy]);
                            }
                        }
                    }
                }
            }
            if !shown[i] {
                vertices.clear();
            }
            regions.push(vertices);
        }
    }
    Ok(regions)
}

pub fn prepare_with(
    figure: &Figure,
    inputs: &Inputs,
    width: u32,
    height: u32,
    dpr: f64,
    em: f64,
    widths: &dyn terms::TextWidths,
) -> Result<Prepared, Error> {
    let scene = &figure.scene;
    let view_now = view_for(figure, inputs, width, height)?;
    let view = &view_now;
    // What's laid out from the view that's shown is worked out with it.
    let seen_now = shown_view(figure, inputs, height as f64 / width as f64)?;
    let seen = with_seen(inputs, seen_now);
    let inputs = &*seen;
    let mut env = eval::frame_env(figure, inputs)?;
    // The view keeps one scale for both axes.
    let pixel = (view.x[1] - view.x[0]) / width as f64;
    set_units(&mut env, pixel, dpr, em);

    // `show` can ask about the view, and nothing else can.
    let mut seen = env.clone();
    seen.set(VIEW_WIDTH, view.x[1] - view.x[0]);
    let mut shown = Vec::with_capacity(scene.marks.len());
    for ((mark, style), conditional) in scene
        .marks
        .iter()
        .zip(&figure.styles.marks)
        .zip(&figure.conditional)
    {
        shown.push(!conditional || presence::present(mark, style, &seen)?);
    }

    let mut values = scene
        .bindings
        .iter()
        .map(|b| env.get(&b.id).unwrap_or(0.0) as f32)
        .collect::<Vec<_>>();

    // A region's outline is drawn from its own lines, so these vertices are only what it fills
    // and measures. When there are too many to fit, they're sampled coarser, a step at a time,
    // since a fill's edge a fraction of a pixel off beats a figure that isn't drawn.
    let mut flatness = stroke::FLATNESS_PX;
    // Each dot's center, in device pixels, worked out here: a shader's numbers hold seven digits,
    // which a narrow view far from the origin runs out of. They share the regions' array.
    let dots: Vec<[f32; 2]> = scene
        .marks
        .iter()
        .zip(&shown)
        .filter_map(|(mark, shown)| match &mark.form {
            Form::Dot(at) if *shown => Some(
                eval::real(&at[0], &env)
                    .and_then(|x| Ok((x, eval::real(&at[1], &env)?)))
                    .map(|(x, y)| {
                        let (x, y) = device(x, y, view, width, height);
                        [x as f32, y as f32]
                    }),
            ),
            Form::Dot(_) => Some(Ok([0.0; 2])),
            _ => None,
        })
        .collect::<Result<_, Error>>()?;
    let room = GEOMETRY_VEC4S.saturating_sub(dots.len());
    let regions = loop {
        let mut sampled_shown = shown.clone();
        let regions = region_vertices(
            scene,
            &env,
            view,
            width,
            height,
            flatness,
            &mut sampled_shown,
        )?;
        let total: usize = regions.iter().map(Vec::len).sum::<usize>() + regions.len();
        if total <= room || flatness >= MAX_REGION_FLATNESS_PX {
            shown = sampled_shown;
            break regions;
        }
        flatness *= 4.0;
    };
    // After the regions, which only find out they have a gap by sampling.
    values.extend(
        figure
            .presence_slots()
            .map(|(mark, _)| f32::from(u8::from(shown[mark]))),
    );
    // Every pixel adds up every circle, so this grows with both.
    let sided = figure.sided();
    let mut sides = vec![0.0; side_rows(&sided) * SIDE_TEXTURE_WIDTH * 4];
    if sided.is_empty() {
        sides.clear();
    }
    for group in &sided {
        let mark = &scene.marks[group.mark];
        let found = match &mark.form {
            Form::Many { vars, lets, shape } => {
                let ranges = vars.iter().flat_map(|(_, range)| range);
                let exprs = ranges
                    .chain(lets.iter().map(|(_, e)| e))
                    .chain(stroke::shape_exprs(shape));
                // What a style reads per instance can be something of the frame's, too.
                let read: Vec<f64> = group
                    .names
                    .iter()
                    .map(|name| env.get(name).unwrap_or(f64::NAN))
                    .collect();
                kept(
                    &figure.kept.sides,
                    group.mark,
                    kept_key(exprs, &env, &read),
                    || stroke::sided_instances(mark, group, &env),
                )?
            }
            _ => stroke::sided_instances(mark, group, &env)?,
        };
        let count = found.len() / (group.stride * 4);
        if count > MAX_SIDED_CIRCLES {
            return Err(Error::new(format!(
                "`{}` has {count} circles with sides, and the limit is {MAX_SIDED_CIRCLES}",
                mark.id
            )));
        }
        sides[group.base * 4..][..found.len()].copy_from_slice(&found);
        values.push(count as f32);
    }
    if values.len() > VALUE_VEC4S * 4 {
        return Err(Error::new(format!(
            "too many bindings and vanishing marks: {}, and the limit is {} for now",
            values.len(),
            VALUE_VEC4S * 4
        )));
    }

    let total: usize = regions.iter().map(Vec::len).sum::<usize>() + regions.len();
    if total > room {
        return Err(Error::new(format!(
            "regions need {total} vertices, and the limit is {room} for now, with {} dots",
            dots.len()
        )));
    }
    let mut geometry = vec![0.0f32; GEOMETRY_VEC4S * 4];
    // Dots from the end, the first last: see `dot_slot`.
    for (k, [x, y]) in dots.iter().enumerate() {
        geometry[dot_slot(k) * 4] = *x;
        geometry[dot_slot(k) * 4 + 1] = *y;
    }
    let mut start = regions.len();
    for (k, vertices) in regions.iter().enumerate() {
        geometry[k * 4] = start as f32;
        geometry[k * 4 + 1] = vertices.len() as f32;
        for (i, v) in vertices.iter().enumerate() {
            geometry[(start + i) * 4] = v[0] as f32;
            geometry[(start + i) * 4 + 1] = v[1] as f32;
        }
        start += vertices.len();
    }

    // A curve whose distance is measured is traced once, for that and for its stroke.
    let mut curves = vec![None; scene.marks.len()];
    let mut traced = Vec::new();
    for (i, (mark, style)) in scene.marks.iter().zip(&figure.styles.marks).enumerate() {
        if !nearest::measures(mark, style) {
            continue;
        }
        let mut segments = Vec::new();
        if shown[i] {
            // Its stroke shares the trace, so it reaches as far as the stroke needs.
            let reach = if style.stroke_is_line(&mark.form) {
                stroke::half_width(style, &env, dpr)?
            } else {
                0.0
            };
            let trace = || {
                let kept = Some((&*figure.kept, i));
                stroke::lines_kept(&mark.form, &env, view, width, height, true, reach, kept)
            };
            let frame = [
                view.x[0],
                view.x[1],
                view.y[0],
                view.y[1],
                f64::from(width),
                f64::from(height),
                reach,
            ];
            let lines = match &mark.form {
                Form::Field { field, grad, .. } => {
                    let exprs = [field, &grad[0], &grad[1]];
                    kept(&figure.kept.traces, i, kept_key(exprs, &env, &frame), trace)?
                }
                Form::Parametric(arc) => {
                    let exprs = arc.point.iter().chain(&arc.range).chain(&arc.depth);
                    kept(&figure.kept.traces, i, kept_key(exprs, &env, &frame), trace)?
                }
                _ => trace()?,
            };
            for line in &lines {
                for pair in line.points.windows(2) {
                    let (ax, ay) = device(pair[0][0], pair[0][1], view, width, height);
                    let (bx, by) = device(pair[1][0], pair[1][1], view, width, height);
                    let segment = [ax as f32, ay as f32, bx as f32, by as f32];
                    if segment.iter().all(|v| v.is_finite()) {
                        segments.push(segment);
                    }
                }
            }
            curves[i] = Some(lines);
        }
        traced.push(segments);
    }
    let stroke::Built {
        strokes,
        inks,
        colors,
    } = stroke::build(figure, &env, view, width, height, dpr, &shown, &curves)?;
    if colors.len() / 4 > INK_TEXTURE_WIDTH * INK_TEXTURE_ROWS {
        return Err(Error::new(format!(
            "lines of their own color number {}, and the limit is {} for now",
            colors.len() / 4,
            INK_TEXTURE_WIDTH * INK_TEXTURE_ROWS
        )));
    }
    let nearest = {
        let mut last = figure
            .kept
            .nearest
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match &*last {
            Some(((from, w, h), texture)) if *from == traced && (*w, *h) == (width, height) => {
                texture.clone()
            }
            _ => {
                let texture = nearest::texture(&traced, width, height);
                *last = Some(((traced.clone(), width, height), texture.clone()));
                texture
            }
        }
    };
    if nearest.len() > nearest::TEXTURE_WIDTH * nearest::TEXTURE_ROWS * 4 {
        return Err(Error::new(format!(
            "measuring distances to curves needs {} texels, and the limit is {} for now",
            nearest.len() / 4,
            nearest::TEXTURE_WIDTH * nearest::TEXTURE_ROWS
        )));
    }
    let paper = match &figure.styles.paper {
        Some(paper) => eval::color(paper, &env)?,
        None => [1.0; 3],
    };
    let ground = eval::toned(paper, &figure.styles.tone, &env)?;
    let edge = Edge::of(&figure.styles.panels, &env)?;

    let mut labels = Vec::new();
    for (i, (mark, style)) in scene.marks.iter().zip(&figure.styles.marks).enumerate() {
        // A readout has no place: it's said beside the figure (`readouts`).
        let Form::Label {
            text,
            values,
            subject,
            at: Some(at),
            offset,
            away,
        } = &mark.form
        else {
            continue;
        };
        // Text with `fill: none` has no paint.
        if !shown[i] || style.no_fill {
            continue;
        }
        let (x, y) = pair(at, &env)?;
        let (dx, dy) = device(x, y, view, width, height);
        let gap = length_or_em(
            &style.distance,
            match style.place {
                Place::Sides => DEFAULT_SIDE_GAP,
                _ => DEFAULT_LABEL_DISTANCE,
            },
            &env,
        )?;
        let (ox, oy) = match away {
            // An offset is in design pixels.
            None => {
                let (ox, oy) = pair(offset, &env)?;
                (ox * dpr, oy * dpr)
            }
            // The document says which way, in its own coordinates, and the style how far.
            Some(direction) => {
                let (ax, ay) = pair(direction, &env)?;
                let (sx, sy) = device(x + ax, y + ay, view, width, height);
                let (along_x, along_y) = (sx - dx, sy - dy);
                let length = along_x.hypot(along_y);
                let distance = gap;
                if length > 0.0 {
                    (along_x / length * distance, along_y / length * distance)
                } else {
                    (0.0, 0.0)
                }
            }
        };
        let toward = match ox.hypot(oy) {
            0.0 => UP_RIGHT,
            length => [ox / length, oy / length],
        };
        let text = label_text(text, values, subject.as_ref(), style, &env, false)?;
        let size = length_or_em(&style.size, DEFAULT_LABEL_SIZE, &env)?;
        labels.push(Label {
            id: mark.id.clone(),
            laid: formula::lay(&text, size, style.font, widths),
            text,
            x: dx + ox,
            y: dy + oy,
            size,
            color: match &style.negative {
                Some(c) => eval::color(c, &env)?,
                None => [0.0; 3],
            },
            halo: length_or(&style.halo, 0.0, &env)?,
            opacity: match &style.opacity {
                Some(o) => eval::real(o, &env)?.clamp(0.0, 1.0),
                None => 1.0,
            },
            font: style.font,
            anchor: [dx, dy],
            place: style.place,
            toward,
            gap,
            leader: match &style.leader {
                Some(w) => Some(Leader {
                    width: length(w, &env)?,
                    gap: length_or(&style.leader_gap, 0.0, &env)?,
                }),
                None => None,
            },
        });
    }

    // Some seconds before, for whether a new term's place is moving. Nothing comes before 0.
    let earlier = |ago: f64| -> Option<Env> {
        let time = inputs.time - ago;
        if time < 0.0 || !ago.is_finite() {
            return None;
        }
        let then = Inputs {
            time,
            params: inputs.params.clone(),
        };
        let mut env = eval::frame_env(figure, &then).ok()?;
        set_units(&mut env, pixel, dpr, em);
        Some(env)
    };
    labels.extend(terms::labels(
        figure,
        &env,
        view,
        width,
        height,
        dpr,
        &shown,
        &mut terms::Before::new(&earlier),
    )?);

    let mut prepared = Prepared {
        sides,
        values,
        shown,
        geometry,
        strokes,
        inks,
        colors,
        traced,
        nearest,
        labels,
        paper,
        ground,
        edge,
        dpr,
        em,
        pixel,
        view: view_now,
        seen: seen_now,
    };
    place::settle(figure, &env, &mut prepared, width, height, widths)?;
    Ok(prepared)
}

#[cfg(test)]
mod tests {

    /// A filled circle's chords, in device pixels: how far each one's middle is inside the circle.
    fn circle_chords(prepared: &Prepared, size: u32, radius_px: f64) -> (usize, f64) {
        let at = |i: usize, k: usize| f64::from(prepared.geometry[i * 4 + k]);
        let (start, count) = (at(0, 0) as usize, at(0, 1) as usize);
        let center = f64::from(size) / 2.0;
        let worst = (start..start + count - 1)
            .map(|i| {
                let mid = [
                    (at(i, 0) + at(i + 1, 0)) / 2.0 - center,
                    (at(i, 1) + at(i + 1, 1)) / 2.0 - center,
                ];
                radius_px - mid[0].hypot(mid[1])
            })
            .fold(0.0, f64::max);
        (count, worst)
    }

    /// Drawn small, a region's fill follows its curve as closely as a stroke does. Drawn large
    /// enough that its vertices don't fit, they're sampled coarser and the figure is still drawn.
    #[test]
    fn regions_too_fine_to_fit_are_sampled_coarser() {
        let doc = "viewport { x: -1.1..1.1, y: -1.1..1.1 }\n\
                   region r = (cos(t), sin(t)) for t in 0..2·π";
        let figure = crate::build(doc, &["style r { fill: black }"]).unwrap();
        let chords = |size: u32| {
            let prepared = prepare(&figure, &Inputs::at(0.0), size, size, 1.0).unwrap();
            circle_chords(&prepared, size, f64::from(size) / 2.2)
        };
        let (count, worst) = chords(400);
        assert!(worst <= stroke::FLATNESS_PX, "{worst}");
        assert_eq!(count, 257);
        // At 4000 pixels, as fine as that is 513 vertices, and with the region's own slot 514.
        let (count, worst) = chords(4000);
        assert_eq!(count, 257);
        assert!(count < GEOMETRY_VEC4S);
        assert!(
            worst > stroke::FLATNESS_PX && worst <= 4.0 * stroke::FLATNESS_PX,
            "{worst}"
        );
    }

    /// Kris's figure: a cube root of unity, as each format writes it.
    #[test]
    fn a_label_writes_a_complex_value_as_its_style_says() {
        let doc = "fn σ(n) = exp(2πi·(n/q))\nlet q = 3\nlet root = σ(2)\n\
                   label n = \"{root}\" at (0, 0)\nlabel half = \"{root/2}\" at (0, 0)\nlabel one = \"{σ(0)}\" at (0, 0)\n\
                   label i = \"{σ(3/4)}\" at (0, 0)";
        let shown = |sheet: &str| -> Vec<String> {
            let figure = crate::build(doc, &[sheet]).unwrap();
            let prepared = prepare(&figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            prepared.labels.iter().map(|l| l.text.clone()).collect()
        };
        assert_eq!(
            shown(""),
            ["(−0.50, −0.87)", "(−0.25, −0.43)", "(1, 0)", "(0, 1)"]
        );
        assert_eq!(
            shown("style label { format: complex }"),
            ["−0.50 − 0.87i", "−0.25 − 0.43i", "1", "i"]
        );
        assert_eq!(
            shown("style label { format: polar }"),
            ["e^(−2πi/3)", "0.50e^(−2πi/3)", "1", "e^(πi/2)"]
        );
        assert_eq!(
            shown("style label { format: complex; digits: 3 }")[0],
            "−0.500 − 0.866i"
        );
    }

    /// The sheet says what a label shows of the value it's about.
    #[test]
    fn a_style_says_what_a_label_shows() {
        let doc = "fn σ(n) = exp(2πi·(n/q))\nparam q = 3 in 1..9\nlet root = σ(2)\n\
                   label root at root\nlabel q = \"arms\" at (0, 0)\nlabel n = \"{q - 1}\" at (0, 0)\n\
                   label m = \"{q} of them\" at (0, 0)";
        let shown = |sheet: &str| -> Vec<String> {
            let sheet = format!("style label {{ format: complex }} {sheet}");
            let figure = crate::build(doc, &[&sheet]).unwrap();
            let prepared = prepare(&figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            prepared.labels.iter().map(|l| l.words()).collect()
        };
        // With no `text`, a label says its own words, or its value if it has none.
        assert_eq!(shown(""), ["−0.50 − 0.87i", "arms", "2", "3 of them"]);
        assert_eq!(
            shown("style label { text: expr = value }"),
            ["σ(2) = −0.50 − 0.87i", "q = 3", "q − 1 = 2", "3 of them"]
        );
        assert_eq!(
            shown("style label { text: name = value; digits: 1 }"),
            ["root = −0.5 − 0.9i", "q = 3", "q − 1 = 2", "3 of them"]
        );
        assert_eq!(
            shown("style label { text: caption }"),
            ["root", "arms", "2", "3 of them"]
        );
        assert_eq!(
            shown(
                "style label { text: caption = value } style root { text: name = expr = value; format: polar }"
            ),
            ["root = σ(2) = e^(−2πi/3)", "arms = 3", "2", "3 of them"]
        );
        let err = crate::build(doc, &["style label { text: nope }"]).unwrap_err();
        assert!(err.message.contains("made of `caption`"), "{err}");
        // A rule that names the value reaches its dot and its label, each taking what's its own.
        let figure = crate::build(
            "let P = (1, 2)\ndot P\nlabel P at P",
            &["style P { radius: 4px; text: name = value; digits: 1; leader: 1px }"],
        )
        .unwrap();
        let prepared = prepare(&figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
        assert_eq!(prepared.labels[0].words(), "P = (1, 2)");
        // With no label beside it, a dot still can't take a label's property.
        let err = crate::build("let P = (1, 2)\ndot P", &["style P { text: name }"]).unwrap_err();
        assert!(err.message.contains("isn't a label"), "{err}");
    }

    /// Kris's report: in a group drawn through a map, `label val at val` was drawn at the image
    /// and said the value. A label on its own point says its image, where it's drawn. What it's
    /// about is still the value as the group wrote it, which `text: value` says, and an equation
    /// with the image is written through the map, so that it holds.
    #[test]
    fn a_label_through_a_map_says_its_image() {
        let doc = "fn twice(w) = 2·w\nfn shift(w) = w + 1\n\
                   group g() {\n  let val = 1\n  let k = 3\n  label val at val\n  \
                   label n = \"{val}\" at val\n  label k at 1\n}\n";
        let shown = |uses: &str, sheet: &str| -> Vec<String> {
            let figure = crate::build(&format!("{doc}{uses}"), &[sheet]).unwrap();
            let prepared = prepare(&figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            prepared.labels.iter().map(|l| l.words()).collect()
        };
        let mapped = "use g() through twice";
        // With no words of its own, a label on its point says its image. One with words says
        // them, its values as written. A label that isn't on the value it's about says that
        // value: the map moves places, and `k` is a count.
        assert_eq!(shown(mapped, ""), ["2", "1", "3"]);
        assert_eq!(
            shown(mapped, "style label { text: image }"),
            ["2", "2", "3"]
        );
        assert_eq!(
            shown(mapped, "style label { text: value }"),
            ["1", "1", "3"]
        );
        assert_eq!(
            shown(mapped, "style label { text: name = image }"),
            ["twice(val) = 2", "twice(val) = 2", "k = 3"]
        );
        assert_eq!(
            shown(mapped, "style label { text: name = value = image }"),
            [
                "twice(val) = twice(1) = 2",
                "twice(val) = twice(1) = 2",
                "k = 3"
            ]
        );
        // Without the image, nothing is written through the map.
        assert_eq!(
            shown(mapped, "style label { text: name = value }"),
            ["val = 1", "val = 1", "k = 3"]
        );
        // Maps compose, the outer one last.
        assert_eq!(
            shown(
                "group outer() { use g() through shift }\nuse outer() through twice",
                "style label { text: name = image }"
            ),
            ["twice(shift(val)) = 4", "twice(shift(val)) = 4", "k = 3"]
        );
        // Drawn as it is, the image is the value, and it's said once.
        assert_eq!(shown("use g()", ""), ["1", "1", "3"]);
        assert_eq!(
            shown("use g()", "style label { text: name = value = image }"),
            ["val = 1", "val = 1", "k = 3"]
        );
        // A copy has its own names, and a text's `{…}` is said as it was written.
        assert_eq!(
            shown(
                "use g() through twice as up",
                "style label { text: name = image }"
            ),
            ["twice(up_val) = 2", "twice(val) = 2", "up_k = 3"]
        );
        // A control's value isn't drawn through anything.
        let err =
            crate::build("param q = 1 in 0..2", &["style q.control { text: image }"]).unwrap_err();
        assert!(err.message.contains("image"), "{err}");
    }

    /// A sheet says how many decimal places a control's value is said to, as it does a label's.
    #[test]
    fn a_controls_digits_are_its_sheets() {
        let doc = "param mu = 0 in -0.06..0.06\nparam n = 1 in 0..5 step 1";
        let digits = |sheet: &str| -> Vec<Option<u8>> {
            let figure = crate::build(doc, &[sheet]).unwrap();
            figure.styles.controls.iter().map(|c| c.digits).collect()
        };
        assert_eq!(digits(""), [None, None]);
        assert_eq!(digits("style mu.control { digits: 5 }"), [Some(5), None]);
        assert_eq!(digits("style control { digits: 0 }"), [Some(0), Some(0)]);
        // A later rule takes it back, as `none` does anywhere.
        assert_eq!(
            digits("style control { digits: 4 }\nstyle n.control { digits: none }"),
            [Some(4), None]
        );
        for wrong in ["2.5", "-1", "16", "mu"] {
            let sheet = format!("style mu.control {{ digits: {wrong} }}");
            let err = crate::build(doc, &[&sheet]).unwrap_err();
            assert!(err.message.contains("decimal places"), "{wrong}: {err}");
        }
    }

    /// A label's `{…}` is read where the label is written: in a group, its parameters and, under
    /// `as`, its own names. It's still said as it was written.
    #[test]
    fn a_label_in_a_group_reads_the_group_s_names() {
        let shown = |doc: &str, sheet: &str| -> Vec<String> {
            let figure = crate::build(doc, &[sheet]).unwrap();
            let prepared = prepare(&figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            prepared.labels.iter().map(|l| l.words()).collect()
        };
        let param = "group g(k) {\n  label n = \"{k + 1}\" at 0\n}\nuse g(2)";
        assert_eq!(shown(param, ""), ["3"]);
        assert_eq!(
            shown(param, "style label { text: expr = value }"),
            ["k + 1 = 3"]
        );
        let copy = "group g() {\n  let val = 1\n  label n = \"{val}\" at val\n}\n\
                    use g() as up\nuse g() as down";
        assert_eq!(shown(copy, ""), ["1", "1"]);
        // So is a panel's text written in a group.
        let doc = "group g(k) {\n  label n at 0\n  text n = \"{k}\"\n}\n\
                   panel a {\n  viewport { x: 0..1, y: 0..1 }\n  use g(5)\n}";
        let composition = crate::compose(doc, &[]).unwrap();
        let figure = &composition.panels[0].figure;
        let prepared = prepare(figure, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
        assert_eq!(prepared.labels[0].words(), "5");
    }

    #[test]
    fn a_number_rounded_to_nothing_has_no_sign() {
        assert_eq!(super::number(-0.001, super::Places::of(2)), "0.00");
        assert_eq!(super::number(-1e-12, super::Places::of(2)), "0");
        assert_eq!(
            super::written_point(
                1e-17,
                -2.0,
                crate::style::Format::Complex,
                super::Places::of(2)
            ),
            "-2i"
        );
    }

    #[test]
    fn a_leader_runs_from_its_gap_to_short_of_its_text() {
        let figure = crate::build(
            "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }\nlabel n = \"P\" at (0, 0) away (1, 0)",
            &["style n { size: 20px; distance: 60px; leader: 1px; leader_gap: 8px; place: fixed }"],
        )
        .unwrap();
        let labels = prepare(&figure, &Inputs::at(0.0), 400, 400, 1.0)
            .unwrap()
            .labels;
        let label = &labels[0];
        assert_eq!(
            label.leader,
            Some(Leader {
                width: 1.0,
                gap: 8.0
            })
        );
        // Along +x from (200, 200): 8 px out, to 60 − 10 (half the text's width) − 5 (a quarter
        // of its size).
        let ends = leader_ends(label, [10.0, 7.0]).unwrap();
        assert_eq!(ends, [[208.0, 200.0], [245.0, 200.0]]);
        // Straight up, the text's height decides where it stops.
        let up = Label {
            x: 200.0,
            y: 140.0,
            ..label.clone()
        };
        assert_eq!(leader_ends(&up, [10.0, 7.0]).unwrap()[1], [200.0, 152.0]);
        // Too close for one, and none asked for.
        let near = Label {
            x: 215.0,
            ..label.clone()
        };
        assert!(leader_ends(&near, [10.0, 7.0]).is_none());
        assert!(
            leader_ends(
                &Label {
                    leader: None,
                    ..label.clone()
                },
                [10.0, 7.0]
            )
            .is_none()
        );
        let err =
            crate::build("segment s = (0, 0), (1, 0)", &["style s { leader: 1px }"]).unwrap_err();
        assert!(err.message.contains("isn't a label"), "{err}");
    }
    use super::*;
    use crate::build;

    fn label_of(doc: &str, sheet: &str, id: &str) -> Label {
        let figure = crate::build(doc, &[sheet]).unwrap();
        let prepared = prepare(&figure, &Inputs::default(), 400, 400, 1.0).unwrap();
        prepared.labels.iter().find(|l| l.id == id).unwrap().clone()
    }

    #[test]
    fn a_labels_mathematics_is_laid_out_and_its_words_arent() {
        let doc = "viewport { x: -2..2, y: -2..2 }
                   let n = 3
                   label plain = \"arg z\" at (0, 0)
                   label power = \"area = $x^{n}/2$\" at (0, 0)
                   label price = \"$$5\" at (0, 0)";
        let plain = label_of(doc, "", "plain");
        assert!(plain.laid.is_none());
        assert_eq!(
            plain.half(&terms::Estimate)[1],
            plain.size * TEXT_HALF_HEIGHT
        );
        // A value goes into a span as it does into words, and is laid out with it.
        let power = label_of(doc, "", "power");
        assert_eq!(power.text, "area = $x^3/2$");
        assert_eq!(power.words(), "area = x^3/2");
        let laid = power.laid.as_ref().expect("laid out");
        assert_eq!(laid.rules.len(), 1);
        assert!(laid.runs.iter().any(|r| r.text == "3"));
        // A fraction is taller than a line, and the label's box says so.
        let [half_width, half_height] = power.half(&terms::Estimate);
        assert_eq!(half_width, laid.width / 2.0);
        assert!(half_height > power.size * TEXT_HALF_HEIGHT);
        // Two dollar signs are one, in words.
        assert_eq!(label_of(doc, "", "price").words(), "$5");
        let open = "label n = \"area = $x^2\" at (0, 0)";
        let err = crate::build(open, &[]).unwrap_err();
        assert!(err.message.contains("no `$` closes"), "{err}");
    }

    /// What Pencil writes about a value is mathematics, set as it whatever the label's font.
    #[test]
    fn a_values_label_is_mathematics_in_any_font() {
        let doc = "viewport { x: -2..2, y: -2..2 }
                   let root = (-0.5, sqrt(3)/2)
                   label root at root
                   label note = \"the root\" at root";
        let sheet = |font: &str| {
            format!("style label {{ font: {font}; text: name = value; format: polar }}")
        };
        let math = label_of(doc, &sheet("math"), "root");
        assert_eq!(math.text, "$root = e^(2πi/3)$");
        assert_eq!(math.words(), "root = e^(2πi/3)");
        // The power is a real superscript: smaller, and above the line.
        let laid = math.laid.as_ref().expect("laid out");
        let (base, power) = (&laid.runs[0], laid.runs.last().unwrap());
        assert!(power.size < base.size && power.y < base.y, "{laid:?}");
        // In sans it's laid out the same: the font is for a label's own words, which aren't.
        let sans = label_of(doc, &sheet("sans"), "root");
        assert_eq!((&sans.text, &sans.laid), (&math.text, &math.laid));
        let note = label_of(doc, &sheet("math"), "note");
        assert_eq!((note.text.as_str(), &note.laid), ("the root", &None));
        // A sans label's own words stay words, set by the renderer, as they are in math.
        let note = label_of(doc, &sheet("sans"), "note");
        assert_eq!((note.text.as_str(), &note.laid), ("the root", &None));
    }

    #[test]
    fn a_label_sits_away_from_its_point_at_the_distance_its_style_sets() {
        let doc = "viewport { x: -2..2, y: -2..2 }
                   label n = \"P\" at (0, 0) away (3, 4)
                   label m = \"Q\" at (0, 0) away (0, 0)";
        let at = |sheet: &str| {
            let figure = crate::build(doc, &[sheet]).unwrap();
            let prepared = prepare(&figure, &Inputs::default(), 400, 400, 1.0).unwrap();
            let n = prepared
                .labels
                .iter()
                .find(|l| l.id == "n")
                .unwrap()
                .clone();
            let m = prepared
                .labels
                .iter()
                .find(|l| l.id == "m")
                .unwrap()
                .clone();
            (
                n.x - n.anchor[0],
                n.y - n.anchor[1],
                m.x - m.anchor[0],
                m.y - m.anchor[1],
            )
        };
        // Up and to the right on the screen, so y goes down. No direction means no move.
        let (x, y, mx, my) = at("style label { distance: 10px; place: fixed }");
        assert!((x - 6.0).abs() < 1e-9 && (y + 8.0).abs() < 1e-9, "{x} {y}");
        assert_eq!((mx, my), (0.0, 0.0));
        let (x, y, ..) = at("style label { distance: 20px; place: fixed }");
        assert!(
            (x - 12.0).abs() < 1e-9 && (y + 16.0).abs() < 1e-9,
            "{x} {y}"
        );
    }

    #[test]
    fn a_label_takes_offset_or_away() {
        let err =
            crate::parse::parse("label n = \"P\" at (0, 0) away (1, 0) offset (2, 3)").unwrap_err();
        assert!(err.message.contains("not both"), "{err}");
    }

    #[test]
    fn labels_resolve_position_offset_and_style() {
        let doc = "viewport { x: 0..4, y: 0..4 }
                   label n = \"P\" at (1, 3) offset (2, -3)";
        let sheet = "style n { fill: white; size: 10px; halo: 2px; opacity: 0.5 }";
        let f = build(doc, &[sheet]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 2.0).unwrap();
        let label = &p.labels[0];
        assert_eq!(label.text, "P");
        assert_eq!((label.x, label.y), (104.0, 94.0));
        assert_eq!((label.size, label.halo, label.opacity), (20.0, 4.0, 0.5));
        assert_eq!(label.color, [1.0; 3]);
    }

    #[test]
    fn a_design_width_scales_sizes_with_the_output() {
        let doc = "viewport { x: 0..4, y: 0..4 } style figure { width: 200px }
                   label n = \"P\" at (2, 2)";
        let f = build(doc, &["style n { size: 10px }"]).unwrap();
        let scale = design_scale(&f, 400).unwrap();
        assert_eq!(scale, 2.0);
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, scale).unwrap();
        assert_eq!(p.labels[0].size, 20.0);
        assert_eq!(p.dpr, 2.0);
    }

    #[test]
    fn a_sheet_sizes_the_figure_and_another_sheet_can_size_it_again() {
        let doc = "viewport { x: 0..4, y: 0..2 }
                   let P = (1, 1)
                   dot P";
        let size = |sheets: &[&str]| crate::compose(doc, sheets).unwrap().size;
        // Without a size, the shape is the window's.
        assert_eq!(size(&[]), [4.0, 2.0]);
        let page = "style figure { width: 640px; height: 320px }";
        let video = "style figure { width: 1280px; height: 720px }";
        assert_eq!(size(&[page]), [640.0, 320.0]);
        assert_eq!(size(&[page, video]), [1280.0, 720.0]);
        assert_eq!(design_scale(&build(doc, &[video]).unwrap(), 640), Some(0.5));

        let err = |sheet: &str| build(doc, &[sheet]).unwrap_err().message;
        assert!(err("style figure { width: 640 }").contains("needs a unit"));
        assert!(err("style figure { pad: 0.1 }").contains("not `pad`"));
        let panels = "panel a { viewport { x: 0..1, y: 0..1 } }
                      panel b { viewport { x: 0..1, y: 0..1 } }";
        let err = crate::compose(panels, &["style figure { width: 300px }"]).unwrap_err();
        assert!(err.message.contains("`style panel`"), "{err}");
    }

    #[test]
    fn a_length_is_in_the_figure_s_units_unless_it_says_px_or_em() {
        let doc = "viewport { x: 0..4, y: 0..4 }
                   let P = (2, 2)
                   dot P
                   label n = \"P\" at P
                   curve c = circle(P, (3, 2))";
        let sheet = "style figure { width: 200px; em: 10px }";
        let f = build(doc, &[sheet]).unwrap();
        // 400 device pixels across 4 units, and drawn at twice its design width.
        let p = prepare(&f, &Inputs::at(0.0), 400, 400, 2.0).unwrap();
        assert_eq!((p.pixel, p.dpr, p.em), (0.01, 2.0, 20.0));
        let mut env = crate::eval::Env::new(0.0);
        p.units(&mut env);
        let device = |text: &str| {
            let f = build(doc, &[sheet, &format!("style c {{ width: {text} }}")]).unwrap();
            let c = f.scene.marks.iter().position(|m| m.id == "c").unwrap();
            (stroke_width(&f.styles.marks[c], &env).unwrap() * 1e9).round() / 1e9
        };
        assert_eq!(device("0.1"), 10.0);
        assert_eq!(device("2px"), 4.0);
        assert_eq!(device("1.5em"), 30.0);
        assert_eq!(device("0.05 + 1px"), 7.0);
        assert_eq!(device("2·(1em - 1px)"), 36.0);

        // A label's size in ems follows the reader's text size, and not the figure's.
        let sized = |em: f64| {
            let f = build(doc, &[sheet, "style n { size: 1em }"]).unwrap();
            prepare_with(&f, &Inputs::at(0.0), 400, 400, 2.0, em, &terms::Estimate)
                .unwrap()
                .labels
                .iter()
                .find(|l| l.id == "n")
                .unwrap()
                .size
        };
        assert_eq!(sized(32.0), 32.0);
        assert_eq!(sized(24.0), 24.0);

        // A figure's own size can't be in ems: they're the reader's, and the figure is the design.
        let err = build(doc, &["style figure { width: 40em }"]).unwrap_err();
        assert!(err.message.contains("can't size a figure"), "{err}");
    }

    const DRAG: &str = "
        viewport { x: -2..2, y: -2..2 }
        param a = 1 in 0.2..1.85
        let P = (cos(a), sin(a))
        dot P
        handle P sets a = atan2(max(pointer.y, 0), pointer.x)";

    /// A param with steps lands on one however it's driven: its default, time, a reader, a drag.
    #[test]
    fn a_stepped_param_only_takes_its_steps() {
        let doc = "
            viewport { x: -2..2, y: -2..2 }
            param a = 1 in 0.2..1.85 step 0.25
            param n = 2.6 in 1..10 step 1
            bind n = 1 + time
            let P = (cos(a), sin(a))
            dot P
            handle P sets a = atan2(max(pointer.y, 0), pointer.x)";
        let f = build(doc, &[]).unwrap();
        let env = eval::frame_env(&f, &Inputs::at(2.4)).unwrap();
        assert_eq!(
            env.get("a"),
            Some(0.95),
            "the default goes to the nearest step"
        );
        assert_eq!(env.get("n"), Some(3.0), "so does a binding");
        let read = Inputs {
            time: 0.0,
            params: vec![("a".into(), 1.3)],
        };
        assert_eq!(eval::frame_env(&f, &read).unwrap().get("a"), Some(1.2));
        let drag = |px: f64, py: f64| {
            only(drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap()).1
        };
        // At 45°, π/4 is nearest 0.7.
        assert!((drag(300.0, 100.0) - 0.7).abs() < 1e-12);
        // The range's end isn't a step, so a drag stops at the last one before it.
        assert!((drag(1.0, 201.0) - 1.7).abs() < 1e-12);
        assert_eq!(drag(399.0, 199.0), 0.2);
    }

    #[test]
    fn a_step_has_to_be_above_zero() {
        let err = build("param n = 1 in 0..4 step 0", &[]).unwrap_err();
        assert!(
            err.to_string().contains("a step has to be above 0"),
            "{err}"
        );
    }

    #[test]
    fn a_drag_follows_the_inverse_within_the_range() {
        let f = build(DRAG, &[]).unwrap();
        let drag =
            |px: f64, py: f64| only(drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap());
        // At 45°: world (1, 1) is pixel (300, 100).
        assert_eq!(drag(300.0, 100.0).0, "a");
        assert!((drag(300.0, 100.0).1 - std::f64::consts::FRAC_PI_4).abs() < 1e-9);
        // Past either end, the range holds it.
        assert_eq!(drag(399.0, 199.0).1, 0.2);
        assert_eq!(drag(1.0, 201.0).1, 1.85);
    }

    #[test]
    fn handles_are_found_near_their_mark() {
        let f = build(DRAG, &[]).unwrap();
        let (x, y) = device(1f64.cos(), 1f64.sin(), &f.scene.viewport, 400, 400);
        let at = |px, py| handle_at(&f, &Inputs::at(0.0), 400, 400, px, py, 10.0).unwrap();
        assert_eq!(at(x + 5.0, y), Some(0));
        assert_eq!(at(x + 30.0, y), None);
    }

    const FITTED: &str = "
        viewport { fit: c, pad: 0 }
        param a = 1 in 0..3
        param b = 1 in 0..3
        let P = (a * b, 0)
        curve c = circle((0, 0), P)
        dot P
        handle P sets a = pointer.x";

    #[test]
    fn a_fit_view_ignores_dragged_params_but_follows_others() {
        let f = build(FITTED, &[]).unwrap();
        let with = |params: &[(&str, f64)]| {
            let inputs = Inputs {
                time: 0.0,
                params: params.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            };
            view_for(&f, &inputs, 100, 100).unwrap().x
        };
        assert_eq!(with(&[]), [-1.0, 1.0]);
        // `a` has a handle, so dragging it holds the view.
        assert_eq!(with(&[("a", 2.0)]), [-1.0, 1.0]);
        // `b` is a plain param, so the view fits it.
        assert_eq!(with(&[("b", 2.0)]), [-2.0, 2.0]);
    }

    /// A point on the unit circle, dragged by its angle, and one on a line that only takes
    /// whole numbers.
    const KEYED: &str = "viewport { x: -2..2, y: -2..2 }
        param theta = 0 in 0..π
        param n = 0 in -1..1 step 1
        param shown = 1 in 0..1 step 1
        let P = (cos(theta), sin(theta))
        let N = (n, -1.5)
        // Where a line through the origin meets y = 1: nowhere, once it's turned flat.
        let Q = intersect(line((0, 1), (1, 1)), line((0, 0), (1 - shown, shown)))
        dot P, N, Q
        handle P sets theta = atan2(max(pointer.y, 0), pointer.x)
        handle N sets n = pointer.x
        handle Q sets shown = pointer.x";

    /// The one param a one-param handle set.
    fn only(mut values: Vec<(String, f64)>) -> (String, f64) {
        assert_eq!(values.len(), 1, "{values:?}");
        values.remove(0)
    }

    fn held(params: &[(&str, f64)]) -> Inputs {
        Inputs {
            time: 0.0,
            params: params.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
        }
    }

    #[test]
    fn a_handle_says_where_it_is() {
        let f = build(KEYED, &[]).unwrap();
        let places = handle_places(&f, &Inputs::at(0.0), 400, 400).unwrap();
        // P is at (1, 0) and N at (0, −1.5), in a view 4 across drawn 400 wide.
        assert_eq!(
            places,
            [
                Some((300.0, 200.0)),
                Some((200.0, 350.0)),
                Some((200.0, 100.0))
            ]
        );
        // A mark that doesn't exist has no place, and a key on it does nothing.
        let hidden = held(&[("shown", 0.0)]);
        assert_eq!(handle_places(&f, &hidden, 400, 400).unwrap()[2], None);
        assert_eq!(
            nudge_value(&f, &hidden, 2, 400, 400, 4.0, 0.0).unwrap(),
            None
        );
        // A figure with no handles has none.
        let plain = build("let P = (0, 0)\ndot P", &[]).unwrap();
        assert!(
            handle_places(&plain, &Inputs::at(0.0), 400, 400)
                .unwrap()
                .is_empty()
        );
    }

    /// A view a reader turns, round and round across and between two limits up and down, and a
    /// point with a handle of its own.
    const TURNED: &str = "viewport { x: -4..4, y: -3..3, up: z, yaw: turn, pitch: tilt }
        param turn = 0 in -π..π
        param tilt = 0.5 in 0.1..1.45
        param a = 1 in 0..2
        let P = (a, 0, 0)
        dot P
        handle view sets turn = mod(pointer.yaw + π, 2·π) - π, tilt = pointer.pitch
        handle P sets a = pointer.x";

    fn value(values: &[(String, f64)], name: &str) -> f64 {
        values.iter().find(|(n, _)| n == name).unwrap().1
    }

    /// Where a view with z up draws a point, as the site's `wire3d.ts` does it.
    fn wire3d(p: [f64; 3], yaw: f64, pitch: f64) -> (f64, f64) {
        let across = p[0] * yaw.cos() - p[1] * yaw.sin();
        let away = p[0] * yaw.sin() + p[1] * yaw.cos();
        (across, p[2] * pitch.cos() + away * pitch.sin())
    }

    #[test]
    fn an_implicit_curve_is_on_the_floor_of_a_turned_view() {
        // The circle of radius 2 about (1, 0.5) in the plane, seen from a turned and tilted
        // view: its field is zero where the view draws each of its points, and not beside them.
        let f = build(
            "viewport { x: -4..4, y: -3..3, up: z, yaw: turn, pitch: tilt }
             param turn = 0.7 in -π..π
             param tilt = 0.5 in 0.1..1.45
             curve round = implicit (x, y): (x - 1)² + (y - 0.5)² = 4",
            &[],
        )
        .unwrap();
        let crate::ir::Form::Field {
            vars, field, grad, ..
        } = &f.scene.marks[0].form
        else {
            panic!("a field");
        };
        for (turn, tilt) in [(0.7, 0.5), (-2.1, 1.2), (0.0, 1.45)] {
            let inputs = held(&[("turn", turn), ("tilt", tilt)]);
            let mut env = eval::frame_env(&f, &inputs).unwrap();
            let mut at = |p: [f64; 3], across: f64| {
                let (x, y) = wire3d(p, turn, tilt);
                env.set(&vars[0], x + across);
                env.set(&vars[1], y);
                (
                    eval::real(field, &env).unwrap(),
                    eval::real(&grad[0], &env).unwrap(),
                )
            };
            for k in 0..12 {
                let a = k as f64 * 0.5;
                let p = [1.0 + 2.0 * a.cos(), 0.5 + 2.0 * a.sin(), 0.0];
                let (on, slope) = at(p, 0.0);
                assert!(on.abs() < 1e-12, "{turn} {tilt} {a}: {on}");
                // The gradient is the page's: a step across the page changes the field by it.
                let h = 1e-6;
                let (beside, _) = at(p, h);
                assert!(
                    (beside / h - slope).abs() < 1e-4 * (1.0 + slope.abs()),
                    "{beside} {slope}"
                );
                let (inside, _) = at([1.0 + 1.5 * a.cos(), 0.5 + 1.5 * a.sin(), 0.0], 0.0);
                assert!(inside < -1.0, "{inside}");
            }
        }
        // A view that isn't turned keeps the field as it's written.
        let flat = build("curve round = implicit (x, y): x² + y² = 4", &[]).unwrap();
        let crate::ir::Form::Field { field, .. } = &flat.scene.marks[0].form else {
            panic!("a field");
        };
        assert!(!format!("{field:?}").contains("view."));
    }

    /// A view that fits points in space far from the origin, and that a reader turns.
    const FAR: &str = "viewport { fit: A B C, pad: 0.5, up: z, yaw: turn, pitch: tilt }
        param turn = -0.5 in -π..π
        param tilt = 0.9 in 0.1..1.45
        param s = 1 in 0..2
        let A = (40, 30, 0)
        let B = (40 + s, 30, 0)
        let C = (40, 30 + s, s / 2)
        dot A, B, C
        handle view sets turn = mod(pointer.yaw + π, 2·π) - π, tilt = pointer.pitch";

    #[test]
    fn a_fitted_view_turns_about_what_it_fits() {
        let f = build(FAR, &[]).unwrap();
        let points = |s: f64| {
            [
                [40.0, 30.0, 0.0],
                [40.0 + s, 30.0, 0.0],
                [40.0, 30.0 + s, s / 2.0],
            ]
        };
        let holds = |view: &Viewport, turn: f64, tilt: f64, s: f64| {
            points(s).iter().all(|p| {
                let (x, y) = wire3d(*p, turn, tilt);
                view.x[0] < x && x < view.x[1] && view.y[0] < y && y < view.y[1]
            })
        };
        // A fit takes points in space, where the view draws them.
        let own = view_for(&f, &Inputs::at(0.0), 400, 300).unwrap();
        assert!(holds(&own, -0.5, 0.9, 1.0));
        assert!(own.x[1] - own.x[0] < 4.0, "{:?}", own.x);
        // Turned by a reader, the points are 50 from the origin and would swing far out of a
        // window 3 wide. They stay in it, and it keeps its size.
        for (turn, tilt) in [(1.2, 0.5), (3.0, 1.4), (-2.0, 0.2)] {
            let inputs = held(&[("turn", turn), ("tilt", tilt)]);
            let view = view_for(&f, &inputs, 400, 300).unwrap();
            assert!(holds(&view, turn, tilt, 1.0), "{turn} {tilt}: {view:?}");
            assert!((view.x[1] - view.x[0] - (own.x[1] - own.x[0])).abs() < 1e-12);
            // What a host flies between is the window before the turn, so a turn isn't a move.
            let before = unturned(&f, &inputs, 400, 300).unwrap();
            assert_eq!(before.x, own.x);
            assert_eq!(before.y, own.y);
            // A window a host shows in place of the frame's own is turned with it too.
            let shown = showing(&inputs, Some(window(&own)));
            assert_eq!(view_for(&f, &shown, 400, 300).unwrap().x, view.x);
        }
        // A slider's change still refits it.
        let wider = view_for(&f, &held(&[("s", 2.0), ("turn", 1.2)]), 400, 300).unwrap();
        assert!(holds(&wider, 1.2, 0.9, 2.0));
        assert!(wider.x[1] - wider.x[0] > own.x[1] - own.x[0]);
    }

    #[test]
    fn a_press_away_from_any_mark_takes_hold_of_the_view() {
        let f = build(TURNED, &[]).unwrap();
        let at = |px, py| handle_at(&f, &Inputs::at(0.0), 400, 300, px, py, 10.0).unwrap();
        // P is at (1, 0), which is drawn at (250, 150), and its own handle is nearer there.
        assert_eq!(at(252.0, 150.0), Some(1));
        assert_eq!(at(20.0, 20.0), Some(0));
        assert_eq!(at(250.0, 170.0), Some(0));
        // The view's handle is the panel, so a page puts what it focuses in the middle of it.
        let places = handle_places(&f, &Inputs::at(0.0), 400, 300).unwrap();
        assert_eq!(places, [Some((200.0, 150.0)), Some((250.0, 150.0))]);
        assert_eq!(view_turn(&f, &Inputs::at(0.0)).unwrap(), (0.0, 0.5));
        // A view that only yaws has no pitch to read.
        let yawed = build(
            "viewport { x: -1..1, y: -1..1, yaw: 0.25 }\nlet P = (0, 0, 1)\ndot P",
            &[],
        )
        .unwrap();
        assert_eq!(view_turn(&yawed, &Inputs::at(0.0)).unwrap(), (0.25, 0.0));
    }

    #[test]
    fn a_drag_turns_the_view_a_radian_for_half_the_panels_shorter_side() {
        let f = build(TURNED, &[]).unwrap();
        let turn = |from: (f64, f64), dx: f64, dy: f64| {
            turn_value(&f, &Inputs::at(0.0), 0, 400, 300, from, dx, dy).unwrap()
        };
        // The panel is 300 high, so 150 pixels is a radian: right turns it, and down tilts it.
        let turned = turn((0.0, 0.5), 150.0, 0.0);
        assert!((value(&turned.values, "turn") - 1.0).abs() < 1e-12);
        assert!((value(&turned.values, "tilt") - 0.5).abs() < 1e-12);
        assert_eq!(turned.stopped, (false, false));
        let turned = turn((0.0, 0.5), -30.0, 75.0);
        assert!((value(&turned.values, "turn") + 0.2).abs() < 1e-12);
        assert!((value(&turned.values, "tilt") - 1.0).abs() < 1e-12);

        // What it turns is the point the reader sees: half a radian of yaw takes P, at (1, 0) on
        // the floor, to where a turn of half a radian puts it.
        let held = Inputs {
            time: 0.0,
            params: turn((0.0, 0.5), 75.0, 0.0).values,
        };
        let env = eval::frame_env(&f, &held).unwrap();
        let crate::ir::Form::Dot(at) = &f.scene.marks[0].form else {
            panic!();
        };
        let (x, y) = pair(at, &env).unwrap();
        assert!((x - 0.5f64.cos()).abs() < 1e-12, "{x}");
        assert!((y - 0.5f64.sin() * 0.5f64.sin()).abs() < 1e-12, "{y}");

        // Across goes round and round: past π the turn comes back in at −π, and nothing stops.
        let turned = turn((3.0, 0.5), 150.0, 0.0);
        assert!((value(&turned.values, "turn") - (4.0 - 2.0 * std::f64::consts::PI)).abs() < 1e-12);
        assert_eq!(turned.stopped, (false, false));
        // The tilt stops at the end of its range, and says so, for the drag to start again
        // there. The turn goes on.
        let turned = turn((0.0, 0.5), 150.0, 600.0);
        assert_eq!(value(&turned.values, "tilt"), 1.45);
        assert!((value(&turned.values, "turn") - 1.0).abs() < 1e-12);
        assert_eq!(turned.stopped, (false, true));
        let turned = turn((0.0, 0.5), 0.0, -600.0);
        assert_eq!(value(&turned.values, "tilt"), 0.1);
        assert_eq!(turned.stopped, (false, true));
    }

    #[test]
    fn a_view_with_steps_takes_the_nearest_however_slowly_the_pointer_moves() {
        let f = build(
            "viewport { x: -4..4, y: -3..3, yaw: turn }
             param turn = 0 in -2..2 step 0.5
             let P = (1, 0, 1)
             dot P
             handle view sets turn = pointer.yaw",
            &[],
        )
        .unwrap();
        // Measured from where the drag took hold, small moves add up to a step.
        let turn = |dx: f64| {
            only(
                turn_value(&f, &Inputs::at(0.0), 0, 400, 300, (0.0, 0.0), dx, 0.0)
                    .unwrap()
                    .values,
            )
            .1
        };
        assert_eq!(turn(30.0), 0.0);
        assert_eq!(turn(40.0), 0.5);
        assert_eq!(turn(120.0), 1.0);
        // A key reaches the next step, as it does on a mark's handle, and stops at the end.
        let key = |from: f64, dx: f64| {
            only(
                nudge_value(&f, &held(&[("turn", from)]), 0, 400, 300, dx, 0.0)
                    .unwrap()
                    .unwrap(),
            )
            .1
        };
        assert_eq!(key(0.0, 4.0), 0.5);
        assert_eq!(key(0.5, -4.0), 0.0);
        assert_eq!(key(2.0, 4.0), 2.0);
    }

    /// Newton's method on x² + y² = 4, x·y = 1, its step written out by Cramer's rule, with a
    /// way back; and three actions that show what a press does with the values it works out.
    const REFINED: &str = "param mu = 2 in -3..3\n\
        param nu = 1 in -3..3\n\
        param count = 0 in 0..5 step 1\n\
        fn F(m, n) = m² + n² - 4\n\
        fn G(m, n) = m·n - 1\n\
        fn J(m, n) = 2·m² - 2·n²\n\
        action refine \"one Newton step\" sets mu = mu - (F(mu, nu)·mu - 2·nu·G(mu, nu)) / J(mu, nu), nu = nu - (2·mu·G(mu, nu) - nu·F(mu, nu)) / J(mu, nu)\n\
        action back \"start again\" sets mu = 2, nu = 1\n\
        action swap sets mu = nu, nu = mu\n\
        action far sets mu = mu + 10, count = count + 0.6\n\
        action root sets mu = sqrt(mu - 5), nu = nu / 2\n";

    #[test]
    fn an_action_sets_its_params_from_the_figure_as_it_stands() {
        let f = build(REFINED, &[]).unwrap();
        let named = |name: &str| f.scene.actions.iter().position(|a| a.id == name).unwrap();
        let press =
            |name: &str, params: &[(&str, f64)]| act(&f, &held(params), named(name)).unwrap();
        assert_eq!(
            f.scene.actions[0].caption.as_deref(),
            Some("one Newton step")
        );
        assert_eq!(f.scene.actions[2].caption, None);

        // Six presses, beside Newton's method worked out here with its Jacobian inverted.
        let (mut x, mut y) = (2.0_f64, 1.0_f64);
        let mut at = vec![("mu", x), ("nu", y)];
        for step in 0..6 {
            let pressed = press("refine", &at);
            let (f0, g0) = (x * x + y * y - 4.0, x * y - 1.0);
            // The Jacobian is [[2x, 2y], [y, x]], and its inverse is [[x, −2y], [−y, 2x]] / det.
            let det = 2.0 * x * x - 2.0 * y * y;
            (x, y) = (
                x - (x * f0 - 2.0 * y * g0) / det,
                y - (-y * f0 + 2.0 * x * g0) / det,
            );
            assert!((value(&pressed, "mu") - x).abs() < 1e-12, "step {step}");
            assert!((value(&pressed, "nu") - y).abs() < 1e-12, "step {step}");
            at = vec![("mu", x), ("nu", y)];
        }
        // Where it settles solves both equations.
        assert!((x * x + y * y - 4.0).abs() < 1e-12 && (x * y - 1.0).abs() < 1e-12);

        // The way back, wherever it stands.
        let pressed = press("back", &at);
        assert_eq!((value(&pressed, "mu"), value(&pressed, "nu")), (2.0, 1.0));
        // Each value reads the figure before the press, so two params can change places.
        let pressed = press("swap", &[("mu", 0.5), ("nu", -1.5)]);
        assert_eq!((value(&pressed, "mu"), value(&pressed, "nu")), (-1.5, 0.5));
        // A value past a param's range stops at its end, and one off its steps takes the nearest.
        let pressed = press("far", &[("mu", 1.0), ("count", 2.0)]);
        assert_eq!(
            (value(&pressed, "mu"), value(&pressed, "count")),
            (3.0, 3.0)
        );
        // A next value that isn't a number leaves its param where it is, and sets the others.
        let pressed = press("root", &[("mu", 1.0), ("nu", 1.0)]);
        assert_eq!((value(&pressed, "mu"), value(&pressed, "nu")), (1.0, 0.5));
        // On the line where the Jacobian has no inverse there's no step to take.
        let pressed = press("refine", &[("mu", 1.0), ("nu", 1.0)]);
        assert_eq!((value(&pressed, "mu"), value(&pressed, "nu")), (1.0, 1.0));
    }

    #[test]
    fn an_action_that_cannot_be_pressed_says_why() {
        for (doc, says) in [
            (
                "let a = 1\naction go sets a = a + 1",
                "`action go` sets `a`, which isn't a param: only a `param` can be set",
            ),
            (
                "param a = 1 in 0..2\naction go sets a = 1, a = 2",
                "`action go` sets `a` twice",
            ),
            (
                "param a = 1 in 0..2\naction go sets a = 1\naction go sets a = 2",
                "`action go` is written on line 2 already",
            ),
            (
                "param a = 1 in 0..2\naction go sets a = b",
                "unknown name `b`",
            ),
            ("param a = 1 in 0..2\naction go sets a = (1, 2)", "number"),
            ("param a = 1 in 0..2\naction go a = 1", "sets"),
        ] {
            let err = build(doc, &[]).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {err}");
        }
    }

    #[test]
    fn a_key_turns_the_view_from_how_it_stands() {
        let f = build(TURNED, &[]).unwrap();
        let key = |params: &[(&str, f64)], dx: f64, dy: f64| {
            nudge_value(&f, &held(params), 0, 400, 300, dx, dy)
                .unwrap()
                .unwrap()
        };
        let turned = key(&[("turn", 1.0)], 3.0, 0.0);
        assert!((value(&turned, "turn") - 1.02).abs() < 1e-12);
        assert!((value(&turned, "tilt") - 0.5).abs() < 1e-12);
        let turned = key(&[("tilt", 1.0)], 0.0, -30.0);
        assert!((value(&turned, "tilt") - 0.8).abs() < 1e-12);
        // At the end of the tilt's range a key that way does nothing, and doesn't hang.
        let turned = key(&[("tilt", 1.45)], 0.0, 3.0);
        assert_eq!(value(&turned, "tilt"), 1.45);
    }

    #[test]
    fn a_key_moves_a_handle_through_its_inverse() {
        let f = build(KEYED, &[]).unwrap();
        let at = held(&[("theta", std::f64::consts::FRAC_PI_2)]);
        // At the top of the circle, left is counterclockwise: the mark is at (200, 100), and 10
        // pixels left of it is the angle atan2(1, −0.1).
        let (name, value) = only(
            nudge_value(&f, &at, 0, 400, 400, -10.0, 0.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(name, "theta");
        assert!((value - 1.0f64.atan2(-0.1)).abs() < 1e-12, "{value}");
        // Up is straight out from the circle, so the angle stays.
        let (_, value) = only(
            nudge_value(&f, &at, 0, 400, 400, 0.0, -10.0)
                .unwrap()
                .unwrap(),
        );
        assert!(
            (value - std::f64::consts::FRAC_PI_2).abs() < 1e-12,
            "{value}"
        );
        // The param's range stops it: past the end of the half circle, it stays at π.
        let end = held(&[("theta", std::f64::consts::PI)]);
        let (_, value) = only(
            nudge_value(&f, &end, 0, 400, 400, 0.0, 10.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(value, std::f64::consts::PI);
    }

    #[test]
    fn a_key_reaches_the_next_step_of_a_param_that_has_steps() {
        let f = build(KEYED, &[]).unwrap();
        // N's steps are 100 pixels apart, and 4 pixels doesn't round to the next one. The move
        // grows until it does.
        let (name, value) = only(
            nudge_value(&f, &Inputs::at(0.0), 1, 400, 400, 4.0, 0.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!((name.as_str(), value), ("n", 1.0));
        let (_, value) = only(
            nudge_value(&f, &Inputs::at(0.0), 1, 400, 400, -4.0, 0.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(value, -1.0);
        // At the end of its range there's no next step, and it stays.
        let (_, value) = only(
            nudge_value(&f, &held(&[("n", 1.0)]), 1, 400, 400, 4.0, 0.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(value, 1.0);
        // Up and down don't move it at all.
        let (_, value) = only(
            nudge_value(&f, &Inputs::at(0.0), 1, 400, 400, 0.0, 4.0)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(value, 0.0);
    }

    /// A point written from two params, dragged by setting both, each in its own range.
    const PLANE: &str = "viewport { x: -2..2, y: -2..2 }
        param a = 0 in -1.5..1.5
        param b = 0 in -1..1 step 0.25
        let z = a + b·i
        dot z
        handle z sets a = pointer.x, b = pointer.y";

    /// Where a handle's mark is in the figure's own coordinates, with these params.
    fn mark_at(f: &Figure, handle: usize, params: &[(String, f64)]) -> (f64, f64) {
        let inputs = Inputs {
            time: 0.0,
            params: params.to_vec(),
        };
        pair(
            &f.scene.handles[handle].at,
            &eval::frame_env(f, &inputs).unwrap(),
        )
        .unwrap()
    }

    /// The device pixel of a point in a view 400 pixels square.
    fn pixel(view: f64, x: f64, y: f64) -> (f64, f64) {
        (
            (x + view) / (2.0 * view) * 400.0,
            (view - y) / (2.0 * view) * 400.0,
        )
    }

    #[test]
    fn a_two_param_drag_sets_both_and_each_stops_at_its_own_range() {
        let f = build(PLANE, &[]).unwrap();
        let drag = |x: f64, y: f64| {
            let (px, py) = pixel(2.0, x, y);
            drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap()
        };
        let named = |values: Vec<(String, f64)>| {
            let names: Vec<String> = values.iter().map(|(n, _)| n.clone()).collect();
            assert_eq!(names, ["a", "b"]);
            (values[0].1, values[1].1)
        };
        // Inside both ranges the point is where the pointer is, with b on its steps.
        let (a, b) = named(drag(0.3, 0.5));
        assert!((a - 0.3).abs() < 1e-12 && b == 0.5, "{a} {b}");
        assert_eq!(named(drag(-0.7, 0.3)).1, 0.25, "b takes its nearest step");
        // Past a's range only a stops, and b goes on following the pointer.
        let (a, b) = named(drag(1.9, -0.5));
        assert_eq!((a, b), (1.5, -0.5));
        let (a, b) = named(drag(1.9, 0.75));
        assert_eq!((a, b), (1.5, 0.75));
        // Past b's range only b stops.
        let (a, b) = named(drag(-0.4, 1.8));
        assert!((a + 0.4).abs() < 1e-12 && b == 1.0, "{a} {b}");
        // Past both, it's the corner.
        assert_eq!(named(drag(-1.9, -1.9)), (-1.5, -1.0));
    }

    #[test]
    fn both_inverses_read_the_params_as_they_were_before_the_drag() {
        // b's inverse reads a. It sees a before this drag sets it, not after.
        let f = build(
            "viewport { x: -2..2, y: -2..2 }
             param a = 0.5 in -2..2
             param b = 0 in -2..2
             let P = (a, b - a)
             dot P
             handle P sets a = pointer.x, b = pointer.y + a",
            &[],
        )
        .unwrap();
        let (px, py) = pixel(2.0, 1.0, 0.0);
        let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
        assert_eq!(values, [("a".to_string(), 1.0), ("b".to_string(), 0.5)]);
    }

    #[test]
    fn an_inverse_with_no_answer_leaves_only_its_own_param() {
        // b is where the line from the origin through the pointer meets y = 1, which a level
        // pointer never does.
        let f = build(
            "viewport { x: -2..2, y: -2..2 }
             param a = 0.5 in -2..2
             param b = 0.5 in -2..2
             let P = (a, b)
             dot P
             handle P sets a = pointer.x, b = real(intersect(line((0, 0), pointer), line((0, 1), (1, 1))))",
            &[],
        )
        .unwrap();
        let drag = |x: f64, y: f64| {
            let (px, py) = pixel(2.0, x, y);
            drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap()
        };
        let pairs = |a: f64, b: f64| vec![("a".to_string(), a), ("b".to_string(), b)];
        assert_eq!(drag(1.0, 0.0), pairs(1.0, 0.5));
        assert_eq!(drag(1.0, 1.0), pairs(1.0, 1.0));
    }

    /// Kris's lattice: z = a + bω, and the handle turns the pointer into the two coefficients.
    fn lattice(step: &str) -> String {
        format!(
            "viewport {{ x: -4..4, y: -4..4 }}
             param a = 0 in -3..3{step}
             param b = 0 in -3..3{step}
             let ω = e^(i·π/3)
             let z = a + b·ω
             dot z
             handle z sets a = pointer.x - pointer.y·real(ω)/imag(ω), b = pointer.y/imag(ω)"
        )
    }

    /// Points whose coefficients are inside both ranges.
    const INSIDE: [(f64, f64); 6] = [
        (0.0, 0.0),
        (0.3, 0.2),
        (-1.7, 1.1),
        (1.0, -2.5),
        (-2.9, -0.4),
        (2.5, 2.0),
    ];

    #[test]
    fn a_lattice_point_follows_the_pointer_through_its_inverse() {
        let f = build(&lattice(""), &[]).unwrap();
        for (x, y) in INSIDE {
            let (px, py) = pixel(4.0, x, y);
            let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
            let (zx, zy) = mark_at(&f, 0, &values);
            assert!(
                (zx - x).abs() < 1e-12 && (zy - y).abs() < 1e-12,
                "at ({x}, {y}) z is ({zx}, {zy})"
            );
        }
    }

    #[test]
    fn a_stepped_lattice_point_lands_on_the_nearest_lattice_point_by_its_coefficients() {
        let f = build(&lattice(" step 1"), &[]).unwrap();
        let (h, w) = (3f64.sqrt() / 2.0, 0.5);
        for (x, y) in INSIDE {
            let (px, py) = pixel(4.0, x, y);
            let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
            // The coefficients worked out here, apart from the figure, and rounded.
            let (b, a) = ((y / h).round(), (x - y * w / h).round());
            assert_eq!(values, [("a".to_string(), a), ("b".to_string(), b)]);
            let (zx, zy) = mark_at(&f, 0, &values);
            assert!(
                (zx - (a + b * w)).abs() < 1e-12 && (zy - b * h).abs() < 1e-12,
                "at ({x}, {y}) z is ({zx}, {zy})"
            );
        }
    }

    #[test]
    fn a_key_moves_a_two_param_handle_on_the_screen() {
        // On the plane, right is a and up is b.
        let f = build(&PLANE.replace(" step 0.25", ""), &[]).unwrap();
        let key = |dx, dy| nudge_value(&f, &Inputs::at(0.0), 0, 400, 400, dx, dy).unwrap();
        let near = |got: Option<Vec<(String, f64)>>, a: f64, b: f64| {
            let got = got.unwrap();
            assert!(
                (got[0].1 - a).abs() < 1e-12 && (got[1].1 - b).abs() < 1e-12,
                "{got:?}"
            );
        };
        near(key(10.0, 0.0), 0.1, 0.0);
        near(key(-10.0, 0.0), -0.1, 0.0);
        near(key(0.0, -10.0), 0.0, 0.1);
        near(key(0.0, 10.0), 0.0, -0.1);
        // On the lattice, up moves z straight up, which changes both coefficients.
        let f = build(&lattice(""), &[]).unwrap();
        let values = nudge_value(&f, &Inputs::at(0.0), 0, 400, 400, 0.0, -10.0)
            .unwrap()
            .unwrap();
        let (zx, zy) = mark_at(&f, 0, &values);
        assert!(zx.abs() < 1e-12 && (zy - 0.2).abs() < 1e-12, "{zx} {zy}");
        assert!(values.iter().all(|(_, v)| v.abs() > 0.01), "{values:?}");
        // With steps, a key goes on until a coefficient reaches its next one: right is 1, and
        // up is ω.
        let f = build(&lattice(" step 1"), &[]).unwrap();
        let key = |dx, dy| {
            nudge_value(&f, &Inputs::at(0.0), 0, 400, 400, dx, dy)
                .unwrap()
                .unwrap()
        };
        let pairs = |a: f64, b: f64| [("a".to_string(), a), ("b".to_string(), b)];
        assert_eq!(key(4.0, 0.0), pairs(1.0, 0.0));
        assert_eq!(key(0.0, -4.0), pairs(0.0, 1.0));
    }

    #[test]
    fn a_range_that_follows_the_other_param_is_the_one_it_has_after_the_drag() {
        // p can't pass q, and one drag sets both. At (0.3, 0.9) q is 0.3, so p is too, as the
        // frame draws it, whichever is declared first.
        let follows = [
            "param q = 1 in 0..2\nparam p = 0.5 in 0..q",
            "param p = 0.5 in 0..q\nparam q = 1 in 0..2",
        ];
        for params in follows {
            let doc = format!(
                "viewport {{ x: -2..2, y: -2..2 }}\n{params}\nlet z = q + p·i\ndot z\n\
                 handle z sets q = pointer.x, p = pointer.y"
            );
            let f = build(&doc, &[]).unwrap();
            let (px, py) = pixel(2.0, 0.3, 0.9);
            let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
            assert!(
                (values[0].1 - 0.3).abs() < 1e-12 && (values[1].1 - 0.3).abs() < 1e-12,
                "{params}: {values:?}"
            );
            // Held at what the drag gave, the frame draws the same values.
            let env =
                eval::frame_env(&f, &held(&[("q", values[0].1), ("p", values[1].1)])).unwrap();
            assert_eq!(
                (env.get("q"), env.get("p")),
                (Some(values[0].1), Some(values[1].1))
            );
            // Below q, p is where the pointer is.
            let (px, py) = pixel(2.0, 1.5, 0.9);
            let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
            assert!(
                (values[0].1 - 1.5).abs() < 1e-12 && (values[1].1 - 0.9).abs() < 1e-12,
                "{params}: {values:?}"
            );
        }
        // Neither following the other, each stops at its own end.
        let f = build(
            "viewport { x: -2..2, y: -2..2 }\nparam q = 1 in 0..2\nparam p = 0.5 in 0..1\n\
             let z = q + p·i\ndot z\nhandle z sets q = pointer.x, p = pointer.y",
            &[],
        )
        .unwrap();
        let (px, py) = pixel(2.0, 0.3, 1.5);
        let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
        assert!(
            (values[0].1 - 0.3).abs() < 1e-12 && values[1].1 == 1.0,
            "{values:?}"
        );
    }

    #[test]
    fn a_key_moves_a_lattice_point_nearer_its_own_way_than_any_other_keys() {
        const KEYS: [(&str, f64, f64); 4] = [
            ("right", 4.0, 0.0),
            ("left", -4.0, 0.0),
            ("up", 0.0, -4.0),
            ("down", 0.0, 4.0),
        ];
        for angle in [20.0, 60.0, 170.0] {
            for (a, b) in [
                ("", ""),
                (" step 1", ""),
                ("", " step 1"),
                (" step 1", " step 1"),
            ] {
                let doc = format!(
                    "viewport {{ x: -4..4, y: -4..4 }}
                     param a = 0 in -3..3{a}
                     param b = 0 in -3..3{b}
                     let ω = e^(i·{angle}·π/180)
                     let z = a + b·ω
                     dot z
                     handle z sets a = pointer.x - pointer.y·real(ω)/imag(ω), b = pointer.y/imag(ω)"
                );
                let f = build(&doc, &[]).unwrap();
                for from in [
                    vec![],
                    vec![("a".to_string(), 1.0), ("b".to_string(), -1.0)],
                ] {
                    let inputs = Inputs {
                        time: 0.0,
                        params: from.clone(),
                    };
                    let start = mark_at(&f, 0, &from);
                    let mut moves = 0;
                    for (key, dx, dy) in KEYS {
                        let values = nudge_value(&f, &inputs, 0, 400, 400, dx, dy)
                            .unwrap()
                            .unwrap();
                        if values.is_empty() {
                            continue;
                        }
                        moves += 1;
                        let (x, y) = mark_at(&f, 0, &values);
                        // In the figure's own coordinates, where up is +y.
                        let (mx, my) = (x - start.0, y - start.1);
                        let along = |(_, kx, ky): (&str, f64, f64)| (mx * kx - my * ky) / 4.0;
                        let own = along((key, dx, dy));
                        assert!(
                            own > 1e-6
                                && KEYS
                                    .iter()
                                    .filter(|other| other.0 != key)
                                    .all(|&other| own > along(other)),
                            "ω at {angle}°, a{a}, b{b}, from {from:?}: {key} moved the mark by \
                             ({mx}, {my})"
                        );
                    }
                    // Unstepped, inside both ranges, every key moves it.
                    if a.is_empty() && b.is_empty() {
                        assert_eq!(moves, 4, "ω at {angle}°, from {from:?}");
                    } else {
                        assert!(moves >= 2, "ω at {angle}°, a{a}, b{b}, from {from:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_key_with_no_move_its_way_does_nothing() {
        // At a's right end and b's top, with ω at 20°, a can only go down and b down, and either
        // takes the mark mostly left: up, right and down would slide it along an edge, the
        // wrong way.
        let doc = "viewport { x: -4..4, y: -4..4 }
             param a = 1 in -1..1
             param b = 1 in -1..1
             let ω = e^(i·20·π/180)
             let z = a + b·ω
             dot z
             handle z sets a = pointer.x - pointer.y·real(ω)/imag(ω), b = pointer.y/imag(ω)";
        let f = build(doc, &[]).unwrap();
        let key = |dx, dy| {
            nudge_value(&f, &Inputs::at(0.0), 0, 400, 400, dx, dy)
                .unwrap()
                .unwrap()
        };
        assert_eq!(key(0.0, -4.0), []);
        assert_eq!(key(4.0, 0.0), []);
        assert_eq!(key(0.0, 4.0), []);
        assert!(!key(-4.0, 0.0).is_empty());
    }

    #[test]
    fn two_names_for_one_point_can_each_have_a_handle_and_a_drag_takes_the_later() {
        // The one-handle-per-mark check goes by name, and w is another name for z.
        let f = build(
            "viewport { x: -2..2, y: -2..2 }
             param a = 0.5 in -1..1
             param b = 0 in -1..1
             let z = a + b·i
             let w = z
             dot z, w
             handle z sets a = pointer.x
             handle w sets b = pointer.y",
            &[],
        )
        .unwrap();
        let (px, py) = pixel(2.0, 0.5, 0.0);
        assert_eq!(
            handle_at(&f, &Inputs::at(0.0), 400, 400, px, py, 10.0).unwrap(),
            Some(1)
        );
    }

    #[test]
    fn a_handle_can_read_the_pointer_as_a_point() {
        // The log of the pointer, as a complex number: its real part is the log of its
        // distance, and its imaginary part its angle.
        let f = build(
            "viewport { x: -4..4, y: -4..4 }
             param s = 0 in -1..1
             param t = 0 in -3..3
             let z = exp(s + t·i)
             dot z
             handle z sets s = real(ln(pointer)), t = imag(ln(pointer))",
            &[],
        )
        .unwrap();
        let (x, y) = (0.5f64.exp() * 1f64.cos(), 0.5f64.exp() * 1f64.sin());
        let (px, py) = pixel(4.0, x, y);
        let values = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py).unwrap();
        assert!((values[0].1 - 0.5).abs() < 1e-12, "{values:?}");
        assert!((values[1].1 - 1.0).abs() < 1e-12, "{values:?}");
        // The one-param form reads it the same way.
        let f = build(
            "viewport { x: -4..4, y: -4..4 }
             param r = 1 in 0..3
             let P = (r, 0)
             dot P
             handle P sets r = abs(pointer)",
            &[],
        )
        .unwrap();
        let (px, py) = pixel(4.0, 1.2, 1.6);
        let [(_, r)] = drag_value(&f, &Inputs::at(0.0), 0, 400, 400, px, py)
            .unwrap()
            .try_into()
            .unwrap();
        assert!((r - 2.0).abs() < 1e-12, "{r}");
    }

    #[test]
    fn a_fit_view_ignores_both_params_a_handle_sets() {
        let f = build(
            "viewport { fit: c, pad: 0 }
             param a = 1 in 0..3
             param b = 0 in 0..3
             param k = 1 in 1..3
             let P = (a, b)
             curve c = circle((0, 0), k·P)
             dot P
             handle P sets a = pointer.x, b = pointer.y",
            &[],
        )
        .unwrap();
        let x = |params: &[(&str, f64)]| view_for(&f, &held(params), 100, 100).unwrap().x;
        assert_eq!(x(&[]), [-1.0, 1.0]);
        assert_eq!(x(&[("a", 2.0), ("b", 2.0)]), [-1.0, 1.0]);
        assert_eq!(x(&[("k", 2.0)]), [-2.0, 2.0]);
    }

    #[test]
    fn a_host_can_show_a_window_on_its_way_to_the_frames_own() {
        let f = build(
            "viewport { fit: c, pad: 0 }
             param k = 1 in 1..4
             curve c = circle((0, 0), (k, 0))
             segment big = (0, 0), (1, 1)",
            &["style big { show: 5 - view.width; stroke: black }"],
        )
        .unwrap();
        let own = view_for(&f, &Inputs::at(0.0), 200, 100).unwrap();
        let shown = Inputs {
            time: 0.0,
            params: vec![
                ("view:x".to_string(), 5.0),
                ("view:y".to_string(), -1.0),
                ("view:width".to_string(), 6.0),
            ],
        };
        // The window it's given, at the frame's shape, whatever the figure would fit.
        let v = view_for(&f, &shown, 200, 100).unwrap();
        assert_eq!((v.x, v.y), ([2.0, 8.0], [-2.5, 0.5]));
        assert_eq!(window(&v), [5.0, -1.0, 6.0]);
        assert_ne!(own.x, v.x);
        // Two of the three say nothing.
        let partial = Inputs {
            time: 0.0,
            params: shown.params[..2].to_vec(),
        };
        assert_eq!(view_for(&f, &partial, 200, 100).unwrap().x, own.x);
        // What a mark reads as the view's width is the width that's shown: the figure's own
        // window is under 5 wide here, and the one it's given isn't.
        assert!(own.x[1] - own.x[0] < 5.0);
        assert!(prepare(&f, &Inputs::at(0.0), 200, 100, 1.0).unwrap().shown[1]);
        assert!(!prepare(&f, &shown, 200, 100, 1.0).unwrap().shown[1]);
    }

    /// A circle a tenth the size and three along at each beat, the second starting while a move
    /// to the first could still be under way, and a last beat back to the start.
    const STEPPED: &str = "viewport { fit: c, pad: 0 }
         pause 1
         beat one for 3
         pause 1
         beat two for 0.25
         beat three for 4
         pause 2
         beat back for 2
         let k = mod(ceil(beat), 4)
         curve c = circle((3·k, 0), (3·k + 10^(-k), 0))";
    const MOVES: &str = "style panel { transition: 2; transition_out: 0.8 }";

    fn stepped_window(k: f64) -> crate::zoom::Window {
        [3.0 * k, 0.0, 2.0 * 10f64.powf(-k)]
    }

    fn near(a: crate::zoom::Window, b: crate::zoom::Window) -> bool {
        a.iter()
            .zip(b)
            .all(|(a, b)| (a - b).abs() < 1e-9 * b.abs().max(1.0))
    }

    /// A figure that reads the view that's shown: a dot at its middle, and another a quarter of
    /// its width across and up the plane from there. `view` is its viewport, and with `space`
    /// its points are written as points in space, on the plane.
    fn laid_out_from_the_view(view: &str, space: bool) -> Figure {
        let on_plane = |x: &str, y: &str| match space {
            true => format!("({x}, {y}, 0)"),
            false => format!("({x}, {y})"),
        };
        let doc = format!(
            "param k = 1 in 0..3 step 1
             param turn = 0.4 in -π..π
             param tilt = 0.8 in 0.1..1.4
             let a = {a}
             let b = {b}
             {view}
             let mid = view.center
             let corner = mid + 0.25·view.width·(1 + i)
             let hub = {middle}
             let rim = {out}
             dot hub, rim",
            a = on_plane("3·k", "1"),
            b = on_plane("3·k + 10^(-k)", "1.5"),
            middle = on_plane("mid.x", "mid.y"),
            out = on_plane("corner.x", "corner.y"),
        );
        build(&doc, &[]).unwrap()
    }

    const LEVEL: &str = "viewport { fit: a b, pad: 0.5 }";
    const FITTED_TURNED: &str = "viewport { fit: a b, pad: 0.5, up: z, yaw: turn, pitch: tilt }
         handle view sets turn = pointer.yaw, tilt = pointer.pitch";
    const TURNED_UP_Y: &str = "viewport { fit: a b, pad: 0.5, yaw: turn, pitch: tilt }";

    /// Where a frame draws its two dots, in device pixels.
    fn two_dots(figure: &Figure, inputs: &Inputs) -> [[f64; 2]; 2] {
        let prepared = prepare(figure, inputs, 300, 200, 1.0).unwrap();
        [0, 1].map(|k| {
            let at = dot_slot(k) * 4;
            [prepared.geometry[at], prepared.geometry[at + 1]].map(f64::from)
        })
    }

    #[test]
    fn what_reads_the_view_is_laid_out_from_the_one_thats_shown() {
        let turn = |turn: f64, tilt: f64| Inputs {
            time: 0.0,
            params: vec![("turn".to_string(), turn), ("tilt".to_string(), tilt)],
        };
        for (view, space) in [(LEVEL, false), (FITTED_TURNED, true), (TURNED_UP_Y, true)] {
            let figure = laid_out_from_the_view(view, space);
            let rest = two_dots(&figure, &Inputs::at(0.0));
            // The view's middle is the frame's, and the other dot is where it is in every view.
            assert!(
                (rest[0][0] - 150.0).abs() < 1e-3 && (rest[0][1] - 100.0).abs() < 1e-3,
                "{view}: {rest:?}"
            );
            assert!((rest[1][0] - rest[0][0]).abs() > 20.0, "{view}: {rest:?}");
            for inputs in [Inputs::at(0.0), turn(2.0, 1.2), turn(-1.0, 0.3)] {
                let turned = two_dots(&figure, &inputs);
                assert!(
                    (turned[0][0] - 150.0).abs() < 1e-3 && (turned[0][1] - 100.0).abs() < 1e-3,
                    "{view} {inputs:?}: {turned:?}"
                );
                // With the view on its way, off to one side and further out, they're where they
                // were on the page: the figure moves under them.
                let own = window(&unturned(&figure, &inputs, 300, 200).unwrap());
                let away = [own[0] + 0.3 * own[2], own[1] - 0.2 * own[2], 2.5 * own[2]];
                let moving = two_dots(&figure, &showing(&inputs, Some(away)));
                for (was, is) in turned.iter().flatten().zip(moving.iter().flatten()) {
                    assert!(
                        (was - is).abs() < 1e-3,
                        "{view} {inputs:?}: {turned:?} {moving:?}"
                    );
                }
                // And the point it reads is the plane's own, further off as the view is.
                let seen = |inputs: &Inputs| {
                    let seen = seen(&figure, inputs, 300, 200).unwrap();
                    crate::compile::SEEN.map(|id| {
                        let found = seen.params.iter().find(|(name, _)| name == id);
                        found.unwrap().1
                    })
                };
                let (here, there) = (seen(&inputs), seen(&showing(&inputs, Some(away))));
                assert!((there[2] / here[2] - 2.5).abs() < 1e-12);
                assert!((there[0] - here[0]).hypot(there[1] - here[1]) > 0.1 * own[2]);
            }
        }
    }

    #[test]
    fn a_readers_turn_leaves_the_views_middle_where_it_was_to_the_bit() {
        let figure = laid_out_from_the_view(FITTED_TURNED, true);
        let seen = |turn: f64, tilt: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("turn".to_string(), turn), ("tilt".to_string(), tilt)],
            };
            let seen = seen(&figure, &inputs, 300, 200).unwrap();
            let parts = crate::compile::SEEN.map(|id| {
                let found = seen.params.iter().find(|(name, _)| name == id);
                found.unwrap().1.to_bits()
            });
            // What's laid out from it is worked out from the same values, so it's kept.
            let env = eval::frame_env(&figure, &seen).unwrap();
            (parts, env.get("corner.x").unwrap().to_bits())
        };
        let rest = seen(0.4, 0.8);
        for (turn, tilt) in [(0.41, 0.8), (2.0, 1.2), (-3.0, 0.11), (0.4, 1.4)] {
            assert_eq!(seen(turn, tilt), rest, "{turn} {tilt}");
        }
    }

    #[test]
    fn the_view_has_no_value_without_a_frame_and_a_view_isnt_worked_out_from_itself() {
        // A frame's values alone say nothing of a view: what reads it is absent.
        let figure = laid_out_from_the_view(LEVEL, false);
        let env = eval::frame_env(&figure, &Inputs::at(0.0)).unwrap();
        assert!(env.is_absent("mid.x") && env.is_absent("corner.y"));
        assert!(env.get("a.x").is_some());
        // An edge-on plane has no point at the view's middle, and the frame still draws.
        let edge_on = build(
            "viewport { x: -1..1, y: -1..1, up: z, pitch: 0 }
             let hub = (view.center.x, view.center.y, 0)
             let other = (0.5, 0, 0)
             dot hub, other",
            &[],
        )
        .unwrap();
        assert_eq!(
            seen(&edge_on, &Inputs::at(0.0), 200, 200).unwrap().params,
            []
        );
        let prepared = prepare(&edge_on, &Inputs::at(0.0), 200, 200, 1.0).unwrap();
        assert_eq!(prepared.shown, [false, true]);
        // A readout is beside the figure, in no view, so one that reads the view says so.
        let read = build(
            "viewport { x: -1..1, y: -1..1 }
             let half = 0.3·view.width
             label wide = \"{view.width}\"
             label part = \"{half}\"
             label plain = \"{1 + 1}\"",
            &[],
        )
        .unwrap();
        let said = readouts(&read, &Inputs::at(0.0), &terms::Estimate, false).unwrap();
        let said: Vec<&str> = said.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(said, ["—", "—", "$1 + 1 = 2$"]);
        // A figure that doesn't read the view has none of its bindings.
        let plain = build("let p = (0, 0)\ndot p", &[]).unwrap();
        assert!(!reads_view(&plain) && reads_view(&figure));
        for (doc, says) in [
            (
                "viewport { fit: p }\nlet p = view.center + (1, 0)\ndot p",
                "what a viewport's `fit` names reads `view.center`",
            ),
            (
                "let wide = 2·view.width\nlet p = (wide, 0)\nviewport { fit: p }\ndot p",
                "what a viewport's `fit` names reads `view.width`",
            ),
            (
                "viewport { x: -1..1, y: -1..1, yaw: view.width }\nlet p = (0, 0, 0)\ndot p",
                "a viewport's `yaw` reads `view.width`",
            ),
            (
                "viewport { x: -1..1, y: -1..1, up: z, pitch: view.center.x }\nlet p = (0, 0, 0)\ndot p",
                "a viewport's `pitch` reads `view.center`",
            ),
        ] {
            let err = build(doc, &[]).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {}", err.message);
        }
        for doc in [
            "param a = 0 in 0..view.width\nlet p = (a, 0)\ndot p",
            "viewport { x: -view.width..1, y: -1..1 }\nlet p = (0, 0)\ndot p",
            "let q = view.middle\ndot q",
        ] {
            assert!(build(doc, &[]).is_err(), "{doc}");
        }
    }

    #[test]
    fn a_view_with_a_transition_moves_from_a_beats_time() {
        use crate::zoom::{Path, Transition, ease};
        let plain = build(STEPPED, &[]).unwrap();
        let moving = build(STEPPED, &[MOVES]).unwrap();
        let at = |f: &Figure, time: f64| window(&view_for(f, &Inputs::at(time), 200, 200).unwrap());
        // With no transition the view is where it's asked to be, at once.
        assert!(near(at(&plain, 1.0), stepped_window(0.0)));
        assert!(near(at(&plain, 1.001), stepped_window(1.0)));
        // With one it leaves when the beat starts, from where it was.
        assert!(near(at(&moving, 0.5), stepped_window(0.0)));
        assert!(near(at(&moving, 1.0), stepped_window(0.0)));
        let path = Path::new(stepped_window(0.0), stepped_window(1.0));
        let timing = Transition {
            longest: 2.0,
            out: 0.8,
        };
        let takes = timing.duration(&path);
        assert!((0.5..2.0).contains(&takes), "by its length: {takes}");
        for part in [0.1, 0.5, 0.9] {
            let shown = at(&moving, 1.0 + part * takes);
            let expected = path.at(ease(false, part));
            assert!(near(shown, expected), "{part}: {shown:?} for {expected:?}");
        }
        // And it's there when its time is up, and stays.
        assert!(near(at(&moving, 1.0 + takes), stepped_window(1.0)));
        assert!(near(at(&moving, 4.5), stepped_window(1.0)));
    }

    #[test]
    fn a_move_that_meets_another_starts_from_where_the_view_is() {
        use crate::zoom::{Path, Transition};
        let moving = build(STEPPED, &[MOVES]).unwrap();
        let at = |time: f64| window(&view_for(&moving, &Inputs::at(time), 200, 200).unwrap());
        let timing = Transition {
            longest: 2.0,
            out: 0.8,
        };
        // The move to the second circle starts at 5 and the third's beat at 5.25, before it's
        // there.
        let second = timing.duration(&Path::new(stepped_window(1.0), stepped_window(2.0)));
        assert!(second > 0.25);
        let (before, after) = (at(5.25 - 1e-4), at(5.25 + 1e-4));
        let apart = (before[0] - after[0]).hypot(before[1] - after[1]) / before[2];
        assert!(
            apart < 1e-2,
            "no jump on the way: {before:?} then {after:?}"
        );
        assert!(
            crate::zoom::differ(before, stepped_window(2.0)),
            "not there yet"
        );
        // It ends at the third, and the way back out is quicker than the sheet's longest.
        assert!(near(at(5.25 + 2.0), stepped_window(3.0)));
        assert!(near(at(11.25), stepped_window(3.0)));
        assert!(crate::zoom::differ(at(11.25 + 0.7), stepped_window(0.0)));
        assert!(near(at(11.25 + 0.8), stepped_window(0.0)));
    }

    #[test]
    fn a_reader_who_holds_the_beat_gets_the_view_asked_for() {
        // Their move is the host's, from what's on screen, so the frame's own is where it ends.
        let moving = build(STEPPED, &[MOVES]).unwrap();
        let held = Inputs {
            time: 1.2,
            params: vec![("beat".to_string(), 1.0)],
        };
        let v = window(&view_for(&moving, &held, 200, 200).unwrap());
        assert!(near(v, stepped_window(1.0)), "{v:?}");
    }

    #[test]
    fn a_figure_that_plays_works_out_only_what_time_moves() {
        let read = |path: &str| {
            let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/");
            std::fs::read_to_string(format!("{corpus}{path}")).unwrap()
        };
        // The figure's steps are a reader's to take, so here time is given them too, as
        // `031-newton-zoom` gives it its own.
        let document = read("032-newton-doyle/newton-doyle.pen");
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
        let figure = crate::compose(
            &document.replacen(turn, &format!("{played}{turn}"), 1),
            &[&read("theme.style"), &read("032-newton-doyle/plain.style")],
        )
        .unwrap();
        let bindings: usize = figure
            .panels
            .iter()
            .map(|p| p.figure.scene.bindings.len())
            .sum();
        // What a page asks of a frame: each view, the frame, and where the handles are.
        let frame = |time: f64, params: &[(&str, f64)]| {
            let mut inputs = held(params);
            inputs.time = time;
            let (width, height) = (812, 810);
            let before = eval::WORKED.get();
            for (i, panel) in figure.panels.iter().enumerate() {
                let [_, _, w, h] = figure.rect_px(i, width, height);
                unturned(&panel.figure, &inputs, w, h).unwrap();
                handle_places(&panel.figure, &inputs, w, h).unwrap();
            }
            let text = crate::terms::Estimate;
            figure
                .prepare(&inputs, width, height, 1.0, None, &text)
                .unwrap();
            eval::WORKED.get() - before
        };
        // In the pause after the fourth move, which is as near the ones before it as a move is
        // long, so where the view is goes back through every beat to the first. Nothing moves,
        // and most of a frame is what the last one was. It was 76 times over every binding.
        for params in [&[][..], &[("k", 0.0)], &[("k", 0.0), ("turn", 0.3)]] {
            frame(13.2, params);
            for i in 1..6 {
                let worked = frame(13.2 + i as f64 / 60.0, params);
                assert!(
                    worked < bindings / 2,
                    "{params:?}, frame {i}: {worked} of {bindings} bindings"
                );
            }
        }
        // And a reader's turn of a figure that has played and is paused there.
        frame(13.3, &[("turn", 0.0)]);
        for i in 1..6 {
            let worked = frame(13.3, &[("turn", 0.1 * i as f64)]);
            assert!(worked < bindings, "turn {i}: {worked} of {bindings}");
        }
    }

    #[test]
    fn a_transition_is_a_time_in_seconds() {
        let sheet = |s: &str| build(STEPPED, &[s]).map(|f| f.scene.viewport.transition);
        let timing = |longest, out| Some(crate::zoom::Transition { longest, out });
        assert_eq!(
            sheet("style panel { transition: 2 }").unwrap(),
            timing(2.0, 2.0)
        );
        assert_eq!(sheet(MOVES).unwrap(), timing(2.0, 0.8));
        // A way out can't take longer than the longest.
        assert_eq!(
            sheet("style panel { transition: 1; transition_out: 3 }").unwrap(),
            timing(1.0, 1.0)
        );
        // `none` takes back an earlier rule's, as in CSS, and no time is no move.
        let none = "style panel { transition: none; transition_out: none }";
        assert_eq!(
            build(STEPPED, &[MOVES, none])
                .unwrap()
                .scene
                .viewport
                .transition,
            None
        );
        assert_eq!(sheet("style panel { transition: 0 }").unwrap(), None);
        for (rule, says) in [
            (
                "transition: 2px",
                "`transition` is a time in seconds, with no unit, as a beat's length is",
            ),
            (
                "transition_out: 1",
                "`transition_out` is how long a `transition` takes to a wider view, and this sheet has no `transition`",
            ),
            (
                "transition: -1",
                "a view's `transition` can't take less than no time",
            ),
            (
                "transition: time",
                "a view's `transition` must be constant, and it uses `time`",
            ),
        ] {
            let error = sheet(&format!("style panel {{ {rule} }}")).unwrap_err();
            assert_eq!(error.message, says, "{rule}");
        }
    }

    #[test]
    fn a_fit_view_keeps_the_frames_shape() {
        let f = build(FITTED, &[]).unwrap();
        let v = view_for(&f, &Inputs::at(0.0), 200, 100).unwrap();
        assert_eq!((v.x, v.y), ([-2.0, 2.0], [-1.0, 1.0]));
    }

    #[test]
    fn too_many_vertices_fail_loudly() {
        let parts: Vec<String> = (0..600).map(|i| format!("({i}, 0)")).collect();
        let doc = format!("region r = {}", parts.join(", "));
        let f = build(&doc, &[]).unwrap();
        let err = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap_err();
        assert!(err.message.contains("the limit is"), "{err}");
    }

    #[test]
    fn polygon_distance_is_exact_and_signed() {
        let doc = "viewport { x: 0..100, y: 0..100 }
                   region r = (10, 10), (30, 10), (30, 30), (10, 30)";
        let f = build(doc, &[]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
        // In device pixels, y is flipped: the square spans y 70 to 90.
        let (d, _) = polygon_distance(&p.geometry, 0, 20.0, 80.0);
        assert_eq!(d, -10.0);
        let (d, n) = polygon_distance(&p.geometry, 0, 40.0, 80.0);
        assert_eq!(d, 10.0);
        assert_eq!(n, (1.0, 0.0));
    }

    /// Both orientations of a region fill the same: winding is nonzero either way.
    #[test]
    fn region_winding_is_orientation_independent() {
        let doc = "viewport { x: 0..100, y: 0..100 }
                   region r = (10, 30), (30, 30), (30, 10), (10, 10)";
        let f = build(doc, &[]).unwrap();
        let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
        assert!(polygon_distance(&p.geometry, 0, 20.0, 80.0).0 < 0.0);
    }
}
