//! Turns marks into lines of stroke segments, each by its own form's fast path, and
//! defines their coverage. The GPU pass in `wgsl::COVERAGE_SHADER` and `rasterize`
//! here implement the same coverage.
//!
//! Segments overlap at joints, so coverage combines by maximum. That keeps a joint
//! from darkening where two segments both cover it.

use crate::Figure;
use crate::compile::CONSTANTS;
use crate::error::Error;
use crate::eval::{self, Env};
use crate::fast;
use crate::frame::{self, DEFAULT_STROKE_WIDTH};
use crate::ir::{Arc, Branch, Expr, Form, Part, Shape, Viewport};
use crate::style::{Cap, MarkStyle, SELF_SCALE, SELF_T, SELF_Z};
use crate::trace::Polyline;

pub const FLOATS_PER_SEGMENT: usize = 12;
/// More than this in one collection is surely a mistake in its ranges.
const MANY_LIMIT: usize = 200_000;
/// A circle smaller than this, in device pixels, doesn't show.
const MIN_CIRCLE_PX: f64 = 0.35;
const MAX_CIRCLE_PIECES: usize = 1440;
const DEFAULT_ARROW_HEAD: f64 = 14.0;
/// An arrow head's half width, as a fraction of its length.
const ARROW_HEAD_WIDE: f64 = 0.45;
/// Grid cell size for tracing an implicit curve, in device pixels.
pub const CELL_PX: f64 = 6.0;
/// How far a chord may stray from a parametric curve, in device pixels.
pub const FLATNESS_PX: f64 = 0.05;
const INITIAL_INTERVALS: usize = 32;
const MAX_DEPTH: usize = 8;
/// A span that's still far longer than the frame, and not past one edge of it, is halved without
/// counting toward `MAX_DEPTH`, this many times at most: in a view a ten-millionth as wide as the
/// curve's range, the part in sight is found first and made flat after. All of a curve's spans
/// share `FREE_HALVINGS`, so one that crosses the frame again and again can't run away.
const FREE_DEPTH: usize = 48;
const FREE_HALVINGS: usize = 4096;
/// A chord still this far from flat at the deepest subdivision isn't the curve bending. The curve
/// has gone through infinity or jumped, so the two ends aren't joined.
const JUMP_PX: f64 = 2.0;
/// How far to chase the point where a curve stops existing: 2⁻²⁴ of a starting interval.
const EDGE_DEPTH: usize = 24;
/// How many times a span with no point at either end is halved, looking for a piece inside it.
const GAP_DEPTH: usize = 3;

/// The fraction of a pixel on the near side of a straight edge: the exact box
/// filter. `t` is the edge's signed offset from the pixel center along unit normal
/// `n`, in pixels. A diagonal edge ramps over √2 pixels, not one, and thin strokes
/// are the difference of two of these.
pub fn box_coverage(t: f64, nx: f64, ny: f64) -> f64 {
    let (u, v) = (nx.abs().min(ny.abs()), nx.abs().max(ny.abs()));
    let (a, b) = ((v - u) / 2.0, (v + u) / 2.0);
    let at = t.abs();
    if at >= b {
        return if t > 0.0 { 1.0 } else { 0.0 };
    }
    if at <= a {
        return 0.5 + t / v;
    }
    let tail = (b - at) * (b - at) / (2.0 * u * v);
    if t > 0.0 { 1.0 - tail } else { tail }
}

/// A parametric curve's samples. Where its point doesn't exist the curve has a gap, so it
/// can come in pieces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sampled {
    pub pieces: Vec<Vec<[f64; 2]>>,
    /// The parameter at each point of each piece.
    pub params: Vec<Vec<f64>>,
    /// Whether the point exists across the whole range, as far as sampling can tell.
    pub complete: bool,
}

/// Samples a parametric curve directly, subdividing until chords are flat enough. No
/// field is involved, which is the point of keeping this form as written.
pub fn sample_arc(
    arc: &Arc,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
) -> Result<Sampled, Error> {
    sample_within(arc, env, view, width, height, false, FLATNESS_PX)
}

/// `sample_arc`, with chords that may stray `flatness` device pixels from the curve: a region's
/// outline, which a frame samples coarser when its regions are too many vertices to fill.
pub fn sample_arc_within(
    arc: &Arc,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    flatness: f64,
) -> Result<Sampled, Error> {
    sample_within(arc, env, view, width, height, false, flatness)
}

/// A curve's point, resolved once for every sample of it, and for every instance of a collection
/// of it: resolving is the cost of many samples, and a collection can be thousands of curves.
struct ArcProgram {
    /// The point laid out to run at one sample after another, where it can be: its two
    /// coordinates, for a loop that sets the curve's parameter. It's all a frame needs of the
    /// point, so a collection keeps it for the next one.
    fast: Option<fast::Program>,
    /// And where it can't, the point as it resolved, for `fast::run` or for `eval`.
    slow: Option<Slow>,
    /// The names that differ from one instance to the next, which `bind` reads again.
    locals: Vec<String>,
    /// Where the tape is staged to work a point out again from what it kept before the view's
    /// turn was read: how many numbers it keeps of a point, and the tape's shape.
    staged: Option<(usize, u64)>,
}

/// A point that isn't a tape's to work out.
struct Slow {
    slots: fast::Slots,
    var: u32,
    point: [Option<fast::Node>; 2],
    locals: Vec<u32>,
}

/// The names a view's turn is read by: what a point in space is drawn through.
const VIEW_TURN: [&str; 2] = [crate::compile::VIEW_YAW, crate::compile::VIEW_PITCH];

/// The most numbers kept of a point from before the view's turn. A point in space is three.
const STAGED_MOST: usize = 4;

impl ArcProgram {
    /// `locals` are a collection's variables and `with` names. Every other name keeps the value
    /// it has in `env`, so they have to be all that changes between the curves this is used for.
    fn new<'a>(arc: &Arc, env: &Env, locals: impl Iterator<Item = &'a String>) -> Self {
        Self::staged(arc, env, locals, &[])
    }

    /// `new`, with the tape staged so that the names in `late` are read last: see `staged`.
    fn staged<'a>(
        arc: &Arc,
        env: &Env,
        locals: impl Iterator<Item = &'a String>,
        late: &[&str],
    ) -> Self {
        #[cfg(test)]
        RESOLVED.set(RESOLVED.get() + 1);
        let mut slots = fast::Slots::new();
        let locals: Vec<String> = locals.cloned().collect();
        let local_slots: Vec<u32> = locals.iter().map(|name| slots.variable(name)).collect();
        let var = slots.variable(&arc.var);
        let point = [
            fast::compile(&arc.point[0], &mut slots, env),
            fast::compile(&arc.point[1], &mut slots, env),
        ];
        let mut fast = match &point {
            [Some(x), Some(y)] => fast::Program::laid(&slots, &[&[x, y]], &[var], &local_slots),
            _ => None,
        };
        if let Some(program) = fast.as_mut().filter(|_| !late.is_empty()) {
            program.stage(0, late);
        }
        let slow = fast.is_none().then_some(Slow {
            slots,
            var,
            point,
            locals: local_slots,
        });
        Self::of(fast, slow, locals)
    }

    /// A point's tape from an earlier frame, with this frame's values: what `staged` would make
    /// of the same curve now. None if a name it reads has no value now, and then it isn't a tape.
    fn kept<'a>(
        mut program: fast::Program,
        env: &Env,
        locals: impl Iterator<Item = &'a String>,
    ) -> Option<Self> {
        program
            .refresh(env)
            .then(|| Self::of(Some(program), None, locals.cloned().collect()))
    }

    fn of(fast: Option<fast::Program>, slow: Option<Slow>, locals: Vec<String>) -> Self {
        let staged = fast.as_ref().and_then(|program| {
            let kept = program.staged(0).filter(|kept| *kept <= STAGED_MOST)?;
            Some((kept, program.shape(0)))
        });
        Self {
            fast,
            slow,
            locals,
            staged,
        }
    }

    /// Takes this instance's values. False if one has none, and then this isn't for it.
    fn bind(&mut self, env: &Env) -> bool {
        for (k, name) in self.locals.iter().enumerate() {
            let Some(value) = env.get(name) else {
                return false;
            };
            if let Some(program) = &mut self.fast {
                program.set_local(k, value);
            }
            if let Some(slow) = &mut self.slow {
                slow.slots.set(slow.locals[k], value);
            }
        }
        if let Some(program) = &mut self.fast {
            program.settle();
        }
        true
    }

    /// Whether the curve is known to stay past one edge of the frame, by more than `reach` device
    /// pixels, all the way along `range`: the test `push_line` makes of a line's points, made of
    /// the curve's range (`range.rs`), which holds every point a sampling of it could find. False
    /// where that can't be told.
    fn past_an_edge(
        &mut self,
        range: [f64; 2],
        view: &Viewport,
        width: u32,
        height: u32,
        reach: f64,
    ) -> bool {
        if EVERY_CURVE.get() {
            return false;
        }
        let Some(program) = &mut self.fast else {
            return false;
        };
        let block = [[range[0].min(range[1]), range[0].max(range[1])]];
        if !program.bound(0, &block) {
            return false;
        }
        let (Some(x), Some(y)) = (program.range(0, 0), program.range(0, 1)) else {
            return false;
        };
        // A device coordinate rises or falls with its own, so the range's ends are its ends.
        let ends = [
            frame::device(x.lo, y.lo, view, width, height),
            frame::device(x.hi, y.hi, view, width, height),
        ];
        let (least, most) = (
            [ends[0].0.min(ends[1].0), ends[0].1.min(ends[1].1)],
            [ends[0].0.max(ends[1].0), ends[0].1.max(ends[1].1)],
        );
        let frame = [width as f64, height as f64];
        (0..2).any(|axis| -most[axis] > reach || least[axis] - frame[axis] > reach)
    }
}

/// How many blocks of one run of a collection's curves are given a range before the rest are left
/// to be sampled: what a run costs where nothing can be told of it.
const FAMILY_BLOCKS: usize = 64;

/// A run of a collection's curves, the ones its last variable counts through, as one point of
/// two variables: the curve's parameter and that variable. A range of it over a block of the two
/// says of many curves at once that a stretch of each stays off the frame, which is most of a
/// grid at every scale: its coarse levels have a line or two in a view, of a hundred each.
struct Family {
    /// The point's two coordinates, for a loop that sets the curve's parameter and the count.
    program: fast::Program,
    /// The names that differ from one run to the next, which `bind` reads again.
    locals: Vec<String>,
}

impl Family {
    /// `locals` are the collection's other variables and its `with` names, none of which reads
    /// `count`, the last variable. None where the point isn't a tape's to work out.
    fn new<'a>(
        arc: &Arc,
        env: &Env,
        locals: impl Iterator<Item = &'a String>,
        count: &str,
    ) -> Option<Self> {
        #[cfg(test)]
        RESOLVED.set(RESOLVED.get() + 1);
        let mut slots = fast::Slots::new();
        let locals: Vec<String> = locals.cloned().collect();
        let local_slots: Vec<u32> = locals.iter().map(|name| slots.variable(name)).collect();
        let vars = [slots.variable(&arc.var), slots.variable(count)];
        let x = fast::compile(&arc.point[0], &mut slots, env)?;
        let y = fast::compile(&arc.point[1], &mut slots, env)?;
        let program = fast::Program::laid(&slots, &[&[&x, &y]], &vars, &local_slots)?;
        Some(Self { program, locals })
    }

    /// A run's tape from an earlier frame, with this frame's values, as `ArcProgram::kept` is.
    fn kept<'a>(
        mut program: fast::Program,
        env: &Env,
        locals: impl Iterator<Item = &'a String>,
    ) -> Option<Self> {
        let locals = locals.cloned().collect();
        program.refresh(env).then_some(Self { program, locals })
    }

    /// Takes this run's values. False if one has none, and then nothing is told of the run.
    fn bind(&mut self, env: &Env) -> bool {
        for (k, name) in self.locals.iter().enumerate() {
            match env.get(name) {
                Some(value) => self.program.set_local(k, value),
                None => return false,
            }
        }
        self.program.settle();
        true
    }

    /// Which of the curves counted `from..=to` are known to draw nothing, each over `range` of its
    /// parameter, in a stroke that reaches `reach` device pixels from its line as `push_spots`
    /// has it.
    ///
    /// A curve's samples start `INITIAL_INTERVALS` stretches apart and every chord of it is within
    /// one of those, so a stretch whose range is past one edge of the frame by more than the
    /// reach has no chord that `within` keeps. A curve all of whose stretches are, draws nothing.
    /// The stretches needn't be past the same edge, which is what tells of a line that crosses a
    /// turned view's corner far off. Blocks are halved in whichever variable their range leans
    /// on more, while they're bigger than the frame and what's left of `FAMILY_BLOCKS` allows.
    #[allow(clippy::too_many_arguments)]
    fn empties(
        &mut self,
        range: [f64; 2],
        from: i64,
        to: i64,
        view: &Viewport,
        width: u32,
        height: u32,
        reach: f64,
    ) -> Vec<bool> {
        let many = (to - from + 1) as usize;
        let mut known = vec![0usize; many];
        let frame = [width as f64, height as f64];
        let scale = [
            (frame[0] / (view.x[1] - view.x[0])).abs(),
            (frame[1] / (view.y[1] - view.y[0])).abs(),
        ];
        // A block: curves `[0]..[1]` of the run and first stretches `[2]..[3]`, each up to its end.
        let mut blocks = std::collections::VecDeque::from([[0, many, 0, INITIAL_INTERVALS]]);
        let mut left = FAMILY_BLOCKS;
        while let Some(at) = blocks.pop_front() {
            if left == 0 {
                break;
            }
            left -= 1;
            let ends = [
                first_param(range[0], range[1], at[2]),
                first_param(range[0], range[1], at[3]),
            ];
            let block = [
                [ends[0].min(ends[1]), ends[0].max(ends[1])],
                [
                    (from + at[0] as i64) as f64,
                    (from + at[1] as i64 - 1) as f64,
                ],
            ];
            let found = match self.program.bound(0, &block) {
                true => self.program.range(0, 0).zip(self.program.range(0, 1)),
                false => None,
            };
            let mut leans = [1.0, 1.0];
            if let Some((x, y)) = found {
                // A device coordinate rises or falls with its own, so the range's ends are its.
                let ends = [
                    frame::device(x.lo, y.lo, view, width, height),
                    frame::device(x.hi, y.hi, view, width, height),
                ];
                let (least, most) = (
                    [ends[0].0.min(ends[1].0), ends[0].1.min(ends[1].1)],
                    [ends[0].0.max(ends[1].0), ends[0].1.max(ends[1].1)],
                );
                // As `within` has an edge: a chord with both ends past it has nothing kept.
                if (0..2).any(|k| most[k] + reach < 0.0 || least[k] > frame[k] + reach) {
                    for count in &mut known[at[0]..at[1]] {
                        *count += at[3] - at[2];
                    }
                    continue;
                }
                // One no bigger than the frame and what's around it has little left to tell.
                if (0..2).all(|k| most[k] - least[k] <= frame[k] + 2.0 * reach) {
                    continue;
                }
                let (x, y) = (x.leans(), y.leans());
                leans = [0, 1].map(|v| x[v] * scale[0] + y[v] * scale[1]);
            }
            let (curves, stretches) = (at[1] - at[0], at[3] - at[2]);
            let by_stretch = match (curves > 1, stretches > 1) {
                (true, true) => leans[0] >= leans[1],
                (false, true) => true,
                (true, false) => false,
                (false, false) => continue,
            };
            if by_stretch {
                let middle = at[2] + stretches / 2;
                blocks.push_back([at[0], at[1], at[2], middle]);
                blocks.push_back([at[0], at[1], middle, at[3]]);
            } else {
                let middle = at[0] + curves / 2;
                blocks.push_back([at[0], middle, at[2], at[3]]);
                blocks.push_back([middle, at[1], at[2], at[3]]);
            }
        }
        known.iter().map(|k| *k == INITIAL_INTERVALS).collect()
    }
}

