//! A faster way to evaluate the same expressions, for the loops that run one thousands of times
//! a frame: a curve's samples and a collection's instances. Names are resolved to slots and
//! functions to a node up front, so nothing is looked up or compared per evaluation. A piece that
//! appears more than once is worked out once per sample, which matters because inlining functions
//! copies their arguments: `coth` of something is that something many times over.
//!
//! `eval` stays the definition. This has to agree with it to the bit, which a test holds it to
//! on every expression in the corpus, and anything it doesn't know how to do it leaves to `eval`.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::eval::{self, Env};
use crate::ir::Expr;
use crate::range::Range;

#[derive(Clone, Debug)]
pub enum Node {
    /// One piece, however many places it's used, remembered until a value changes.
    Shared(u32, Rc<Node>),
    Num(f64),
    Slot(u32),
    Negate(Box<Node>),
    Add(Box<[Node; 2]>),
    Subtract(Box<[Node; 2]>),
    Multiply(Box<[Node; 2]>),
    Divide(Box<[Node; 2]>),
    Power(Box<[Node; 2]>),
    Square(Box<Node>),
    Min(Box<[Node; 2]>),
    Max(Box<[Node; 2]>),
    Arctan2(Box<[Node; 2]>),
    Mod(Box<[Node; 2]>),
    Sqrt(Box<Node>),
    Sin(Box<Node>),
    Cos(Box<Node>),
    Tan(Box<Node>),
    Arccos(Box<Node>),
    Floor(Box<Node>),
    Exp(Box<Node>),
    Ln(Box<Node>),
    Abs(Box<Node>),
    Sign(Box<Node>),
    IfNonnegative(Box<[Node; 3]>),
    Clamp(Box<[Node; 3]>),
    Mix(Box<[Node; 3]>),
    Where(Box<[Node; 2]>),
    Exists(Vec<Node>),
}

/// Why there's no number. Only `Unknown` needs `eval`, to say what's wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    Absent,
    Unknown,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Known,
    Absent,
    Unknown,
}

/// The values a compiled expression reads.
pub struct Slots {
    index: HashMap<String, u32>,
    values: Vec<f64>,
    states: Vec<State>,
    /// What's been compiled so far, so equal pieces become one.
    pieces: HashMap<PieceKey, (u32, Node)>,
    next_piece: u32,
    /// Each shared piece's value, and the generation it's from. Setting a value starts a new one.
    remembered: Vec<(Cell<u64>, Cell<f64>)>,
    generation: Cell<u64>,
}

/// A piece, by what it is: a head and the pieces it takes, or a number or a name.
#[derive(PartialEq, Eq, Hash)]
enum PieceKey {
    Number(u64),
    Name(String),
    App(String, Vec<u32>),
}

impl Slots {
    /// Takes names' values from `env` as they're first compiled.
    pub fn new() -> Self {
        Self {
            index: HashMap::new(),
            values: Vec::new(),
            states: Vec::new(),
            pieces: HashMap::new(),
            next_piece: 0,
            remembered: Vec::new(),
            generation: Cell::new(1),
        }
    }

    fn slot(&mut self, name: &str, env: &Env) -> u32 {
        if let Some(slot) = self.index.get(name) {
            return *slot;
        }
        let slot = self.values.len() as u32;
        self.index.insert(name.to_string(), slot);
        match env.get(name) {
            Some(value) => {
                self.values.push(value);
                self.states.push(State::Known);
            }
            None => {
                self.values.push(0.0);
                self.states.push(if env.is_absent(name) {
                    State::Absent
                } else {
                    State::Unknown
                });
            }
        }
        slot
    }

    /// A variable the loop will set, such as a curve's parameter.
    pub fn variable(&mut self, name: &str) -> u32 {
        let slot = self.index.get(name).copied().unwrap_or_else(|| {
            let slot = self.values.len() as u32;
            self.index.insert(name.to_string(), slot);
            self.values.push(0.0);
            self.states.push(State::Known);
            slot
        });
        self.states[slot as usize] = State::Known;
        slot
    }

    pub fn set(&mut self, slot: u32, value: f64) {
        self.values[slot as usize] = value;
        self.generation.set(self.generation.get() + 1);
    }

    /// The slot a name was given, if anything compiled so far reads it.
    pub fn find(&self, name: &str) -> Option<u32> {
        self.index.get(name).copied()
    }

    /// What a slot holds.
    pub fn get(&self, slot: u32) -> f64 {
        self.values[slot as usize]
    }

    /// Every slot's value, for a `Tape` to read.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The piece this key names, or this node as a new one. A piece of leaves is cheaper to work
    /// out than to remember.
    fn piece(&mut self, key: PieceKey, node: Node) -> (Node, u32) {
        if let Some((id, known)) = self.pieces.get(&key) {
            return (known.clone(), *id);
        }
        let id = self.next_piece;
        self.next_piece += 1;
        let node = if node.is_small() {
            node
        } else {
            let slot = self.remembered.len() as u32;
            self.remembered.push((Cell::new(0), Cell::new(0.0)));
            Node::Shared(slot, Rc::new(node))
        };
        self.pieces.insert(key, (id, node.clone()));
        (node, id)
    }
}

impl Default for Slots {
    fn default() -> Self {
        Self::new()
    }
}

impl Node {
    fn is_leaf(&self) -> bool {
        matches!(self, Node::Num(_) | Node::Slot(_))
    }

    /// One operation on leaves.
    fn is_small(&self) -> bool {
        match self {
            Node::Num(_) | Node::Slot(_) => true,
            Node::Negate(a) | Node::Abs(a) | Node::Sign(a) | Node::Floor(a) => a.is_leaf(),
            Node::Add(p) | Node::Subtract(p) | Node::Multiply(p) | Node::Divide(p) => {
                p.iter().all(Node::is_leaf)
            }
            _ => false,
        }
    }
}

/// Resolves an expression, or says it's one for `eval`.
pub fn compile(e: &Expr, slots: &mut Slots, env: &Env) -> Option<Node> {
    compile_piece(e, slots, env).map(|(node, _)| node)
}