#[cfg(test)]
thread_local! {
    /// How many curves this thread has sampled, for tests of what a collection leaves out.
    static SAMPLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times this thread has resolved a collection's point, for one curve or a run.
    static RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many first points this thread has worked out whole, and how many from what was kept
    /// of them before the view's turn, for tests of what a turn costs.
    static WORKED: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

thread_local! {
    /// Whether a collection made on this thread samples every one of its curves.
    static EVERY_CURVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with every collection it draws sampling each of its curves, and not only those that
/// might reach the frame. For tests, which hold the two to the same strokes: a figure has no use
/// for it.
#[doc(hidden)]
pub fn with_every_curve<T>(f: impl FnOnce() -> T) -> T {
    let before = EVERY_CURVE.replace(true);
    let made = f();
    EVERY_CURVE.set(before);
    made
}

/// One curve's part of what a collection keeps: its `FIRSTS` points, and where the curve's tape
/// is staged, a row for each of what the point was worked out from, and a row's length.
struct First<'a> {
    points: &'a mut [[f64; 2]],
    before: Option<(&'a mut [f64], usize)>,
}

/// The points every sampling of a curve starts from, whatever the view: its first samples, and
/// the middle of each stretch between them. Kept from one frame to the next for a collection's
/// curves, they're worked out once while nothing they read changes.
pub(crate) const FIRSTS: usize = 2 * INITIAL_INTERVALS + 1;
/// A point that hasn't been worked out, and one the curve doesn't have, among kept points.
const UNKNOWN: [f64; 2] = [f64::NAN, 0.0];
const NO_POINT: [f64; 2] = [f64::NAN, 1.0];
/// How many of a collection's curves have their first points kept: a megabyte a thousand.
const FIRSTS_KEPT: usize = 4096;

/// `sample_arc`. With `frame_only`, a piece that's off the frame isn't refined, since nothing
/// there shows. Its length comes out shorter, so that's not for what measures along the line.
fn sample_within(
    arc: &Arc,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    frame_only: bool,
    flatness: f64,
) -> Result<Sampled, Error> {
    let mut program = ArcProgram::new(arc, env, std::iter::empty());
    sample_with(
        &mut program,
        None,
        arc,
        env,
        view,
        width,
        height,
        frame_only,
        flatness,
    )
}

/// The parameter at a curve's first sample `i`, of the `INITIAL_INTERVALS + 1` its range starts
/// with. Each from the nearer bound, so a range from 1e17 still ends at its own end.
fn first_param(lo: f64, hi: f64, i: usize) -> f64 {
    match 2 * i <= INITIAL_INTERVALS {
        true => lo + (hi - lo) * i as f64 / INITIAL_INTERVALS as f64,
        false => hi - (hi - lo) * (INITIAL_INTERVALS - i) as f64 / INITIAL_INTERVALS as f64,
    }
}

/// `sample_within`, with the curve's point already resolved.
#[allow(clippy::too_many_arguments)]
fn sample_with(
    program: &mut ArcProgram,
    mut firsts: Option<First<'_>>,
    arc: &Arc,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    frame_only: bool,
    flatness: f64,
) -> Result<Sampled, Error> {
    #[cfg(test)]
    SAMPLED.set(SAMPLED.get() + 1);
    let (lo, hi) = (
        eval::real(&arc.range[0], env)?,
        eval::real(&arc.range[1], env)?,
    );
    // A range can run down as well as up, as `0..t` does for an angle that's negative, and
    // it's drawn from its first bound either way.
    if hi == lo {
        return Ok(Sampled {
            pieces: Vec::new(),
            params: Vec::new(),
            complete: true,
        });
    }
    let ArcProgram { fast, slow, .. } = program;
    // Only what the fast way leaves to `eval` needs its own values to change.
    let mut slow_env: Option<Env> = None;
    // The point at `t`. With a `row`, which is only for a staged tape: from what the row keeps
    // of the point, if it does, and if not the row is given what this run can keep.
    let mut at = |t: f64, row: Option<&mut [f64]>| -> Result<Option<[f64; 2]>, Error> {
        if let Some(program) = fast {
            match row {
                Some(row) if row[0] == 1.0 => program.run_late(0, &row[1..]),
                row => {
                    program.set(0, t);
                    program.run(0);
                    if let Some(row) = row {
                        row[0] = 1.0;
                        program.early(0, &mut row[1..]);
                    }
                }
            }
            let (x, y) = (program.out(0, 0), program.out(0, 1));
            // A point at infinity, such as a pole, isn't a point to draw through.
            return Ok((x.is_finite() && y.is_finite()).then_some([x, y]));
        }
        if let Some(Slow {
            slots,
            var,
            point: [Some(x), Some(y)],
            ..
        }) = slow
        {
            slots.set(*var, t);
            match (fast::run(x, slots), fast::run(y, slots)) {
                // A point at infinity, such as a pole, isn't a point to draw through.
                (Ok(x), Ok(y)) => return Ok((x.is_finite() && y.is_finite()).then_some([x, y])),
                (Err(fast::Stop::Absent), _) | (_, Err(fast::Stop::Absent)) => return Ok(None),
                // `eval` says what's wrong.
                _ => {}
            }
        }
        let slow_env = slow_env.get_or_insert_with(|| env.clone());
        slow_env.set(&arc.var, t);
        let point = eval::real(&arc.point[0], slow_env)
            .and_then(|x| Ok([x, eval::real(&arc.point[1], slow_env)?]));
        match point {
            Ok(p) => Ok(p.iter().all(|v| v.is_finite()).then_some(p)),
            Err(e) if e.absent => Ok(None),
            Err(e) => Err(e),
        }
    };
    let device = |p: [f64; 2]| frame::device(p[0], p[1], view, width, height);

    struct Span {
        t0: f64,
        p0: Option<[f64; 2]>,
        t1: f64,
        p1: Option<[f64; 2]>,
        depth: usize,
        /// How many times it was halved for being long: see `FREE_DEPTH`.
        free: usize,
        /// Which of the first stretches it is, if it's one whole.
        first: Option<usize>,
    }
    // A first point, from those kept if it's there, and kept if there's somewhere to keep it.
    let mut at = |index: Option<usize>, t: f64| -> Result<Option<[f64; 2]>, Error> {
        let (Some(index), Some(kept)) = (index, firsts.as_mut()) else {
            return at(t, None);
        };
        let p = kept.points[index];
        if !p[0].is_nan() {
            return Ok(Some(p));
        }
        if p[1] == NO_POINT[1] {
            return Ok(None);
        }
        let row = kept.before.as_mut().map(|(rows, row)| {
            let from = index * *row;
            &mut rows[from..from + *row]
        });
        #[cfg(test)]
        {
            let late = usize::from(row.as_ref().is_some_and(|row| row[0] == 1.0));
            let mut worked = WORKED.get();
            worked[late] += 1;
            WORKED.set(worked);
        }
        let p = at(t, row)?;
        kept.points[index] = p.unwrap_or(NO_POINT);
        Ok(p)
    };
    let mut halvings = FREE_HALVINGS;
    let first = at(Some(0), lo)?;
    let mut current: Vec<[f64; 2]> = first.into_iter().collect();
    let mut current_at: Vec<f64> = first.map(|_| lo).into_iter().collect();
    let mut pieces = Vec::new();
    let mut params = Vec::new();
    let mut complete = first.is_some();
    let mut stack = Vec::new();
    let mut previous = first;
    let param = |i: usize| first_param(lo, hi, i);
    for i in 1..=INITIAL_INTERVALS {
        let t = param(i);
        let p = at(Some(i), t)?;
        stack.push(Span {
            t0: param(i - 1),
            p0: previous,
            t1: t,
            p1: p,
            depth: 0,
            free: 0,
            first: Some(i),
        });
        previous = p;
    }
    stack.reverse();
    // A curve with no point at any first sample is taken to have none, as one built on an absent
    // value has, and isn't looked into further.
    let any = stack
        .iter()
        .any(|span| span.p0.is_some() || span.p1.is_some());
    while let Some(span) = stack.pop() {
        let gap = span.p0.is_none() && span.p1.is_none();
        if gap {
            complete = false;
            // A piece can lie wholly between two first samples, as where a curve cut off at a
            // square's edge comes back across its corner, so a gap is looked into a few times
            // finer before it's left.
            if !any || span.depth >= GAP_DEPTH {
                continue;
            }
        }
        let tm = (span.t0 + span.t1) / 2.0;
        let pm = at(span.first.map(|i| INITIAL_INTERVALS + i), tm)?;
        if gap {
            for (t0, p0, t1, p1) in [(tm, pm, span.t1, None), (span.t0, None, tm, pm)] {
                stack.push(Span {
                    t0,
                    p0,
                    t1,
                    p1,
                    depth: span.depth + 1,
                    free: span.free,
                    first: None,
                });
            }
            continue;
        }
        let mut jump = false;
        let mut long = false;
        let divide = match (span.p0, span.p1, pm) {
            // Both ends exist, so this is the usual flatness test, unless the middle doesn't.
            (Some(p0), Some(p1), Some(pm)) => {
                let (a, b, m) = (device(p0), device(p1), device(pm));
                let stray = (m.0 - (a.0 + b.0) / 2.0).hypot(m.1 - (a.1 + b.1) / 2.0);
                // All three past the same edge, and by more than the curve bends here.
                let (w, h) = (width as f64, height as f64);
                let outside = (a.0.max(b.0).max(m.0) < -stray)
                    || (a.1.max(b.1).max(m.1) < -stray)
                    || (a.0.min(b.0).min(m.0) > w + stray)
                    || (a.1.min(b.1).min(m.1) > h + stray);
                let off = frame_only && outside;
                long = !outside
                    && stray > flatness
                    && span.free < FREE_DEPTH
                    && halvings > 0
                    && (a.0 - b.0).hypot(a.1 - b.1) > 2.0 * w.hypot(h);
                jump = !off && !long && stray > JUMP_PX && span.depth >= MAX_DEPTH;
                long || (!off && stray > flatness && span.depth < MAX_DEPTH)
            }
            // One end doesn't exist: close in on where the curve stops.
            _ => span.depth < EDGE_DEPTH,
        };
        if divide {
            let (depth, free) = match long {
                true => (span.depth, span.free + 1),
                false => (span.depth + 1, span.free),
            };
            halvings -= usize::from(long);
            stack.push(Span {
                t0: tm,
                p0: pm,
                t1: span.t1,
                p1: span.p1,
                depth,
                free,
                first: None,
            });
            stack.push(Span {
                t0: span.t0,
                p0: span.p0,
                t1: tm,
                p1: pm,
                depth,
                free,
                first: None,
            });
            continue;
        }
        match (span.p0, span.p1) {
            (Some(_), Some(p1)) if jump => {
                pieces.push(std::mem::take(&mut current));
                params.push(std::mem::take(&mut current_at));
                current = vec![p1];
                current_at = vec![span.t1];
            }
            (Some(_), Some(p1)) => {
                current.push(p1);
                current_at.push(span.t1);
            }
            (Some(_), None) => {
                complete = false;
                pieces.push(std::mem::take(&mut current));
                params.push(std::mem::take(&mut current_at));
            }
            (None, Some(p1)) => {
                complete = false;
                current = vec![p1];
                current_at = vec![span.t1];
            }
            (None, None) => {}
        }
    }
    pieces.push(current);
    params.push(current_at);
    params.retain(|piece| piece.len() >= 2);
    pieces.retain(|piece| piece.len() >= 2);
    Ok(Sampled {
        pieces,
        params,
        complete,
    })
}

/// Whether an expression can't change between frames: it uses no bindings or signals.
fn is_constant(e: &Expr) -> bool {
    let mut constant = true;
    e.visit_syms(&mut |s| constant &= CONSTANTS.contains(&s));
    constant
}

/// An implicit curve's lines: its field's, or each of its branches' one after another, since
/// each of those crosses zero where the curve's own field may only touch it. `programs` are
/// the traced fields as they were last resolved, and are left as they're resolved now, so a
/// collection's next curve, or the next frame, only gives them new values.
fn field_lines(
    (vars, field, grad, branches): (&[String; 2], &Expr, &[Expr; 2], &[Branch]),
    env: &Env,
    view: &Viewport,
    [width, height]: [u32; 2],
    reach: f64,
    programs: &mut Vec<Option<fast::Program>>,
) -> Result<Vec<Polyline>, Error> {
    let cols = (width as f64 / CELL_PX).ceil() as u32;
    let rows = (height as f64 / CELL_PX).ceil() as u32;
    // A stroke ends square across its line, so its end can come back as far as its half
    // width toward the frame, and a pixel more for its edge. Thin strokes need only the
    // one cell, as before.
    let margin = ((reach.max(0.0) + 1.0) / CELL_PX).ceil().max(1.0) as u32;
    let own = [(field, grad)];
    let traced: Vec<(&Expr, &[Expr; 2])> = match branches {
        [] => own.to_vec(),
        branches => branches.iter().map(|b| (&b.field, &b.grad)).collect(),
    };
    programs.resize_with(traced.len(), || None);
    let mut lines = Vec::new();
    for ((field, grad), program) in traced.into_iter().zip(programs) {
        lines.extend(crate::trace::trace_with(
            program, vars, field, grad, env, view, cols, rows, margin,
        )?);
    }
    Ok(lines)
}

/// The lines a mark's stroke follows, in world coordinates. A traced curve runs `reach` device
/// pixels past the frame, so a stroke that wide doesn't show where it ends.
pub fn lines(
    form: &Form,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    frame_only: bool,
    reach: f64,
) -> Result<Vec<Polyline>, Error> {
    lines_kept(form, env, view, width, height, frame_only, reach, None)
}

/// `lines`, for a figure's own mark: a field resolved for an earlier frame is used again.
#[allow(clippy::too_many_arguments)]
pub fn lines_kept(
    form: &Form,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    frame_only: bool,
    reach: f64,
    kept: Option<(&frame::Kept, usize)>,
) -> Result<Vec<Polyline>, Error> {
    match form {
        // A curve that knows its own path doesn't need tracing.
        Form::Field {
            line: Some(arc), ..
        } => lines(
            &Form::Parametric(arc.clone()),
            env,
            view,
            width,
            height,
            frame_only,
            reach,
        ),
        Form::Field {
            vars,
            field,
            grad,
            branches,
            ..
        } => {
            let mut programs = match kept {
                Some((kept, mark)) => kept.take_fields(mark, branches.len().max(1)),
                None => Vec::new(),
            };
            let size = [width, height];
            let curve = (vars, field, grad, branches.as_slice());
            let lines = field_lines(curve, env, view, size, reach, &mut programs);
            if let Some((kept, mark)) = kept {
                kept.keep_fields(mark, programs);
            }
            lines
        }
        Form::Parametric(arc) => {
            let mut program = ArcProgram::new(arc, env, std::iter::empty());
            arc_lines(
                &mut program,
                None,
                arc,
                env,
                view,
                width,
                height,
                frame_only,
            )
        }
        Form::Polyline { points, closed } => {
            let mut world = Vec::with_capacity(points.len() + 1);
            for p in points {
                world.push([eval::real(&p[0], env)?, eval::real(&p[1], env)?]);
            }
            if *closed {
                world.push(world[0]);
            }
            Ok(vec![Polyline {
                points: world,
                closed: *closed,
                params: Vec::new(),
            }])
        }
        Form::Region(parts) => {
            let mut world = Vec::new();
            for part in parts {
                match part {
                    Part::Point(p) => {
                        world.push([eval::real(&p[0], env)?, eval::real(&p[1], env)?]);
                    }
                    Part::Arc(arc) => {
                        let sampled = sample_arc(arc, env, view, width, height)?;
                        world.extend(sampled.pieces.into_iter().flatten());
                    }
                }
            }
            if world.is_empty() {
                return Ok(Vec::new());
            }
            world.push(world[0]);
            Ok(vec![Polyline {
                points: world,
                closed: true,
                params: Vec::new(),
            }])
        }
        // One line from its first piece to its last. Where an arc's point doesn't exist the
        // line has a gap, as the arc drawn alone has, and nothing is drawn across it.
        Form::Path(parts) => {
            let mut found = Vec::new();
            let mut world: Vec<[f64; 2]> = Vec::new();
            let mut flush = |world: &mut Vec<[f64; 2]>| {
                if world.len() > 1 {
                    found.push(Polyline {
                        points: std::mem::take(world),
                        closed: false,
                        params: Vec::new(),
                    });
                }
                world.clear();
            };
            for part in parts {
                match part {
                    Part::Point(p) => {
                        world.push([eval::real(&p[0], env)?, eval::real(&p[1], env)?]);
                    }
                    Part::Arc(arc) => {
                        let sampled = sample_arc(arc, env, view, width, height)?;
                        if !sampled.complete {
                            flush(&mut world);
                        }
                        for (k, piece) in sampled.pieces.into_iter().enumerate() {
                            if k > 0 {
                                flush(&mut world);
                            }
                            world.extend(piece);
                        }
                        if !sampled.complete {
                            flush(&mut world);
                        }
                    }
                }
            }
            flush(&mut world);
            Ok(found)
        }
        // An arrow is built in device pixels, where its head has its size.
        Form::Dot(_)
        | Form::Label { .. }
        | Form::Term { .. }
        | Form::Arrow { .. }
        | Form::Outline { .. }
        | Form::Many { .. } => Ok(Vec::new()),
    }
}

/// What `build` makes: one segment list per line stroke, in mark order, and for a collection whose
/// lines each have their own color, which color each of its segments is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Built {
    pub strokes: Vec<Vec<f32>>,
    /// Per line stroke, one number per segment: its row of `colors`, plus one. Empty for a stroke
    /// in one color, which the shader works out itself.
    pub inks: Vec<Vec<f32>>,
    /// The linear color of each instance's line, four floats each, the last unused.
    pub colors: Vec<f32>,
}

/// The color of the instance whose segments start at `before`, if it drew any: a row of `colors`,
/// which those segments name.
#[allow(clippy::too_many_arguments)]
fn ink(
    lets: &[(String, Expr)],
    shape: &Shape,
    style: &MarkStyle,
    env: &mut Env,
    before: usize,
    segments: &[f32],
    inks: &mut Vec<f32>,
    colors: &mut Vec<f32>,
) -> Result<(), Error> {
    let count = segments.len() / FLOATS_PER_SEGMENT;
    if segments.len() == before {
        return Ok(());
    }
    let Some(stroke) = &style.stroke else {
        return Ok(());
    };
    // Its `with` names, if the color reads one, which the fast way doesn't leave behind.
    let mut named = false;
    stroke.visit_syms(&mut |s| named |= lets.iter().any(|(name, _)| name == s));
    if named {
        instance(lets, shape, env)?;
    }
    let [r, g, b] = eval::color(stroke, env)?;
    colors.extend_from_slice(&[r as f32, g as f32, b as f32, 0.0]);
    inks.resize(count, (colors.len() / 4) as f32);
    Ok(())
}

/// Builds one segment list per line stroke, in mark order, in device pixels, using a curve's
/// lines from `traced` where it's already been traced:
/// `x0 y0 x1 y1  r0 r1 s0 s1  dash_on dash_period line_length 0`. `s0` and `s1` are how far
/// along its line each end is and `line_length` is where the line ends, measured alike, as
/// `push_spots` says. A nonzero length clips coverage to the line's arc length, so it ends square
/// as in SVG, even where an earlier segment's round joint would overhang the end.
#[allow(clippy::too_many_arguments)]
pub fn build(
    figure: &Figure,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    dpr: f64,
    shown: &[bool],
    traced: &[Option<Vec<Polyline>>],
) -> Result<Built, Error> {
    let mut layers = Vec::new();
    let mut inks = Vec::new();
    let mut colors = Vec::new();
    for (i, (mark, style)) in figure
        .scene
        .marks
        .iter()
        .zip(&figure.styles.marks)
        .enumerate()
    {
        if !style.stroke_is_line(&mark.form) {
            continue;
        }
        let mut segments = Vec::new();
        let mut layer_inks = Vec::new();
        let inked = crate::style::inked(mark, style);
        // An absent mark keeps its layer, empty, so the rest stay where the shader expects.
        if !shown[i] {
            layers.push(segments);
            inks.push(layer_inks);
            continue;
        }
        let to_device = |p: [f64; 2]| {
            let (x, y) = frame::device(p[0], p[1], view, width, height);
            [x, y]
        };
        let size = [width as f64, height as f64];
        if let Form::Many {
            vars,
            lets,
            shape: shape @ Shape::Curves(arc),
        } = &mark.form
        {
            let mut local = env.clone();
            local.set(SELF_SCALE, width as f64 / (view.x[1] - view.x[0]) / dpr);
            let mut count = 0;
            // Each curve's first points, kept while nothing the collection reads changes. A trim
            // moves a curve's range with the style, so a trimmed one's aren't kept.
            let reads = |e: &Expr, name: &str| {
                let mut found = false;
                e.visit_syms(&mut |s| found |= s == name);
                found
            };
            // And where only the curves' point reads the view's turn, as a point in space does,
            // what each first point was worked out from before it did: the same while the rest
            // of what the collection reads is.
            let turn = {
                let rest = arc.range.iter().chain(lets.iter().map(|(_, e)| e));
                let mut rest = rest.chain(vars.iter().flat_map(|(_, range)| range));
                let own = !rest.any(|e| VIEW_TURN.iter().any(|name| reads(e, name)));
                &VIEW_TURN[..if own { VIEW_TURN.len() } else { 0 }]
            };
            let (key, before) = match style.trim {
                Some(_) => (None, None),
                None => {
                    let exprs = arc.point.iter().chain(&arc.range);
                    let exprs = exprs.chain(lets.iter().map(|(_, e)| e));
                    let exprs = exprs.chain(vars.iter().flat_map(|(_, range)| range));
                    let (key, before) = figure.kept.key_but(i, exprs, env, turn);
                    (Some(key), before)
                }
            };
            let turn = &turn[..if before.is_some() { turn.len() } else { 0 }];
            let mut firsts = match &key {
                Some(key) => figure.kept.take_firsts(i, key, before.as_deref()),
                None => frame::Firsts::default(),
            };
            let mut index = 0;
            // The point as the last frame resolved it, for one curve and for a run of them. The
            // expressions are the mark's own, so only the values they read have changed.
            let [mut point_before, mut family_before] = match &key {
                Some(_) => figure.kept.take_points(i),
                None => [None, None],
            };
            // Resolved at the first instance, when its names have values, and used for the rest.
            let mut program: Option<ArcProgram> = None;
            // A width that's the same all along a curve says before it's sampled whether there's
            // anything to draw: a collection can hold more curves than a frame shows, as a grid
            // at every scale does.
            let width_first = style
                .width
                .as_ref()
                .filter(|_| style.head.is_none() && !style.width_varies_along());
            // And with it, how far the stroke reaches from its curve, which says whether a curve
            // that's known to stay off the frame could draw anything. One whose style reads a
            // depth it hasn't got is left to say so.
            let even = style.head.is_none()
                && !style.width_varies_along()
                && (!style.reads_depth() || arc.depth.is_some());
            // What a run of the last variable's curves has alike, where nothing but the curve's
            // point reads that variable: whether there's anything to draw of them, and which are
            // known to stay off the frame. Worked out at a run's first curve, as that curve
            // would have.
            enum Run {
                Nothing,
                Some(Vec<bool>),
                Any,
            }
            let (outer, last) = match vars.split_last() {
                Some((last, outer)) => (outer, Some(last)),
                None => (&vars[..], None),
            };
            let alike = !EVERY_CURVE.get()
                && last.is_some_and(|(var, _)| {
                    let exprs = lets.iter().map(|(_, e)| e).chain(&arc.range);
                    !exprs.chain(width_first).any(|e| reads(e, var))
                });
            // A stroke that's the same all along, and reads nothing where it is, has only its
            // width to work out, so one that's known to draw nothing can be left out whole.
            let plain = even
                && style.ink().is_none()
                && !style.reads_depth()
                && style.dash.is_none()
                && style.trim.is_none();
            let mut family: Option<Option<Family>> = None;
            let mut one = |env: &mut Env, at: usize, index: usize| -> Result<(), Error> {
                if instance(lets, shape, env)?.is_none() {
                    return Ok(());
                }
                if let Some(w) = width_first
                    && pixels(w, env)? <= 0.0
                {
                    return Ok(());
                }
                // A range that doesn't exist for this one means there's no curve.
                for bound in &arc.range {
                    match eval::real(bound, env) {
                        Ok(_) => {}
                        Err(e) if e.absent => return Ok(()),
                        Err(e) => return Err(e),
                    }
                }
                let Some(arc) = trimmed(arc, style, env)? else {
                    return Ok(());
                };
                let before = segments.len();
                let names = vars
                    .iter()
                    .map(|(v, _)| v)
                    .chain(lets.iter().map(|(v, _)| v));
                let resolved = program.get_or_insert_with(|| {
                    let before = point_before.take();
                    let program = before
                        .and_then(|program| ArcProgram::kept(program, env, names.clone()))
                        .unwrap_or_else(|| ArcProgram::staged(&arc, env, names, turn));
                    // What was kept is for a tape laid out as this one is, or it's no use.
                    let (row, shape) = program
                        .staged
                        .map_or((0, 0), |(kept, shape)| (kept + 1, shape));
                    if (firsts.row, firsts.shape) != (row, shape) {
                        firsts.before.clear();
                        (firsts.row, firsts.shape) = (row, shape);
                    }
                    program
                });
                // One whose names have no value this time is resolved by itself.
                let mut own;
                let resolved = if resolved.bind(env) {
                    resolved
                } else {
                    own = ArcProgram::new(&arc, env, std::iter::empty());
                    &mut own
                };
                if even {
                    let wide = match &style.width {
                        Some(w) => pixels(w, env)?,
                        None => DEFAULT_STROKE_WIDTH * dpr,
                    };
                    // As `push_line` has it.
                    let reach = wide.max(0.0) + 2.0;
                    let range = [
                        eval::real(&arc.range[0], env)?,
                        eval::real(&arc.range[1], env)?,
                    ];
                    if resolved.past_an_edge(range, view, width, height, reach) {
                        return Ok(());
                    }
                }
                let kept = (key.is_some() && index <= FIRSTS_KEPT).then(|| {
                    let frame::Firsts {
                        points,
                        before,
                        row,
                        ..
                    } = &mut firsts;
                    if points.len() < at + FIRSTS {
                        points.resize(at + FIRSTS, UNKNOWN);
                    }
                    // The rows are the staged tape's, and this is it unless it's the curve's own.
                    let before = resolved.staged.filter(|_| *row > 0).map(|_| {
                        if before.len() < (at + FIRSTS) * *row {
                            before.resize((at + FIRSTS) * *row, 0.0);
                        }
                        (&mut before[at * *row..(at + FIRSTS) * *row], *row)
                    });
                    First {
                        points: &mut points[at..at + FIRSTS],
                        before,
                    }
                });
                push_arc(
                    resolved,
                    kept,
                    &arc,
                    style,
                    env,
                    view,
                    width,
                    height,
                    dpr,
                    &mut segments,
                )?;
                if inked {
                    ink(
                        lets,
                        shape,
                        style,
                        env,
                        before,
                        &segments,
                        &mut layer_inks,
                        &mut colors,
                    )?;
                }
                Ok(())
            };
            for_each(outer, &mut local, &mut 0, &mut |env| {
                let Some((var, range)) = last else {
                    count += 1;
                    index += 1;
                    return one(env, 0, index);
                };
                let Some((from, to)) = whole_numbers(range, env)? else {
                    return Ok(());
                };
                let mut run = None;
                for n in from..=to {
                    count += 1;
                    if count > MANY_LIMIT {
                        return Err(too_many());
                    }
                    let at = index * FIRSTS;
                    index += 1;
                    if alike && run.is_none() {
                        env.set(var, n as f64);
                        run = Some((|| {
                            if instance(lets, shape, env)?.is_none() {
                                return Ok(Run::Nothing);
                            }
                            if let Some(w) = width_first
                                && pixels(w, env)? <= 0.0
                            {
                                return Ok(Run::Nothing);
                            }
                            let mut along = [0.0; 2];
                            for (k, bound) in arc.range.iter().enumerate() {
                                match eval::real(bound, env) {
                                    Ok(v) => along[k] = v,
                                    Err(e) if e.absent => return Ok(Run::Nothing),
                                    Err(e) => return Err(e),
                                }
                            }
                            // A run too long to draw is left to say so, a curve at a time.
                            let countable = to
                                .checked_sub(from)
                                .is_some_and(|more| more < MANY_LIMIT as i64);
                            if !plain || !countable {
                                return Ok(Run::Any);
                            }
                            let names = outer
                                .iter()
                                .map(|(v, _)| v)
                                .chain(lets.iter().map(|(v, _)| v));
                            let family = family.get_or_insert_with(|| {
                                let before = family_before.take();
                                before
                                    .and_then(|program| Family::kept(program, env, names.clone()))
                                    .or_else(|| Family::new(arc, env, names, var))
                            });
                            let Some(family) = family.as_mut() else {
                                return Ok(Run::Any);
                            };
                            if !family.bind(env) {
                                return Ok(Run::Any);
                            }
                            let wide = match &style.width {
                                Some(w) => pixels(w, env)?,
                                None => DEFAULT_STROKE_WIDTH * dpr,
                            };
                            // As `push_spots` has it.
                            let reach = (wide / 2.0).max(0.0) + size[0].max(size[1]);
                            let empty = family.empties(along, from, to, view, width, height, reach);
                            Ok(Run::Some(empty))
                        })()?);
                    }
                    match &run {
                        Some(Run::Nothing) => continue,
                        Some(Run::Some(empty)) if empty[(n - from) as usize] => continue,
                        _ => {}
                    }
                    env.set(var, n as f64);
                    one(env, at, index)?;
                }
                Ok(())
            })?;
            if let Some(key) = key {
                figure.kept.keep_firsts(i, key, firsts);
                // One that no curve asked for this frame is still what the next would resolve.
                let point = program.and_then(|program| program.fast).or(point_before);
                let run = family.flatten().map(|family| family.program);
                figure.kept.keep_points(i, [point, run.or(family_before)]);
            }
            layers.push(segments);
            inks.push(layer_inks);
            continue;
        }
        if let Form::Many {
            vars,
            lets,
            shape:
                shape @ Shape::Fields {
                    vars: plane,
                    field,
                    grad,
                    branches,
                },
        } = &mark.form
        {
            let mut local = env.clone();
            local.set(SELF_SCALE, width as f64 / (view.x[1] - view.x[0]) / dpr);
            // Every curve is traced as far past the frame as the widest of them needs.
            let mut reach: f64 = 0.0;
            for_each(vars, &mut local, &mut 0, &mut |env| {
                if instance(lets, shape, env)?.is_some() {
                    reach = reach.max(half_width(style, env, dpr)?);
                }
                Ok(())
            })?;
            // All of them are the same while nothing they read changes, as one curve's trace
            // is. Each curve's lines end with an empty one, so the curves can be told apart.
            let (w, h) = (f64::from(width), f64::from(height));
            let frame = [view.x[0], view.x[1], view.y[0], view.y[1], w, h, reach, 2.0];
            let exprs = [field, &grad[0], &grad[1]].into_iter();
            let exprs = exprs.chain(
                branches
                    .iter()
                    .flat_map(|b| [&b.field, &b.grad[0], &b.grad[1]]),
            );
            let exprs = exprs.chain(lets.iter().map(|(_, e)| e));
            let exprs = exprs.chain(vars.iter().flat_map(|(_, range)| range));
            let key = figure.kept.key(i, exprs, env, &frame);
            let traced = figure.kept.trace(i, key, || {
                // The field is resolved once, and each curve gives it its own values.
                let mut programs = figure.kept.take_fields(i, branches.len().max(1));
                let mut found = Vec::new();
                let mut local = local.clone();
                let curve = (plane, field, grad, branches.as_slice());
                for_each(vars, &mut local, &mut 0, &mut |env| {
                    if instance(lets, shape, env)?.is_some() {
                        let size = [width, height];
                        found.extend(field_lines(curve, env, view, size, reach, &mut programs)?);
                    }
                    found.push(Polyline {
                        points: Vec::new(),
                        closed: false,
                        params: Vec::new(),
                    });
                    Ok(())
                })?;
                figure.kept.keep_fields(i, programs);
                Ok(found)
            })?;
            let mut curves = traced.split(|line| line.points.is_empty());
            for_each(vars, &mut local, &mut 0, &mut |env| {
                let lines = curves.next().unwrap_or_default();
                // Its `with` names, for what its style reads.
                if lines.is_empty() || instance(lets, shape, env)?.is_none() {
                    return Ok(());
                }
                let before = segments.len();
                for line in lines {
                    push_line(line, style, env, dpr, size, &to_device, None, &mut segments)?;
                }
                if inked {
                    ink(
                        lets,
                        shape,
                        style,
                        env,
                        before,
                        &segments,
                        &mut layer_inks,
                        &mut colors,
                    )?;
                }
                Ok(())
            })?;
            layers.push(segments);
            inks.push(layer_inks);
            continue;
        }
        if let Form::Many { vars, lets, shape } = &mark.form {
            let mut local = env.clone();
            local.set(SELF_SCALE, width as f64 / (view.x[1] - view.x[0]) / dpr);
            let frame = Target {
                view,
                width,
                height,
                dpr,
            };
            let mut run = FastInstances::new(vars, lets, shape, style, &local);
            let mut count = 0;
            for_each(vars, &mut local, &mut count, &mut |env| {
                let before = segments.len();
                push_instance(
                    vars,
                    lets,
                    shape,
                    style,
                    env,
                    &frame,
                    &mut run,
                    &mut segments,
                )?;
                if inked {
                    ink(
                        lets,
                        shape,
                        style,
                        env,
                        before,
                        &segments,
                        &mut layer_inks,
                        &mut colors,
                    )?;
                }
                Ok(())
            })?;
            layers.push(segments);
            inks.push(layer_inks);
            continue;
        }
        // How much of it to draw, from its start.
        let trim = match &style.trim {
            Some(t) => eval::real(t, env)?.clamp(0.0, 1.0),
            None => 1.0,
        };
        if trim <= 0.0 {
            layers.push(segments);
            inks.push(Vec::new());
            continue;
        }
        if let Form::Arrow { from, to } = &mark.form {
            let a = to_device([eval::real(&from[0], env)?, eval::real(&from[1], env)?]);
            let b = to_device([eval::real(&to[0], env)?, eval::real(&to[1], env)?]);
            // It grows from its tail, head first. Its tip is worked out from the nearer end, so
            // one drawn in full is at `to` exactly, however far away its tail is.
            let tip = Place {
                from_b: trim > 0.5,
                fraction: if trim > 0.5 { 1.0 - trim } else { trim },
            };
            let b = tip.at(a, b);
            push_arrow(a, b, style, env, dpr, size, &mut segments)?;
            layers.push(segments);
            inks.push(Vec::new());
            continue;
        }
        if let Form::Outline {
            view: Some(other), ..
        } = &mark.form
        {
            push_outline(other, style, env, view, width, height, dpr, &mut segments)?;
            layers.push(segments);
            inks.push(Vec::new());
            continue;
        }
        // A curve that knows its own path, such as a circle drawn as a line, is trimmed along it.
        let path = match &mark.form {
            Form::Parametric(arc) => Some(arc),
            Form::Field {
                line: Some(arc), ..
            } if style.trim.is_some() => Some(arc),
            _ => None,
        };
        if let Some(arc) = path {
            if let Some(arc) = trimmed(arc, style, env)? {
                let mut program = ArcProgram::new(&arc, env, std::iter::empty());
                push_arc(
                    &mut program,
                    None,
                    &arc,
                    style,
                    env,
                    view,
                    width,
                    height,
                    dpr,
                    &mut segments,
                )?;
            }
            layers.push(segments);
            inks.push(Vec::new());
            continue;
        }
        // Dashes and tapers measure along the line, so they need all of it.
        let frame_only = !style.needs_arc_length();
        let lines = match &traced[i] {
            Some(lines) => lines.clone(),
            None => {
                let reach = if matches!(mark.form, Form::Field { .. }) {
                    half_width(style, env, dpr)?
                } else {
                    0.0
                };
                let kept = Some((&*figure.kept, i));
                let trace = || {
                    lines_kept(
                        &mark.form, env, view, width, height, frame_only, reach, kept,
                    )
                };
                match &mark.form {
                    // A trace is the same while nothing it reads changes, as it is in one panel
                    // while another is turned. The last number tells it from a measured curve's.
                    Form::Field {
                        field,
                        grad,
                        line: None,
                        ..
                    } => {
                        let (w, h) = (f64::from(width), f64::from(height));
                        let frame = [view.x[0], view.x[1], view.y[0], view.y[1], w, h, reach, 1.0];
                        let exprs = [field, &grad[0], &grad[1]];
                        let key = figure.kept.key(i, exprs, env, &frame);
                        figure.kept.trace(i, key, trace)?
                    }
                    _ => trace()?,
                }
            }
        };
        for line in lines {
            // Ticks say two lengths are equal, so they wait for the stroke to reach its middle.
            if style.ticks.is_some() && trim >= 0.5 && line.points.len() == 2 {
                let ends = [to_device(line.points[0]), to_device(line.points[1])];
                push_ticks(ends, style, env, dpr, size, &mut segments)?;
            }
            let line = if trim < 1.0 {
                trim_line(&line, trim)
            } else {
                line
            };
            push_line(
                &line,
                style,
                env,
                dpr,
                size,
                &to_device,
                None,
                &mut segments,
            )?;
        }
        layers.push(segments);
        inks.push(Vec::new());
    }
    Ok(Built {
        strokes: layers,
        inks,
        colors,
    })
}

/// The part of a curve a style's `trim` draws: from the start of its parameter, that fraction of
/// the way to its end. Fully drawn, it's the curve as it was, so a loop stays a loop. None if
/// nothing of it is drawn.
fn trimmed<'a>(
    arc: &'a Arc,
    style: &MarkStyle,
    env: &Env,
) -> Result<Option<std::borrow::Cow<'a, Arc>>, Error> {
    use std::borrow::Cow;
    let Some(trim) = &style.trim else {
        return Ok(Some(Cow::Borrowed(arc)));
    };
    let trim = eval::real(trim, env)?.clamp(0.0, 1.0);
    if trim <= 0.0 {
        return Ok(None);
    }
    if trim >= 1.0 {
        return Ok(Some(Cow::Borrowed(arc)));
    }
    let lo = eval::real(&arc.range[0], env)?;
    let hi = eval::real(&arc.range[1], env)?;
    Ok(Some(Cow::Owned(Arc {
        var: arc.var.clone(),
        point: arc.point.clone(),
        range: [Expr::Num(lo), Expr::Num(lo + (hi - lo) * trim)],
        depth: arc.depth.clone(),
    })))
}