fn compile_piece(e: &Expr, slots: &mut Slots, env: &Env) -> Option<(Node, u32)> {
    Some(match e {
        Expr::Num(n) => slots.piece(PieceKey::Number(n.to_bits()), Node::Num(*n)),
        Expr::Sym(s) => match s.as_str() {
            name if let Some(v) = crate::compile::constant_value(name) => {
                slots.piece(PieceKey::Number(v.to_bits()), Node::Num(v))
            }
            "white" | "black" => return None,
            name => {
                let slot = Node::Slot(slots.slot(name, env));
                slots.piece(PieceKey::Name(name.to_string()), slot)
            }
        },
        Expr::App(head, args) => {
            let mut ids = Vec::with_capacity(args.len());
            let node = {
                let ids = &mut ids;
                let mut go = |x: &Expr| {
                    let (node, id) = compile_piece(x, slots, env)?;
                    ids.push(id);
                    Some(node)
                };
                match (head.as_str(), args.as_slice()) {
                    ("Add", [a, b]) => Node::Add(Box::new([go(a)?, go(b)?])),
                    ("Subtract", [a, b]) => Node::Subtract(Box::new([go(a)?, go(b)?])),
                    ("Multiply", [a, b]) => Node::Multiply(Box::new([go(a)?, go(b)?])),
                    ("Divide", [a, b]) => Node::Divide(Box::new([go(a)?, go(b)?])),
                    // As `eval::power` has a square, without working out the 2.
                    ("Power", [a, Expr::Num(n)]) if *n == 2.0 => {
                        let a = go(a)?;
                        // The 2 is still a piece, so that this isn't taken for `a` by itself.
                        go(&args[1])?;
                        Node::Square(Box::new(a))
                    }
                    ("Power", [a, b]) => Node::Power(Box::new([go(a)?, go(b)?])),
                    ("Min", [a, b]) => Node::Min(Box::new([go(a)?, go(b)?])),
                    ("Max", [a, b]) => Node::Max(Box::new([go(a)?, go(b)?])),
                    ("Arctan2", [a, b]) => Node::Arctan2(Box::new([go(a)?, go(b)?])),
                    ("Mod", [a, b]) => Node::Mod(Box::new([go(a)?, go(b)?])),
                    ("Negate", [a]) => Node::Negate(Box::new(go(a)?)),
                    ("Sqrt", [a]) => Node::Sqrt(Box::new(go(a)?)),
                    ("Sin", [a]) => Node::Sin(Box::new(go(a)?)),
                    ("Cos", [a]) => Node::Cos(Box::new(go(a)?)),
                    ("Tan", [a]) => Node::Tan(Box::new(go(a)?)),
                    ("Arccos", [a]) => Node::Arccos(Box::new(go(a)?)),
                    ("Floor", [a]) => Node::Floor(Box::new(go(a)?)),
                    ("Exp", [a]) => Node::Exp(Box::new(go(a)?)),
                    ("Ln", [a]) => Node::Ln(Box::new(go(a)?)),
                    ("Abs", [a]) => Node::Abs(Box::new(go(a)?)),
                    ("Sign", [a]) => Node::Sign(Box::new(go(a)?)),
                    ("IfNonnegative", [x, a, b]) => {
                        Node::IfNonnegative(Box::new([go(x)?, go(a)?, go(b)?]))
                    }
                    ("Clamp", [x, lo, hi]) => Node::Clamp(Box::new([go(x)?, go(lo)?, go(hi)?])),
                    ("Where", [c, v]) => Node::Where(Box::new([go(c)?, go(v)?])),
                    ("Exists", fields) => {
                        Node::Exists(fields.iter().map(&mut go).collect::<Option<Vec<_>>>()?)
                    }
                    ("Mix", [a, b, t]) => {
                        // Only for numbers: this mixing colors is `eval`'s.
                        let (a, b, t) = (go(a)?, go(b)?, go(t)?);
                        Node::Mix(Box::new([a, b, t]))
                    }
                    _ => return None,
                }
            };
            slots.piece(PieceKey::App(head.clone(), ids), node)
        }
    })
}

/// Runs a resolved expression. Keep in step with `eval::eval`.
pub fn run(node: &Node, slots: &Slots) -> Result<f64, Stop> {
    let go = |n: &Node| run(n, slots);
    Ok(match node {
        Node::Shared(slot, inner) => {
            let (from, value) = &slots.remembered[*slot as usize];
            if from.get() == slots.generation.get() {
                value.get()
            } else {
                let result = run(inner, slots)?;
                from.set(slots.generation.get());
                value.set(result);
                result
            }
        }
        Node::Num(n) => *n,
        Node::Slot(i) => {
            let i = *i as usize;
            match slots.states[i] {
                State::Known => slots.values[i],
                State::Absent => return Err(Stop::Absent),
                State::Unknown => return Err(Stop::Unknown),
            }
        }
        Node::Negate(a) => -go(a)?,
        Node::Add(p) => go(&p[0])? + go(&p[1])?,
        Node::Subtract(p) => go(&p[0])? - go(&p[1])?,
        Node::Multiply(p) => go(&p[0])? * go(&p[1])?,
        Node::Divide(p) => go(&p[0])? / go(&p[1])?,
        Node::Power(p) => eval::power(go(&p[0])?, go(&p[1])?),
        Node::Square(a) => {
            let a = go(a)?;
            a * a
        }
        Node::Min(p) => go(&p[0])?.min(go(&p[1])?),
        Node::Max(p) => go(&p[0])?.max(go(&p[1])?),
        Node::Arctan2(p) => go(&p[0])?.atan2(go(&p[1])?),
        Node::Mod(p) => {
            let (x, y) = (go(&p[0])?, go(&p[1])?);
            x - y * (x / y).floor()
        }
        Node::Sqrt(a) => go(a)?.sqrt(),
        Node::Sin(a) => go(a)?.sin(),
        Node::Cos(a) => go(a)?.cos(),
        Node::Tan(a) => go(a)?.tan(),
        Node::Arccos(a) => go(a)?.acos(),
        Node::Floor(a) => go(a)?.floor(),
        Node::Exp(a) => go(a)?.exp(),
        Node::Ln(a) => go(a)?.ln(),
        Node::Abs(a) => go(a)?.abs(),
        Node::Sign(a) => {
            let v = go(a)?;
            if v == 0.0 { 0.0 } else { v.signum() }
        }
        Node::IfNonnegative(p) => {
            if go(&p[0])? >= 0.0 {
                go(&p[1])?
            } else {
                go(&p[2])?
            }
        }
        Node::Clamp(p) => go(&p[0])?.max(go(&p[1])?).min(go(&p[2])?),
        Node::Mix(p) => {
            let t = go(&p[2])?;
            let (a, b) = (go(&p[0])?, go(&p[1])?);
            a + (b - a) * t
        }
        Node::Where(p) => {
            if go(&p[0])? >= 0.0 {
                go(&p[1])?
            } else {
                return Err(Stop::Absent);
            }
        }
        Node::Exists(fields) => {
            let mut all = 1.0;
            for field in fields {
                match go(field) {
                    Ok(_) => {}
                    Err(Stop::Absent) => all = 0.0,
                    Err(stop) => return Err(stop),
                }
            }
            all
        }
    })
}