/// Short marks across a segment's middle, square to it and evenly spaced along it, drawn in
/// its own stroke without its dashes.
fn push_ticks(
    ends: [[f64; 2]; 2],
    style: &MarkStyle,
    env: &Env,
    dpr: f64,
    frame: [f64; 2],
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let count = match &style.ticks {
        Some(n) => eval::real(n, env)?.round().max(0.0) as usize,
        None => 0,
    };
    let (dx, dy) = (ends[1][0] - ends[0][0], ends[1][1] - ends[0][1]);
    let length = dx.hypot(dy);
    if count == 0 || length.is_nan() || length <= 1e-9 {
        return Ok(());
    }
    let (ux, uy) = (dx / length, dy / length);
    let long = match &style.tick {
        Some(t) => pixels(t, env)?,
        None => DEFAULT_TICK * dpr,
    };
    let apart = long * 0.4;
    let middle = [
        (ends[0][0] + ends[1][0]) / 2.0,
        (ends[0][1] + ends[1][1]) / 2.0,
    ];
    let plain = MarkStyle {
        dash: None,
        gap: None,
        trim: None,
        ..style.clone()
    };
    for i in 0..count {
        let along = (i as f64 - (count as f64 - 1.0) / 2.0) * apart;
        let c = [middle[0] + ux * along, middle[1] + uy * along];
        let tick = Polyline {
            points: vec![
                [c[0] - uy * long / 2.0, c[1] + ux * long / 2.0],
                [c[0] + uy * long / 2.0, c[1] - ux * long / 2.0],
            ],
            closed: false,
            params: Vec::new(),
        };
        push_line(&tick, &plain, env, dpr, frame, &|p| p, None, segments)?;
    }
    Ok(())
}

/// The first `fraction` of a line by its length. It isn't a loop any more unless it's all there.
fn trim_line(line: &Polyline, fraction: f64) -> Polyline {
    let length = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    let total: f64 = line.points.windows(2).map(|w| length(w[0], w[1])).sum();
    let mut left = total * fraction;
    let mut points = vec![line.points[0]];
    for w in line.points.windows(2) {
        let step = length(w[0], w[1]);
        if step >= left {
            let k = if step > 0.0 { left / step } else { 0.0 };
            points.push([
                w[0][0] + (w[1][0] - w[0][0]) * k,
                w[0][1] + (w[1][1] - w[0][1]) * k,
            ]);
            break;
        }
        left -= step;
        points.push(w[1]);
    }
    Polyline {
        points,
        closed: false,
        params: Vec::new(),
    }
}

/// A parametric curve as lines, in world units.
#[allow(clippy::too_many_arguments)]
fn arc_lines(
    program: &mut ArcProgram,
    firsts: Option<First<'_>>,
    arc: &Arc,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    frame_only: bool,
) -> Result<Vec<Polyline>, Error> {
    let close_enough = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9;
    let sampled = sample_with(
        program,
        firsts,
        arc,
        env,
        view,
        width,
        height,
        frame_only,
        FLATNESS_PX,
    )?;
    // Only a fixed range makes a loop. A moving range whose ends happen to meet is
    // still an open line for that frame, or its dashes would jump as it passes.
    let fixed = sampled.complete && arc.range.iter().all(is_constant);
    Ok(sampled
        .pieces
        .into_iter()
        .zip(sampled.params)
        .map(|(points, params)| {
            let closed = fixed && close_enough(points[0], points[points.len() - 1]);
            Polyline {
                points,
                closed,
                params,
            }
        })
        .collect())
}

/// One parametric curve's stroke, ending in a head if it has one.
#[allow(clippy::too_many_arguments)]
fn push_arc(
    program: &mut ArcProgram,
    firsts: Option<First<'_>>,
    arc: &Arc,
    style: &MarkStyle,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    dpr: f64,
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let to_device = |p: [f64; 2]| {
        let (x, y) = frame::device(p[0], p[1], view, width, height);
        [x, y]
    };
    let size = [width as f64, height as f64];
    let Some(head) = &style.head else {
        // Dashes and tapers measure along the line, so they need all of it.
        let frame_only = !style.needs_arc_length();
        for line in arc_lines(program, firsts, arc, env, view, width, height, frame_only)? {
            let along = Along::of(arc);
            push_line(&line, style, env, dpr, size, &to_device, along, segments)?;
        }
        return Ok(());
    };
    let wanted = pixels(head, env)?;
    for line in arc_lines(program, firsts, arc, env, view, width, height, false)? {
        let points: Vec<[f64; 2]> = line.points.iter().map(|p| to_device(*p)).collect();
        // The head is no longer than 60% of the curve's last stretch, if it's told how
        // long that is, so that it doesn't dwarf a spiral's tightest turns.
        let limit = match &style.head_span {
            Some(span) => {
                let span = eval::real(span, env)?;
                let lo = eval::real(&arc.range[0], env)?;
                let hi = eval::real(&arc.range[1], env)?;
                let mut local = env.clone();
                // Back from the end toward the start, whichever way the range runs.
                local.set(&arc.var, hi - span * (hi - lo).signum());
                match (
                    eval::real(&arc.point[0], &local),
                    eval::real(&arc.point[1], &local),
                ) {
                    (Ok(x), Ok(y)) => {
                        let [lx, ly] = to_device([x, y]);
                        let [tx, ty] = points[points.len() - 1];
                        (tx - lx).hypot(ty - ly) * 0.6
                    }
                    _ => wanted,
                }
            }
            None => wanted,
        };
        push_curve_arrow(
            &points,
            &line.params,
            wanted.min(limit),
            style,
            env,
            dpr,
            size,
            Along::of(arc),
            segments,
        )?;
    }
    Ok(())
}

/// The rectangle another panel looks at, kept big enough to read as a marker.
#[allow(clippy::too_many_arguments)]
fn push_outline(
    other: &Viewport,
    style: &MarkStyle,
    env: &Env,
    view: &Viewport,
    width: u32,
    height: u32,
    dpr: f64,
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let aspect = match (other.design_width, other.design_height) {
        (Some(w), Some(h)) => h / w,
        _ => 1.0,
    };
    let window = frame::fit_window(other, env, aspect)?;
    let least = match &style.radius {
        Some(r) => pixels(r, env)?,
        None => 0.0,
    };
    let grow = |a: (f64, f64)| {
        let half = ((a.1 - a.0) / 2.0).max(least);
        let center = (a.0 + a.1) / 2.0;
        (center - half, center + half)
    };
    let corner = |x: f64, y: f64| frame::device(x, y, view, width, height);
    let (x0, y1) = corner(window.x[0], window.y[0]);
    let (x1, y0) = corner(window.x[1], window.y[1]);
    let (x0, x1) = grow((x0, x1));
    let (y0, y1) = grow((y0, y1));
    let line = Polyline {
        points: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]],
        closed: true,
        params: Vec::new(),
    };
    let size = [width as f64, height as f64];
    push_line(&line, style, env, dpr, size, &|p| p, None, segments)?;
    Ok(())
}

/// A line in device pixels that ends in a head. The stroke stops inside the head, so its cap
/// doesn't poke past the tip, and the head points along the chord from there, so the stroke
/// ends on its axis even where the curve bends.
#[allow(clippy::too_many_arguments)]
fn push_curve_arrow(
    points: &[[f64; 2]],
    params: &[f64],
    head: f64,
    style: &MarkStyle,
    env: &Env,
    dpr: f64,
    frame: [f64; 2],
    along: Option<Along>,
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let Some(&tip) = points.last() else {
        return Ok(());
    };
    let back = head * 0.7;
    let away = |p: [f64; 2]| (p[0] - tip[0]).hypot(p[1] - tip[1]);
    // The last point further from the tip than the stroke's end.
    let Some(outer) = points.iter().rposition(|p| away(*p) > back) else {
        return Ok(());
    };
    let (a, b) = (points[outer], points[outer + 1]);
    // Found back from `b`, the end inside, and no further than it can be, so it's as exact on a
    // chord that comes from 1e17 pixels away as on a short one.
    let at = |s: f64| Place {
        from_b: true,
        fraction: s,
    };
    let length = (a[0] - b[0]).hypot(a[1] - b[1]);
    let (mut near, mut far) = (0.0, (2.0 * (back + away(b)) / length).min(1.0));
    for _ in 0..40 {
        let mid = (near + far) / 2.0;
        if away(at(mid).at(a, b)) > back {
            far = mid;
        } else {
            near = mid;
        }
    }
    let end = at(far).at(a, b);
    let mut stroke: Vec<[f64; 2]> = points[..=outer].to_vec();
    stroke.push(end);
    // The curve's parameter where the stroke stops, so a style can still read along it.
    let mut stroke_params = Vec::new();
    if params.len() == points.len() {
        stroke_params.extend_from_slice(&params[..=outer]);
        stroke_params.push(at(far).of(params[outer], params[outer + 1]));
    }
    let line = Polyline {
        points: stroke,
        closed: false,
        params: stroke_params,
    };
    // The head has the ink the stroke ends with, so it fades with it.
    let faded = push_line(&line, style, env, dpr, frame, &|p| p, along, segments)?;
    let (dx, dy) = (tip[0] - end[0], tip[1] - end[1]);
    let len = dx.hypot(dy);
    if len <= 0.0 {
        return Ok(());
    }
    let (ux, uy) = (dx / len, dy / len);
    segments.extend_from_slice(&[
        (tip[0] - ux * head) as f32,
        (tip[1] - uy * head) as f32,
        tip[0] as f32,
        tip[1] as f32,
        (head * ARROW_HEAD_WIDE) as f32,
        0.0,
        0.0,
        head as f32,
        0.0,
        0.0,
        head as f32,
        faded,
    ]);
    Ok(())
}

/// Runs through every combination of a collection's variables, in whole numbers, including
/// both ends of each range. A range that doesn't exist this frame has no instances.
pub fn for_each(
    vars: &[(String, [Expr; 2])],
    env: &mut Env,
    count: &mut usize,
    each: &mut impl FnMut(&mut Env) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some(((var, range), rest)) = vars.split_first() else {
        *count += 1;
        if *count > MANY_LIMIT {
            return Err(too_many());
        }
        return each(env);
    };
    let Some((lo, hi)) = whole_numbers(range, env)? else {
        return Ok(());
    };
    for i in lo..=hi {
        env.set(var, i as f64);
        for_each(rest, env, count, each)?;
    }
    Ok(())
}

fn too_many() -> Error {
    Error::new(format!("a collection has over {MANY_LIMIT} instances"))
}

/// The whole numbers a collection's variable counts through, both ends included. None for a
/// range that doesn't exist this frame.
fn whole_numbers(range: &[Expr; 2], env: &Env) -> Result<Option<(i64, i64)>, Error> {
    let bound = |e: &Expr| match eval::real(e, env) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.absent => Ok(None),
        Err(e) => Err(e),
    };
    let (Some(lo), Some(hi)) = (bound(&range[0])?, bound(&range[1])?) else {
        return Ok(None);
    };
    Ok(Some((lo.ceil() as i64, hi.floor() as i64)))
}

/// One instance's numbers.
#[derive(Debug, Clone, Copy)]
pub enum Instance {
    Dot([f64; 2]),
    Circle([f64; 2], f64),
    /// `a`, `b` and `c`.
    Cycle([f64; 4]),
    /// A curve has no numbers of its own: it's sampled.
    Curve,
}

impl Instance {
    fn is_finite(&self) -> bool {
        match self {
            Instance::Dot(at) => at.iter().all(|v| v.is_finite()),
            Instance::Circle(at, r) => at.iter().all(|v| v.is_finite()) && r.is_finite(),
            Instance::Cycle(coefficients) => coefficients.iter().all(|v| v.is_finite()),
            Instance::Curve => true,
        }
    }

    fn from_numbers(shape: &Shape, n: &[f64]) -> Instance {
        match shape {
            Shape::Dots(_) => Instance::Dot([n[0], n[1]]),
            Shape::Circles { .. } => Instance::Circle([n[0], n[1]], n[2]),
            Shape::Cycles { .. } => Instance::Cycle([n[0], n[1], n[2], n[3]]),
            Shape::Curves(_) | Shape::Fields { .. } => Instance::Curve,
        }
    }
}

pub(crate) fn shape_exprs(shape: &Shape) -> Vec<&Expr> {
    match shape {
        Shape::Dots(at) => at.iter().collect(),
        Shape::Circles { center, r } => vec![&center[0], &center[1], r],
        Shape::Cycles { a, b, c } => vec![a, &b[0], &b[1], c],
        Shape::Curves(_) | Shape::Fields { .. } => Vec::new(),
    }
}

/// Below this, a circle a view wide is off a straight line by much less than a pixel.
const STRAIGHT_ACROSS_VIEW: f64 = 1e-9;

/// The numbers of one instance, leaving its `with` names in `env` for its style. Nothing if it
/// doesn't exist.
pub fn instance(
    lets: &[(String, Expr)],
    shape: &Shape,
    env: &mut Env,
) -> Result<Option<Instance>, Error> {
    for (name, e) in lets {
        match eval::real(e, env) {
            Ok(value) => env.set(name, value),
            Err(e) if e.absent => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    let env = &*env;
    let mut numbers = Vec::with_capacity(4);
    for e in shape_exprs(shape) {
        match eval::real(e, env) {
            Ok(value) => numbers.push(value),
            Err(e) if e.absent => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    Ok(Some(Instance::from_numbers(shape, &numbers)))
}

/// The instances of a collection with colored sides, each as its circle's coefficients and then
/// what its style reads. One that doesn't exist, or isn't a circle this frame, has no sides.
pub fn sided_instances(
    mark: &crate::ir::Mark,
    group: &crate::Sided,
    env: &Env,
) -> Result<Vec<f32>, Error> {
    let Form::Many { vars, lets, shape } = &mark.form else {
        return Ok(Vec::new());
    };
    let mut local = env.clone();
    let mut out = Vec::new();
    let mut count = 0;
    // A circle through three points of a map is a long expression, worked out for every
    // instance, every frame, so it goes the fast way where that can say.
    let mut run = FastInstances::new(vars, lets, shape, &MarkStyle::default(), env);
    for_each(vars, &mut local, &mut count, &mut |env| {
        let found = match run.numbers(vars, shape, env) {
            Some(found) => {
                // Its `with` names, for what its style reads.
                if !group.names.is_empty() {
                    run.leave(lets, env);
                }
                found
            }
            None => instance(lets, shape, env)?,
        };
        let coefficients = match found {
            Some(Instance::Cycle(coefficients)) => coefficients,
            Some(Instance::Circle([x, y], r)) => {
                [1.0 / r, x / r, y / r, (x * x + y * y - r * r) / r]
            }
            _ => return Ok(()),
        };
        if !coefficients.iter().all(|v| v.is_finite()) {
            return Ok(());
        }
        let start = out.len();
        out.extend(coefficients.map(|v| v as f32));
        for name in &group.names {
            out.push(env.get(name).unwrap_or(0.0) as f32);
        }
        out.resize(start + group.stride * 4, 0.0);
        Ok(())
    })?;
    Ok(out)
}

struct Target<'a> {
    view: &'a Viewport,
    width: u32,
    height: u32,
    dpr: f64,
}

/// One collection's expressions, resolved, and which of its sizes depend on the instance.
struct FastInstances {
    slots: fast::Slots,
    vars: Vec<u32>,
    lets: Option<Vec<(u32, fast::Node)>>,
    /// The numbers `Instance::from_numbers` takes, if all of them compile.
    numbers: Option<Vec<fast::Node>>,
    found: Vec<f64>,
    /// A size that's the same for every instance, worked out once, in device pixels.
    radius: Option<f64>,
    half: Option<f64>,
}

impl FastInstances {
    fn new(
        vars: &[(String, [Expr; 2])],
        lets: &[(String, Expr)],
        shape: &Shape,
        style: &MarkStyle,
        env: &Env,
    ) -> Self {
        let mut slots = fast::Slots::new();
        let var_slots = vars.iter().map(|(name, _)| slots.variable(name)).collect();
        let let_slots: Vec<u32> = lets.iter().map(|(name, _)| slots.variable(name)).collect();
        let compiled: Option<Vec<_>> = lets
            .iter()
            .zip(&let_slots)
            .map(|((_, e), slot)| Some((*slot, fast::compile(e, &mut slots, env)?)))
            .collect();
        let numbers: Option<Vec<_>> = shape_exprs(shape)
            .into_iter()
            .map(|e| fast::compile(e, &mut slots, env))
            .collect();
        // Does a size read anything that changes per instance?
        let local = |e: &Expr| {
            let mut found = false;
            e.visit_syms(&mut |name| {
                found |= vars.iter().any(|(v, _)| v == name) || lets.iter().any(|(v, _)| v == name);
            });
            found
        };
        let constant = |e: &Option<Expr>| match e {
            Some(e) if !local(e) => frame::length(e, env).ok(),
            _ => None,
        };
        Self {
            vars: var_slots,
            lets: compiled,
            numbers,
            found: Vec::with_capacity(4),
            radius: constant(&style.radius),
            half: constant(&style.width),
            slots,
        }
    }

    /// Puts the instance's `with` names in `env`, as `instance` leaves them.
    fn leave(&self, lets: &[(String, Expr)], env: &mut Env) {
        for ((name, _), (slot, _)) in lets.iter().zip(self.lets.iter().flatten()) {
            env.set(name, self.slots.get(*slot));
        }
    }

    /// The instance's numbers the fast way, or nothing if that's for `eval` to say.
    fn numbers(
        &mut self,
        vars: &[(String, [Expr; 2])],
        shape: &Shape,
        env: &Env,
    ) -> Option<Option<Instance>> {
        let numbers = self.numbers.as_ref()?;
        for ((name, _), slot) in vars.iter().zip(&self.vars) {
            self.slots.set(*slot, env.get(name)?);
        }
        for (slot, node) in self.lets.as_ref()? {
            match fast::run(node, &self.slots) {
                Ok(value) => self.slots.set(*slot, value),
                Err(fast::Stop::Absent) => return Some(None),
                Err(fast::Stop::Unknown) => return None,
            }
        }
        self.found.clear();
        let mut absent = false;
        for node in numbers {
            match fast::run(node, &self.slots) {
                Ok(value) => self.found.push(value),
                Err(fast::Stop::Absent) => absent = true,
                Err(fast::Stop::Unknown) => return None,
            }
        }
        Some((!absent).then(|| Instance::from_numbers(shape, &self.found)))
    }
}

/// Adds one instance, unless it can't be seen: off the frame, or too small to show.
#[allow(clippy::too_many_arguments)]
fn push_instance(
    vars: &[(String, [Expr; 2])],
    lets: &[(String, Expr)],
    shape: &Shape,
    style: &MarkStyle,
    env: &mut Env,
    frame: &Target,
    run: &mut FastInstances,
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let numbers = match run.numbers(vars, shape, env) {
        Some(numbers) => numbers,
        None => instance(lets, shape, env)?,
    };
    let Some(numbers) = numbers else {
        return Ok(());
    };
    // At a pole there's no number to draw at, and every comparison below would let it through.
    if !numbers.is_finite() {
        return Ok(());
    }
    let view_width = frame.view.x[1] - frame.view.x[0];
    let (center, radius) = match numbers {
        Instance::Dot(at) => (at, None),
        Instance::Circle(at, r) => (at, Some(r)),
        Instance::Curve => return Ok(()),
        Instance::Cycle([a, bx, by, _]) if (a * view_width).abs() >= STRAIGHT_ACROSS_VIEW => {
            ([bx / a, by / a], Some(1.0 / a.abs()))
        }
        // A line, from the point on it nearest the middle of the view, and long enough to cross it.
        Instance::Cycle([a, bx, by, c]) => {
            let view = frame.view;
            let p = [(view.x[0] + view.x[1]) / 2.0, (view.y[0] + view.y[1]) / 2.0];
            let d = (a * (p[0] * p[0] + p[1] * p[1]) - 2.0 * (bx * p[0] + by * p[1]) + c) / 2.0;
            let foot = [p[0] + d * bx, p[1] + d * by];
            let reach = view_width.hypot(view.y[1] - view.y[0]);
            let end = |s: f64| {
                let (x, y) = frame::device(
                    foot[0] - s * by,
                    foot[1] + s * bx,
                    view,
                    frame.width,
                    frame.height,
                );
                [x, y]
            };
            let line = Polyline {
                points: vec![end(-reach), end(reach)],
                closed: false,
                params: Vec::new(),
            };
            instance(lets, shape, env)?;
            let size = [frame.width as f64, frame.height as f64];
            push_line(&line, style, env, frame.dpr, size, &|p| p, None, segments)?;
            return Ok(());
        }
    };
    // A size that reads the instance needs its `with` names, which only `eval` looks at.
    let mut size = |e: &Option<Expr>, known: Option<f64>, default: f64| -> Result<f64, Error> {
        match (known, e) {
            (Some(value), _) => Ok(value),
            (None, Some(e)) => {
                instance(lets, shape, env)?;
                pixels(e, env)
            }
            (None, None) => Ok(default * frame.dpr),
        }
    };
    let (w, h) = (frame.width as f64, frame.height as f64);
    let (cx, cy) = frame::device(center[0], center[1], frame.view, frame.width, frame.height);
    match radius {
        None => {
            let r = size(&style.radius, run.radius, frame::DEFAULT_DOT_RADIUS)?;
            if r <= 0.0 || cx < -r || cy < -r || cx > w + r || cy > h + r {
                return Ok(());
            }
            segments.extend_from_slice(&[
                cx as f32, cy as f32, cx as f32, cy as f32, r as f32, r as f32, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0,
            ]);
        }
        Some(r) => {
            let mut r = r.abs() * w / (frame.view.x[1] - frame.view.x[0]);
            // `radius` caps a circle in pixels, so it can't grow to hide what's around it.
            if style.radius.is_some() {
                r = r.min(size(&style.radius, run.radius, 0.0)?);
            }
            let half = size(&style.width, run.half, DEFAULT_STROKE_WIDTH)? / 2.0;
            if r < MIN_CIRCLE_PX {
                return Ok(());
            }
            let at = |t: f64| [cx + r * t.cos(), cy + r * t.sin()];
            // Enough pieces that a chord strays by no more than the flatness.
            let turn = (1.0 - (FLATNESS_PX / r).min(1.0)).acos() * 2.0;
            if style.dash.is_some() {
                let pieces =
                    ((std::f64::consts::TAU / turn).ceil() as usize).clamp(12, MAX_CIRCLE_PIECES);
                let line = Polyline {
                    points: (0..=pieces)
                        .map(|i| at(std::f64::consts::TAU * i as f64 / pieces as f64))
                        .collect(),
                    closed: true,
                    params: Vec::new(),
                };
                push_line(&line, style, env, frame.dpr, [w, h], &|p| p, None, segments)?;
                return Ok(());
            }
            // Only the arc that can be on the frame, as seen from a circle around the frame. A
            // huge circle is nearly all off it, and this keeps what's left to the flatness.
            let (fx, fy) = (w / 2.0 - cx, h / 2.0 - cy);
            let d = fx.hypot(fy);
            let reach = w.hypot(h) / 2.0 + half + 1.0;
            if d > r + reach || r > d + reach {
                return Ok(());
            }
            let (from, span) = if d <= 0.0 {
                (0.0, std::f64::consts::TAU)
            } else {
                let cos = ((d * d + r * r - reach * reach) / (2.0 * d * r)).clamp(-1.0, 1.0);
                let half_span = cos.acos();
                (fy.atan2(fx) - half_span, half_span * 2.0)
            };
            let pieces = ((span / turn).ceil() as usize).max(12);
            let mut a = at(from);
            for i in 1..=pieces {
                let b = at(from + span * i as f64 / pieces as f64);
                let on_frame = a[0].max(b[0]) > -half
                    && a[1].max(b[1]) > -half
                    && a[0].min(b[0]) < w + half
                    && a[1].min(b[1]) < h + half;
                if on_frame {
                    segments.extend_from_slice(&[
                        a[0] as f32,
                        a[1] as f32,
                        b[0] as f32,
                        b[1] as f32,
                        half as f32,
                        half as f32,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    ]);
                }
                a = b;
            }
        }
    }
    Ok(())
}

/// A shaft up into the head, and the head as one segment tapering to nothing, clipped square
/// at its base: a triangle, in the same coverage as the rest of the line.
fn push_arrow(
    a: [f64; 2],
    b: [f64; 2],
    style: &MarkStyle,
    env: &Env,
    dpr: f64,
    frame: [f64; 2],
    segments: &mut Vec<f32>,
) -> Result<(), Error> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    // Written so a point that isn't a number draws nothing too.
    if len.is_nan() || len <= 1e-3 {
        return Ok(());
    }
    let (ux, uy) = (dx / len, dy / len);
    let wanted = match &style.head {
        Some(h) => pixels(h, env)?,
        None => DEFAULT_ARROW_HEAD * dpr,
    };
    let head = wanted.min(len / 2.0);
    let shaft = Polyline {
        points: vec![a, [b[0] - ux * head * 0.8, b[1] - uy * head * 0.8]],
        closed: false,
        params: Vec::new(),
    };
    push_line(&shaft, style, env, dpr, frame, &|p| p, None, segments)?;
    segments.extend_from_slice(&[
        (b[0] - ux * head) as f32,
        (b[1] - uy * head) as f32,
        b[0] as f32,
        b[1] as f32,
        (head * ARROW_HEAD_WIDE) as f32,
        0.0,
        0.0,
        head as f32,
        0.0,
        0.0,
        head as f32,
        0.0,
    ]);
    Ok(())
}

/// How long a tick across a segment is, in style pixels.
const DEFAULT_TICK: f64 = 10.0;

/// Half a stroke's widest width, in device pixels, for how far past the frame its line has to
/// run. A width that follows `self.t` is sampled along it.
pub fn half_width(style: &MarkStyle, env: &Env, dpr: f64) -> Result<f64, Error> {
    let Some(width) = &style.width else {
        return Ok(DEFAULT_STROKE_WIDTH * dpr / 2.0);
    };
    let mut env = env.clone();
    let mut widest: f64 = 0.0;
    // A width that follows depth is tried far behind, at the middle and far in front.
    let depths: &[f64] = if style.reads_depth() {
        &[-1e9, 0.0, 1e9]
    } else {
        &[0.0]
    };
    for depth in depths {
        env.set(SELF_Z, *depth);
        for k in 0..=16 {
            env.set(SELF_T, k as f64 / 16.0);
            widest = widest.max(pixels(width, &env)?);
        }
    }
    Ok(widest / 2.0)
}

/// A style's length in device pixels, through the frame's units.
fn pixels(e: &Expr, env: &Env) -> Result<f64, Error> {
    frame::length(e, env)
}

/// A curve's own parameter and its points' third coordinate, for a style that reads `self.z`.
#[derive(Clone, Copy)]
struct Along<'a> {
    var: &'a str,
    depth: &'a Expr,
}

impl<'a> Along<'a> {
    fn of(arc: &'a Arc) -> Option<Along<'a>> {
        arc.depth.as_ref().map(|depth| Along {
            var: &arc.var,
            depth,
        })
    }
}

/// How finely a stroke is cut where its style changes along it: a piece is no longer than this,
/// in device pixels, where the change is, so a step lands where it happens and not at the
/// nearest sample.
const CUT_PX: f64 = 0.25;
/// How much a piece's ink can differ end to end before it's cut again. A piece has one ink.
const INK_STEP: f64 = 1.0 / 64.0;
const CUT_DEPTH: usize = 16;

/// A place on a stroke: where, how far along, and its half width and ink there.
#[derive(Clone, Copy)]
struct Spot {
    at: [f64; 2],
    run: f64,
    param: f64,
    radius: f64,
    ink: f64,
}

/// A line's stroke, on a frame `frame` device pixels in size. Returns how much of its ink the
/// line's end is missing, for a head to have the same.
#[allow(clippy::too_many_arguments)]
fn push_line(
    line: &Polyline,
    style: &MarkStyle,
    env: &Env,
    dpr: f64,
    frame: [f64; 2],
    to_device: &impl Fn([f64; 2]) -> [f64; 2],
    along: Option<Along>,
    segments: &mut Vec<f32>,
) -> Result<f32, Error> {
    let points: Vec<[f64; 2]> = line.points.iter().map(|p| to_device(*p)).collect();
    let mut lengths = Vec::with_capacity(points.len());
    let mut total = 0.0;
    lengths.push(0.0);
    for w in points.windows(2) {
        total += (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        lengths.push(total);
    }
    if total <= 0.0 {
        return Ok(0.0);
    }

    // What the style reads along the stroke. Its `z` needs the curve's own parameter at each
    // point, which only a curve of points in space has.
    let along = along.filter(|_| line.params.len() == points.len());
    let by_depth = style.reads_depth();
    if by_depth && along.is_none() {
        return Err(Error::new(
            "`self.z` is a point's third coordinate, and this isn't a curve of points in space",
        ));
    }
    let ink = style.ink();
    let (mut even_width, mut even_ink) = (None, None);
    // A width that's the same all along says how far the stroke reaches from its line, and a
    // line that's further than that off one edge of the frame draws nothing: most of a grid's
    // lines, in a view that's a small part of the grid.
    let even = !style.width_varies_along();
    let even_inked = !ink.is_some_and(crate::style::varies_along);
    if even {
        let width = match &style.width {
            Some(w) => pixels(w, env)?,
            None => DEFAULT_STROKE_WIDTH * dpr,
        };
        even_width = Some(width);
        // A square end reaches past its point by the half width, and its corner by more.
        let reach = width.max(0.0) + 2.0;
        let past = |axis: usize, edge: f64, sign: f64| {
            points.iter().all(|p| (p[axis] - edge) * sign > reach)
        };
        if past(0, 0.0, -1.0)
            || past(0, frame[0], 1.0)
            || past(1, 0.0, -1.0)
            || past(1, frame[1], 1.0)
        {
            return Ok(0.0);
        }
    }
    // The line's own values, for what its style reads along it: where along it a spot is, and
    // how deep. They're a copy of `env`, made when something is first worked out there, since a
    // stroke that's the same all along reads nothing, and a grid is thousands of those.
    let mut own: Option<Env> = None;
    let mut along_now = 0.0;
    fn reading<'a>(own: &'a mut Option<Env>, env: &Env, along_now: f64) -> &'a mut Env {
        let own = own.get_or_insert_with(|| env.clone());
        own.set(SELF_T, along_now);
        own
    }
    let mut spot = |at: [f64; 2], run: f64, param: f64| -> Result<Spot, Error> {
        along_now = run / total;
        if let (true, Some(along)) = (by_depth, along) {
            let own = reading(&mut own, env, along_now);
            own.set(along.var, param);
            let z = eval::real(along.depth, own)?;
            own.set(SELF_Z, z);
        }
        // What doesn't read where along the stroke it is, is the first spot's at every spot.
        let width = match (&style.width, even_width) {
            (_, Some(width)) => width,
            (Some(w), None) => pixels(w, reading(&mut own, env, along_now))?,
            (None, None) => DEFAULT_STROKE_WIDTH * dpr,
        };
        if even {
            even_width = Some(width);
        }
        let inked = match (ink, even_ink) {
            (_, Some(inked)) => inked,
            (Some(ink), None) => {
                eval::real(ink, reading(&mut own, env, along_now))?.clamp(0.0, 1.0)
            }
            (None, None) => 1.0,
        };
        if even_inked {
            even_ink = Some(inked);
        }
        let ink = inked;
        Ok(Spot {
            at,
            run,
            param,
            radius: (width / 2.0).max(0.0),
            ink,
        })
    };
    let param = |i: usize| line.params.get(i).copied().unwrap_or(0.0);
    let mut spots = Vec::with_capacity(points.len());
    for (i, point) in points.iter().enumerate() {
        spots.push(spot(*point, lengths[i], param(i))?);
    }
    // Where ink changes, or a width that follows depth, cut the stroke until each piece is
    // even, so the change is where the curve says and not where a sample happened to fall.
    if ink.is_some() || by_depth {
        let mut cut = Vec::with_capacity(spots.len());
        cut.push(spots[0]);
        for pair in spots.windows(2) {
            // Last first, so they come off the stack in order.
            let mut stack = vec![(pair[0], pair[1], 0)];
            while let Some((a, b, depth)) = stack.pop() {
                // By the piece's own length: far enough along a long line, the difference of
                // two runs is only rounding.
                let long =
                    (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]) > CUT_PX && depth < CUT_DEPTH;
                let stepped = (a.ink - b.ink).abs() > INK_STEP;
                if !long || !(stepped || by_depth) {
                    cut.push(b);
                    continue;
                }
                let middle = spot(
                    [(a.at[0] + b.at[0]) / 2.0, (a.at[1] + b.at[1]) / 2.0],
                    (a.run + b.run) / 2.0,
                    (a.param + b.param) / 2.0,
                )?;
                // A width that runs straight from one end to the other needs no cut.
                let bent = (middle.radius - (a.radius + b.radius) / 2.0).abs() > 0.02;
                if stepped || bent {
                    stack.push((middle, b, depth + 1));
                    stack.push((a, middle, depth + 1));
                } else {
                    cut.push(b);
                }
            }
        }
        spots = cut;
    }

    let (mut on, mut period) = (0.0, 0.0);
    // A dash of no length is no dashing, so `dash: 0` draws solid, as `dash: none` does.
    let dash = match &style.dash {
        Some(dash) => Some(pixels(dash, reading(&mut own, env, along_now))?).filter(|d| *d > 0.0),
        None => None,
    };
    if let Some(dash) = dash {
        let gap = match &style.gap {
            Some(gap) => pixels(gap, reading(&mut own, env, along_now))?,
            None => dash,
        };
        (on, period) = (dash, dash + gap);
        // A loop gets a whole number of dashes, stretched to fit, so it has no seam.
        if line.closed && period > 0.0 {
            let stretch = total / ((total / period).round().max(1.0) * period);
            on *= stretch;
            period *= stretch;
        }
    }

    // A loop of constant width has no ends. A taper's seam does: the width jumps there.
    let seamless = line.closed && (spots[0].radius - spots[spots.len() - 1].radius).abs() < 1e-6;
    let square = !seamless && style.cap != Cap::Round;
    push_spots(&spots, square, [on, period], frame, segments);
    let end = &spots[spots.len() - 2..];
    Ok(missing_ink(&end[0], &end[1]))
}