/// Resolved expressions laid out in a row, each step reading earlier ones, for the loops that run
/// the same expressions at one point after another: a trace's grid and a curve's samples. There's
/// nothing to look up or remember as it runs, and what doesn't read the loop's own variables is
/// worked out once, ahead of the loop. It's `run`, step for step, so it agrees with it to the bit.
#[derive(Debug)]
pub struct Tape {
    steps: Vec<Step>,
    values: Vec<f64>,
    /// Where the steps that read the loop's variables start. The ones before are `settle`'s.
    varying: usize,
    outs: Vec<u32>,
    /// What each step can be over a block of the loop's variables, as `bound` last left it, and
    /// whether it got to the end.
    ranges: Vec<Range>,
    bounded: bool,
    /// Where the varying steps that read a late slot start, once `stage` has put them last.
    late: usize,
    /// The steps before `late` that the ones from it on read, and the outs among them: all that
    /// `run_late` needs of a `run`.
    early: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Num(f64),
    Slot(u32),
    Negate(u32),
    Add(u32, u32),
    Subtract(u32, u32),
    Multiply(u32, u32),
    Divide(u32, u32),
    Power(u32, u32),
    Square(u32),
    Min(u32, u32),
    Max(u32, u32),
    Arctan2(u32, u32),
    Mod(u32, u32),
    Sqrt(u32),
    Sin(u32),
    Cos(u32),
    Tan(u32),
    Arccos(u32),
    Floor(u32),
    Exp(u32),
    Ln(u32),
    Abs(u32),
    Sign(u32),
    Clamp(u32, u32, u32),
    Mix(u32, u32, u32),
}

impl Tape {
    /// Lays out `nodes`, which were compiled into `slots`, for a loop that sets `variables`. None
    /// if they hold a choice, which works out only the side it takes, or read a name with no value:
    /// those are `run`'s. Every other value has to be in `slots` by now: `settle` again after one
    /// of those changes.
    pub fn new(nodes: &[&Node], slots: &Slots, variables: &[u32]) -> Option<Tape> {
        let mut laying = Laying {
            slots,
            variables,
            steps: Vec::new(),
            shared: HashMap::new(),
            known: HashMap::new(),
        };
        let outs: Vec<u32> = nodes
            .iter()
            .map(|node| laying.lay(node))
            .collect::<Option<_>>()?;
        // The steps that don't vary go first. Each reads only its own kind, so the order holds.
        let mut place = vec![0u32; laying.steps.len()];
        let mut steps = Vec::with_capacity(laying.steps.len());
        for varying in [false, true] {
            for (i, (step, varies)) in laying.steps.iter().enumerate() {
                if *varies == varying {
                    place[i] = steps.len() as u32;
                    steps.push(step.moved(&place));
                }
            }
        }
        let varying = laying.steps.iter().filter(|(_, varies)| !varies).count();
        let mut tape = Tape {
            values: vec![0.0; steps.len()],
            steps,
            varying,
            outs: outs.iter().map(|out| place[*out as usize]).collect(),
            ranges: Vec::new(),
            bounded: false,
            late: 0,
            early: Vec::new(),
        };
        tape.late = tape.steps.len();
        tape.settle(&slots.values);
        Some(tape)
    }

    /// Works out again what doesn't read the loop's variables, after another value changed.
    /// `values` are the slots', as `Slots::values` gives them.
    pub fn settle(&mut self, values: &[f64]) {
        self.work(0, self.varying, values);
        self.ranges.clear();
        self.bounded = false;
    }

    /// Works the expressions out at the variables' values now.
    pub fn run(&mut self, values: &[f64]) {
        self.work(self.varying, self.steps.len(), values);
    }

    /// What the last `run` made of the expression at this place in `nodes`.
    pub fn out(&self, index: usize) -> f64 {
        self.values[self.outs[index] as usize]
    }

    /// Puts last the steps that read the `late` slots, which the loop doesn't set but which
    /// change more often than the rest, as a view's turn does while it's dragged. A `run` then
    /// works out the same numbers in another order, and `run_late` works out only those steps,
    /// from what `early` kept of a run at the same variables. Says how many numbers `early`
    /// keeps, or None where no varying step reads a late slot and there's nothing to stage.
    pub fn stage(&mut self, late: &[u32]) -> Option<usize> {
        let count = self.steps.len();
        // Which steps read a late slot, themselves or through what they read.
        let mut reads = vec![false; count];
        for i in 0..count {
            reads[i] = match self.steps[i] {
                Step::Slot(slot) => late.contains(&slot),
                step => step.steps().any(|r| reads[r as usize]),
            };
        }
        if !reads[self.varying..].iter().any(|r| *r) {
            return None;
        }
        // Each step reads only earlier ones, and one that reads no late slot reads none that
        // does, so the order holds.
        let mut place: Vec<u32> = (0..count as u32).collect();
        let mut steps = self.steps[..self.varying].to_vec();
        for last in [false, true] {
            if last {
                self.late = steps.len();
            }
            for i in self.varying..count {
                if reads[i] == last {
                    place[i] = steps.len() as u32;
                    steps.push(self.steps[i].moved(&place));
                }
            }
        }
        self.steps = steps;
        for out in &mut self.outs {
            *out = place[*out as usize];
        }
        let (varying, from) = (self.varying as u32, self.late as u32);
        let between = |r: u32| varying <= r && r < from;
        let late = self.steps[self.late..].iter();
        let mut early: Vec<u32> = late.flat_map(|step| step.steps()).collect();
        early.extend(&self.outs);
        early.retain(|r| between(*r));
        early.sort_unstable();
        early.dedup();
        self.early = early;
        // The steps that vary have moved, and every one of them is worked out again by a `run`.
        self.ranges.clear();
        self.bounded = false;
        Some(self.early.len())
    }

    /// What the last `run` left for `run_late`, after `stage`.
    pub fn early(&self, into: &mut [f64]) {
        for (kept, at) in into.iter_mut().zip(&self.early) {
            *kept = self.values[*at as usize];
        }
    }

    /// `run`, where `early` is what a run at the same variables kept and nothing but the late
    /// slots has changed since: only the steps that read those are worked out.
    pub fn run_late(&mut self, values: &[f64], early: &[f64]) {
        for (kept, at) in early.iter().zip(&self.early) {
            self.values[*at as usize] = *kept;
        }
        self.work(self.late, self.steps.len(), values);
    }

    /// A number that's the same for tapes laid out alike, so that what `early` kept of one is
    /// what `run_late` reads in another. It's worked out for every frame, so it's a cheap one.
    pub fn shape(&self) -> u64 {
        let mut shape = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |n: u64| {
            shape = (shape ^ n)
                .wrapping_mul(0x0000_0100_0000_01b3)
                .rotate_left(23)
        };
        for step in &self.steps {
            let (kind, reads) = step.reads();
            mix(kind);
            reads.into_iter().for_each(&mut mix);
        }
        mix(self.varying as u64);
        mix(self.late as u64);
        for at in self.early.iter().chain(&self.outs) {
            mix(u64::from(*at));
        }
        shape
    }

    /// Bounds every step over a block of the loop's variables, for `range` to read: `block` has
    /// the least and the most of each of `variables`, in their order. False where a step can't
    /// be bounded there, and then nothing is known of the block. What doesn't read the variables
    /// is the one number `settle` made of it. Keep in step with `work`: each rule here is for the
    /// arithmetic that does there.
    pub fn bound(&mut self, variables: &[u32], block: &[[f64; 2]]) -> bool {
        let (steps, varying) = (&self.steps, self.varying);
        if self.ranges.len() != steps.len() {
            // What `settle` made is one number each, until it's settled again.
            self.ranges.clear();
            for i in 0..steps.len() {
                let settled = Range::point(self.values[i]).filter(|_| i < varying);
                self.ranges.push(settled.unwrap_or(Range::NONE));
            }
        }
        self.bounded = false;
        for (i, step) in steps.iter().enumerate().skip(varying) {
            let found = &self.ranges[..i];
            let v = |r: u32| Some(found[r as usize]).filter(|r| r.lo <= r.hi);
            let Some(range) = step.range(v, variables, block) else {
                return false;
            };
            self.ranges[i] = range;
        }
        self.bounded = true;
        true
    }

    /// What the last `bound` made of the expression at this place in `nodes`. None if it's not a
    /// number.
    pub fn range(&self, index: usize) -> Option<Range> {
        let out = self.ranges.get(self.outs[index] as usize).copied();
        out.filter(|r| self.bounded && r.lo <= r.hi)
    }

    /// Keep in step with `run`.
    fn work(&mut self, from: usize, to: usize, values: &[f64]) {
        // A step reads only steps before it, which `new` holds to, so each read is of a value
        // already worked out and within `found`.
        let (steps, found) = (&self.steps[..to], &mut self.values[..to]);
        for i in from..to {
            let v = |r: u32| found[r as usize];
            let value = match steps[i] {
                Step::Num(n) => n,
                Step::Slot(slot) => values[slot as usize],
                Step::Negate(a) => -v(a),
                Step::Add(a, b) => v(a) + v(b),
                Step::Subtract(a, b) => v(a) - v(b),
                Step::Multiply(a, b) => v(a) * v(b),
                Step::Divide(a, b) => v(a) / v(b),
                Step::Power(a, b) => eval::power(v(a), v(b)),
                Step::Square(a) => v(a) * v(a),
                Step::Min(a, b) => v(a).min(v(b)),
                Step::Max(a, b) => v(a).max(v(b)),
                Step::Arctan2(a, b) => v(a).atan2(v(b)),
                Step::Mod(a, b) => {
                    let (x, y) = (v(a), v(b));
                    x - y * (x / y).floor()
                }
                Step::Sqrt(a) => v(a).sqrt(),
                Step::Sin(a) => v(a).sin(),
                Step::Cos(a) => v(a).cos(),
                Step::Tan(a) => v(a).tan(),
                Step::Arccos(a) => v(a).acos(),
                Step::Floor(a) => v(a).floor(),
                Step::Exp(a) => v(a).exp(),
                Step::Ln(a) => v(a).ln(),
                Step::Abs(a) => v(a).abs(),
                Step::Sign(a) => {
                    let x = v(a);
                    if x == 0.0 { 0.0 } else { x.signum() }
                }
                Step::Clamp(x, lo, hi) => v(x).max(v(lo)).min(v(hi)),
                Step::Mix(a, b, t) => v(a) + (v(b) - v(a)) * v(t),
            };
            found[i] = value;
        }
    }
}

impl Step {
    /// This step's range over a block, from the ranges of what it reads. None where it has none
    /// that's known: the inverse functions and a tangent aren't bounded yet.
    fn range(
        self,
        v: impl Fn(u32) -> Option<Range>,
        variables: &[u32],
        block: &[[f64; 2]],
    ) -> Option<Range> {
        match self {
            Step::Num(n) => Range::point(n),
            Step::Slot(slot) => {
                let which = variables.iter().position(|v| *v == slot)?;
                Range::between(block[which][0], block[which][1], which)
            }
            Step::Negate(a) => v(a)?.negate(),
            Step::Add(a, b) => v(a)?.plus(v(b)?),
            Step::Subtract(a, b) => v(a)?.subtract(v(b)?),
            Step::Multiply(a, b) => v(a)?.multiply(v(b)?),
            Step::Divide(a, b) => v(a)?.divide(v(b)?),
            Step::Power(a, b) => v(a)?.power(v(b)?, eval::power),
            Step::Square(a) => v(a)?.square(),
            Step::Min(a, b) => v(a)?.min(v(b)?),
            Step::Max(a, b) => v(a)?.max(v(b)?),
            Step::Mod(a, b) => {
                let (x, y) = (v(a)?, v(b)?);
                x.subtract(y.multiply(x.divide(y)?.floor()?)?)
            }
            Step::Sqrt(a) => v(a)?.sqrt(),
            Step::Sin(a) => v(a)?.sin(),
            Step::Cos(a) => v(a)?.cos(),
            Step::Floor(a) => v(a)?.floor(),
            Step::Exp(a) => v(a)?.exp(),
            Step::Ln(a) => v(a)?.ln(),
            Step::Abs(a) => v(a)?.abs(),
            Step::Sign(a) => v(a)?.sign(),
            Step::Clamp(x, lo, hi) => v(x)?.max(v(lo)?)?.min(v(hi)?),
            Step::Mix(a, b, t) => {
                let (a, b) = (v(a)?, v(b)?);
                a.plus(b.subtract(a)?.multiply(v(t)?)?)
            }
            Step::Arctan2(..) | Step::Tan(_) | Step::Arccos(_) => None,
        }
    }

    /// What tells this step from every other: which it is, and what it reads.
    fn key(self) -> [u64; 4] {
        let kind = {
            let kind = std::mem::discriminant(&self);
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            kind.hash(&mut hasher);
            hasher.finish()
        };
        let (_, reads) = self.reads();
        [kind, reads[0], reads[1], reads[2]]
    }

    /// Which step this is, as a number of its own, and what it reads.
    fn reads(self) -> (u64, [u64; 3]) {
        let one = |kind: u64, a: u32| (kind, [u64::from(a), 0, 0]);
        let two = |kind: u64, a: u32, b: u32| (kind, [u64::from(a), u64::from(b), 0]);
        let three = |kind, a, b, c| (kind, [u64::from(a), u64::from(b), u64::from(c)]);
        match self {
            Step::Num(n) => (0, [n.to_bits(), 0, 0]),
            Step::Slot(a) => one(1, a),
            Step::Negate(a) => one(2, a),
            Step::Square(a) => one(3, a),
            Step::Sqrt(a) => one(4, a),
            Step::Sin(a) => one(5, a),
            Step::Cos(a) => one(6, a),
            Step::Tan(a) => one(7, a),
            Step::Arccos(a) => one(8, a),
            Step::Floor(a) => one(9, a),
            Step::Exp(a) => one(10, a),
            Step::Ln(a) => one(11, a),
            Step::Abs(a) => one(12, a),
            Step::Sign(a) => one(13, a),
            Step::Add(a, b) => two(14, a, b),
            Step::Subtract(a, b) => two(15, a, b),
            Step::Multiply(a, b) => two(16, a, b),
            Step::Divide(a, b) => two(17, a, b),
            Step::Power(a, b) => two(18, a, b),
            Step::Min(a, b) => two(19, a, b),
            Step::Max(a, b) => two(20, a, b),
            Step::Arctan2(a, b) => two(21, a, b),
            Step::Mod(a, b) => two(22, a, b),
            Step::Clamp(a, b, c) => three(23, a, b, c),
            Step::Mix(a, b, c) => three(24, a, b, c),
        }
    }