/// How much of its ink a piece is missing, so that none missing is 0, as it is for everything that
/// isn't a line.
fn missing_ink(a: &Spot, b: &Spot) -> f32 {
    (1.0 - (a.ink + b.ink) / 2.0) as f32
}

/// A line's spots as segments, all measured in `f64` and only then made single precision.
///
/// A curve that runs out toward a pole can be 1e17 pixels long and more, which single precision
/// can't measure to a pixel, nor double precision to a pixel's width once it's added up that far.
/// So only what's within reach of the frame is kept, cut where it leaves in `f64`, and each stretch
/// of the line that's kept is measured from where it starts: the distance there from the line's
/// start, if that's near enough for the line's square start to show, and otherwise only where that
/// falls in its dashes, which is all that's seen of it. Its end is measured back from the line's
/// own end, which is where that's exact, and only as far as can show. Either way the dashes and the
/// end are where they were along the whole line, and a taper, which `self.t` measures along all of
/// it, is untouched.
fn push_spots(
    spots: &[Spot],
    square: bool,
    [on, period]: [f64; 2],
    frame: [f64; 2],
    segments: &mut Vec<f32>,
) {
    let widest = spots.iter().map(|s| s.radius).fold(0.0, f64::max);
    // A segment's coverage reaches less than two pixels past its half width, so this keeps all
    // that shows, and leaves a line that's merely off the edge as it is.
    let reach = widest + frame[0].max(frame[1]);
    let length = |i: usize| {
        let (a, b) = (spots[i].at, spots[i + 1].at);
        (b[0] - a[0]).hypot(b[1] - a[1])
    };
    let mut to_end = vec![0.0; spots.len()];
    for i in (0..spots.len() - 1).rev() {
        to_end[i] = to_end[i + 1] + length(i);
    }
    // Each segment's part within reach, where it starts and ends on it, and its index.
    let parts: Vec<(usize, [Place; 2])> = spots
        .windows(2)
        .enumerate()
        .filter_map(|(i, pair)| Some((i, within(pair[0].at, pair[1].at, reach, frame)?)))
        .collect();
    // A part's ends in device pixels, and its length, from the same numbers. One that isn't cut is
    // the segment as it was, so it still meets its neighbors.
    let part = |i: usize, [start, end]: [Place; 2]| {
        let (a, b) = (spots[i].at, spots[i + 1].at);
        let (from, to) = (start.at(a, b), end.at(a, b));
        let long = match start == Place::A && end == Place::B {
            true => length(i),
            false => (to[0] - from[0]).hypot(to[1] - from[1]),
        };
        (from, to, long)
    };
    let mut rest = &parts[..];
    while let Some(&(first, [start, end])) = rest.first() {
        // A stretch goes on from segment to segment while the line stays within reach.
        let mut count = 1;
        while let [(i, [_, ends]), (next, [starts, _]), ..] = rest[count - 1..] {
            if next != i + 1 || ends != Place::B || starts != Place::A {
                break;
            }
            count += 1;
        }
        let (stretch, after) = rest.split_at(count);
        rest = after;
        let whole: f64 = stretch.iter().map(|&(i, ends)| part(i, ends).2).sum();
        let (a, b) = (&spots[first], &spots[first + 1]);
        let from_start = start.of(a.run, b.run);
        let base = if from_start <= reach {
            from_start
        } else if period > 0.0 {
            let phase = (from_start - reach).rem_euclid(period);
            reach + if phase.is_finite() { phase } else { 0.0 }
        } else {
            reach
        };
        let clip = if square {
            let (from, ..) = part(first, [start, end]);
            let left = to_end[first + 1] + (b.at[0] - from[0]).hypot(b.at[1] - from[1]);
            base + left.min(whole + reach)
        } else {
            0.0
        };
        let mut position = base;
        for &(i, [start, end]) in stretch {
            let (a, b) = (&spots[i], &spots[i + 1]);
            let (from, to, long) = part(i, [start, end]);
            let next = position + long;
            segments.extend_from_slice(&[
                from[0] as f32,
                from[1] as f32,
                to[0] as f32,
                to[1] as f32,
                start.of(a.radius, b.radius) as f32,
                end.of(a.radius, b.radius) as f32,
                position as f32,
                next as f32,
                on as f32,
                period as f32,
                clip as f32,
                // A piece that's cut keeps the ink of all of it.
                missing_ink(a, b),
            ]);
            position = next;
        }
    }
}

/// A place on a segment, as a fraction of the way along it from whichever of its ends it's
/// nearer, so that it's exact near either. From the far end, a place a few hundred pixels from
/// the near end of a segment 1e18 pixels long is a fraction that rounds to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    from_b: bool,
    fraction: f64,
}

impl Place {
    const A: Place = Place {
        from_b: false,
        fraction: 0.0,
    };
    const B: Place = Place {
        from_b: true,
        fraction: 0.0,
    };

    /// What's here of something that's `u` at the segment's first end and `v` at its second, and
    /// runs straight between them. At an end, it's what's there exactly.
    fn of(self, u: f64, v: f64) -> f64 {
        let (near, far) = if self.from_b { (v, u) } else { (u, v) };
        if self.fraction == 0.0 {
            near
        } else {
            near + (far - near) * self.fraction
        }
    }

    fn at(self, a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
        [self.of(a[0], b[0]), self.of(a[1], b[1])]
    }
}

/// The part of the segment from `a` to `b` within `reach` of a frame this big, if any is: where it
/// starts and where it ends. A segment of no length is kept where it is.
fn within(a: [f64; 2], b: [f64; 2], reach: f64, frame: [f64; 2]) -> Option<[Place; 2]> {
    if !a.iter().chain(&b).all(|v| v.is_finite()) {
        return None;
    }
    // How far along from `o` toward `e` the segment is within reach, as fractions of it.
    let clip = |o: [f64; 2], e: [f64; 2]| -> Option<[f64; 2]> {
        let (dx, dy) = (e[0] - o[0], e[1] - o[1]);
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for (p, q) in [
            (-dx, o[0] + reach),
            (dx, frame[0] + reach - o[0]),
            (-dy, o[1] + reach),
            (dy, frame[1] + reach - o[1]),
        ] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else if p < 0.0 {
                from = from.max(q / p);
            } else {
                to = to.min(q / p);
            }
        }
        Some([from, to])
    };
    if a == b {
        return clip(a, b).map(|_| [Place::A, Place::B]);
    }
    // Each half from its own end, so a cut is worked out from the end it's nearer.
    let half = |o, e| {
        clip(o, e)
            .map(|[from, to]| [from, to.min(0.5)])
            .filter(|[from, to]| from < to)
    };
    let (near_a, near_b) = (half(a, b), half(b, a));
    let place = |from_b, fraction| Place { from_b, fraction };
    match (near_a, near_b) {
        (Some([from, _]), Some([to, _])) => Some([place(false, from), place(true, to)]),
        (Some([from, to]), None) => Some([place(false, from), place(false, to)]),
        (None, Some([to, from])) => Some([place(true, from), place(true, to)]),
        (None, None) => None,
    }
}

/// One segment's coverage of the pixel centered at `(px, py)`.
pub fn segment_coverage(s: &[f32], px: f64, py: f64) -> f64 {
    let f = |i: usize| s[i] as f64;
    let (ax, ay, bx, by) = (f(0), f(1), f(2), f(3));
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let along = if len2 > 1e-12 {
        ((px - ax) * dx + (py - ay) * dy) / len2
    } else {
        0.0
    };
    let t = along.clamp(0.0, 1.0);
    let (cx, cy) = (ax + dx * t, ay + dy * t);
    let (vx, vy) = (px - cx, py - cy);
    let rho = vx.hypot(vy);
    // Along the segment, the normal is its own. Only a cap needs the way to this pixel, which near
    // the centerline would be rounding error in the shader's single precision.
    let (nx, ny) = if (along > 0.0 && along < 1.0) || rho < 0.01 {
        if len2 > 1e-12 {
            let len = len2.sqrt();
            (-dy / len, dx / len)
        } else {
            (1.0, 0.0)
        }
    } else {
        (vx / rho, vy / rho)
    };
    let half = f(4) + (f(5) - f(4)) * t;
    let mut coverage = box_coverage(half - rho, nx, ny) - box_coverage(-half - rho, nx, ny);
    let (on, period) = (f(8), f(9));
    if period > 0.0 {
        // Unclamped, so a joint's round overhang still reads as the gap it lies in.
        let phase = (f(6) + (f(7) - f(6)) * along).rem_euclid(period);
        let center = on / 2.0;
        let mut away = (phase - center).abs();
        away = away.min(period - away);
        coverage *= (0.5 + center - away).clamp(0.0, 1.0);
    }
    if f(10) > 0.0 {
        let position = f(6) + (f(7) - f(6)) * along;
        coverage *= (0.5 + position).clamp(0.0, 1.0);
        coverage *= (0.5 + f(10) - position).clamp(0.0, 1.0);
    }
    // A piece's ink, for an opacity that varies along a stroke. Where pieces overlap, the
    // most ink wins, so what's faded never dims what's drawn in full over it.
    coverage * (1.0 - f(11))
}

/// The CPU equivalent of the coverage pass: each segment's quad, combined by maximum.
pub fn rasterize(segments: &[f32], width: u32, height: u32) -> Vec<f64> {
    let mut out = vec![0.0f64; (width * height) as usize];
    for s in segments.chunks(FLOATS_PER_SEGMENT) {
        let pad = (s[4].max(s[5]) + 2.0) as f64;
        let (ax, ay, bx, by) = (s[0] as f64, s[1] as f64, s[2] as f64, s[3] as f64);
        let x0 = (ax.min(bx) - pad).floor().max(0.0) as u32;
        let y0 = (ay.min(by) - pad).floor().max(0.0) as u32;
        let x1 = ((ax.max(bx) + pad).ceil().max(0.0) as u32).min(width);
        let y1 = ((ay.max(by) + pad).ceil().max(0.0) as u32).min(height);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = segment_coverage(s, x as f64 + 0.5, y as f64 + 0.5);
                let slot = &mut out[(y * width + x) as usize];
                *slot = slot.max(c);
            }
        }
    }
    out
}