    /// The steps this one reads.
    fn steps(self) -> impl Iterator<Item = u32> {
        let (kind, reads) = self.reads();
        let count = match kind {
            0 | 1 => 0,
            2..=13 => 1,
            14..=22 => 2,
            _ => 3,
        };
        reads.into_iter().take(count).map(|r| r as u32)
    }

    /// This step, reading from where the steps it reads have gone.
    fn moved(self, place: &[u32]) -> Step {
        self.moved_by(&|r| place[r as usize])
    }

    fn moved_by(self, p: &dyn Fn(u32) -> u32) -> Step {
        match self {
            Step::Num(_) | Step::Slot(_) => self,
            Step::Negate(a) => Step::Negate(p(a)),
            Step::Add(a, b) => Step::Add(p(a), p(b)),
            Step::Subtract(a, b) => Step::Subtract(p(a), p(b)),
            Step::Multiply(a, b) => Step::Multiply(p(a), p(b)),
            Step::Divide(a, b) => Step::Divide(p(a), p(b)),
            Step::Power(a, b) => Step::Power(p(a), p(b)),
            Step::Square(a) => Step::Square(p(a)),
            Step::Min(a, b) => Step::Min(p(a), p(b)),
            Step::Max(a, b) => Step::Max(p(a), p(b)),
            Step::Arctan2(a, b) => Step::Arctan2(p(a), p(b)),
            Step::Mod(a, b) => Step::Mod(p(a), p(b)),
            Step::Sqrt(a) => Step::Sqrt(p(a)),
            Step::Sin(a) => Step::Sin(p(a)),
            Step::Cos(a) => Step::Cos(p(a)),
            Step::Tan(a) => Step::Tan(p(a)),
            Step::Arccos(a) => Step::Arccos(p(a)),
            Step::Floor(a) => Step::Floor(p(a)),
            Step::Exp(a) => Step::Exp(p(a)),
            Step::Ln(a) => Step::Ln(p(a)),
            Step::Abs(a) => Step::Abs(p(a)),
            Step::Sign(a) => Step::Sign(p(a)),
            Step::Clamp(a, b, c) => Step::Clamp(p(a), p(b), p(c)),
            Step::Mix(a, b, c) => Step::Mix(p(a), p(b), p(c)),
        }
    }
}

/// Expressions laid out for a loop, with the values they read: all the loop needs, and nothing
/// of how they were resolved, so it can be kept from one frame to the next and only given the
/// new frame's values. Resolving a field and its gradient costs as much as a good part of
/// tracing it.
#[derive(Debug)]
pub struct Program {
    /// Each name read, and its slot. The loop's variables and the locals aren't among them.
    names: Vec<(String, u32)>,
    values: Vec<f64>,
    variables: Vec<u32>,
    /// The slots of names that are set between loops, as a collection's are for each curve.
    locals: Vec<u32>,
    tapes: Vec<Tape>,
}

impl Program {
    /// Resolves each group of expressions into a tape, for a loop that sets `variables`. None if
    /// any of it isn't a tape's to work out.
    pub fn new(groups: &[&[&Expr]], variables: &[&str], env: &Env) -> Option<Program> {
        let mut slots = Slots::new();
        let variables: Vec<u32> = variables.iter().map(|v| slots.variable(v)).collect();
        let mut resolved = Vec::with_capacity(groups.len());
        for group in groups {
            let nodes: Vec<Node> = group
                .iter()
                .map(|e| compile(e, &mut slots, env))
                .collect::<Option<_>>()?;
            resolved.push(nodes);
        }
        let groups: Vec<Vec<&Node>> = resolved
            .iter()
            .map(|nodes| nodes.iter().collect())
            .collect();
        let groups: Vec<&[&Node]> = groups.iter().map(Vec::as_slice).collect();
        Program::laid(&slots, &groups, &variables, &[])
    }

    /// `new`, of expressions already resolved into `slots`. `locals` are slots that are neither
    /// the loop's nor the frame's: `set_local` gives each its value, and then `settle`.
    pub fn laid(
        slots: &Slots,
        groups: &[&[&Node]],
        variables: &[u32],
        locals: &[u32],
    ) -> Option<Program> {
        let mut tapes = Vec::with_capacity(groups.len());
        for nodes in groups {
            tapes.push(Tape::new(nodes, slots, variables)?);
        }
        let names = slots
            .index
            .iter()
            .filter(|(_, slot)| !variables.contains(slot) && !locals.contains(slot))
            .map(|(name, slot)| (name.clone(), *slot))
            .collect();
        Some(Program {
            names,
            values: slots.values.clone(),
            variables: variables.to_vec(),
            locals: locals.to_vec(),
            tapes,
        })
    }

    /// Gives the local at this place in `locals` its value. `settle` before the next `run`.
    pub fn set_local(&mut self, local: usize, value: f64) {
        self.values[self.locals[local] as usize] = value;
    }

    /// Works out again what doesn't read the loop's variables, after a local changed.
    pub fn settle(&mut self) {
        for tape in &mut self.tapes {
            tape.settle(&self.values);
        }
    }

    /// `Tape::stage` for a group, with the late slots by name. A name nothing reads is no slot.
    pub fn stage(&mut self, group: usize, late: &[&str]) -> Option<usize> {
        let named = |name: &&str| self.names.iter().find(|(known, _)| known == name);
        let late: Vec<u32> = late
            .iter()
            .filter_map(named)
            .map(|(_, slot)| *slot)
            .collect();
        self.tapes[group].stage(&late)
    }

    /// How many numbers `early` keeps of a group, if it's staged.
    pub fn staged(&self, group: usize) -> Option<usize> {
        let tape = &self.tapes[group];
        (tape.late < tape.steps.len()).then_some(tape.early.len())
    }

    /// `Tape::early`, `Tape::run_late` and `Tape::shape` for a group.
    pub fn early(&self, group: usize, into: &mut [f64]) {
        self.tapes[group].early(into);
    }

    pub fn run_late(&mut self, group: usize, early: &[f64]) {
        self.tapes[group].run_late(&self.values, early);
    }

    pub fn shape(&self, group: usize) -> u64 {
        self.tapes[group].shape()
    }

    /// Takes another frame's values. False if a name has none there, and then this isn't for it.
    pub fn refresh(&mut self, env: &Env) -> bool {
        for (name, slot) in &self.names {
            match env.get(name) {
                Some(value) => self.values[*slot as usize] = value,
                None => return false,
            }
        }
        for tape in &mut self.tapes {
            tape.settle(&self.values);
        }
        true
    }

    /// Sets the loop's variable at this place in `variables`.
    pub fn set(&mut self, variable: usize, value: f64) {
        self.values[self.variables[variable] as usize] = value;
    }

    /// Works out a group at the variables' values now, for `out` to read.
    pub fn run(&mut self, group: usize) {
        self.tapes[group].run(&self.values);
    }

    pub fn out(&self, group: usize, index: usize) -> f64 {
        self.tapes[group].out(index)
    }

    /// Whether `bound` has a rule for every step of a group, so that it can say something of it
    /// somewhere.
    pub fn bounds(&self, group: usize) -> bool {
        let tape = &self.tapes[group];
        tape.steps[tape.varying..]
            .iter()
            .all(|s| !matches!(s, Step::Arctan2(..) | Step::Tan(_) | Step::Arccos(_)))
    }

    /// Bounds a group over a block of the loop's variables, the least and the most of each in
    /// their order, for `range` to read. False where it can't be bounded there.
    pub fn bound(&mut self, group: usize, block: &[[f64; 2]]) -> bool {
        self.tapes[group].bound(&self.variables, block)
    }

    /// What the last `bound` of a group made of the expression at this place in it.
    pub fn range(&self, group: usize, index: usize) -> Option<Range> {
        self.tapes[group].range(index)
    }
}

/// A tape being laid out: each step, and whether it reads a variable.
struct Laying<'a> {
    slots: &'a Slots,
    variables: &'a [u32],
    steps: Vec<(Step, bool)>,
    /// Where each shared piece went, so it's one step however many read it.
    shared: HashMap<u32, u32>,
    /// Where each step went, by what it is, so that the same step is worked out once. Small
    /// pieces aren't shared as nodes, since remembering one costs `run` more than it saves, but
    /// here a step read twice costs nothing more.
    known: HashMap<[u64; 4], u32>,
}

impl Laying<'_> {
    fn lay(&mut self, node: &Node) -> Option<u32> {
        let (step, varies) = match node {
            Node::Shared(id, inner) => {
                if let Some(at) = self.shared.get(id) {
                    return Some(*at);
                }
                let at = self.lay(inner)?;
                self.shared.insert(*id, at);
                return Some(at);
            }
            Node::Num(n) => (Step::Num(*n), false),
            Node::Slot(slot) => {
                if self.slots.states[*slot as usize] != State::Known {
                    return None;
                }
                (Step::Slot(*slot), self.variables.contains(slot))
            }
            Node::Negate(a) => self.one(a, Step::Negate)?,
            Node::Square(a) => self.one(a, Step::Square)?,
            Node::Sqrt(a) => self.one(a, Step::Sqrt)?,
            Node::Sin(a) => self.one(a, Step::Sin)?,
            Node::Cos(a) => self.one(a, Step::Cos)?,
            Node::Tan(a) => self.one(a, Step::Tan)?,
            Node::Arccos(a) => self.one(a, Step::Arccos)?,
            Node::Floor(a) => self.one(a, Step::Floor)?,
            Node::Exp(a) => self.one(a, Step::Exp)?,
            Node::Ln(a) => self.one(a, Step::Ln)?,
            Node::Abs(a) => self.one(a, Step::Abs)?,
            Node::Sign(a) => self.one(a, Step::Sign)?,
            Node::Add(p) => self.two(p, Step::Add)?,
            Node::Subtract(p) => self.two(p, Step::Subtract)?,
            Node::Multiply(p) => self.two(p, Step::Multiply)?,
            Node::Divide(p) => self.two(p, Step::Divide)?,
            Node::Power(p) => self.two(p, Step::Power)?,
            Node::Min(p) => self.two(p, Step::Min)?,
            Node::Max(p) => self.two(p, Step::Max)?,
            Node::Arctan2(p) => self.two(p, Step::Arctan2)?,
            Node::Mod(p) => self.two(p, Step::Mod)?,
            Node::Clamp(p) => self.three(p, Step::Clamp)?,
            Node::Mix(p) => self.three(p, Step::Mix)?,
            Node::IfNonnegative(_) | Node::Where(_) | Node::Exists(_) => return None,
        };
        let key = step.key();
        if let Some(at) = self.known.get(&key) {
            return Some(*at);
        }
        self.steps.push((step, varies));
        let at = self.steps.len() as u32 - 1;
        self.known.insert(key, at);
        Some(at)
    }

    fn varies(&self, at: u32) -> bool {
        self.steps[at as usize].1
    }

    fn one(&mut self, a: &Node, step: fn(u32) -> Step) -> Option<(Step, bool)> {
        let a = self.lay(a)?;
        Some((step(a), self.varies(a)))
    }

    fn two(&mut self, p: &[Node; 2], step: fn(u32, u32) -> Step) -> Option<(Step, bool)> {
        let (a, b) = (self.lay(&p[0])?, self.lay(&p[1])?);
        Some((step(a, b), self.varies(a) || self.varies(b)))
    }

    fn three(&mut self, p: &[Node; 3], step: fn(u32, u32, u32) -> Step) -> Option<(Step, bool)> {
        let (a, b, c) = (self.lay(&p[0])?, self.lay(&p[1])?, self.lay(&p[2])?);
        let varies = self.varies(a) || self.varies(b) || self.varies(c);
        Some((step(a, b, c), varies))
    }
}