/// `rasterize` for a stroke whose segments each have their own color: at each pixel, the coverage
/// of the segment that covers it most, and that segment's ink. The first of equals keeps it, as
/// the GPU's depth test does, so where lines of two colors cross, one shows, and neither darkens.
pub fn rasterize_inked(segments: &[f32], inks: &[f32], width: u32, height: u32) -> Vec<(f64, f32)> {
    let mut out = vec![(0.0f64, 0.0f32); (width * height) as usize];
    for (s, &ink) in segments.chunks(FLOATS_PER_SEGMENT).zip(inks) {
        let pad = (s[4].max(s[5]) + 2.0) as f64;
        let (ax, ay, bx, by) = (s[0] as f64, s[1] as f64, s[2] as f64, s[3] as f64);
        let x0 = (ax.min(bx) - pad).floor().max(0.0) as u32;
        let y0 = (ay.min(by) - pad).floor().max(0.0) as u32;
        let x1 = ((ax.max(bx) + pad).ceil().max(0.0) as u32).min(width);
        let y1 = ((ay.max(by) + pad).ceil().max(0.0) as u32).min(height);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = segment_coverage(s, x as f64 + 0.5, y as f64 + 0.5).clamp(0.0, 1.0);
                let slot = &mut out[(y * width + x) as usize];
                if c > slot.0 {
                    *slot = (c, ink);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    mod collections {
        const FLATNESS_CHECK: usize = crate::stroke::FLOATS_PER_SEGMENT;
        use crate::build;
        use crate::eval::Frame;
        use crate::frame::{Inputs, prepare};
        use crate::stroke::{FLOATS_PER_SEGMENT, RESOLVED, SAMPLED, WORKED, with_every_curve};

        fn with(n: f64) -> Inputs {
            Inputs {
                time: 0.0,
                params: vec![("n".to_string(), n)],
            }
        }

        const DOTS: &str = "
            viewport { x: 0..10, y: 0..10 } style figure { width: 100px }
            param n = 3 in 0..9
            dots d = (i, 5) for i in 1..n";

        /// Each curve of an implicit collection is traced with its own values, and styled by
        /// them: here three circles, each as wide as its radius says and in its own color.
        #[test]
        fn implicit_curves_are_traced_one_for_each_instance() {
            let doc = "
                viewport { x: -4..4, y: -4..4 }
                param k = 1 in 0..2
                param other = 0 in 0..1
                curves rings = implicit (x, y): x² + y² = (k·r)² for r in 1..3";
            let sheet = "style rings { stroke: hue(r / 3); width: r·1px }";
            let figure = build(doc, &[sheet]).unwrap();
            let at = |k: f64, other: f64| {
                let inputs = Inputs {
                    time: 0.0,
                    params: vec![("k".to_string(), k), ("other".to_string(), other)],
                };
                prepare(&figure, &inputs, 400, 400, 1.0).unwrap()
            };
            let whole = at(1.0, 0.0);
            let radii = |strokes: &[f32]| {
                let mut found = std::collections::BTreeMap::new();
                for s in strokes.chunks(FLOATS_PER_SEGMENT) {
                    // A segment's half width is its curve's `r`, halved, and it's on that circle.
                    let r = f64::from(s[4]) * 2.0;
                    for end in [[s[0], s[1]], [s[2], s[3]]] {
                        let x = -4.0 + f64::from(end[0]) / 50.0;
                        let y = 4.0 - f64::from(end[1]) / 50.0;
                        let off = x.hypot(y) / r;
                        let (least, most) = found.entry(r as u32).or_insert((off, off));
                        (*least, *most) = (least.min(off), most.max(off));
                    }
                }
                found
            };
            let found = radii(&whole.strokes[0]);
            assert_eq!(found.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
            for (r, (least, most)) in &found {
                assert!(
                    (least - 1.0).abs() < 1e-3 && (most - 1.0).abs() < 1e-3,
                    "{r}"
                );
            }
            // A color for each, in the order they're drawn, and every segment names its own.
            assert_eq!(whole.colors.len(), 3 * 4);
            let (strokes, inks) = (&whole.strokes[0], &whole.inks[0]);
            assert_eq!(inks.len(), strokes.len() / FLOATS_PER_SEGMENT);
            for (s, ink) in strokes.chunks(FLOATS_PER_SEGMENT).zip(inks) {
                assert_eq!(f64::from(s[4]) * 2.0, f64::from(*ink), "the ink of a width");
            }
            // What they read moves them, and what they don't read leaves them as they were.
            let half = radii(&at(0.5, 0.0).strokes[0]);
            for (least, most) in half.values() {
                assert!((least - 0.5).abs() < 1e-3 && (most - 0.5).abs() < 1e-3);
            }
            assert_eq!(at(1.0, 1.0).strokes[0], whole.strokes[0]);
            assert_eq!(at(1.0, 0.0).strokes[0], whole.strokes[0]);
        }

        /// A `±` in an equation is its two curves, which is how a hyperbola's two branches are
        /// one statement, and where they meet both are the line between.
        #[test]
        fn an_equation_with_both_signs_is_two_curves() {
            let doc = "
                viewport { x: -5..5, y: -5..5 }
                param k = 1 in -2..2
                let B = (-1.5, 2)
                let C = (-1.5, -2)
                curves h = implicit (x, y): dist((x, y), B) - dist((x, y), C) = ±k";
            let sheet = "style h { stroke: black; width: 2px + self.sign·1px }";
            let figure = build(doc, &[sheet]).unwrap();
            for k in [1.0, 0.004, 0.0] {
                let inputs = Inputs {
                    time: 0.0,
                    params: vec![("k".to_string(), k)],
                };
                let strokes = prepare(&figure, &inputs, 400, 400, 1.0).unwrap().strokes;
                let mut seen = [false; 2];
                for s in strokes[0].chunks(FLOATS_PER_SEGMENT) {
                    // The + curve is 3 pixels wide and the - curve 1.
                    let sign = if s[4] == 1.5 { 1.0 } else { -1.0 };
                    seen[usize::from(sign < 0.0)] = true;
                    let x = -5.0 + f64::from(s[0]) / 40.0;
                    let y = 5.0 - f64::from(s[1]) / 40.0;
                    let apart = (x + 1.5).hypot(y - 2.0) - (x + 1.5).hypot(y + 2.0);
                    assert!(
                        (apart - sign * k).abs() < 1e-3,
                        "{k}: {apart} at ({x}, {y})"
                    );
                }
                assert_eq!(seen, [true, true], "{k}");
            }
        }

        /// Exactly at the pole, and either side of it, nothing is drawn through infinity.
        #[test]
        fn a_curve_through_a_pole_breaks_there() {
            // x = 1 + 1/t, which runs off to both infinities at t = 0.
            let doc = "viewport { x: -4..4, y: -4..4 }
                   curve c = parametric (t): (1 + 1 / t, t) for t in -3..3";
            let figure = crate::build(doc, &[]).unwrap();
            let env = crate::eval::frame_env(&figure, &crate::frame::Inputs::at(0.0)).unwrap();
            let crate::ir::Form::Parametric(arc) = &figure.scene.marks[0].form else {
                panic!();
            };
            let view =
                crate::frame::view_for(&figure, &crate::frame::Inputs::at(0.0), 400, 400).unwrap();
            let sampled = crate::stroke::sample_arc(arc, &env, &view, 400, 400).unwrap();
            assert_eq!(sampled.pieces.len(), 2, "one each side of the pole");
            for piece in &sampled.pieces {
                assert!(piece.iter().flatten().all(|v| v.is_finite()));
                let side = piece[0][1].signum();
                assert!(
                    piece.iter().all(|p| p[1].signum() == side),
                    "a piece crosses t = 0"
                );
            }
        }

        /// A piece that lies wholly between two of the first samples is still found, beside
        /// one they reach, and a curve with no point at any of them is still nothing.
        #[test]
        fn a_piece_between_two_first_samples_is_found() {
            // A point exists only where `sqrt` has a value: for t within `half` of 0.3, and past
            // `rest`. The first samples are 1/32 apart, at 0.28125 and 0.3125, so a piece
            // narrower than that around 0.3 has neither.
            let sampled = |half: f64, rest: f64| {
                let doc = format!(
                    "viewport {{ x: 0..1, y: -1..1 }}
                     fn there(t) = sqrt(max({half} - abs(t - 0.3), t - {rest}))
                     curve c = parametric (t): (t, there(t) - there(t)) for t in 0..1"
                );
                let figure = crate::build(&doc, &[]).unwrap();
                let at = crate::frame::Inputs::at(0.0);
                let env = crate::eval::frame_env(&figure, &at).unwrap();
                let crate::ir::Form::Parametric(arc) = &figure.scene.marks[0].form else {
                    panic!();
                };
                let view = crate::frame::view_for(&figure, &at, 400, 400).unwrap();
                crate::stroke::sample_arc(arc, &env, &view, 400, 400).unwrap()
            };
            let found = sampled(0.008, 0.7);
            assert!(!found.complete);
            let [piece, rest] = &found.pieces[..] else {
                panic!("{} pieces", found.pieces.len());
            };
            // Both its ends are closed in on, as the ends of any piece are.
            let (first, last) = (piece[0][0], piece[piece.len() - 1][0]);
            assert!((first - 0.292).abs() < 1e-6, "{first}");
            assert!((last - 0.308).abs() < 1e-6, "{last}");
            assert!((rest[0][0] - 0.7).abs() < 1e-6);
            // One that the first samples do reach is the same piece it always was.
            let wide = sampled(0.1, 2.0);
            assert_eq!(wide.pieces.len(), 1);
            assert!((wide.pieces[0][0][0] - 0.2).abs() < 1e-6);
            // With no point at any first sample, the curve is taken to have none: one built on
            // a value that doesn't exist has none anywhere, and isn't worth looking into.
            assert!(sampled(0.008, 2.0).pieces.is_empty());
        }

        #[test]
        fn a_collection_is_one_layer_with_a_count_that_follows_its_range() {
            let f = build(DOTS, &["style d { fill: black; radius: 3px }"]).unwrap();
            let count = |n: f64| {
                let p = prepare(&f, &with(n), 100, 100, 1.0).unwrap();
                assert_eq!(p.strokes.len(), 1);
                p.strokes[0].len() / FLOATS_PER_SEGMENT
            };
            // Both ends are included.
            assert_eq!(count(3.0), 3);
            assert_eq!(count(7.0), 7);
            assert_eq!(count(0.0), 0);
        }

        #[test]
        fn dots_cover_a_disc_in_the_color_they_are_filled_with() {
            let f = build(DOTS, &["style d { fill: black; radius: 3px }"]).unwrap();
            let frame = Frame::new(&f, &with(3.0), 100, 100).unwrap();
            // World (2, 5) is pixel (20, 50).
            assert_eq!(frame.shade(20.5, 50.5).unwrap(), [0.0; 3]);
            assert_eq!(frame.shade(20.5, 55.5).unwrap(), [1.0; 3]);
            assert_eq!(frame.shade(5.5, 50.5).unwrap(), [1.0; 3]);
        }

        #[test]
        fn a_size_can_vary_per_instance_and_know_the_scale() {
            // 10 px per world unit, so radius 0.2·i is 2·i px, capped at 5 px.
            let f = build(
                DOTS,
                &["style d { fill: black; radius: min(0.2·i·self.scale·1px, 5px) }"],
            )
            .unwrap();
            let p = prepare(&f, &with(4.0), 100, 100, 1.0).unwrap();
            let radii: Vec<f32> = p.strokes[0]
                .chunks(FLOATS_PER_SEGMENT)
                .map(|s| s[4])
                .collect();
            assert_eq!(radii, [2.0, 4.0, 5.0, 5.0]);
            // That's only for what's worked out per instance.
            let err = build(DOTS, &["style d { fill: black; opacity: i }"]).unwrap_err();
            assert!(err.message.contains("unknown name"), "{err}");
        }

        #[test]
        fn circles_follow_their_radius_within_flatness() {
            let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }
                       circles c = circle((0, 0), (1 + i, 0)) for i in 0..0";
            let f = build(doc, &["style c { stroke: black; width: 2px }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            let segments: Vec<&[f32]> = p.strokes[0].chunks(FLOATS_PER_SEGMENT).collect();
            assert!(segments.len() > 40);
            for s in segments {
                let r = (s[0] as f64 - 200.0).hypot(s[1] as f64 - 200.0);
                assert!((r - 100.0).abs() < 1e-3, "{r}");
            }
            let frame = Frame::new(&f, &Inputs::at(0.0), 400, 400).unwrap();
            // On the line, nearly all of the pixel is covered.
            assert!(frame.shade(300.5, 200.5).unwrap()[0] < 0.01);
            assert_eq!(frame.shade(200.5, 200.5).unwrap(), [1.0; 3]);
        }

        #[test]
        fn what_cannot_be_seen_costs_nothing() {
            let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }
                       circles far = circle((50, 50), (51, 50)) for i in 0..9
                       circles tiny = circle((0, 0), (0.0001, 0)) for i in 0..9
                       dots away = (50, 50) for i in 0..9";
            let f = build(
                doc,
                &["style far, tiny { stroke: black; width: 1px }
                   style away { fill: black }"],
            )
            .unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            assert!(p.strokes.iter().all(Vec::is_empty), "{:?}", p.strokes);
        }

        /// Only the instances that don't exist go, not the whole collection.
        #[test]
        fn an_absent_instance_leaves_a_gap() {
            let doc = "viewport { x: -5..5, y: -5..5 } style figure { width: 100px }
                       curve c = circle((0, 0), (2, 0))
                       dots d = intersect(c, line((i, 0), (i, 1)), 1) for i in -4..4";
            let f = build(doc, &["style d { fill: black }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            assert_eq!(p.strokes[0].len() / FLOATS_PER_SEGMENT, 5);
        }

        #[test]
        fn a_with_name_is_worked_out_per_instance_and_styles_can_read_it() {
            let doc = "viewport { x: 0..10, y: 0..10 } style figure { width: 100px }
                       dots d = (z.x, 5) for i in 1..3 with z = (i·2, i), s = z.y";
            let f = build(doc, &["style d { fill: black; radius: s·1px }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            let got: Vec<(f32, f32)> = p.strokes[0]
                .chunks(FLOATS_PER_SEGMENT)
                .map(|s| (s[0], s[4]))
                .collect();
            assert_eq!(got, [(20.0, 1.0), (40.0, 2.0), (60.0, 3.0)]);
        }

        /// A circle far bigger than the frame stays true to the flatness where it's seen.
        #[test]
        fn a_huge_circle_is_only_sampled_where_it_can_be_seen() {
            let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }
                       circles c = circle((0, -1000), (0, 0)) for i in 0..0";
            let f = build(doc, &["style c { stroke: black; width: 2px }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            let segments: Vec<&[f32]> = p.strokes[0].chunks(FLATNESS_CHECK).collect();
            // Nearly straight here, so few pieces are enough, where it was over a thousand.
            assert!(
                segments.len() >= 4 && segments.len() < 50,
                "{}",
                segments.len()
            );
            for s in &segments {
                // Mid-chord, it's within the flatness of the true curve.
                let (mx, my) = ((s[0] + s[2]) as f64 / 2.0, (s[1] + s[3]) as f64 / 2.0);
                let r = (mx - 200.0).hypot(my - 100_200.0);
                assert!((r - 100_000.0).abs() < 0.1, "{r}");
            }
            // It crosses the whole frame, along the top of the world's y = 0.
            let frame = Frame::new(&f, &Inputs::at(0.0), 400, 400).unwrap();
            assert!(frame.shade(10.5, 200.5).unwrap()[0] < 0.5);
            assert!(frame.shade(390.5, 200.5).unwrap()[0] < 0.5);
            assert_eq!(frame.shade(200.5, 150.5).unwrap(), [1.0; 3]);
        }

        #[test]
        fn a_radius_caps_a_circle_in_pixels() {
            let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }
                       circles c = circle((0, 0), (1, 0)) for i in 0..0";
            let f = build(doc, &["style c { stroke: black; width: 1px; radius: 6px }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            let r = (p.strokes[0][0] as f64 - 200.0).hypot(p.strokes[0][1] as f64 - 200.0);
            assert!((r - 6.0).abs() < 1e-3, "{r}");
        }

        #[test]
        fn a_curve_can_end_in_a_head() {
            let doc = "viewport { x: 0..100, y: 0..100 } style figure { width: 100px }
                       curve c = parametric (t): (t, 50) for t in 10..90";
            let f = build(doc, &["style c { stroke: black; width: 2px; head: 10px }"]).unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            let last = p.strokes[0].chunks(FLOATS_PER_SEGMENT).last().unwrap();
            // The head: from 10 px back, tapering to nothing at the tip.
            assert_eq!((last[0], last[2]), (80.0, 90.0));
            assert_eq!((last[4], last[5]), (4.5, 0.0));
            // The stroke stops inside it.
            let chunks: Vec<_> = p.strokes[0].chunks(FLOATS_PER_SEGMENT).collect();
            let stroke_end = chunks[chunks.len() - 2][2];
            assert!((stroke_end - 83.0).abs() < 1e-3, "{stroke_end}");
            let frame = Frame::new(&f, &Inputs::at(0.0), 100, 100).unwrap();
            assert_eq!(frame.shade(50.5, 50.5).unwrap(), [0.0; 3]);
            assert_eq!(frame.shade(50.5, 55.5).unwrap(), [1.0; 3]);
            assert!(frame.shade(85.5, 50.5).unwrap()[0] < 0.5);
            assert_eq!(frame.shade(85.5, 56.5).unwrap(), [1.0; 3]);
        }

        #[test]
        fn a_head_is_held_to_its_curves_last_stretch() {
            let doc = "viewport { x: 0..100, y: 0..100 } style figure { width: 100px }
                       curve c = parametric (t): (10 + 80·t / 4, 50) for t in 0..4";
            let f = build(
                doc,
                &["style c { stroke: black; width: 2px; head: 50px; head_span: 1 }"],
            )
            .unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            let last = p.strokes[0].chunks(FLOATS_PER_SEGMENT).last().unwrap();
            // One unit of t is 20 px, and 60% of that is 12.
            assert!((last[7] - 12.0).abs() < 1e-3, "{}", last[7]);
            // When the range runs the other way, its last stretch is toward its start. Here
            // that's t = 1, 20 px back, and not t = -1, which is only 10.
            let doc = "viewport { x: 0..100, y: 0..100 } style figure { width: 100px }
                       curve c = parametric (t): (20·exp(t·ln(2)), 50) for t in 2..0";
            let f = build(
                doc,
                &["style c { stroke: black; width: 2px; head: 50px; head_span: 1 }"],
            )
            .unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 100, 100, 1.0).unwrap();
            let last = p.strokes[0].chunks(FLOATS_PER_SEGMENT).last().unwrap();
            assert!((last[7] - 12.0).abs() < 1e-3, "{}", last[7]);
        }

        #[test]
        fn a_runaway_range_fails_loudly() {
            let doc = "dots d = (i, 0) for i in 0..9999999";
            let f = build(doc, &["style d { fill: black }"]).unwrap();
            let err = prepare(&f, &Inputs::at(0.0), 10, 10, 1.0).unwrap_err();
            assert!(err.message.contains("instances"), "{err}");
        }

        /// A frame's strokes as bits, and how many curves were sampled for them.
        fn drawn(doc: &str, sheet: &str, every: bool) -> (Vec<Vec<u32>>, usize) {
            let f = build(doc, &[sheet]).unwrap();
            let before = SAMPLED.get();
            let draw = || prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            let p = if every {
                with_every_curve(draw)
            } else {
                draw()
            };
            let bits = |s: &Vec<f32>| s.iter().map(|v| v.to_bits()).collect();
            (p.strokes.iter().map(bits).collect(), SAMPLED.get() - before)
        }

        /// A grid at every scale is a thousand lines each way, and a view shows a few dozen: the
        /// level whose cells it can tell apart, and a line or two of each coarser one. Only
        /// those are sampled, in a view two across and in one a millionth of that, and what's
        /// drawn is what sampling every line draws, to the bit.
        #[test]
        fn a_grid_at_every_scale_samples_the_lines_a_view_may_show() {
            let sheet = "style across, up { stroke: black;
                             width: 0.75px·smoothstep(log(8), log(90), log(c·self.scale)) }";
            for half in [1.0, 0.03, 1e-4, 2e-7] {
                let (x, y) = (0.2222213, 0.9001307);
                let doc = format!(
                    "viewport {{ x: {}..{}, y: {}..{} }} style figure {{ width: 400px }}
                     let at = ({x}, {y})
                     curves across = parametric (t): (c·(round(at.x / c) + m), at.y + 60·c·t)
                       for t in -1..1 for j in 0..9, m in -60..60 with c = 10^(-j)
                     curves up = parametric (t): (at.x + 60·c·t, c·(round(at.y / c) + m))
                       for t in -1..1 for j in 0..9, m in -60..60 with c = 10^(-j)",
                    x - half,
                    x + half,
                    y - half,
                    y + half
                );
                let (some, sampled) = drawn(&doc, sheet, false);
                let (all, every) = drawn(&doc, sheet, true);
                assert_eq!(some, all, "a view {half} either way");
                let lines = |strokes: &[Vec<u32>]| strokes.iter().map(Vec::len).sum::<usize>();
                assert!(lines(&some) > 0, "a view {half} either way draws nothing");
                // Each line that's sampled is one a frame's width of the frame, at most.
                assert!(
                    sampled <= 260 && 3 * sampled <= every,
                    "a view {half} either way: {sampled} lines sampled, of {every}"
                );
            }
        }

        /// The lines of a surface in a turned view cross the page at a slant, so a far one is
        /// past no one edge of the frame all the way along, and it's told stretch by stretch.
        /// What's drawn is what sampling every line draws.
        #[test]
        fn a_turned_surfaces_far_lines_are_left_out() {
            let sheet = "style wires { stroke: black;
                             width: 1px·smoothstep(log(16), log(60), log(c·self.scale)) }";
            for (half, yaw) in [(0.5, 0.6), (1e-3, -2.1), (1e-5, 0.6), (1e-5, 1.3)] {
                let (x, y) = (0.2222213, 0.9001307);
                let doc = format!(
                    "let at = ({x}, {y})
                     fn on(v) = (v.x, v.y, 0.3·sin(3·v.x)·cos(2·v.y))
                     let low = on((at.x - {half}, at.y - {half}))
                     let high = on((at.x + {half}, at.y + {half}))
                     viewport {{ fit: low high, pad: 1, up: z, yaw: {yaw}, pitch: 0.9 }}
                     style figure {{ width: 400px }}
                     curves wires = parametric (t): on((c·(round(at.x / c) + m), at.y + 30·c·t))
                       for t in -1..1 for j in 0..7, m in -30..30 with c = 10^(-j)"
                );
                let (some, sampled) = drawn(&doc, sheet, false);
                let (all, every) = drawn(&doc, sheet, true);
                assert_eq!(some, all, "a view {half} either way, turned {yaw}");
                assert!(some.iter().any(|s| !s.is_empty()), "{half}: nothing drawn");
                assert!(
                    2 * sampled <= every,
                    "a view {half} either way, turned {yaw}: {sampled} sampled, of {every}"
                );
            }
        }

        /// Turning a view moves every point of a surface's lines and none of the surface, so a
        /// turn works each first point out from what was kept of it before the view was read,
        /// and not from the surface again. What's drawn is what a figure that kept nothing
        /// draws, to the bit: after a turn, a tilt, another turn, a change to the surface, which
        /// starts over, a frame of another size, and the same frame again.
        #[test]
        fn a_turn_works_a_surfaces_lines_out_from_where_they_were() {
            let sheet = "style wires { stroke: black; width: 1px }";
            let frames: [(f64, f64, f64, u32); 9] = [
                (0.6, 0.9, 0.3, 400),
                (0.9, 0.9, 0.3, 400),
                (0.9, 0.2, 0.3, 400),
                (-2.5, 1.2, 0.3, 400),
                (-2.5, 1.2, 0.5, 400),
                (-2.4, 1.2, 0.5, 400),
                (-2.4, 1.2, 0.5, 300),
                (-2.4, 1.2, 0.5, 300),
                (0.0, 0.0, 0.5, 300),
            ];
            // A surface, one with a pole on it, a view that's only turned about one axis, and a
            // `with` name that reads the param the view turns by, so that a turn changes the
            // surface too and only a tilt leaves it where it was.
            let figures = [
                (
                    "viewport { fit: low high, pad: 1, up: z, yaw: turn, pitch: tilt }",
                    "(m / 4, t, lift·sin(3·t)·cos(2·m / 4)) for t in -1..1 for m in -8..8",
                    true,
                ),
                (
                    "viewport { fit: low high, pad: 1, up: z, yaw: turn, pitch: tilt }",
                    "(m / 4, t, lift / (t - m / 16)) for t in -1..1 for m in -8..8",
                    true,
                ),
                (
                    "viewport { fit: low high, pad: 1, yaw: turn }",
                    "(t, lift·m / 8, t·t·m / 8) for t in -1..1 for j in 0..1, m in -8..8",
                    true,
                ),
                (
                    "viewport { fit: low high, pad: 1, up: z, yaw: turn, pitch: tilt }",
                    "(m / 4, t, lift·d·t) for t in -1..1 for m in -8..8 with d = cos(turn)",
                    false,
                ),
            ];
            for (viewport, wires, apart) in figures {
                let doc = format!(
                    "param turn = 0.6 in -π..π
                     param tilt = 0.9 in -2..2
                     param lift = 0.3 in 0..1
                     let low = (-1, -1, 0)
                     let high = (1, 1, 1)
                     {viewport}
                     style figure {{ width: 400px }}
                     curves wires = parametric (t): {wires}"
                );
                let kept = build(&doc, &[sheet]).unwrap();
                let mut before = [f64::NAN; 3];
                for (turn, tilt, lift, width) in frames {
                    let inputs = Inputs {
                        time: 0.0,
                        params: vec![
                            ("turn".to_string(), turn),
                            ("tilt".to_string(), tilt),
                            ("lift".to_string(), lift),
                        ],
                    };
                    let bits = |p: crate::frame::Prepared| -> Vec<Vec<u32>> {
                        let bits = |s: &Vec<f32>| s.iter().map(|v| v.to_bits()).collect();
                        p.strokes.iter().map(bits).collect()
                    };
                    let fresh = build(&doc, &[sheet]).unwrap();
                    let fresh = bits(prepare(&fresh, &inputs, width, width, 1.0).unwrap());
                    WORKED.set([0; 2]);
                    let after = bits(prepare(&kept, &inputs, width, width, 1.0).unwrap());
                    let [whole, late] = WORKED.get();
                    let case = format!("{wires}: turned {turn}, tilted {tilt}, lifted {lift}");
                    assert_eq!(after, fresh, "{case}, {width} wide");
                    assert!(after.iter().any(|s| !s.is_empty()), "{case}: nothing drawn");
                    // Only a frame that the surface came through unchanged has anything kept.
                    // A frame of another size reads the same points, and works none out.
                    let same = before[0] == lift && (apart || before[1] == turn);
                    let tilted = viewport.contains("pitch") && before[2] != tilt;
                    let turned = same && (before[1] != turn || tilted);
                    match (turned, same) {
                        (true, _) => assert!(whole == 0 && late > 0, "{case}: {whole} {late}"),
                        (false, true) => assert_eq!(late, 0, "{case}"),
                        (false, false) => assert!(whole > 0 && late == 0, "{case}: {whole} {late}"),
                    }
                    before = [lift, turn, tilt];
                }
            }
        }

        /// A collection's point is the mark's own expressions, so it's resolved for the first
        /// frame and given each later frame's values: after a param moves, a view moves, and a
        /// turn. A name that stops having a value leaves nothing to draw, and no tape, and the
        /// point is resolved again once it has one. Each frame is what a figure that kept
        /// nothing draws, to the bit.
        #[test]
        fn a_collections_point_is_resolved_once_for_every_frame() {
            let doc = "param p = 0.5 in -3..3
                       param turn = 0.4 in -π..π
                       curve c = circle((0, 0), (2, 0))
                       let q = intersect(c, line((p, 0), (p, 1)), 1)
                       let low = (-3, -3, 0)
                       let high = (3, 3, 1)
                       viewport { fit: low high, pad: 1, up: z, yaw: turn, pitch: 0.8 }
                       style figure { width: 400px }
                       curves wires = parametric (t): (d·m, 3·t, q.y·sin(t + m)·d)
                         for t in -1..1 for j in 0..2, m in -9..9 with d = 3^(-j)";
            let sheet = "style wires { stroke: black; width: 1px }";
            let kept = build(doc, &[sheet]).unwrap();
            // The param, the turn, the frame's width, and whether the point is resolved.
            let frames = [
                (0.5, 0.4, 400, true),
                (0.5, 0.4, 400, false),
                (1.5, 0.4, 400, false),
                (1.5, -2.0, 400, false),
                (1.0, 1.0, 300, false),
                // Past the circle, where the line doesn't meet it.
                (2.5, 1.0, 300, true),
                (2.5, 1.0, 300, true),
                (1.0, 1.0, 300, true),
                (-1.0, 0.0, 300, false),
            ];
            for (at, turn, width, resolved) in frames {
                let inputs = Inputs {
                    time: 0.0,
                    params: vec![("p".to_string(), at), ("turn".to_string(), turn)],
                };
                let bits = |p: crate::frame::Prepared| -> Vec<Vec<u32>> {
                    let bits = |s: &Vec<f32>| s.iter().map(|v| v.to_bits()).collect();
                    p.strokes.iter().map(bits).collect()
                };
                let fresh = build(doc, &[sheet]).unwrap();
                let fresh = bits(prepare(&fresh, &inputs, width, width, 1.0).unwrap());
                RESOLVED.set(0);
                let after = bits(prepare(&kept, &inputs, width, width, 1.0).unwrap());
                let case = format!("p = {at}, turned {turn}, {width} wide");
                assert_eq!(after, fresh, "{case}");
                assert_eq!(RESOLVED.get() > 0, resolved, "{case}: {}", RESOLVED.get());
                let drawn = after.iter().any(|s| !s.is_empty());
                assert_eq!(drawn, at <= 2.0, "{case}");
            }
        }

        /// A run of curves is told apart only where nothing but the curve's point reads the
        /// variable that counts them. Where a `with` name does, or the range, each is looked at
        /// by itself, and it's the same frame.
        #[test]
        fn a_run_whose_names_read_its_count_is_drawn_curve_by_curve() {
            let sheet = "style lines { stroke: black; width: 1px }";
            for lines in [
                "(d, 5·t) for t in -1..1 for j in 0..2, m in -40..40 with d = m·10^(-j)",
                "(m·10^(-j), t) for t in -1..m / 8 for j in 0..2, m in -40..40",
                "(m / 10, 5·t) for t in -1..1 for m in -40..40",
            ] {
                let doc = format!(
                    "viewport {{ x: -1..1, y: -1..1 }} style figure {{ width: 400px }}
                     curves lines = parametric (t): {lines}"
                );
                let (some, _) = drawn(&doc, sheet, false);
                let (all, _) = drawn(&doc, sheet, true);
                assert_eq!(some, all, "{lines}");
                assert!(some.iter().any(|s| !s.is_empty()), "{lines}: nothing drawn");
            }
        }

        #[test]
        fn a_collection_is_not_in_a_labels_way() {
            let doc = "viewport { x: -2..2, y: -2..2 } style figure { width: 400px }
                       dots d = (i, 0) for i in -2..2
                       label n = \"P\" at (0, 0)";
            let f = build(
                doc,
                &["style d { fill: black }
                   style n { place: settle; size: 16px }"],
            )
            .unwrap();
            let p = prepare(&f, &Inputs::at(0.0), 400, 400, 1.0).unwrap();
            assert_eq!((p.labels[0].x, p.labels[0].y), (200.0, 200.0));
        }
    }
    use crate::build as build_figure;
    use crate::frame::{Inputs, prepare};

    fn supersampled(t: f64, nx: f64, ny: f64) -> f64 {
        // Pixel centered at 0, covered where n·q <= t.
        let n = 512;
        let mut inside = 0;
        for j in 0..n {
            for i in 0..n {
                let qx = (i as f64 + 0.5) / n as f64 - 0.5;
                let qy = (j as f64 + 0.5) / n as f64 - 0.5;
                if nx * qx + ny * qy <= t {
                    inside += 1;
                }
            }
        }
        inside as f64 / (n * n) as f64
    }

    #[test]
    fn box_coverage_matches_a_supersampled_edge() {
        let mut box_worst = 0.0f64;
        let mut ramp_worst = 0.0f64;
        for angle in [0.0f64, 7.0, 22.5, 45.0, 60.0, 89.0, 133.0] {
            let (ny, nx) = angle.to_radians().sin_cos();
            for t in [-0.9, -0.6, -0.3, -0.1, 0.0, 0.2, 0.45, 0.7] {
                let truth = supersampled(t, nx, ny);
                box_worst = box_worst.max((box_coverage(t, nx, ny) - truth).abs());
                ramp_worst = ramp_worst.max(((0.5 + t).clamp(0.0, 1.0) - truth).abs());
            }
        }
        assert!(box_worst < 3e-3, "box filter error {box_worst}");
        // The common one-pixel ramp is measurably worse, which is why it isn't used.
        assert!(
            ramp_worst > 10.0 * box_worst,
            "ramp {ramp_worst}, box {box_worst}"
        );
    }

    const CIRCLE: &str = "curve c = implicit (x, y): x^2 + y^2 = 1";

    /// A figure's first mark as lines, at 400 pixels, with params set.
    fn lines_of(doc: &str, params: &[(&str, f64)]) -> Vec<Polyline> {
        let figure = build_figure(doc, &[]).unwrap();
        let inputs = Inputs {
            time: 0.0,
            params: params.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        };
        let env = crate::eval::frame_env(&figure, &inputs).unwrap();
        let (form, view) = (&figure.scene.marks[0].form, &figure.scene.viewport);
        lines(form, &env, view, 400, 400, false, 0.0).unwrap()
    }

    /// A square or an `abs` is 0 without going below it, so a curve written as one has no
    /// change of sign to find. It's traced as what's squared, which has.
    #[test]
    fn a_curve_that_only_touches_zero_is_traced() {
        let view = "viewport { x: -2..2, y: -2..2 }\n";
        for (curve, on) in [
            ("(x - y)² = 0", [1.0, -1.0]),
            ("abs(x + y) = 0", [1.0, 1.0]),
            ("0 = (x + y)^4", [1.0, 1.0]),
        ] {
            let found = lines_of(&format!("{view}curve c = implicit (x, y): {curve}"), &[]);
            assert_eq!(found.len(), 1, "{curve}");
            let points = &found[0].points;
            for p in points {
                assert!((on[0] * p[0] + on[1] * p[1]).abs() < 1e-9, "{curve}: {p:?}");
            }
            // From one side of the view to the other.
            let (first, last) = (points[0], points[points.len() - 1]);
            assert!(
                (first[0] - last[0]).abs() > 4.0,
                "{curve}: {first:?} {last:?}"
            );
        }
        // A size that would have to be below 0 is still no curve.
        let doc = format!("{view}curve c = implicit (x, y): abs(x + y) = -1");
        assert!(lines_of(&doc, &[]).is_empty());
    }

    /// A hyperbola as one equation is below zero only between its two branches, a sliver the
    /// grid loses as the branches close on the line they become. Each branch crosses zero.
    #[test]
    fn a_hyperbola_is_whole_as_it_closes_to_a_line() {
        let doc = |sides: [&str; 2]| {
            format!(
                "viewport {{ x: -5..5, y: -5..5 }}
                 param k = 1 in -2..2
                 let B = (-1.5, 2)
                 let C = (-1.5, -2)
                 curve h = implicit (x, y): {} = {}",
                sides[0], sides[1]
            )
        };
        let forms = [
            ["abs(dist((x, y), B) - dist((x, y), C))", "abs(k)"],
            ["(dist((x, y), B) - dist((x, y), C))²", "k²"],
        ];
        let apart = |p: &[f64; 2]| (p[0] + 1.5).hypot(p[1] - 2.0) - (p[0] + 1.5).hypot(p[1] + 2.0);
        for sides in forms {
            for k in [1.0, 0.004, 0.0, -0.004] {
                let found = lines_of(&doc(sides), &[("k", k)]);
                // Two branches, each from one side of the view to the other and on the curve.
                assert_eq!(found.len(), 2, "{sides:?} at {k}");
                for line in &found {
                    let (first, last) = (line.points[0], line.points[line.points.len() - 1]);
                    assert!((first[0] - last[0]).abs() > 10.0, "{sides:?} at {k}");
                    for p in &line.points {
                        let off = apart(p).abs() - k.abs();
                        assert!(off.abs() < 1e-6, "{sides:?} at {k}: {p:?} is {off} off");
                    }
                }
                // One above the line between the two points and one below, and at 0 both on it.
                let mut heights: Vec<f64> = found.iter().map(|l| l.points[0][1]).collect();
                heights.sort_by(f64::total_cmp);
                if k == 0.0 {
                    assert!(heights.iter().all(|y| y.abs() < 1e-9), "{heights:?}");
                } else {
                    assert!(heights[0] < 0.0 && heights[1] > 0.0, "{heights:?}");
                }
            }
        }
    }

    fn layer_of(doc: &str, sheet: &str, size: u32) -> Vec<f32> {
        let figure = build_figure(doc, &[sheet]).unwrap();
        prepare(&figure, &Inputs::at(0.0), size, size, 1.0)
            .unwrap()
            .strokes
            .remove(0)
    }

    /// A wide stroke on a traced curve runs past the frame by more than half its width, so its
    /// square end can't show inside, even where the curve leaves at a slant.
    #[test]
    fn a_wide_traced_stroke_ends_out_of_sight() {
        // It leaves through the top at a shallow slant, so a square end there would tilt into view.
        let doc = "viewport { x: -1..1, y: -1..1 }\n\
                   curve c = implicit (x, y): y = 0.35·x + 0.8 + 0.01·x^2";
        for (width, beyond) in [(2.0, 5.0), (40.0, 21.0), (90.0, 46.0)] {
            let segments = layer_of(
                doc,
                &format!("style c {{ stroke: black; width: {width}px }}"),
                256,
            );
            let first = &segments[..FLOATS_PER_SEGMENT];
            let last = &segments[segments.len() - FLOATS_PER_SEGMENT..];
            for (x, y) in [(first[0], first[1]), (last[2], last[3])] {
                // How far outside the 256-pixel frame it ends.
                let outside = (-x).max(x - 256.0).max(-y).max(y - 256.0);
                assert!(outside >= beyond, "{width}px: the line ends at ({x}, {y})");
            }
        }
    }

    fn layer(sheet: &str, size: u32) -> Vec<f32> {
        layer_of(CIRCLE, sheet, size)
    }

    /// Where a layer's segments start and end, in device pixels, in order.
    fn ends(s: &[f32]) -> ([f64; 2], [f64; 2]) {
        let first = &s[..FLOATS_PER_SEGMENT];
        let last = &s[s.len() - FLOATS_PER_SEGMENT..];
        (
            [first[0] as f64, first[1] as f64],
            [last[2] as f64, last[3] as f64],
        )
    }

    #[test]
    fn trim_draws_from_a_strokes_start() {
        // A circle starts due east of its center and runs counterclockwise, so a quarter of it
        // ends due north. The view is 4 units across 400 pixels, with y down.
        let layer =
            |sheet: &str, size: u32| layer_of("curve c = circle((0, 0), (1, 0))", sheet, size);
        let quarter = layer("style c { stroke: black; width: 2px; trim: 0.25 }", 400);
        let (start, end) = ends(&quarter);
        assert!(
            (start[0] - 300.0).abs() < 0.5 && (start[1] - 200.0).abs() < 0.5,
            "{start:?}"
        );
        assert!(
            (end[0] - 200.0).abs() < 0.5 && (end[1] - 100.0).abs() < 0.5,
            "{end:?}"
        );
        let length = |s: &[f32]| s[s.len() - FLOATS_PER_SEGMENT + 7] as f64;
        let whole = layer("style c { stroke: black; width: 2px; draw: line }", 400);
        assert!((length(&quarter) / length(&whole) - 0.25).abs() < 0.01);
        // All of it is the circle as it was, and none of it is nothing.
        assert_eq!(
            layer("style c { stroke: black; width: 2px; trim: 1 }", 400),
            whole
        );
        assert!(layer("style c { stroke: black; width: 2px; trim: 0 }", 400).is_empty());
        assert!(layer("style c { stroke: black; width: 2px; trim: -1 }", 400).is_empty());

        // A segment by its length, and an arrow from its tail, with its head at the new tip.
        let doc =
            "viewport { x: 0..4, y: 0..4 }\nsegment s = (0, 2), (4, 2)\narrow a = (0, 1), (4, 1)";
        let figure = build_figure(
            doc,
            &["style s, a { stroke: black; width: 2px; trim: 0.5 }"],
        )
        .unwrap();
        let strokes = prepare(&figure, &Inputs::at(0.0), 400, 400, 1.0)
            .unwrap()
            .strokes;
        let (start, end) = ends(&strokes[0]);
        assert_eq!((start, end), ([0.0, 200.0], [200.0, 200.0]));
        let (_, tip) = ends(&strokes[1]);
        assert_eq!(tip, [200.0, 300.0]);
    }

    #[test]
    fn ticks_cross_a_segments_middle() {
        let doc = "viewport { x: 0..4, y: 0..4 }\nsegment s = (0, 2), (4, 2)";
        let sheet = |extra: &str| {
            format!(
                "style s {{ stroke: black; width: 2px; dash: 5px; ticks: 2; tick: 10px; {extra} }}"
            )
        };
        let figure = build_figure(doc, &[&sheet("")]).unwrap();
        let s = prepare(&figure, &Inputs::at(0.0), 400, 400, 1.0)
            .unwrap()
            .strokes
            .remove(0);
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        // Two ticks first, square to the line and 4 px apart about its middle, and not dashed.
        let ticks: Vec<&&[f32]> = segments.iter().filter(|g| g[0] == g[2]).collect();
        assert_eq!(ticks.len(), 2);
        let mut xs: Vec<f32> = ticks.iter().map(|g| g[0]).collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs, [198.0, 202.0]);
        for g in &ticks {
            assert_eq!(((g[1] - g[3]).abs(), g[8], g[9]), (10.0, 0.0, 0.0));
        }
        // They wait for a trimmed line to reach its middle.
        let count = |extra: &str| {
            let figure = build_figure(doc, &[&sheet(extra)]).unwrap();
            let s = prepare(&figure, &Inputs::at(0.0), 400, 400, 1.0)
                .unwrap()
                .strokes
                .remove(0);
            s.chunks(FLOATS_PER_SEGMENT)
                .filter(|g| g[0] == g[2])
                .count()
        };
        assert_eq!((count("trim: 0.4"), count("trim: 0.5")), (0, 2));
        let err = build_figure("let P = (0, 0)\ndot P", &["style P { ticks: 1 }"]).unwrap_err();
        assert!(err.message.contains("isn't a segment"), "{err}");
    }

    #[test]
    fn trim_a_polygon_by_its_length() {
        let line = Polyline {
            points: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 0.0]],
            closed: true,
            params: Vec::new(),
        };
        let half = trim_line(&line, 0.4);
        assert!(!half.closed);
        let total = 4.0 + 8f64.sqrt();
        let want = 0.4 * total - 2.0;
        assert_eq!(half.points.len(), 3);
        assert!(
            (half.points[2][1] - want).abs() < 1e-12,
            "{:?}",
            half.points
        );
    }

    #[test]
    fn only_a_stroke_with_a_start_can_be_trimmed() {
        let cases = [
            (
                "let P = (0, 0)\ndot P",
                "style P { fill: black; trim: 0.5 }",
                "no start",
            ),
            (
                "curve c = implicit (x, y): x² + y² = 1",
                "style c { stroke: black; trim: 0.5 }",
                "no start",
            ),
            (
                "region r = (0, 0), (1, 0), (0, 1)",
                "style r { stroke: black; trim: 0.5 }",
                "no start",
            ),
            (
                "circles cs = circle((k, 0), (k + 1, 0)) for k in 0..2",
                "style cs { stroke: black; trim: 0.5 }",
                "no start",
            ),
            (
                "curve c = circle((0, 0), (1, 0))",
                "style c { stroke: black; draw: field; trim: 0.5 }",
                "per pixel",
            ),
        ];
        for (doc, sheet, want) in cases {
            let err = build_figure(doc, &[sheet]).unwrap_err();
            assert!(err.message.contains(want), "{doc}: {err}");
        }
    }

    #[test]
    fn segments_chain_and_measure_arc_length() {
        let s = layer("style c { stroke: black; width: 2px }", 400);
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        for pair in segments.windows(2) {
            assert_eq!(pair[0][2..4], pair[1][0..2]);
            assert_eq!(pair[0][7], pair[1][6]);
        }
        // A unit circle at 100 px per unit.
        let total = segments.last().unwrap()[7];
        assert!((total - 628.3).abs() < 0.5, "{total}");
        assert!(segments.iter().all(|g| g[4] == 1.0 && g[5] == 1.0));
    }

    #[test]
    fn taper_follows_self_t() {
        let s = layer("style c { stroke: black; width: 1px + 9px * self.t }", 400);
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        assert!((segments[0][4] - 0.5).abs() < 1e-3);
        assert!((segments.last().unwrap()[5] - 5.0).abs() < 1e-3);
    }

    /// A line across the view, in space: its z is its x less `c`, so it crosses z = 0 at x = c.
    fn crossing(c: f64, sheet: &str) -> Vec<f32> {
        let doc = format!(
            "viewport {{ x: -1..1, y: -1..1 }}\nlet c = {c}\n\
             curve l = parametric (u): (u, 0, u - c) for u in -1..1"
        );
        layer_of(&doc, sheet, 400)
    }

    #[test]
    fn an_opacity_that_follows_depth_cuts_the_stroke_at_the_crossing() {
        // The line is straight, so it's sampled every 12.5 pixels, and the cut still lands on
        // the crossing, wherever that is between samples.
        for c in [-0.613, 0.0, 0.2071, 0.75] {
            let s = crossing(
                c,
                "style l { stroke: black; width: 2px; opacity: 0.6 + 0.4·sign(self.z) }",
            );
            let at = (c + 1.0) * 200.0;
            let (mut behind, mut ahead) = (0, 0);
            for g in s.chunks(FLOATS_PER_SEGMENT) {
                let (x0, x1, faded) = (g[0] as f64, g[2] as f64, g[11] as f64);
                if x1 <= at - CUT_PX {
                    assert!((faded - 0.8).abs() < 1e-6, "c = {c}: {faded} at {x0}..{x1}");
                    behind += 1;
                } else if x0 >= at + CUT_PX {
                    assert!(faded.abs() < 1e-6, "c = {c}: {faded} at {x0}..{x1}");
                    ahead += 1;
                }
            }
            assert!(behind > 0 && ahead > 0, "c = {c}");
            // And coverage carries it: full ink ahead of the crossing, a fifth behind.
            let coverage = rasterize(&s, 400, 400);
            let on_line = |x: f64| coverage[200 * 400 + x as usize];
            assert!((on_line(at + 6.0) - 1.0).abs() < 1e-6, "c = {c}");
            assert!((on_line(at - 6.0) - 0.2).abs() < 1e-6, "c = {c}");
        }
    }

    #[test]
    fn a_width_that_follows_depth_steps_at_the_crossing() {
        let s = crossing(
            0.2071,
            "style l { stroke: black; width: 4px + 2px·sign(self.z) }",
        );
        let at = 1.2071 * 200.0;
        for g in s.chunks(FLOATS_PER_SEGMENT) {
            let (x0, x1) = (g[0] as f64, g[2] as f64);
            if x1 <= at - CUT_PX {
                assert_eq!((g[4], g[5]), (1.0, 1.0), "{x0}..{x1}");
            } else if x0 >= at + CUT_PX {
                assert_eq!((g[4], g[5]), (3.0, 3.0), "{x0}..{x1}");
            }
        }
    }

    #[test]
    fn a_stroke_that_reads_nothing_along_it_is_cut_nowhere() {
        // The same line with a plain style is its samples and no more, with all its ink.
        let plain = crossing(
            0.2071,
            "style l { stroke: black; width: 2px; opacity: 0.5 }",
        );
        assert_eq!(plain.len() / FLOATS_PER_SEGMENT, INITIAL_INTERVALS);
        assert!(plain.chunks(FLOATS_PER_SEGMENT).all(|g| g[11] == 0.0));
        // And a taper, which runs straight between samples, isn't cut either.
        let taper = crossing(0.2071, "style l { stroke: black; width: 1px + 3px·self.t }");
        assert_eq!(taper.len() / FLOATS_PER_SEGMENT, INITIAL_INTERVALS);
    }

    #[test]
    fn an_arrows_head_fades_with_its_stroke() {
        // The curve ends behind, at z = -1, so its head is as faint as the stroke there.
        let doc = "viewport { x: -1..1, y: -1..1 }\n\
                   curve l = parametric (u): (u, 0, -u) for u in -0.8..0.8";
        let s = layer_of(
            doc,
            "style l { stroke: black; width: 2px; head: 12px; opacity: 0.6 + 0.4·sign(self.z) }",
            400,
        );
        let head = &s[s.len() - FLOATS_PER_SEGMENT..];
        assert_eq!(head[5], 0.0, "the head comes to a point");
        assert!((head[11] - 0.8).abs() < 1e-6, "{}", head[11]);
    }

    #[test]
    fn loops_get_a_whole_number_of_dashes() {
        let s = layer(
            "style c { stroke: black; width: 2px; dash: 10px; gap: 7px }",
            400,
        );
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        let (total, on, period) = (
            segments.last().unwrap()[7] as f64,
            segments[0][8] as f64,
            segments[0][9] as f64,
        );
        let count = total / period;
        assert!((count - count.round()).abs() < 1e-3, "{count}");
        assert!((on / period - 10.0 / 17.0).abs() < 1e-4);
    }

    #[test]
    fn coverage_is_full_on_the_stroke_and_zero_off_it() {
        let s = layer("style c { stroke: black; width: 4px }", 400);
        let c = rasterize(&s, 400, 400);
        let at = |x: u32, y: u32| c[(y * 400 + x) as usize];
        assert_eq!(at(300, 200), 1.0);
        assert_eq!(at(305, 200), 0.0);
        assert_eq!(at(200, 200), 0.0);
    }

    #[test]
    fn dash_ends_are_square_despite_round_joints() {
        // A segment ending just inside a dash must not overhang into the gap.
        let segment = [
            0.0, 10.0, 20.0, 10.0, 4.0, 4.0, 0.0, 20.0, 21.0, 40.0, 0.0, 0.0,
        ];
        assert_eq!(segment_coverage(&segment, 19.5, 10.5), 1.0);
        assert_eq!(segment_coverage(&segment, 23.0, 10.5), 0.0);
    }

    #[test]
    fn line_ends_are_square() {
        let mut segment = [
            10.0, 10.0, 20.0, 10.0, 4.0, 4.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0,
        ];
        assert!(segment_coverage(&segment, 7.5, 10.5) > 0.99);
        assert!(segment_coverage(&segment, 22.5, 10.5) > 0.99);
        segment[10] = 10.0;
        assert_eq!(segment_coverage(&segment, 7.5, 10.5), 0.0);
        assert_eq!(segment_coverage(&segment, 10.5, 10.5), 1.0);
        assert_eq!(segment_coverage(&segment, 22.5, 10.5), 0.0);
    }

    /// A joint before the end of a line must not overhang past that end.
    #[test]
    fn the_whole_line_clips_to_its_length() {
        // Ends 8 pixels past this segment, so it mustn't reach beyond that.
        let segment = [
            10.0, 10.0, 20.0, 10.0, 12.0, 12.0, 92.0, 102.0, 0.0, 0.0, 110.0, 0.0,
        ];
        assert_eq!(segment_coverage(&segment, 26.5, 10.5), 1.0);
        assert_eq!(segment_coverage(&segment, 30.5, 10.5), 0.0);
    }

    /// How far away a line comes from, in world units at 100 pixels each: 1e17 pixels, as a curve
    /// does from a pole, and further. Where the far end comes first, a cut worked out from it
    /// would be hundreds of pixels out by 4e18 and lost by 5e18.
    const AFAR: [&str; 5] = ["10^15", "10^16", "4·10^16", "10^17", "10^20"];

    /// A line down from that high above the frame, turning at (0, 0), pixel (200, 200), and
    /// ending at (1, 0), pixel (300, 200): or the same line the other way, out to there.
    fn from_afar(height: &str, inward: bool) -> String {
        let mut points = [format!("(0, {height})"), "(0, 0)".into(), "(1, 0)".into()];
        if !inward {
            points.reverse();
        }
        format!(
            "viewport {{ x: -2..2, y: -2..2 }}\npath p = {}",
            points.join(", ")
        )
    }

    /// Its length is far past what single precision can measure to a pixel, and what's on the
    /// frame is drawn all the same, coming in or going out, and ends square where it ends.
    #[test]
    fn a_line_from_far_off_the_frame_is_drawn_to_its_end() {
        for height in AFAR {
            for inward in [true, false] {
                let doc = from_afar(height, inward);
                let s = layer_of(&doc, "style p { stroke: black; width: 4px }", 400);
                let c = rasterize(&s, 400, 400);
                let at = |x: u32, y: u32| c[(y * 400 + x) as usize];
                for (x, y, want) in [
                    (200, 3, 1.0),
                    (200, 150, 1.0),
                    (250, 200, 1.0),
                    (299, 200, 1.0),
                    (300, 200, 0.0),
                ] {
                    assert_eq!(at(x, y), want, "{doc}: at ({x}, {y})");
                }
                // What's carried is about as big as the frame, not as the line.
                assert!(s.iter().all(|v| v.abs() < 2000.0), "{doc}: {s:?}");
            }
        }
    }

    /// An arrow whose tail is that far away keeps its shaft on the frame, not only its head.
    #[test]
    fn an_arrow_from_far_off_the_frame_keeps_its_shaft() {
        for height in AFAR {
            let doc =
                format!("viewport {{ x: -2..2, y: -2..2 }}\narrow v = (0.5, {height}), (0.5, 0)");
            let s = layer_of(&doc, "style v { stroke: black; width: 4px }", 400);
            let c = rasterize(&s, 400, 400);
            for y in [3, 100, 170] {
                assert_eq!(c[y * 400 + 250], 1.0, "{doc}: at (250, {y})");
            }
            // And so does a curve with a head, straight, so it isn't cut up as it comes, and its
            // tip is at the end of its range, pixel (250, 175).
            let doc = format!(
                "viewport {{ x: -2..2, y: -2..2 }}\n\
                 curve v = parametric (t): (0.5, t) for t in {height}..0.25"
            );
            let s = layer_of(
                &doc,
                "style v { stroke: black; width: 4px; head: 12px }",
                400,
            );
            let c = rasterize(&s, 400, 400);
            for y in [3, 100, 160, 172] {
                assert_eq!(c[y * 400 + 250], 1.0, "{doc}: at (250, {y})");
            }
            assert_eq!(c[177 * 400 + 250], 0.0, "{doc}: past its tip");
        }
    }

    /// Whole dashes and gaps along a line of pixels, between the first and last, which it cuts.
    fn dashes_along(on: impl Iterator<Item = bool>) -> Vec<(bool, i32)> {
        let mut runs: Vec<(bool, i32)> = Vec::new();
        for on in on {
            match runs.last_mut() {
                Some((was, length)) if *was == on => *length += 1,
                _ => runs.push((on, 1)),
            }
        }
        runs.get(1..runs.len().saturating_sub(1))
            .unwrap_or_default()
            .to_vec()
    }

    /// Dashes are measured along the whole line, as before, and so keep their length and gap on
    /// the frame however far away the line starts or ends, on the leg that comes from there too.
    #[test]
    fn dashes_go_on_along_a_line_from_far_off_the_frame() {
        for height in AFAR {
            for inward in [true, false] {
                let doc = from_afar(height, inward);
                let s = layer_of(
                    &doc,
                    "style p { stroke: black; width: 2px; dash: 7px; gap: 5px }",
                    400,
                );
                let c = rasterize(&s, 400, 400);
                let on = |x: usize, y: usize| c[y * 400 + x] > 0.5;
                // Down the far leg from the frame's top to near the turn, and along the other
                // from just past the turn to just before the end.
                for (leg, runs) in [
                    ("far", dashes_along((5..195).map(|y| on(200, y)))),
                    ("near", dashes_along((205..295).map(|x| on(x, 200)))),
                ] {
                    assert!(runs.len() >= 12, "{doc}, {leg} leg: {runs:?}");
                    for (on, length) in &runs {
                        let want = if *on { 7 } else { 5 };
                        assert!((length - want).abs() <= 1, "{doc}, {leg} leg: {runs:?}");
                    }
                }
            }
        }
    }

    /// Where a line leaves the frame and comes back, what's cut away still counts: its dashes
    /// fall where they did along the whole line, and it still ends where it ends.
    #[test]
    fn a_line_that_leaves_the_frame_keeps_its_dashes_where_they_were() {
        // Up 30 units, 3000 pixels, well past what's kept, and back down.
        let doc = "viewport { x: -2..2, y: -2..2 }
                   path p = (-1, 0), (0, 30), (1, 0)";
        let s = layer_of(
            doc,
            "style p { stroke: black; width: 2px; dash: 7px; gap: 5px }",
            400,
        );
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        // It's in two pieces: some of it is cut away.
        let breaks = segments
            .windows(2)
            .filter(|pair| pair[0][2..4] != pair[1][0..2])
            .count();
        assert_eq!(breaks, 1);
        let total = 2.0 * 100f64.hypot(3000.0);
        let last = segments.last().unwrap();
        let (at, clip, period) = (last[7] as f64, last[10] as f64, last[9] as f64);
        let phase = |s: f64| s.rem_euclid(period);
        assert!((phase(at) - phase(total)).abs() < 1e-3, "{at} {total}");
        assert!((clip - at).abs() < 1e-3, "{clip} {at}");
    }

    /// A taper follows `self.t` along the whole line, not only the part on the frame: this one is
    /// at its start, thin, on its way up, and at its end, wide, on its way down.
    #[test]
    fn a_taper_is_measured_along_all_of_a_line_that_leaves_the_frame() {
        let doc = "viewport { x: -2..2, y: -2..2 }
                   path p = (-1, 0), (0, 10^6), (1, 0)";
        let s = layer_of(
            doc,
            "style p { stroke: black; width: 1px + 8px·self.t }",
            400,
        );
        let c = rasterize(&s, 400, 400);
        // Across each leg, which is all but upright, the coverage adds up to its width.
        let across = |xs: std::ops::Range<usize>| xs.map(|x| c[100 * 400 + x]).sum::<f64>();
        let (up, down) = (across(0..200), across(200..400));
        assert!((up - 1.0).abs() < 0.01, "{up}");
        assert!((down - 9.0).abs() < 0.01, "{down}");
    }

    /// Segments overlap at joints, and that must not show as a darker knot.
    #[test]
    fn joints_dont_double_cover() {
        let s = layer("style c { stroke: black; width: 4px }", 400);
        let c = rasterize(&s, 400, 400);
        assert!(c.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn parametric_curves_land_on_the_curve_and_subdivide_where_curved() {
        let doc = "curve p = parametric (t): (cos(t), sin(t)) for t in 0..2·π";
        let s = layer_of(doc, "style p { stroke: black; width: 1px }", 400);
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        for g in &segments {
            let (x, y) = ((g[0] as f64 - 200.0) / 100.0, (200.0 - g[1] as f64) / 100.0);
            assert!((x.hypot(y) - 1.0).abs() < 1e-5, "{x} {y}");
        }
        assert!(segments.len() > INITIAL_INTERVALS, "{}", segments.len());
        // Its ends meet, so a constant-width loop has no clip.
        assert_eq!(segments[0][10], 0.0);
    }

    #[test]
    fn straight_parametric_curves_stay_cheap() {
        let doc = "curve p = parametric (t): (t, 0) for t in -1..1";
        let s = layer_of(doc, "style p { stroke: black; width: 1px }", 400);
        assert_eq!(s.len() / FLOATS_PER_SEGMENT, INITIAL_INTERVALS);
    }

    #[test]
    fn a_range_that_runs_down_draws_the_same_curve_from_its_first_bound() {
        let up = layer_of(
            "curve p = parametric (t): (cos(t), sin(t)) for t in -2..0",
            "style p { stroke: black; width: 2px }",
            400,
        );
        let down = layer_of(
            "curve p = parametric (t): (cos(t), sin(t)) for t in 0..-2",
            "style p { stroke: black; width: 2px }",
            400,
        );
        assert!(!down.is_empty());
        let (a, b) = (rasterize(&up, 400, 400), rasterize(&down, 400, 400));
        let moved: f64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        assert!(moved < 1e-3, "coverage moved by {moved}");
        // Drawn from 0, at (1, 0), which is pixel (300, 200).
        assert!((down[0] - 300.0).abs() < 1e-3 && (down[1] - 200.0).abs() < 1e-3);
        // Half drawn, it's the half nearest 0, so it ends at t = -1.
        let half = layer_of(
            "curve p = parametric (t): (cos(t), sin(t)) for t in 0..-2",
            "style p { stroke: black; width: 2px; trim: 0.5 }",
            400,
        );
        let last = half.chunks(FLOATS_PER_SEGMENT).last().unwrap();
        let end = (100.0 * 1f64.cos() + 200.0, 200.0 + 100.0 * 1f64.sin());
        assert!(
            (last[2] as f64 - end.0).abs() < 1e-2 && (last[3] as f64 - end.1).abs() < 1e-2,
            "{last:?}"
        );
    }

    #[test]
    fn an_empty_range_draws_nothing() {
        let doc = "curve p = parametric (t): (t, 0) for t in 0..0";
        let s = layer_of(doc, "style p { stroke: black; width: 1px }", 400);
        assert!(s.is_empty());
    }

    /// Reported on Unroll's night style: the wound string's ends meet at exactly a = 0,
    /// and that moment mustn't change how its dashes are laid out.
    #[test]
    fn a_moving_range_keeps_its_dashes_when_its_ends_momentarily_meet() {
        let doc = "param a in 0..2·π
                   curve c = parametric (t): (cos(t), sin(t)) for t in a..2·π";
        let sheet = "style c { stroke: black; width: 2px; dash: 7px; gap: 5px }";
        let figure = build_figure(doc, &[sheet]).unwrap();
        let at = |a: f64| {
            let inputs = Inputs {
                time: 0.0,
                params: vec![("a".to_string(), a)],
            };
            prepare(&figure, &inputs, 400, 400, 1.0)
                .unwrap()
                .strokes
                .remove(0)
        };
        let (touching, just_after) = (at(0.0), at(0.0005));
        // The same period either side, and no switch between open and closed.
        assert_eq!(touching[8], just_after[8]);
        assert_eq!(touching[9], just_after[9]);
        assert!(touching[10] > 0.0 && just_after[10] > 0.0);
        let (a, b) = (
            rasterize(&touching, 400, 400),
            rasterize(&just_after, 400, 400),
        );
        let moved: f64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        // Sliding every dash by 0.05 pixels moves far less coverage than rearranging them.
        assert!(moved < 60.0, "coverage moved by {moved}");
    }

    /// A range that can't move stays a real loop, with a whole number of dashes.
    #[test]
    fn a_fixed_range_that_closes_is_a_loop() {
        let doc = "curve c = parametric (t): (cos(t), sin(t)) for t in 0..2·π";
        let s = layer_of(
            doc,
            "style c { stroke: black; width: 2px; dash: 7px; gap: 5px }",
            400,
        );
        let segments: Vec<&[f32]> = s.chunks(FLOATS_PER_SEGMENT).collect();
        let count = segments.last().unwrap()[7] as f64 / segments[0][9] as f64;
        assert!((count - count.round()).abs() < 1e-3, "{count}");
        assert_eq!(segments[0][10], 0.0);
    }

    #[test]
    fn round_caps_keep_the_segments_round_ends() {
        let doc = "viewport { x: 0..4, y: 0..4 }
                   segment s = (1, 2), (3, 2)";
        let butt = layer_of(doc, "style s { stroke: black; width: 8px }", 400);
        let round = layer_of(
            doc,
            "style s { stroke: black; width: 8px; cap: round }",
            400,
        );
        // World x = 1 is pixel 100, and this pixel is 2.5 past the end, on the centerline.
        let past = |s: &[f32]| rasterize(s, 400, 400)[(200 * 400 + 97) as usize];
        assert_eq!(past(&butt), 0.0);
        assert_eq!(past(&round), 1.0);
    }

    #[test]
    fn polylines_keep_their_corners() {
        let doc = "viewport { x: 0..4, y: 0..4 }
                   path p = (1, 1), (3, 1), (3, 3)";
        let s = layer_of(doc, "style p { stroke: black; width: 2px }", 400);
        assert_eq!(s.len() / FLOATS_PER_SEGMENT, 2);
        // An open line clips to its length, so both ends are square.
        assert!(s[10] > 0.0);
        let c = rasterize(&s, 400, 400);
        assert_eq!(c[(300 * 400 + 200) as usize], 1.0);
        assert_eq!(c[(300 * 400 + 95) as usize], 0.0);
    }
}