/// Whether `eval` and this agree on an expression here, to the bit. For tests.
pub fn agrees(e: &Expr, env: &Env) -> Result<(), String> {
    let mut slots = Slots::new();
    let Some(node) = compile(e, &mut slots, env) else {
        return Ok(());
    };
    let slow = eval::real(e, env);
    let fast = run(&node, &slots);
    // A tape, whichever of its steps are worked out ahead: none of them, and all of them.
    let every: Vec<u32> = (0..slots.values.len() as u32).collect();
    for variables in [&every[..], &[]] {
        let Some(mut tape) = Tape::new(&[&node], &slots, variables) else {
            continue;
        };
        tape.run(&slots.values);
        match fast {
            Ok(value) if value.to_bits() == tape.out(0).to_bits() => {}
            Ok(value) if value.is_nan() && tape.out(0).is_nan() => {}
            _ => {
                return Err(format!(
                    "run says {fast:?}, and a tape says {}, for {e:?}",
                    tape.out(0)
                ));
            }
        }
    }
    match (slow, fast) {
        (Ok(a), Ok(b)) if a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()) => Ok(()),
        (Err(a), Err(Stop::Absent)) if a.absent => Ok(()),
        (Err(a), Err(Stop::Unknown)) if !a.absent => Ok(()),
        // `Mix` on colors isn't a number to `eval`, which the type checker keeps from here.
        (Err(a), _) if a.message.contains("found a color") => Ok(()),
        (slow, fast) => Err(format!(
            "eval says {slow:?}, and this says {fast:?}, for {e:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_expression;

    /// A remembered piece can't outlive the values it came from, and it's one piece wherever
    /// it's used, across the expressions compiled together.
    #[test]
    fn a_shared_piece_follows_its_values() {
        let env = Env::new(0.0);
        let (a, b) = (
            parse_expression("(t + 1)·(t + 2)·exp(t + 1) + sin(t)·sin(t)").unwrap(),
            parse_expression("exp(t + 1) - (t + 1)·(t + 2)").unwrap(),
        );
        let mut slots = Slots::new();
        let var = slots.variable("t");
        let (x, y) = (
            compile(&a, &mut slots, &env).unwrap(),
            compile(&b, &mut slots, &env).unwrap(),
        );
        assert!(!slots.remembered.is_empty(), "nothing was shared");
        for t in [0.5f64, -1.25, 0.5, 3.0, 3.0, 0.0] {
            slots.set(var, t);
            let want_x = (t + 1.0) * (t + 2.0) * (t + 1.0).exp() + t.sin() * t.sin();
            let want_y = (t + 1.0).exp() - (t + 1.0) * (t + 2.0);
            // In either order, and more than once.
            assert_eq!(
                run(&y, &slots).unwrap().to_bits(),
                want_y.to_bits(),
                "y at {t}"
            );
            assert_eq!(
                run(&x, &slots).unwrap().to_bits(),
                want_x.to_bits(),
                "x at {t}"
            );
            assert_eq!(
                run(&x, &slots).unwrap().to_bits(),
                want_x.to_bits(),
                "x again at {t}"
            );
        }
    }

    /// A tape's range over a block holds what the tape makes of every point of it, and where
    /// the range says a part of the block is to one side of zero, the tape's values there are.
    #[test]
    fn a_tapes_range_holds_what_it_makes_of_a_block() {
        let mut env = Env::new(0.0);
        env.set("a", 0.75);
        env.set("b", -2.0);
        let blocks = [
            [[0.2, 0.9], [-0.4, 0.3]],
            [[1.5, 1.75], [2.0, 2.25]],
            [[-3.0, -2.9], [0.6, 0.61]],
            [[0.5, 0.5 + 1e-9], [1.0, 1.0 + 1e-9]],
        ];
        let bounded = [
            "x² + y² - 1.5625",
            "exp(a·x)·cos(b + y)² + sqrt(a² + x²) / (1 + y²) - 2",
            // |e^z - 1|² / (|e^z| + 1)², as a Doyle spiral's field has it, z being x + i·y.
            "((exp(x)·cos(y) - 1)² + (exp(x)·sin(y))²) / (sqrt((exp(x)·cos(y))² + (exp(x)·sin(y))²) + 1)² - 0.3",
            "clamp(a·y, -1, 1) + abs(b)·x - sin(a·x)^3 + min(x, y)",
            "mix(x, y, 0.3)·ln(x² + 2) - max(x·y, a)",
            "(x + y)^0.5 - 1",
        ];
        let mut told = 0;
        for source in bounded {
            let e = parse_expression(source).unwrap();
            let mut program = Program::new(&[&[&e]], &["x", "y"], &env)
                .unwrap_or_else(|| panic!("{source} isn't a tape"));
            assert!(program.bounds(0), "{source}");
            for block in blocks {
                if !program.bound(0, &block) {
                    continue;
                }
                let range = program.range(0, 0).unwrap();
                let quarter = [
                    [block[0][0], (block[0][0] + block[0][1]) / 2.0],
                    [(block[1][0] + block[1][1]) / 2.0, block[1][1]],
                ];
                let sides = [range.sided(&block, &block), range.sided(&block, &quarter)];
                told += sides.iter().flatten().count();
                for i in 0..=8 {
                    for j in 0..=8 {
                        let at = |k: usize, n: i32| {
                            block[k][0] + (block[k][1] - block[k][0]) * f64::from(n) / 8.0
                        };
                        let p = [at(0, i).min(block[0][1]), at(1, j).min(block[1][1])];
                        program.set(0, p[0]);
                        program.set(1, p[1]);
                        program.run(0);
                        let v = program.out(0, 0);
                        assert!(
                            range.lo <= v && v <= range.hi,
                            "{source} at {p:?}: {v} not in {range:?}"
                        );
                        let within = [true, i <= 4 && j >= 4];
                        for (side, within) in sides.iter().zip(within) {
                            if let (Some(negative), true) = (side, within) {
                                assert_eq!(v < 0.0, *negative, "{source} at {p:?}: {v}");
                            }
                        }
                    }
                }
            }
        }
        assert!(
            told > 12,
            "a sign was told of {told} blocks and quarters only"
        );
        // A root has no range where what's under it reaches zero, nor a quotient across a zero
        // of what divides, and a tangent has none anywhere yet.
        for (source, block, can) in [
            ("(x + y)^0.5 - 1", [[-1.0, 1.0], [-1.0, 1.0]], true),
            ("1 / (x - y)", [[0.0, 1.0], [0.5, 0.6]], true),
            ("floor(x) + y", [[0.5, 1.5], [0.0, 1.0]], true),
            ("tan(x) - y", [[0.1, 0.2], [0.0, 1.0]], false),
            ("arccos(x) - y", [[0.1, 0.2], [0.5, 1.0]], false),
        ] {
            let e = parse_expression(source).unwrap();
            let mut program = Program::new(&[&[&e]], &["x", "y"], &env)
                .unwrap_or_else(|| panic!("{source} isn't a tape"));
            assert_eq!(program.bounds(0), can, "{source}");
            assert!(!program.bound(0, &block), "{source}");
        }
    }

    /// A staged tape works out what an unstaged one does, to the bit, and from what it kept of a
    /// run it works out the same again after only its late names have changed: whichever of the
    /// expressions read them, and where a late step reads the loop's own variable.
    #[test]
    fn a_staged_tape_works_its_late_steps_out_from_what_it_kept() {
        let mut env = Env::new(0.0);
        env.set("a", 0.75);
        env.set("yaw", 0.3);
        env.set("pitch", -1.1);
        let cases: [(&[&str], usize); 4] = [
            // A point in space through a view: across, and up.
            (
                &[
                    "t·a·cos(yaw) - exp(a·t)·sin(yaw)",
                    "sin(3·t)·cos(pitch) - (exp(a·t)·cos(yaw) + t·a·sin(yaw))·sin(pitch)",
                ],
                3,
            ),
            // One that reads no late name is kept whole, and the variable is read late.
            (&["sqrt(1 + t²)·a", "t·yaw + mod(t, a)·pitch"], 3),
            // What reads a late name before the loop's variable is settled, not staged.
            (&["cos(yaw)·a + t", "sin(pitch)·t"], 1),
            (
                &["exp(t)·cos(yaw)", "exp(t)·sin(yaw) + clamp(t, -a, a)·pitch"],
                2,
            ),
        ];
        for (sources, kept) in cases {
            let exprs: Vec<_> = sources
                .iter()
                .map(|s| parse_expression(s).unwrap())
                .collect();
            let mut slots = Slots::new();
            let t = slots.variable("t");
            let nodes: Vec<Node> = exprs
                .iter()
                .map(|e| compile(e, &mut slots, &env).unwrap())
                .collect();
            let nodes: Vec<&Node> = nodes.iter().collect();
            let mut plain = Tape::new(&nodes, &slots, &[t]).unwrap();
            let mut staged = Tape::new(&nodes, &slots, &[t]).unwrap();
            let late: Vec<u32> = ["yaw", "pitch"]
                .iter()
                .filter_map(|n| slots.find(n))
                .collect();
            assert_eq!(staged.stage(&late), Some(kept), "{sources:?}");
            assert_ne!(plain.shape(), staged.shape(), "{sources:?}");
            let at = [0.5, -1.5, 2.0, 0.0];
            let mut rows = vec![vec![0.0; kept]; at.len()];
            for (turn, tilt) in [(0.3, -1.1), (2.0, -1.1), (2.0, 0.4), (-3.0, 0.0)] {
                for (name, value) in [("yaw", turn), ("pitch", tilt)] {
                    if let Some(slot) = slots.find(name) {
                        slots.set(slot, value);
                    }
                }
                plain.settle(slots.values());
                staged.settle(slots.values());
                let first = (turn, tilt) == (0.3, -1.1);
                for (at_t, row) in at.iter().zip(&mut rows) {
                    slots.set(t, *at_t);
                    plain.run(slots.values());
                    // The loop's variable is whatever was last run, as a kept point finds it.
                    slots.set(t, 77.0);
                    if first {
                        slots.set(t, *at_t);
                        staged.run(slots.values());
                        staged.early(row);
                    } else {
                        staged.run_late(slots.values(), row);
                    }
                    for i in 0..nodes.len() {
                        assert_eq!(
                            staged.out(i).to_bits(),
                            plain.out(i).to_bits(),
                            "{sources:?}: expression {i} at t = {at_t}, turned {turn} and {tilt}"
                        );
                    }
                }
            }
        }
        // Nothing to stage where no step that varies reads a late name.
        let mut slots = Slots::new();
        let t = slots.variable("t");
        let node = compile(
            &parse_expression("a·t + cos(yaw)").unwrap(),
            &mut slots,
            &env,
        );
        let mut tape = Tape::new(&[&node.unwrap()], &slots, &[t]).unwrap();
        // The sum reads both, so that is staged, and it keeps the product.
        assert_eq!(tape.stage(&[slots.find("yaw").unwrap()]), Some(1));
        let node = compile(&parse_expression("a·t").unwrap(), &mut slots, &env).unwrap();
        let mut tape = Tape::new(&[&node], &slots, &[t]).unwrap();
        assert_eq!(tape.stage(&[slots.find("yaw").unwrap()]), None);
    }

    /// A tape is `run`, step for step: whichever names its loop sets, and after another value
    /// changes, once it's settled again.
    #[test]
    fn a_tape_is_run_whatever_its_loop_sets() {
        let mut env = Env::new(0.0);
        env.set("a", 0.75);
        env.set("b", -2.0);
        let exprs = [
            parse_expression("exp(a·t)·cos(b + s)² + sqrt(a² + t²) / (1 + s²)").unwrap(),
            parse_expression("clamp(a·s, -1, 1) + mod(t, 3)·abs(b) - sin(a·b)^3").unwrap(),
        ];
        for loops in [&["t", "s"][..], &["t"], &["s"], &[]] {
            let mut slots = Slots::new();
            let (t, s) = (slots.variable("t"), slots.variable("s"));
            let nodes: Vec<Node> = exprs
                .iter()
                .map(|e| compile(e, &mut slots, &env).unwrap())
                .collect();
            let variables: Vec<u32> = loops.iter().map(|name| slots.variable(name)).collect();
            let nodes: Vec<&Node> = nodes.iter().collect();
            let mut tape = Tape::new(&nodes, &slots, &variables).unwrap();
            for (at_t, at_s) in [(0.5, 0.25), (-1.5, 0.25), (-1.5, 3.0), (2.0, -0.5)] {
                slots.set(t, at_t);
                slots.set(s, at_s);
                // What isn't the loop's is worked out when the tape is settled, and not before.
                tape.settle(slots.values());
                tape.run(slots.values());
                for (i, node) in nodes.iter().enumerate() {
                    assert_eq!(
                        tape.out(i).to_bits(),
                        run(node, &slots).unwrap().to_bits(),
                        "expression {i} at t = {at_t}, s = {at_s}, with {loops:?} the loop's"
                    );
                }
            }
        }
        // Where a tape has only its loop's steps to do, a value that isn't the loop's is as it
        // was when the tape was settled.
        let mut slots = Slots::new();
        let t = slots.variable("t");
        let node = compile(&parse_expression("a·t").unwrap(), &mut slots, &env).unwrap();
        let mut tape = Tape::new(&[&node], &slots, &[t]).unwrap();
        slots.set(t, 2.0);
        tape.run(slots.values());
        assert_eq!(tape.out(0), 1.5);
    }

    /// A choice works out only the side it takes, and a name with no value has nothing to read,
    /// so neither is a tape's.
    #[test]
    fn a_choice_or_a_missing_name_is_not_a_tape() {
        let mut env = Env::new(0.0);
        env.set_absent("gone");
        let t = || Expr::sym("t");
        let cases = [
            Expr::app("IfNonnegative", vec![t(), t(), Expr::Num(1.0)]),
            Expr::app("Where", vec![t(), t()]),
            parse_expression("gone + t").unwrap(),
            parse_expression("nowhere·t").unwrap(),
        ];
        for e in &cases {
            let mut slots = Slots::new();
            let t = slots.variable("t");
            let node = compile(e, &mut slots, &env).unwrap();
            assert!(Tape::new(&[&node], &slots, &[t]).is_none(), "{e:?}");
        }
    }

    /// A square is the number times itself in both, as the shader has it.
    #[test]
    fn a_square_is_a_number_times_itself() {
        let mut env = Env::new(0.0);
        for x in [0.1f64, -3.7, 1e-160, 1.0000000000000002, 123456.789] {
            env.set("x", x);
            let e = parse_expression("x²").unwrap();
            assert_eq!(eval::real(&e, &env).unwrap().to_bits(), (x * x).to_bits());
            agrees(&e, &env).unwrap();
        }
    }

    /// Something that doesn't exist isn't remembered as a value.
    #[test]
    fn a_shared_piece_can_stop_existing() {
        let env = Env::new(0.0);
        let e = Expr::app(
            "Add",
            vec![
                Expr::app(
                    "Where",
                    vec![Expr::sym("t"), Expr::app("Sin", vec![Expr::sym("t")])],
                ),
                Expr::app(
                    "Where",
                    vec![Expr::sym("t"), Expr::app("Sin", vec![Expr::sym("t")])],
                ),
            ],
        );
        let mut slots = Slots::new();
        let var = slots.variable("t");
        let node = compile(&e, &mut slots, &env).unwrap();
        slots.set(var, 1.0);
        assert_eq!(run(&node, &slots), Ok(2.0 * 1f64.sin()));
        slots.set(var, -1.0);
        assert_eq!(run(&node, &slots), Err(Stop::Absent));
        slots.set(var, 1.0);
        assert_eq!(run(&node, &slots), Ok(2.0 * 1f64.sin()));
    }
}
