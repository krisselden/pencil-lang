//! Lowers a parsed document to the scene IR. Functions are inlined, and point algebra
//! and constructions are expanded here, so downstream only sees scalar expressions,
//! still symbolic.

use std::collections::{HashMap, HashSet};

use crate::diff::derivative;
use crate::error::Error;
use crate::eval::{self, Env};
use crate::ir::{
    Arc, Binding, Branch, Choice, Expr, Expression, Form, Handle, Hang, Image, Mark, Param, Part,
    Piece, Scene, Shown, Spot, Subject, System, Viewport,
};
use crate::parse::{
    CONTROL, CurveSyntax, Document, Item, Listed, MINUS_PLUS, ManyKind, Mapped, Over, PLUS_MINUS,
    PartSyntax, Scope, Up, reserved_control,
};

/// Names every expression can use without declaring them.
/// Beyond this, `z^n` goes through exp and ln rather than multiplying out.
const MAX_COMPLEX_POWER: f64 = 8.0;
pub const SIGNALS: [&str; 1] = ["time"];
/// The constants, by their names in the IR, which are MathJSON's. A figure can't take these names.
/// The constants that are numbers, by their names in the IR, which are MathJSON's.
pub const CONSTANTS: [&str; 6] = [
    "Pi",
    "ExponentialE",
    "GoldenRatio",
    "EulerGamma",
    "CatalanConstant",
    "Degrees",
];

/// A constant as written, when nothing in the figure has taken its name, by its MathJSON name.
/// `pi` and `π` are `Pi`, `e`, `ℯ` and `ⅇ` are Euler's number, and `i` and `ⅈ` are the imaginary
/// unit, which isn't a number but the point (0, 1). Each MathJSON name also stands for itself,
/// so MathJSON reads as written.
pub fn written_constant(name: &str) -> Option<&'static str> {
    match name {
        "pi" | "π" => Some("Pi"),
        "e" | "ℯ" | "ⅇ" => Some("ExponentialE"),
        "i" | "ⅈ" => Some("ImaginaryUnit"),
        _ => CONSTANTS
            .iter()
            .chain(&["ImaginaryUnit"])
            .find(|c| **c == name)
            .copied(),
    }
}

/// A constant's value, by its name in the IR.
pub fn constant_value(name: &str) -> Option<f64> {
    use std::f64::consts::{E, PI};
    match name {
        "Pi" => Some(PI),
        "ExponentialE" => Some(E),
        "GoldenRatio" => Some((1.0 + 5f64.sqrt()) / 2.0),
        "EulerGamma" => Some(0.577_215_664_901_532_9),
        "CatalanConstant" => Some(0.915_965_594_177_219),
        "Degrees" => Some(PI / 180.0),
        _ => None,
    }
}
/// The discrete param that beats declare.
pub const BEAT_PARAM: &str = "beat";

/// Builtin heads that take and return scalars.
const SCALAR_HEADS: [&str; 20] = [
    "Mix",
    "Sqrt",
    "Sin",
    "Cos",
    "Tan",
    "Arccos",
    "Exp",
    "Ln",
    "Abs",
    "Sign",
    "Floor",
    "Arctan2",
    "Min",
    "Max",
    "Clamp",
    "Mod",
    "Smoothstep",
    "Power",
    "Snap",
    "Timeline",
];
const MAX_INLINE_DEPTH: usize = 32;
/// How far a line or ray runs, in world units. A constant, so its dashes hold still.
const LINE_REACH: f64 = 100.0;
/// Below this squared distance, in world units, two points are the same point. It's above
/// the noise where a construction brings two points together: at a tangency they're about
/// 1e-8 apart, in a direction that means nothing.
const COINCIDENT: f64 = 1e-12;
/// How far short of touching still counts, as a fraction of the terms that cancel. A
/// tangent by construction must not flicker with rounding.
const TANGENT: f64 = 1e-12;
/// Below this squared sine, two lines are parallel.
const PARALLEL: f64 = 1e-24;
/// How far behind a ray's start still counts, in lengths of its direction. It lets a ray
/// begin exactly on what it meets.
const RAY_START: f64 = 1e-9;

/// What an expression evaluates to, in symbolic scalars.
#[derive(Clone, Debug)]
enum Val {
    Scalar(Expr),
    Point(Expr, Expr),
    /// A point in space. It isn't a complex number: it adds, subtracts and scales, and a mark
    /// draws it where the view puts it.
    Point3(Expr, Expr, Expr),
    Circle {
        x: Expr,
        y: Expr,
        r: Expr,
    },
    /// A circle with a handedness, which is a line when `a` is 0: the zeros of
    /// `a|p|² − 2(bx·x + by·y) + c`, scaled so that `bx² + by² − ac` is 1. Its negative side is
    /// the inside of a counterclockwise circle. `a` is signed curvature.
    Cycle {
        a: Expr,
        bx: Expr,
        by: Expr,
        c: Expr,
    },
    Line {
        a: [Expr; 2],
        b: [Expr; 2],
        ray: bool,
    },
}

impl Val {
    fn kind(&self) -> &'static str {
        match self {
            Val::Scalar(_) => "a number",
            Val::Point(..) => "a point",
            Val::Point3(..) => "a point in space",
            Val::Circle { .. } | Val::Cycle { .. } => "a circle",
            Val::Line { .. } => "a line",
        }
    }

    fn fields(&self) -> Vec<Expr> {
        match self {
            Val::Scalar(e) => vec![e.clone()],
            Val::Point(x, y) => vec![x.clone(), y.clone()],
            Val::Point3(x, y, z) => vec![x.clone(), y.clone(), z.clone()],
            Val::Circle { x, y, r } => vec![x.clone(), y.clone(), r.clone()],
            Val::Cycle { a, bx, by, c } => vec![a.clone(), bx.clone(), by.clone(), c.clone()],
            Val::Line { a, b, .. } => vec![a[0].clone(), a[1].clone(), b[0].clone(), b[1].clone()],
        }
    }

    /// The same kind of value with each field replaced, in `fields` order.
    fn with_fields(&self, fields: Vec<Expr>) -> Val {
        let mut f = fields.into_iter();
        let mut next = || f.next().expect("one field for each of `fields`");
        match self {
            Val::Scalar(_) => Val::Scalar(next()),
            Val::Point(..) => Val::Point(next(), next()),
            Val::Point3(..) => Val::Point3(next(), next(), next()),
            Val::Circle { .. } => Val::Circle {
                x: next(),
                y: next(),
                r: next(),
            },
            Val::Cycle { .. } => Val::Cycle {
                a: next(),
                bx: next(),
                by: next(),
                c: next(),
            },
            Val::Line { ray, .. } => Val::Line {
                a: [next(), next()],
                b: [next(), next()],
                ray: *ray,
            },
        }
    }

    /// This value, existing only where `condition` is nonnegative.
    fn only_where(&self, condition: &Expr) -> Val {
        self.with_fields(
            self.fields()
                .into_iter()
                .map(|field| Expr::app("Where", vec![condition.clone(), field]))
                .collect(),
        )
    }

    fn same_kind(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Line { ray: a, .. }, Val::Line { ray: b, .. }) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

struct Function {
    params: Vec<String>,
    body: Expr,
}

/// The type of a named binding, whose fields are flattened to scalars.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Point,
    Point3,
    Circle,
    Cycle,
    Line,
    Ray,
}

#[derive(Default)]
struct Lowerer {
    functions: HashMap<String, Function>,
    shapes: HashMap<String, Shape>,
    /// Scalar names known at this point in the document.
    scalars: HashSet<String>,
    /// How the viewport turns the view, so a point in space is drawn through it.
    turn: Turn,
    /// What the name `duration` reads: the figure's `duration` statement, or what its beats and
    /// pauses add up to when it has none.
    duration: Length,
    /// The params a `bind` drives, for an error that says why one isn't constant.
    bound: HashSet<String>,
    /// Each sequence's first and last index, for a term read by an index.
    sequences: HashMap<String, (i64, i64)>,
    /// Whether anything has read the view that's shown, so the scene gets `SEEN`'s bindings.
    seen: std::cell::Cell<bool>,
}

/// The name an expression reads the figure's `duration` by, unless the figure takes the name.
pub const DURATION: &str = "duration";

/// What `duration ∞` says, as the lexer names it.
const INFINITY: &str = "∞";

/// What the figure's length is, for an expression that reads `duration`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Length {
    /// The figure has no `duration` statement, and no moves to add up to one.
    #[default]
    Unstated,
    /// The statement's own value is being worked out.
    Working,
    /// There's no statement, and the beats and pauses that add up to it are still being read.
    Adding,
    /// What the statement says, or what the beats and pauses came to.
    Known(f64),
    /// `duration ∞`: time runs on, and there's no length.
    Endless,
}

/// A figure with nothing to say how long it is.
pub const NO_DURATION: &str = "this figure has no `duration` statement, and no beat with a name or a length to add up to one, so there's no `duration` to read";

/// A figure whose time runs on.
const ENDLESS_DURATION: &str =
    "this figure's time runs on, as `duration ∞` says, so there's no `duration` to read";

/// `∞` anywhere but a `duration` statement.
const INFINITY_ONLY_DURATION: &str =
    "`∞` is only a `duration`: `duration ∞` is a clock that runs on and never loops";

/// A length that would be part of the sum it reads.
const DURATION_FROM_ITSELF: &str = "this figure has no `duration` statement, so `duration` is what its beats and pauses add up to, and a beat's length or a pause that reads it, itself or through a `let`, is working it out from itself";

/// The binding that holds a viewport's `yaw`. A mark's point in space is projected through it,
/// so the view can turn with a param or with time like anything else.
pub const VIEW_YAW: &str = "view.yaw";

/// The binding that holds a viewport's `pitch`, as `VIEW_YAW` holds its `yaw`.
pub const VIEW_PITCH: &str = "view.pitch";

/// What `handle view` is a handle on: the view, which a drag turns.
const VIEW: &str = "view";

/// The point of the figure's plane at the middle of the view that's shown, and its parts. With
/// the view's width, `frame::VIEW_WIDTH`, it's what a figure reads of the view it's drawn in, so
/// that what's laid out from it stays where it is on the page while the view moves.
pub const VIEW_CENTER: &str = "view.center";
pub const VIEW_CENTER_X: &str = "view.center.x";
pub const VIEW_CENTER_Y: &str = "view.center.y";

/// The bindings that hold the view that's shown, when a figure reads it. They have no value of
/// their own: a frame gives them one, as an input, once it has found its view (`frame::seen`),
/// and without one they're absent, and so is whatever reads them.
pub const SEEN: [&str; 3] = [VIEW_CENTER_X, VIEW_CENTER_Y, crate::frame::VIEW_WIDTH];

/// What a `SEEN` binding is, in place of an expression.
pub const SHOWN: &str = "Shown";

/// The yaw and the pitch a drag asks of the view, as `handle view`'s expressions read them.
pub const POINTER_YAW: &str = "pointer.yaw";
pub const POINTER_PITCH: &str = "pointer.pitch";

/// What a viewport says of how its view is turned. Each part is there only if the viewport
/// wrote it, so a figure that says none of them is drawn as it always was.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Turn {
    /// `up: z`: the plane is the floor, and z stands up from it.
    up_z: bool,
    yaw: bool,
    pitch: bool,
}

impl Turn {
    fn of(items: &[Item]) -> Self {
        let mut turn = Turn::default();
        for item in items {
            if let Item::Viewport { yaw, pitch, up, .. } = item {
                turn.up_z |= *up == Some(Up::Z);
                turn.yaw |= yaw.is_some();
                turn.pitch |= pitch.is_some();
            }
        }
        turn
    }
}

/// Where a point in space is drawn. The view is orthographic, and when it's level it has an
/// axis across, one up, and one toward the reader: x, y and z, so a figure that never writes a
/// z is the same figure, or with `up: z`, x, z and −y, so the plane is the floor and z the
/// height over it. `yaw` turns the view about the axis that's up, bringing what's toward the
/// reader round to the right, and `pitch` then raises the eye, so what's nearer is drawn lower.
fn projected(x: &Expr, y: &Expr, z: &Expr, turn: Turn) -> [Expr; 2] {
    let (across, up, toward) = if turn.up_z {
        (x.clone(), z.clone(), negated(y.clone()))
    } else {
        (x.clone(), y.clone(), z.clone())
    };
    let (across, toward) = if turn.yaw {
        let (cos, sin) = angles(VIEW_YAW);
        // What's toward the reader after the turn is only read by a pitch.
        let turned = if turn.pitch {
            less(times(&toward, &cos), times(&across, &sin))
        } else {
            toward.clone()
        };
        (plus(times(&across, &cos), times(&toward, &sin)), turned)
    } else {
        (across, toward)
    };
    let up = if turn.pitch {
        let (cos, sin) = angles(VIEW_PITCH);
        less(times(&up, &cos), times(&toward, &sin))
    } else {
        up
    };
    [across, up]
}

/// An angle's cosine and sine, as a view's turn reads them.
fn angles(angle: &str) -> (Expr, Expr) {
    let angle = Expr::sym(angle);
    (
        Expr::app("Cos", vec![angle.clone()]),
        Expr::app("Sin", vec![angle]),
    )
}

// Small builders, so the construction formulas below read like formulas.
fn num(n: f64) -> Expr {
    Expr::Num(n)
}
fn add(a: Expr, b: Expr) -> Expr {
    Expr::app("Add", vec![a, b])
}
fn sub(a: Expr, b: Expr) -> Expr {
    Expr::app("Subtract", vec![a, b])
}
fn mul(a: Expr, b: Expr) -> Expr {
    Expr::app("Multiply", vec![a, b])
}
fn div(a: Expr, b: Expr) -> Expr {
    Expr::app("Divide", vec![a, b])
}
fn sqrt(a: Expr) -> Expr {
    Expr::app("Sqrt", vec![a])
}
fn square(a: Expr) -> Expr {
    Expr::app("Power", vec![a, num(2.0)])
}
fn dot2(a: &[Expr; 2], b: &[Expr; 2]) -> Expr {
    add(
        mul(a[0].clone(), b[0].clone()),
        mul(a[1].clone(), b[1].clone()),
    )
}
fn minus(a: &[Expr; 2], b: &[Expr; 2]) -> [Expr; 2] {
    [
        sub(a[0].clone(), b[0].clone()),
        sub(a[1].clone(), b[1].clone()),
    ]
}
fn plus_scaled(a: &[Expr; 2], d: &[Expr; 2], t: &Expr) -> [Expr; 2] {
    [
        add(a[0].clone(), mul(d[0].clone(), t.clone())),
        add(a[1].clone(), mul(d[1].clone(), t.clone())),
    ]
}
fn length2(d: &[Expr; 2]) -> Expr {
    sqrt(add(square(d[0].clone()), square(d[1].clone())))
}
// Complex arithmetic folds literal 0s and 1s, since `i` is one of each, so `2·i·w` costs what
// it would to write it out.
fn is_num(e: &Expr, n: f64) -> bool {
    matches!(e, Expr::Num(v) if *v == n)
}
fn times(a: &Expr, b: &Expr) -> Expr {
    if is_num(a, 0.0) || is_num(b, 0.0) {
        num(0.0)
    } else if is_num(a, 1.0) {
        b.clone()
    } else if is_num(b, 1.0) {
        a.clone()
    } else {
        mul(a.clone(), b.clone())
    }
}
fn plus(a: Expr, b: Expr) -> Expr {
    if is_num(&a, 0.0) {
        b
    } else if is_num(&b, 0.0) {
        a
    } else {
        add(a, b)
    }
}
fn less(a: Expr, b: Expr) -> Expr {
    if is_num(&b, 0.0) {
        a
    } else if is_num(&a, 0.0) {
        negated(b)
    } else {
        sub(a, b)
    }
}
fn negated(a: Expr) -> Expr {
    if is_num(&a, 0.0) {
        a
    } else {
        Expr::app("Negate", vec![a])
    }
}
/// A function of numbers that is written out in ones every evaluator and shader already has, as
/// the hyperbolic ones are, so that a derivative, the CPU and the GPU all read one formula. A
/// sheet's expressions are lowered by this too. Outside its domain a number has no answer, as
/// `sqrt(-1)` has none: the complex forms are in `builtin`.
pub(crate) fn lowered(head: &str, args: &[Expr]) -> Option<Expr> {
    let one = || num(1.0);
    let of = |head: &str, x: &Expr| Expr::app(head, vec![x.clone()]);
    let angle = |y: Expr, x: Expr| Expr::app("Arctan2", vec![y, x]);
    Some(match (head, args) {
        ("Sec", [x]) => div(one(), of("Cos", x)),
        ("Csc", [x]) => div(one(), of("Sin", x)),
        ("Cot", [x]) => div(of("Cos", x), of("Sin", x)),
        // The angle of (√(1 − x²), x), which keeps its precision near 0 and near ±1.
        ("Arcsin", [x]) => angle(x.clone(), sqrt(sub(one(), square(x.clone())))),
        ("Arctan", [x]) => angle(x.clone(), one()),
        // Between 0 and π, as Desmos has it, so it has no jump at 0.
        ("Arccot", [x]) => angle(one(), x.clone()),
        ("Arcsec", [x]) => Expr::app("Arccos", vec![div(one(), x.clone())]),
        ("Arccsc", [x]) => lowered("Arcsin", &[div(one(), x.clone())])?,
        // Odd, so a large negative x doesn't cancel.
        ("Arsinh", [x]) => mul(
            of("Sign", x),
            Expr::app(
                "Ln",
                vec![add(of("Abs", x), sqrt(add(square(x.clone()), one())))],
            ),
        ),
        ("Arcosh", [x]) => Expr::app(
            "Ln",
            vec![add(x.clone(), sqrt(sub(square(x.clone()), one())))],
        ),
        ("Arcoth", [x]) => div(
            Expr::app(
                "Ln",
                vec![div(add(x.clone(), one()), sub(x.clone(), one()))],
            ),
            num(2.0),
        ),
        // Base 10, as LaTeX's `\log` and Desmos's are, or the base that's given.
        ("Log", [x]) => div(of("Ln", x), num(std::f64::consts::LN_10)),
        ("Log", [x, base]) => div(of("Ln", x), of("Ln", base)),
        ("Ceil", [x]) => negated(of("Floor", &negated(x.clone()))),
        // A half goes away from 0.
        ("Round", [x]) => mul(of("Sign", x), of("Floor", &add(of("Abs", x), num(0.5)))),
        _ => return None,
    })
}

fn is_sum_of_squares(e: &Expr) -> bool {
    let squared = |e: &Expr| matches!(e, Expr::App(head, args) if head == "Power" && args.get(1).is_some_and(|n| is_num(n, 2.0)));
    matches!(e, Expr::App(head, args) if head == "Add" && args.len() == 2 && squared(&args[0]) && squared(&args[1]))
}
/// (a + bi)(c + di).
fn complex_times(a: &Expr, b: &Expr, c: &Expr, d: &Expr) -> [Expr; 2] {
    [
        less(times(a, c), times(b, d)),
        plus(times(a, d), times(b, c)),
    ]
}
/// (a + bi) / (c + di), multiplying through by the conjugate.
fn complex_over(a: &Expr, b: &Expr, c: &Expr, d: &Expr) -> [Expr; 2] {
    let norm = add(square(c.clone()), square(d.clone()));
    [
        div(plus(times(a, c), times(b, d)), norm.clone()),
        div(less(times(b, c), times(a, d)), norm),
    ]
}
fn point(p: [Expr; 2]) -> Val {
    let [x, y] = p;
    Val::Point(x, y)
}
fn min(a: Expr, b: Expr) -> Expr {
    Expr::app("Min", vec![a, b])
}
fn ahead(t: &Expr) -> Expr {
    add(t.clone(), num(RAY_START))
}

/// Reflects a point in the line through `a` and `b`.
fn reflect_in_line(p: &[Expr; 2], a: &[Expr; 2], b: &[Expr; 2]) -> [Expr; 2] {
    let d = minus(b, a);
    let t = div(dot2(&minus(p, a), &d), dot2(&d, &d));
    let foot = plus_scaled(a, &d, &t);
    [
        sub(mul(num(2.0), foot[0].clone()), p[0].clone()),
        sub(mul(num(2.0), foot[1].clone()), p[1].clone()),
    ]
}

/// Where a line or ray meets a circle. `which` names a root, in order along the line's
/// direction, not a place among the points that remain: a ray's start passing into the
/// circle takes away root 0, and root 1 stays where it is, so neither jumps.
fn meet_line_circle(
    a: &[Expr; 2],
    b: &[Expr; 2],
    ray: bool,
    c: &[Expr; 2],
    r: &Expr,
    which: usize,
) -> Val {
    let d = minus(b, a);
    let f = minus(a, c);
    let aa = dot2(&d, &d);
    let bb = mul(num(2.0), dot2(&f, &d));
    let cc = sub(dot2(&f, &f), square(r.clone()));
    let disc = sub(square(bb.clone()), mul(mul(num(4.0), aa.clone()), cc));
    // Tangent means the terms of `cc` cancel, so rounding is relative to them, not to `cc`.
    let cancelling = mul(
        mul(num(4.0), aa.clone()),
        add(dot2(&f, &f), square(r.clone())),
    );
    let meets = add(
        disc.clone(),
        mul(num(TANGENT), add(square(bb.clone()), cancelling)),
    );
    let root = sqrt(Expr::app("Max", vec![num(0.0), disc]));
    let minus_b = Expr::app("Negate", vec![bb]);
    let t = if which == 0 {
        div(sub(minus_b, root), mul(num(2.0), aa))
    } else {
        div(add(minus_b, root), mul(num(2.0), aa))
    };
    let exists = if ray { min(meets, ahead(&t)) } else { meets };
    point(plus_scaled(a, &d, &t)).only_where(&exists)
}

/// Where two lines or rays meet. Parallel lines don't, and a ray only meets what's ahead
/// of its start.
fn meet_lines(
    (a, b, first_ray): (&[Expr; 2], &[Expr; 2], bool),
    (p, q, second_ray): (&[Expr; 2], &[Expr; 2], bool),
) -> Val {
    let d = minus(b, a);
    let e = minus(q, p);
    let w = minus(p, a);
    let cross = |u: &[Expr; 2], v: &[Expr; 2]| {
        sub(
            mul(u[0].clone(), v[1].clone()),
            mul(u[1].clone(), v[0].clone()),
        )
    };
    let den = cross(&d, &e);
    let t = div(cross(&w, &e), den.clone());
    let u = div(cross(&w, &d), den.clone());
    let mut exists = sub(
        square(den),
        mul(num(PARALLEL), mul(dot2(&d, &d), dot2(&e, &e))),
    );
    if first_ray {
        exists = min(exists, ahead(&t));
    }
    if second_ray {
        exists = min(exists, ahead(&u));
    }
    point(plus_scaled(a, &d, &t)).only_where(&exists)
}

/// Where two circles meet: first the point left of the line between their centers. They
/// don't if they're apart, if one is inside the other, or if they're the same circle.
fn meet_circles(c1: &[Expr; 2], r1: &Expr, c2: &[Expr; 2], r2: &Expr, which: usize) -> Val {
    let d = minus(c2, c1);
    let big = length2(&d);
    let a = div(
        add(
            sub(square(r1.clone()), square(r2.clone())),
            square(big.clone()),
        ),
        mul(num(2.0), big.clone()),
    );
    let h2 = sub(square(r1.clone()), square(a.clone()));
    let exists = min(
        sub(dot2(&d, &d), num(COINCIDENT)),
        add(h2.clone(), mul(num(TANGENT), square(r1.clone()))),
    );
    let h = sqrt(Expr::app("Max", vec![num(0.0), h2]));
    let base = plus_scaled(c1, &d, &div(a, big.clone()));
    let n = [Expr::app("Negate", vec![d[1].clone()]), d[0].clone()];
    let along = div(h, big);
    let along = if which == 0 {
        along
    } else {
        Expr::app("Negate", vec![along])
    };
    point(plus_scaled(&base, &n, &along)).only_where(&exists)
}

/// `e` with each of `places`' names replaced by its expression.
fn placed(e: &Expr, places: &[(String, Expr)]) -> Expr {
    match e {
        Expr::Sym(s) => match places.iter().find(|(name, _)| name == s) {
            Some((_, value)) => value.clone(),
            None => e.clone(),
        },
        Expr::App(head, parts) => Expr::App(
            head.clone(),
            parts.iter().map(|p| placed(p, places)).collect(),
        ),
        Expr::Num(_) => e.clone(),
    }
}

type Locals = HashMap<String, Val>;

impl Lowerer {
    /// That `name` isn't defined here, and what might have been meant.
    fn unknown_name(&self, name: &str, locals: &Locals) -> String {
        let known = locals
            .keys()
            .chain(self.shapes.keys())
            .chain(&self.scalars)
            .map(String::as_str)
            .chain(SIGNALS)
            .chain(CONSTANTS)
            .chain([VIEW_CENTER, crate::frame::VIEW_WIDTH])
            .chain(["pi", "π", "e", "i"]);
        crate::suggest::unknown("name", name, known)
    }

    fn named(&self, name: &str) -> Option<Val> {
        let field = |f: &str| Expr::sym(format!("{name}.{f}"));
        match self.shapes.get(name)? {
            Shape::Point => Some(Val::Point(field("x"), field("y"))),
            Shape::Point3 => Some(Val::Point3(field("x"), field("y"), field("z"))),
            Shape::Circle => Some(Val::Circle {
                x: field("x"),
                y: field("y"),
                r: field("r"),
            }),
            Shape::Cycle => Some(Val::Cycle {
                a: field("a"),
                bx: field("bx"),
                by: field("by"),
                c: field("c"),
            }),
            shape @ (Shape::Line | Shape::Ray) => Some(Val::Line {
                a: [field("ax"), field("ay")],
                b: [field("bx"), field("by")],
                ray: *shape == Shape::Ray,
            }),
        }
    }

    /// Whether `name` is a value here, and not a function: a constant, a param, or something the
    /// figure defines.
    fn is_value(&self, name: &str, locals: &Locals) -> bool {
        !self.functions.contains_key(name)
            && !is_built_in(name)
            && (locals.contains_key(name)
                || self.shapes.contains_key(name)
                || self.scalars.contains(name)
                || SIGNALS.contains(&name)
                || CONSTANTS.contains(&name)
                || name == VIEW_CENTER
                || SEEN.contains(&name)
                || written_constant(name).is_some()
                || (name == DURATION && self.duration != Length::Unstated))
    }

    /// What `name(…)` means when `name` is a value and not a function: their product, as
    /// `π(t - 1)` and `a(b + c)` are in Desmos. A power after it is the parentheses' own, so
    /// `a(b + c)²` is a·(b + c)².
    fn times_parentheses(&self, e: &Expr, locals: &Locals) -> Option<Expr> {
        let product = |name: &String, inside: &[Expr]| {
            let inside = match inside {
                [] => return None,
                [one] => one.clone(),
                parts => Expr::app("Tuple", parts.to_vec()),
            };
            self.is_value(name, locals)
                .then(|| (Expr::Sym(name.clone()), inside))
        };
        let Expr::App(head, args) = e else {
            return None;
        };
        if let ("Power", [Expr::App(name, inside), power]) = (head.as_str(), args.as_slice()) {
            let (value, inside) = product(name, inside)?;
            return Some(mul(value, Expr::app("Power", vec![inside, power.clone()])));
        }
        let (value, inside) = product(head, args)?;
        Some(mul(value, inside))
    }

    fn lower(&self, e: &Expr, locals: &Locals, depth: usize) -> Result<Val, Error> {
        if depth > MAX_INLINE_DEPTH {
            return Err(Error::new("functions nest too deeply, or recurse"));
        }
        if let Some(product) = self.times_parentheses(e, locals) {
            return self.lower(&product, locals, depth + 1);
        }
        Ok(match e {
            // A collection rewrites its signs before it lowers anything, so one here is outside
            // any collection, as in a label's `{…}`.
            Expr::App(head, _) if head == PLUS_MINUS || head == MINUS_PLUS => {
                return Err(Error::new(
                    "`±` draws two marks, one for each sign, so it belongs in a collection: `dots` for points, `circles` for circles, `curves` for curves",
                ));
            }
            Expr::Num(_) => Val::Scalar(e.clone()),
            Expr::Sym(s) => {
                if let Some(v) = locals.get(s) {
                    v.clone()
                } else if let Some(v) = self.named(s) {
                    v
                } else if s == VIEW_CENTER {
                    // The view that's shown: a point of the plane, and its width in the figure's
                    // units.
                    self.seen.set(true);
                    Val::Point(Expr::sym(VIEW_CENTER_X), Expr::sym(VIEW_CENTER_Y))
                } else if SEEN.contains(&s.as_str()) {
                    self.seen.set(true);
                    Val::Scalar(e.clone())
                } else if self.scalars.contains(s)
                    || SIGNALS.contains(&s.as_str())
                    || CONSTANTS.contains(&s.as_str())
                {
                    Val::Scalar(e.clone())
                } else if let Some((stem, index, property)) = self.indexed(s, locals) {
                    // `v_k`: the sequence's term at `k`.
                    let index = match index.parse::<f64>() {
                        Ok(number) => num(number),
                        Err(_) => Expr::sym(index),
                    };
                    return self.term(stem, &index, property, locals, depth);
                } else if let Some(constant) = written_constant(s) {
                    // Anything named `i` comes first, so a loop can still count with it.
                    match constant {
                        "ImaginaryUnit" => Val::Point(num(0.0), num(1.0)),
                        _ => Val::Scalar(Expr::sym(constant)),
                    }
                } else if s == DURATION {
                    // A number by the time anything sees it, so a style, the CPU and the GPU all
                    // read the same one.
                    match self.duration {
                        Length::Known(d) => Val::Scalar(num(d)),
                        Length::Working => {
                            return Err(Error::new("`duration` can't be worked out from itself"));
                        }
                        Length::Adding => return Err(Error::new(DURATION_FROM_ITSELF)),
                        Length::Unstated => return Err(Error::new(NO_DURATION)),
                        Length::Endless => return Err(Error::new(ENDLESS_DURATION)),
                    }
                } else if s == INFINITY {
                    return Err(Error::new(INFINITY_ONLY_DURATION));
                } else if let Some((base, axis)) = s.split_once('.') {
                    match (locals.get(base), axis) {
                        // A number is a point on the real axis.
                        (Some(Val::Scalar(x)), "x") => Val::Scalar(x.clone()),
                        (Some(Val::Scalar(_)), "y") => Val::Scalar(num(0.0)),
                        (None, "x") if self.scalars.contains(base) => Val::Scalar(Expr::sym(base)),
                        (None, "y") if self.scalars.contains(base) => Val::Scalar(num(0.0)),
                        (Some(Val::Point(x, _)), "x") | (Some(Val::Circle { x, .. }), "x") => {
                            Val::Scalar(x.clone())
                        }
                        (Some(Val::Point(_, y)), "y") | (Some(Val::Circle { y, .. }), "y") => {
                            Val::Scalar(y.clone())
                        }
                        (Some(Val::Point3(x, ..)), "x") => Val::Scalar(x.clone()),
                        (Some(Val::Point3(_, y, _)), "y") => Val::Scalar(y.clone()),
                        (Some(Val::Point3(.., z)), "z") => Val::Scalar(z.clone()),
                        (Some(Val::Circle { r, .. }), "r") => Val::Scalar(r.clone()),
                        (Some(Val::Cycle { a, .. }), "a") => Val::Scalar(a.clone()),
                        (Some(Val::Cycle { a, bx, .. }), "x") => Val::Scalar(cycle_center(a, bx)),
                        (Some(Val::Cycle { a, by, .. }), "y") => Val::Scalar(cycle_center(a, by)),
                        (Some(Val::Cycle { a, .. }), "r") => Val::Scalar(cycle_radius(a)),
                        _ => return Err(Error::new(self.unknown_name(s, locals))),
                    }
                } else {
                    return Err(Error::new(self.unknown_name(s, locals)));
                }
            }
            Expr::App(head, args) => {
                // `intersect` takes a literal index, which picks a formula.
                if head == "Intersect" {
                    return self.intersect(args, locals, depth);
                }
                if head == PUSHED {
                    return self.pushed(args, locals, depth);
                }
                if head == crate::parse::PART
                    && let [whole, Expr::Sym(part)] = args.as_slice()
                {
                    // Read as a name's part is, with the value under a name nothing else has.
                    const HELD: &str = "\u{0}part";
                    let mut held = locals.clone();
                    held.insert(HELD.to_string(), self.lower(whole, locals, depth + 1)?);
                    return self
                        .lower(&Expr::sym(format!("{HELD}.{part}")), &held, depth + 1)
                        .map_err(|_| Error::new(format!("this value has no part `{part}`")));
                }
                if head == crate::parse::TERM {
                    return match args.as_slice() {
                        [Expr::Sym(stem), index] => self.term(stem, index, None, locals, depth),
                        [Expr::Sym(stem), index, Expr::Sym(property)] => {
                            self.term(stem, index, Some(property), locals, depth)
                        }
                        _ => Err(Error::new(
                            "a term is a sequence's name and an index, as `v_{n+1}`",
                        )),
                    };
                }
                let mut low = Vec::with_capacity(args.len());
                for a in args {
                    low.push(self.lower(a, locals, depth + 1)?);
                }
                if head.starts_with(crate::parse::NABLA) || head.ends_with(crate::parse::PRIME) {
                    return self.derived(head, low, depth);
                }
                if let Some(function) = self.functions.get(head) {
                    if function.params.len() != args.len() {
                        return Err(Error::new(format!(
                            "`{head}` takes {} arguments, found {}",
                            function.params.len(),
                            args.len()
                        )));
                    }
                    let inner: Locals = function.params.iter().cloned().zip(low).collect();
                    return self.lower(&function.body, &inner, depth + 1);
                }
                self.builtin(head, low)?
            }
        })
    }

    /// A function's derivative at its arguments, worked out exactly from what the function
    /// says: `f'(x)` and `f''(x)` for a function of one number, whose value is a number or a
    /// point, and `∇F(p)` for a function of a point, or of two or three numbers, whose value is
    /// a number. The gradient is a vector of the partial derivatives, in the arguments' order.
    fn derived(&self, head: &str, low: Vec<Val>, depth: usize) -> Result<Val, Error> {
        use Val::{Point, Point3, Scalar};
        let gradient = head.starts_with(crate::parse::NABLA);
        let name = head
            .trim_start_matches(crate::parse::NABLA)
            .trim_end_matches(crate::parse::PRIME);
        let primes = head.chars().filter(|c| *c == crate::parse::PRIME).count();
        let Some(function) = self.functions.get(name) else {
            return Err(Error::new(format!(
                "`{head}` is a derivative of `{name}`, and there's no `fn {name}`"
            )));
        };
        // The function's arguments, each part under a name of its own to differentiate by.
        let part = |i: usize| format!("\u{0}d{i}");
        let sym = |i: usize| Expr::sym(part(i));
        let (inner, at): (Locals, Vec<Expr>) = if gradient {
            if primes > 0 {
                return Err(Error::new(format!(
                    "`{head}` is two derivatives at once: write `∇{name}`, a gradient, or a prime"
                )));
            }
            let wrong = || {
                Error::new(format!(
                    "`∇{name}` is the gradient of a function of a point, or of two or three numbers"
                ))
            };
            match (function.params.as_slice(), low.as_slice()) {
                ([p], [Point(x, y)]) => (
                    [(p.clone(), Point(sym(0), sym(1)))].into(),
                    vec![x.clone(), y.clone()],
                ),
                ([p], [Point3(x, y, z)]) => (
                    [(p.clone(), Point3(sym(0), sym(1), sym(2)))].into(),
                    vec![x.clone(), y.clone(), z.clone()],
                ),
                (params, low) if matches!(params.len(), 2 | 3) && params.len() == low.len() => {
                    let mut at = Vec::new();
                    for v in low {
                        match v {
                            Scalar(e) => at.push(e.clone()),
                            _ => return Err(wrong()),
                        }
                    }
                    let inner = params
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (p.clone(), Scalar(sym(i))))
                        .collect();
                    (inner, at)
                }
                _ => return Err(wrong()),
            }
        } else {
            match (function.params.as_slice(), low.as_slice()) {
                ([p], [Scalar(x)]) => ([(p.clone(), Scalar(sym(0)))].into(), vec![x.clone()]),
                _ => {
                    return Err(Error::new(format!(
                        "`{head}` is the derivative of a function of one number: for more, `∇{name}` is its gradient"
                    )));
                }
            }
        };
        let body = self.lower(&function.body, &inner, depth + 1)?;
        let places: Vec<(String, Expr)> = at
            .into_iter()
            .enumerate()
            .map(|(i, e)| (part(i), e))
            .collect();
        let by = |e: &Expr, i: usize, times: usize| -> Result<Expr, Error> {
            let mut e = e.clone();
            for _ in 0..times {
                e = derivative(&e, &part(i))
                    .map_err(|err| Error::new(format!("`{head}`: {}", err.message)))?;
            }
            Ok(placed(&e, &places))
        };
        Ok(if gradient {
            let Scalar(e) = &body else {
                return Err(Error::new(format!(
                    "`∇{name}` is the gradient of a function whose value is a number"
                )));
            };
            match places.len() {
                2 => Point(by(e, 0, 1)?, by(e, 1, 1)?),
                _ => Point3(by(e, 0, 1)?, by(e, 1, 1)?, by(e, 2, 1)?),
            }
        } else {
            match &body {
                Scalar(e) => Scalar(by(e, 0, primes)?),
                Point(x, y) => Point(by(x, 0, primes)?, by(y, 0, primes)?),
                Point3(x, y, z) => Point3(by(x, 0, primes)?, by(y, 0, primes)?, by(z, 0, primes)?),
                _ => {
                    return Err(Error::new(format!(
                        "`{head}` is the derivative of a function whose value is a number or a point"
                    )));
                }
            }
        })
    }

    /// A name that reads a sequence's term by an index that's a name: `v_k`, or `v_k.x`, where
    /// `v` is a sequence and `k` is a value here. A term by its number, `v_3`, is a `let` and
    /// never gets this far unless the sequence has none there.
    fn indexed<'a>(
        &self,
        s: &'a str,
        locals: &Locals,
    ) -> Option<(&'a str, &'a str, Option<&'a str>)> {
        let (name, property) = match s.split_once('.') {
            Some((name, property)) => (name, Some(property)),
            None => (s, None),
        };
        let (stem, index) = name.rsplit_once('_')?;
        let known = self.sequences.contains_key(stem)
            && (index.parse::<i64>().is_ok() || self.is_value(index, locals));
        known.then_some((stem, index, property))
    }

    /// A sequence's term at an index. An index that's a number is that term's `let`. One that
    /// isn't known until the figure runs picks among all the terms, as a choice param picks its
    /// option: the nearest whole number's, and no value past either end.
    fn term(
        &self,
        stem: &str,
        index: &Expr,
        property: Option<&str>,
        locals: &Locals,
        depth: usize,
    ) -> Result<Val, Error> {
        let Some(&(first, last)) = self.sequences.get(stem) else {
            return Err(Error::new(format!(
                "`{stem}` isn't a sequence, so it has no term at an index. A sequence is written `sequence {stem}_0 = …, {stem}_{{n+1}} = … for n in 0..5`"
            )));
        };
        let part = |value: Val| -> Result<Val, Error> {
            let Some(property) = property else {
                return Ok(value);
            };
            let mut inner = Locals::new();
            inner.insert("term#".to_string(), value);
            self.lower(&Expr::sym(format!("term#.{property}")), &inner, depth + 1)
        };
        let at = |i: i64| self.lower(&Expr::sym(format!("{stem}_{i}")), &Locals::new(), depth + 1);
        let has = || format!("`{stem}` has terms {first} to {last}");
        if let Ok(i) = constant(index, "an index") {
            if i.fract() != 0.0 {
                return Err(Error::new(format!(
                    "{}, and an index is a whole number, not {i}",
                    has()
                )));
            }
            if (i as i64) < first || (i as i64) > last {
                return Err(Error::new(format!("{}, and none at {i}", has())));
            }
            return part(at(i as i64)?);
        }
        let Val::Scalar(which) = self.lower(index, locals, depth + 1)? else {
            return Err(Error::new(format!("{}, and an index is a number", has())));
        };
        let mut values = Vec::new();
        for i in first..=last {
            values.push(at(i)?);
        }
        if values.iter().any(|v| matches!(v, Val::Point(..))) {
            for v in &mut values {
                if let Val::Scalar(x) = v {
                    *v = Val::Point(x.clone(), num(0.0));
                }
            }
        }
        if let Some(other) = values.iter().find(|v| !v.same_kind(&values[0])) {
            return Err(Error::new(format!(
                "`{stem}`'s terms are {} and {}, and to read one by an index they have to be of one kind",
                values[0].kind(),
                other.kind()
            )));
        }
        let mut fields = values[0].fields();
        for (k, value) in values.iter().enumerate().skip(1) {
            // From term k on, it's that one's.
            let reached = sub(which.clone(), num(first as f64 + k as f64 - 0.5));
            fields = fields
                .into_iter()
                .zip(value.fields())
                .map(|(before, here)| {
                    Expr::app("IfNonnegative", vec![reached.clone(), here, before])
                })
                .collect();
        }
        // Past either end there's no term, so there's no value.
        let inside = Expr::app(
            "Multiply",
            vec![
                sub(which.clone(), num(first as f64 - 0.5)),
                sub(num(last as f64 + 0.5), which),
            ],
        );
        let fields = fields
            .into_iter()
            .map(|field| Expr::app("Where", vec![inside.clone(), field]))
            .collect();
        part(values[0].with_fields(fields))
    }

    /// Where a direction at a point goes through a map: the derivative of `map(at + s·direction)`
    /// at `s` = 0, exactly.
    fn pushed(&self, args: &[Expr], locals: &Locals, depth: usize) -> Result<Val, Error> {
        let [Expr::Sym(map), at, direction] = args else {
            unreachable!("`through` writes these");
        };
        let mut inner = locals.clone();
        inner.insert(STEP.to_string(), Val::Scalar(Expr::sym(STEP)));
        let moved = add(at.clone(), mul(Expr::sym(STEP), direction.clone()));
        let image = Expr::app(map, vec![moved]);
        let Val::Point(x, y) = self.lower(&image, &inner, depth + 1)? else {
            return Err(Error::new(format!("`{map}` has to give a point")));
        };
        fn at_zero(e: &Expr) -> Expr {
            match e {
                Expr::Sym(s) if s == STEP => num(0.0),
                Expr::App(head, args) => {
                    Expr::App(head.clone(), args.iter().map(at_zero).collect())
                }
                other => other.clone(),
            }
        }
        Ok(Val::Point(
            at_zero(&crate::diff::derivative(&x, STEP)?),
            at_zero(&crate::diff::derivative(&y, STEP)?),
        ))
    }

    fn intersect(&self, args: &[Expr], locals: &Locals, depth: usize) -> Result<Val, Error> {
        let which = match args.get(2) {
            None => 0,
            Some(Expr::Num(n)) if *n == 0.0 => 0,
            Some(Expr::Num(n)) if *n == 1.0 => 1,
            Some(_) => return Err(Error::new("`intersect` picks point 0 or 1")),
        };
        let (Some(u), Some(v)) = (args.first(), args.get(1)) else {
            return Err(Error::new("`intersect` takes two shapes"));
        };
        let u = self.lower(u, locals, depth + 1)?;
        let v = self.lower(v, locals, depth + 1)?;
        use Val::{Circle, Line};
        Ok(match (&u, &v) {
            (Circle { x, y, r }, Line { a, b, ray }) | (Line { a, b, ray }, Circle { x, y, r }) => {
                meet_line_circle(a, b, *ray, &[x.clone(), y.clone()], r, which)
            }
            (
                Line { a, b, ray },
                Line {
                    a: p,
                    b: q,
                    ray: second_ray,
                },
            ) => meet_lines((a, b, *ray), (p, q, *second_ray)),
            (
                Circle { x, y, r },
                Circle {
                    x: x2,
                    y: y2,
                    r: r2,
                },
            ) => meet_circles(
                &[x.clone(), y.clone()],
                r,
                &[x2.clone(), y2.clone()],
                r2,
                which,
            ),
            _ => {
                return Err(Error::new(format!(
                    "`intersect` can't take {} and {}",
                    u.kind(),
                    v.kind()
                )));
            }
        })
    }

    fn builtin(&self, head: &str, low: Vec<Val>) -> Result<Val, Error> {
        use Val::{Circle, Cycle, Line, Point, Point3, Scalar};
        // Where a function wants points, a number is one on the real axis.
        let low = if matches!(
            head,
            "Circle" | "Line" | "Ray" | "Distance" | "Dot" | "Det" | "Midpoint"
        ) {
            low.into_iter()
                .map(|v| match v {
                    Scalar(x) => Point(x, num(0.0)),
                    other => other,
                })
                .collect()
        } else {
            low
        };
        let numbers: Option<Vec<Expr>> = low
            .iter()
            .map(|v| match v {
                Scalar(x) => Some(x.clone()),
                _ => None,
            })
            .collect();
        if let Some(written) = numbers.and_then(|numbers| lowered(head, &numbers)) {
            return Ok(Scalar(written));
        }
        // What the complex forms below are made of.
        let i = || Point(num(0.0), num(1.0));
        let minus_i = || Point(num(0.0), num(-1.0));
        let one = || Scalar(num(1.0));
        let quarter_turn = || Scalar(num(std::f64::consts::FRAC_PI_2));
        let reflected_circle = |x: &Expr, y: &Expr, r: &Expr, p: [Expr; 2]| {
            let _ = (x, y);
            let [cx, cy] = p;
            Circle {
                x: cx,
                y: cy,
                r: r.clone(),
            }
        };
        Ok(match (head, low.as_slice()) {
            ("Exists", [v]) => Scalar(Expr::app("Exists", v.fields())),
            ("Otherwise", [a, b]) => {
                if !a.same_kind(b) {
                    return Err(Error::new(format!(
                        "`otherwise` needs two of one kind, found {} and {}",
                        a.kind(),
                        b.kind()
                    )));
                }
                // All of `a` or all of `b`, never a mix of their fields.
                let has_a = sub(Expr::app("Exists", a.fields()), num(0.5));
                a.with_fields(
                    a.fields()
                        .into_iter()
                        .zip(b.fields())
                        .map(|(x, y)| Expr::app("IfNonnegative", vec![has_a.clone(), x, y]))
                        .collect(),
                )
            }
            ("Tuple", [Scalar(x), Scalar(y)]) => Point(x.clone(), y.clone()),
            // A point in space is a vector, and not a number: it adds, subtracts and scales.
            ("Tuple", [Scalar(x), Scalar(y), Scalar(z)]) => Point3(x.clone(), y.clone(), z.clone()),
            ("Add", [Point3(ax, ay, az), Point3(bx, by, bz)]) => Point3(
                plus(ax.clone(), bx.clone()),
                plus(ay.clone(), by.clone()),
                plus(az.clone(), bz.clone()),
            ),
            ("Subtract", [Point3(ax, ay, az), Point3(bx, by, bz)]) => Point3(
                less(ax.clone(), bx.clone()),
                less(ay.clone(), by.clone()),
                less(az.clone(), bz.clone()),
            ),
            ("Multiply", [Scalar(k), Point3(x, y, z)])
            | ("Multiply", [Point3(x, y, z), Scalar(k)]) => {
                Point3(times(k, x), times(k, y), times(k, z))
            }
            ("Divide", [Point3(x, y, z), Scalar(k)]) => Point3(
                div(x.clone(), k.clone()),
                div(y.clone(), k.clone()),
                div(z.clone(), k.clone()),
            ),
            ("Negate", [Point3(x, y, z)]) => {
                Point3(negated(x.clone()), negated(y.clone()), negated(z.clone()))
            }
            ("Add" | "Subtract" | "Multiply" | "Divide" | "Power", [Point3(..), _])
            | ("Add" | "Subtract" | "Multiply" | "Divide" | "Power", [_, Point3(..)]) => {
                return Err(Error::new(
                    "a point in space adds to and subtracts from another, and scales by a number: it isn't a complex number",
                ));
            }
            ("Add", [Point(ax, ay), Point(bx, by)]) => {
                Point(plus(ax.clone(), bx.clone()), plus(ay.clone(), by.clone()))
            }
            ("Subtract", [Point(ax, ay), Point(bx, by)]) => {
                Point(less(ax.clone(), bx.clone()), less(ay.clone(), by.clone()))
            }
            ("Add" | "Subtract" | "Multiply" | "Divide", [Scalar(a), Scalar(b)]) => {
                Scalar(Expr::app(head, vec![a.clone(), b.clone()]))
            }
            // A point is a complex number, and a number is one on the real axis.
            ("Add", [Scalar(k), Point(x, y)]) | ("Add", [Point(x, y), Scalar(k)]) => {
                Point(plus(x.clone(), k.clone()), y.clone())
            }
            ("Subtract", [Point(x, y), Scalar(k)]) => Point(less(x.clone(), k.clone()), y.clone()),
            ("Subtract", [Scalar(k), Point(x, y)]) => {
                Point(less(k.clone(), x.clone()), negated(y.clone()))
            }
            ("Multiply", [Scalar(k), Point(x, y)]) | ("Multiply", [Point(x, y), Scalar(k)]) => {
                Point(times(k, x), times(k, y))
            }
            ("Multiply", [Point(a, b), Point(c, d)]) => point(complex_times(a, b, c, d)),
            ("Divide", [Point(x, y), Scalar(k)]) => {
                Point(div(x.clone(), k.clone()), div(y.clone(), k.clone()))
            }
            ("Divide", [Point(a, b), Point(c, d)]) => point(complex_over(a, b, c, d)),
            ("Divide", [Scalar(k), Point(c, d)]) => point(complex_over(k, &num(0.0), c, d)),
            // e^w is exp(w), for a complex w as well, with no logarithm of e on the way.
            ("Power", [Scalar(Expr::Sym(base)), w]) if base == "ExponentialE" => {
                self.builtin("Exp", vec![w.clone()])?
            }
            // abs(z)²: the root of a sum of squares, squared, is that sum.
            ("Power", [Scalar(Expr::App(root, inner)), Scalar(Expr::Num(n))])
                if root == "Sqrt" && *n == 2.0 && inner.first().is_some_and(is_sum_of_squares) =>
            {
                Scalar(inner[0].clone())
            }
            // Hyperbolic functions are exp and ln, for numbers and complex numbers alike, so
            // every evaluator and shader already has them.
            (
                "Sinh" | "Cosh" | "Tanh" | "Coth" | "Sech" | "Csch",
                [v @ (Scalar(_) | Point(..))],
            ) => {
                let up = self.builtin("Exp", vec![v.clone()])?;
                let flipped = self.builtin("Negate", vec![v.clone()])?;
                let down = self.builtin("Exp", vec![flipped])?;
                let sum = self.builtin("Add", vec![up.clone(), down.clone()])?;
                let difference = self.builtin("Subtract", vec![up, down])?;
                let two = Scalar(num(2.0));
                match head {
                    "Sinh" => self.builtin("Divide", vec![difference, two])?,
                    "Cosh" => self.builtin("Divide", vec![sum, two])?,
                    "Tanh" => self.builtin("Divide", vec![difference, sum])?,
                    "Coth" => self.builtin("Divide", vec![sum, difference])?,
                    "Sech" => self.builtin("Divide", vec![two, sum])?,
                    _ => self.builtin("Divide", vec![two, difference])?,
                }
            }
            ("Artanh", [v @ (Scalar(_) | Point(..))]) => {
                let one = Scalar(num(1.0));
                let above = self.builtin("Add", vec![one.clone(), v.clone()])?;
                let below = self.builtin("Subtract", vec![one, v.clone()])?;
                let ratio = self.builtin("Divide", vec![above, below])?;
                let log = self.builtin("Ln", vec![ratio])?;
                self.builtin("Divide", vec![log, Scalar(num(2.0))])?
            }
            // Trigonometry of a complex number, from its parts: sin(x + iy) is
            // sin x·cosh y + i·cos x·sinh y, and cos(x + iy) is cos x·cosh y − i·sin x·sinh y.
            ("Sin" | "Cos", [Point(x, y)]) => {
                let up = Expr::app("Exp", vec![y.clone()]);
                let down = Expr::app("Exp", vec![negated(y.clone())]);
                let cosh = div(add(up.clone(), down.clone()), num(2.0));
                let sinh = div(sub(up, down), num(2.0));
                let sin = Expr::app("Sin", vec![x.clone()]);
                let cos = Expr::app("Cos", vec![x.clone()]);
                if head == "Sin" {
                    Point(times(&sin, &cosh), times(&cos, &sinh))
                } else {
                    Point(times(&cos, &cosh), negated(times(&sin, &sinh)))
                }
            }
            ("Tan" | "Sec" | "Csc" | "Cot", [z @ Point(..)]) => {
                let sin = self.builtin("Sin", vec![z.clone()])?;
                let cos = self.builtin("Cos", vec![z.clone()])?;
                match head {
                    "Tan" => self.builtin("Divide", vec![sin, cos])?,
                    "Sec" => self.builtin("Divide", vec![one(), cos])?,
                    "Csc" => self.builtin("Divide", vec![one(), sin])?,
                    _ => self.builtin("Divide", vec![cos, sin])?,
                }
            }
            // Their inverses, on the principal branches: arcsin z = −i·ln(iz + √(1 − z²)),
            // arccos z = π/2 − arcsin z, arctan z = −i·artanh(iz) and arccot z = π/2 − arctan z.
            ("Arcsin", [z @ Point(..)]) => {
                let squared = self.builtin("Multiply", vec![z.clone(), z.clone()])?;
                let under = self.builtin("Subtract", vec![one(), squared])?;
                let root = self.builtin("Sqrt", vec![under])?;
                let turned = self.builtin("Multiply", vec![i(), z.clone()])?;
                let sum = self.builtin("Add", vec![turned, root])?;
                let log = self.builtin("Ln", vec![sum])?;
                self.builtin("Multiply", vec![minus_i(), log])?
            }
            ("Arctan", [z @ Point(..)]) => {
                let turned = self.builtin("Multiply", vec![i(), z.clone()])?;
                let inverse = self.builtin("Artanh", vec![turned])?;
                self.builtin("Multiply", vec![minus_i(), inverse])?
            }
            ("Arccos" | "Arccot", [z @ Point(..)]) => {
                let other = if head == "Arccos" { "Arcsin" } else { "Arctan" };
                let inverse = self.builtin(other, vec![z.clone()])?;
                self.builtin("Subtract", vec![quarter_turn(), inverse])?
            }
            ("Arcsec" | "Arccsc" | "Arcoth", [z @ Point(..)]) => {
                let of = match head {
                    "Arcsec" => "Arccos",
                    "Arccsc" => "Arcsin",
                    _ => "Artanh",
                };
                let over = self.builtin("Divide", vec![one(), z.clone()])?;
                self.builtin(of, vec![over])?
            }
            // arsinh z = ln(z + √(z² + 1)), and arcosh z = ln(z + √(z + 1)·√(z − 1)), whose two
            // roots keep the cut on the real axis below 1.
            ("Arsinh", [z @ Point(..)]) => {
                let squared = self.builtin("Multiply", vec![z.clone(), z.clone()])?;
                let under = self.builtin("Add", vec![squared, one()])?;
                let root = self.builtin("Sqrt", vec![under])?;
                let sum = self.builtin("Add", vec![z.clone(), root])?;
                self.builtin("Ln", vec![sum])?
            }
            ("Arcosh", [z @ Point(..)]) => {
                let above = self.builtin("Add", vec![z.clone(), one()])?;
                let below = self.builtin("Subtract", vec![z.clone(), one()])?;
                let first = self.builtin("Sqrt", vec![above])?;
                let second = self.builtin("Sqrt", vec![below])?;
                let roots = self.builtin("Multiply", vec![first, second])?;
                let sum = self.builtin("Add", vec![z.clone(), roots])?;
                self.builtin("Ln", vec![sum])?
            }
            ("Log", [z @ Point(..)]) => {
                let log = self.builtin("Ln", vec![z.clone()])?;
                self.builtin("Divide", vec![log, Scalar(num(std::f64::consts::LN_10))])?
            }
            ("Real", [Point(x, _)]) | ("Real", [Scalar(x)]) => Scalar(x.clone()),
            ("Imaginary", [Point(_, y)]) => Scalar(y.clone()),
            ("Imaginary", [Scalar(_)]) => Scalar(num(0.0)),
            ("Conjugate", [Point(x, y)]) => Point(x.clone(), negated(y.clone())),
            ("Conjugate", [Scalar(x)]) => Scalar(x.clone()),
            ("Abs", [Point(x, y)]) => Scalar(length2(&[x.clone(), y.clone()])),
            ("Arg", [Point(x, y)]) => Scalar(Expr::app("Arctan2", vec![y.clone(), x.clone()]))
                .only_where(&sub(
                    add(square(x.clone()), square(y.clone())),
                    num(COINCIDENT),
                )),
            ("Arg", [Scalar(x)]) => Scalar(Expr::app("Arctan2", vec![num(0.0), x.clone()])),
            ("Exp", [Point(x, y)]) => {
                let grown = Expr::app("Exp", vec![x.clone()]);
                Point(
                    times(&grown, &Expr::app("Cos", vec![y.clone()])),
                    times(&grown, &Expr::app("Sin", vec![y.clone()])),
                )
            }
            // The principal value, which doesn't exist at 0.
            ("Ln", [Point(x, y)]) => Point(
                Expr::app("Ln", vec![length2(&[x.clone(), y.clone()])]),
                Expr::app("Arctan2", vec![y.clone(), x.clone()]),
            )
            .only_where(&sub(
                add(square(x.clone()), square(y.clone())),
                num(COINCIDENT),
            )),
            // The principal root: the half with a nonnegative real part.
            ("Sqrt", [Point(x, y)]) => {
                let r = length2(&[x.clone(), y.clone()]);
                let half = |e: Expr| sqrt(div(e, num(2.0)));
                let side = Expr::app("IfNonnegative", vec![y.clone(), num(1.0), num(-1.0)]);
                Point(
                    half(add(r.clone(), x.clone())),
                    mul(side, half(sub(r, x.clone()))),
                )
            }
            ("Power", [Point(x, y), Scalar(Expr::Num(n))])
                if n.fract() == 0.0 && n.abs() <= MAX_COMPLEX_POWER =>
            {
                let mut out = [num(1.0), num(0.0)];
                for _ in 0..(n.abs() as usize) {
                    out = complex_times(&out[0], &out[1], x, y);
                }
                if *n < 0.0 {
                    out = complex_over(&num(1.0), &num(0.0), &out[0], &out[1]);
                }
                point(out)
            }
            // Anything else is exp(w·ln z), on the principal branch.
            ("Power", [z, w]) if matches!(z, Point(..)) || matches!(w, Point(..)) => {
                let base = match z {
                    Scalar(k) => Point(k.clone(), num(0.0)),
                    other => other.clone(),
                };
                let log = self.builtin("Ln", vec![base])?;
                let product = self.builtin("Multiply", vec![w.clone(), log])?;
                self.builtin("Exp", vec![product])?
            }
            ("Negate", [Scalar(a)]) => Scalar(Expr::app("Negate", vec![a.clone()])),
            ("Negate", [Point(x, y)]) => Point(
                Expr::app("Negate", vec![x.clone()]),
                Expr::app("Negate", vec![y.clone()]),
            ),
            ("Distance", [Point(ax, ay), Point(bx, by)]) => Scalar(length2(&[
                sub(bx.clone(), ax.clone()),
                sub(by.clone(), ay.clone()),
            ])),
            // The determinant of the matrix whose rows are the two vectors: the area they span,
            // signed, and 0 when they're parallel.
            ("Det", [Point(ax, ay), Point(bx, by)]) => Scalar(sub(
                mul(ax.clone(), by.clone()),
                mul(ay.clone(), bx.clone()),
            )),
            ("Dot", [Point(ax, ay), Point(bx, by)]) => {
                Scalar(dot2(&[ax.clone(), ay.clone()], &[bx.clone(), by.clone()]))
            }
            ("Midpoint", [Point(ax, ay), Point(bx, by)]) => Point(
                div(add(ax.clone(), bx.clone()), num(2.0)),
                div(add(ay.clone(), by.clone()), num(2.0)),
            ),
            // Through three points, in order: counterclockwise has its inside negative. Worked out
            // from the first point, so nothing is divided until it's scaled, and three points in a
            // line are a line.
            ("Circle", [Point(ax, ay), Point(bx, by), Point(cx, cy)]) => {
                let u = [sub(bx.clone(), ax.clone()), sub(by.clone(), ay.clone())];
                let v = [sub(cx.clone(), ax.clone()), sub(cy.clone(), ay.clone())];
                let (uu, vv) = (dot2(&u, &u), dot2(&v, &v));
                let twice = mul(
                    num(2.0),
                    sub(
                        mul(u[0].clone(), v[1].clone()),
                        mul(u[1].clone(), v[0].clone()),
                    ),
                );
                // The center from the first point, over its denominator: the blog's w, before dividing.
                let wx = sub(mul(uu.clone(), v[1].clone()), mul(vv.clone(), u[1].clone()));
                let wy = sub(mul(vv.clone(), u[0].clone()), mul(uu.clone(), v[0].clone()));
                let scale = sqrt(add(square(wx.clone()), square(wy.clone())));
                let exists = sub(
                    add(square(wx.clone()), square(wy.clone())),
                    num(COINCIDENT * COINCIDENT),
                );
                let at = [ax.clone(), ay.clone()];
                // F(p) = a|p − A|² − 2w·(p − A), written out from the origin.
                let world_bx = add(wx.clone(), mul(twice.clone(), ax.clone()));
                let world_by = add(wy.clone(), mul(twice.clone(), ay.clone()));
                let world_c = add(
                    mul(twice.clone(), dot2(&at, &at)),
                    mul(num(2.0), add(mul(wx, ax.clone()), mul(wy, ay.clone()))),
                );
                Cycle {
                    a: div(twice, scale.clone()),
                    bx: div(world_bx, scale.clone()),
                    by: div(world_by, scale.clone()),
                    c: div(world_c, scale),
                }
                .only_where(&exists)
            }
            ("Flip", [Cycle { a, bx, by, c }]) => Cycle {
                a: negated(a.clone()),
                bx: negated(bx.clone()),
                by: negated(by.clone()),
                c: negated(c.clone()),
            },
            ("Flip", [Circle { x, y, r }]) => Cycle {
                a: negated(div(num(1.0), r.clone())),
                bx: negated(div(x.clone(), r.clone())),
                by: negated(div(y.clone(), r.clone())),
                c: negated(div(
                    sub(add(square(x.clone()), square(y.clone())), square(r.clone())),
                    r.clone(),
                )),
            },
            ("Circle", [Point(x, y), Point(tx, ty)]) => Circle {
                x: x.clone(),
                y: y.clone(),
                r: length2(&[sub(tx.clone(), x.clone()), sub(ty.clone(), y.clone())]),
            },
            // Two points only make a line if they're two points.
            ("Line" | "Ray", [Point(ax, ay), Point(bx, by)]) => {
                let a = [ax.clone(), ay.clone()];
                let b = [bx.clone(), by.clone()];
                let d = minus(&b, &a);
                let line = Line {
                    a,
                    b,
                    ray: head == "Ray",
                };
                line.only_where(&sub(dot2(&d, &d), num(COINCIDENT)))
            }
            ("Perpendicular", [Point(x, y), Line { a, b, .. }]) => {
                let d = minus(b, a);
                Line {
                    a: [x.clone(), y.clone()],
                    b: [sub(x.clone(), d[1].clone()), add(y.clone(), d[0].clone())],
                    ray: false,
                }
            }
            ("Mirror", [Point(x, y), Line { a, b, .. }]) => {
                point(reflect_in_line(&[x.clone(), y.clone()], a, b))
            }
            ("Mirror", [Point(x, y), Point(mx, my)]) => Point(
                sub(mul(num(2.0), mx.clone()), x.clone()),
                sub(mul(num(2.0), my.clone()), y.clone()),
            ),
            ("Mirror", [Circle { x, y, r }, Line { a, b, .. }]) => {
                reflected_circle(x, y, r, reflect_in_line(&[x.clone(), y.clone()], a, b))
            }
            (head, _) if SCALAR_HEADS.contains(&head) => {
                let mut scalars = Vec::with_capacity(low.len());
                for v in low {
                    match v {
                        Scalar(s) => scalars.push(s),
                        other => {
                            return Err(Error::new(format!(
                                "{head} needs a number, found {}",
                                other.kind()
                            )));
                        }
                    }
                }
                Scalar(Expr::app(head, scalars))
            }
            // A capitalized name close to one of the figure's own functions is a slip, not a
            // built-in.
            (head, _)
                if !is_built_in(head)
                    && crate::suggest::suggestion(
                        head,
                        self.functions.keys().map(String::as_str),
                    )
                    .is_some() =>
            {
                let known = self.functions.keys().map(String::as_str);
                return Err(Error::new(crate::suggest::unknown("function", head, known)));
            }
            (head, _) if head.chars().next().is_some_and(char::is_uppercase) => {
                let kinds: Vec<&str> = low.iter().map(Val::kind).collect();
                return Err(Error::new(format!(
                    "`{head}` can't take {}",
                    kinds.join(", ")
                )));
            }
            (head, _) => {
                let known = self.functions.keys().map(String::as_str);
                let built_in = crate::parse::FUNCTIONS.iter().map(|(f, _)| *f);
                return Err(Error::new(crate::suggest::unknown(
                    "function",
                    head,
                    known.chain(built_in),
                )));
            }
        })
    }

    fn scalar(&self, e: &Expr, locals: &Locals) -> Result<Expr, Error> {
        match self.lower(e, locals, 0)? {
            Val::Scalar(s) => Ok(s),
            other => Err(Error::new(format!(
                "expected a number, found {}",
                other.kind()
            ))),
        }
    }

    /// Where a point is drawn. A point in space goes through the view.
    fn point(&self, e: &Expr, locals: &Locals) -> Result<[Expr; 2], Error> {
        Ok(self.placed(e, locals)?.0)
    }

    /// Where a point is drawn, and its `z` as written if it's a point in space.
    fn placed(&self, e: &Expr, locals: &Locals) -> Result<([Expr; 2], Option<Expr>), Error> {
        match self.lower(e, locals, 0)? {
            Val::Point(x, y) => Ok(([x, y], None)),
            Val::Scalar(x) => Ok(([x, num(0.0)], None)),
            Val::Point3(x, y, z) => Ok((projected(&x, &y, &z, self.turn), Some(z))),
            other => Err(Error::new(format!(
                "expected a point, found {}",
                other.kind()
            ))),
        }
    }

    fn arc(&self, var: &str, point: &Expr, range: &[Expr; 2]) -> Result<Arc, Error> {
        let mut locals = Locals::new();
        locals.insert(var.to_string(), Val::Scalar(Expr::sym(var)));
        let (point, depth) = self.placed(point, &locals)?;
        Ok(Arc {
            var: var.to_string(),
            point,
            depth,
            range: [
                self.scalar(&range[0], &Locals::new())?,
                self.scalar(&range[1], &Locals::new())?,
            ],
        })
    }

    /// Binds a name's fields as scalars, so each is computed once per frame.
    fn bind(&mut self, scene: &mut Scene, name: &str, val: Val) {
        let mut push = |field: Option<&str>, expr: Expr, scalars: &mut HashSet<String>| {
            let id = match field {
                Some(f) => format!("{name}.{f}"),
                None => name.to_string(),
            };
            scalars.insert(id.clone());
            scene.bindings.push(Binding { id, expr });
        };
        let shape = match val {
            Val::Scalar(e) => {
                push(None, e, &mut self.scalars);
                None
            }
            Val::Point(x, y) => {
                push(Some("x"), x, &mut self.scalars);
                push(Some("y"), y, &mut self.scalars);
                Some(Shape::Point)
            }
            Val::Point3(x, y, z) => {
                push(Some("x"), x, &mut self.scalars);
                push(Some("y"), y, &mut self.scalars);
                push(Some("z"), z, &mut self.scalars);
                Some(Shape::Point3)
            }
            Val::Cycle { a, bx, by, c } => {
                let (x, y, r) = (
                    cycle_center(&a, &bx),
                    cycle_center(&a, &by),
                    cycle_radius(&a),
                );
                push(Some("a"), a, &mut self.scalars);
                push(Some("bx"), bx, &mut self.scalars);
                push(Some("by"), by, &mut self.scalars);
                push(Some("c"), c, &mut self.scalars);
                // Only a circle has a center and a radius: a line doesn't.
                push(Some("x"), x, &mut self.scalars);
                push(Some("y"), y, &mut self.scalars);
                push(Some("r"), r, &mut self.scalars);
                Some(Shape::Cycle)
            }
            Val::Circle { x, y, r } => {
                push(Some("x"), x, &mut self.scalars);
                push(Some("y"), y, &mut self.scalars);
                push(Some("r"), r, &mut self.scalars);
                Some(Shape::Circle)
            }
            Val::Line { a, b, ray } => {
                let [ax, ay] = a;
                let [bx, by] = b;
                push(Some("ax"), ax, &mut self.scalars);
                push(Some("ay"), ay, &mut self.scalars);
                push(Some("bx"), bx, &mut self.scalars);
                push(Some("by"), by, &mut self.scalars);
                Some(if ray { Shape::Ray } else { Shape::Line })
            }
        };
        if let Some(shape) = shape {
            self.shapes.insert(name.to_string(), shape);
        }
    }
}

/// The moves, which are the beats with a name or a length, and the pauses between them, as the
/// document tells them.
#[derive(Default)]
struct Story {
    steps: Vec<Step>,
    moves: Vec<crate::parse::Move>,
    /// Each block's beat, and the marks it made.
    blocks: Vec<(usize, std::ops::Range<usize>)>,
    /// The block being read: its beat, and where its marks start.
    open: Option<(usize, usize)>,
    /// What each beat with no length is about, by its index, with the line it's on.
    step_focus: Vec<(usize, Vec<crate::parse::Focus>, usize)>,
    caption: String,
}

enum Step {
    /// A beat, and its length if it wrote one.
    Move(Option<f64>),
    Pause(f64),
}

/// What a beat with no length takes in a figure with no `duration` statement, in seconds.
const BEAT_LENGTH: f64 = 1.0;

impl Story {
    /// How long the beats and pauses read so far take, added up in the order they run, in a
    /// figure with no `duration` statement, where a beat with no length takes a second.
    fn length(&self) -> f64 {
        self.steps.iter().fold(0.0, |now, step| match step {
            Step::Move(length) => now + length.unwrap_or(BEAT_LENGTH),
            Step::Pause(length) => now + length,
        })
    }

    /// What a beat with no length takes: a second, or under a stated `duration` an even share of
    /// what the written lengths and pauses leave of it.
    fn open_length(&self, stated: Option<f64>) -> Result<f64, Error> {
        let Some(duration) = stated else {
            return Ok(BEAT_LENGTH);
        };
        let open = (self.steps.iter())
            .filter(|step| matches!(step, Step::Move(None)))
            .count();
        let written = self.steps.iter().fold(0.0, |now, step| match step {
            Step::Move(length) => now + length.unwrap_or(0.0),
            Step::Pause(length) => now + length,
        });
        let left = duration - written;
        // What's written already runs past the `duration`: that's the overrun's to say, below.
        if left < -1e-9 {
            return Ok(0.0);
        }
        if open > 0 && left <= 1e-9 {
            let beats = if open == 1 {
                "the beat".to_string()
            } else {
                format!("the {open} beats")
            };
            return Err(Error::new(format!(
                "the beats with lengths and the pauses take {written} seconds, which leaves nothing of the `duration` of {duration} for {beats} with no length"
            )));
        }
        Ok(if open == 0 { 0.0 } else { left / open as f64 })
    }
}

/// The last beat or pause of a figure whose length is what they add up to: one whose beats are
/// moves, with no `duration` statement. `duration` is known once that one is read.
fn adds_up_at(items: &[Item]) -> Option<usize> {
    let stated = items
        .iter()
        .any(|item| matches!(item, Item::Duration { .. }));
    let moves = items.iter().any(|item| matches!(item, Item::Move(_)));
    (moves && !stated)
        .then(|| {
            items
                .iter()
                .rposition(|item| matches!(item, Item::Move(_) | Item::Pause { .. }))
        })
        .flatten()
}

fn declare_beat(scene: &mut Scene, lowerer: &mut Lowerer) {
    scene.params.push(Param {
        id: BEAT_PARAM.to_string(),
        range: [0.0, 0.0],
        limits: [None, None],
        step: None,
        bound: false,
        choice: None,
        caption: None,
    });
    scene.bindings.push(Binding {
        id: BEAT_PARAM.to_string(),
        expr: num(0.0),
    });
    lowerer.scalars.insert(BEAT_PARAM.to_string());
}

/// How far through its move beat `k` is, from 0 to 1. `beat` is whole while a figure holds,
/// so a pause changes nothing, and between two whole numbers while it moves.
fn progress(k: usize) -> Expr {
    Expr::app(
        "Clamp",
        vec![
            sub(Expr::sym(BEAT_PARAM), num(k as f64)),
            num(0.0),
            num(1.0),
        ],
    )
}

/// Times the beats from their lengths, and works out from them when each mark is there and how
/// much it's in focus. Everything is in terms of `beat`, so a reader stepping through and a
/// video playing it see the same thing.
fn finish_story(scene: &mut Scene, story: &Story) -> Result<(), Error> {
    let count = story.moves.len();
    if let Some(param) = scene.params.iter_mut().find(|p| p.id == BEAT_PARAM) {
        param.range = [0.0, count as f64];
    }
    // A `duration` here is one the document stated: with none, this is where it's worked out.
    let open = story.open_length(scene.duration).map_err(|e| {
        let first = story.moves.iter().find(|m| m.length.is_none());
        at_line(first.map_or(0, |m| m.line))(e)
    })?;
    let mut now = 0.0;
    let mut windows = vec![Expr::sym("time")];
    for step in &story.steps {
        match step {
            Step::Pause(length) => now += length,
            Step::Move(length) => {
                let length = length.unwrap_or(open);
                windows.push(num(now));
                now += length;
                windows.push(num(now));
                scene.beat_lengths.push(length);
            }
        }
    }
    if let Some(binding) = scene.bindings.iter_mut().find(|b| b.id == BEAT_PARAM) {
        binding.expr = Expr::app("Timeline", windows);
    }
    match scene.duration {
        // A clock that runs on plays the beats once and holds the last.
        None if scene.endless => {}
        // The same sum `duration` read as, added in the same order.
        None => scene.duration = Some(story.length()),
        Some(d) if d + 1e-9 < now => {
            return Err(Error::new(format!(
                "the beats and pauses take {now} seconds, more than the `duration` of {d}"
            )));
        }
        Some(_) => {}
    }

    let marks = &scene.marks;
    let find = |word: &str, clause: &str, line: usize| -> Result<Vec<usize>, Error> {
        let found: Vec<usize> = match word.strip_prefix('.') {
            Some(tag) => (0..marks.len())
                .filter(|&i| marks[i].tags.iter().any(|t| t == tag))
                .collect(),
            None => (0..marks.len()).filter(|&i| marks[i].id == word).collect(),
        };
        if found.is_empty() {
            let what = match word.strip_prefix('.') {
                Some(tag) => format!("no mark is tagged `{tag}`"),
                None => format!("no mark is named `{word}`"),
            };
            return Err(Error::at(line, 1, format!("`{clause} {word}`: {what}")));
        }
        Ok(found)
    };

    // When each mark arrives and leaves, in beat order.
    let mut events: Vec<Vec<(usize, bool, usize)>> = vec![Vec::new(); marks.len()];
    for (k, range) in &story.blocks {
        for i in range.clone() {
            events[i].push((*k, true, story.moves[*k].line));
        }
    }
    for (k, written) in story.moves.iter().enumerate() {
        for word in &written.show {
            for i in find(word, "show", written.line)? {
                events[i].push((k, true, written.line));
            }
        }
        for word in &written.drop {
            for i in find(word, "drop", written.line)? {
                events[i].push((k, false, written.line));
            }
        }
    }
    let mut lives = Vec::with_capacity(marks.len());
    for (i, mut list) in events.into_iter().enumerate() {
        if list.is_empty() {
            lives.push(None);
            continue;
        }
        list.sort_by_key(|e| e.0);
        // A mark that's ever shown isn't there until it is.
        let mut there = !list.iter().any(|e| e.1);
        let mut life = num(if there { 1.0 } else { 0.0 });
        let mut last = None;
        for (k, show, line) in list {
            let id = &marks[i].id;
            if last == Some(k) {
                return Err(Error::at(
                    line,
                    1,
                    format!("`{id}` arrives or leaves twice in one beat"),
                ));
            }
            if show == there {
                let doing = if show {
                    "shows `{id}`, which is already there"
                } else {
                    "drops `{id}`, which isn't there"
                };
                return Err(Error::at(
                    line,
                    1,
                    format!("this beat {}", doing.replace("{id}", id)),
                ));
            }
            life = if show {
                add(life, progress(k))
            } else {
                sub(life, progress(k))
            };
            there = show;
            last = Some(k);
        }
        lives.push(Some(life));
    }

    let named: Vec<(usize, &[crate::parse::Focus], usize)> = story
        .moves
        .iter()
        .enumerate()
        .map(|(k, written)| (k, written.focus.as_slice(), written.line))
        .collect();
    let focuses = focus_over(scene, &named, progress)?;

    for ((mark, life), focus) in scene.marks.iter_mut().zip(lives).zip(focuses) {
        mark.life = life;
        mark.focus = focus;
    }
    Ok(())
}

/// How much each mark is in focus, as the beats name what they're about. Focus holds until a beat
/// names another, and starts on everything. A beat's `focus` can follow a choice, so what it's about
/// can depend on which option a reader picked. `progress(k)` is how far the figure has come into
/// beat `k`.
fn focus_over(
    scene: &Scene,
    named: &[(usize, &[crate::parse::Focus], usize)],
    progress: impl Fn(usize) -> Expr,
) -> Result<Vec<Option<Expr>>, Error> {
    let marks = &scene.marks;
    let find = |word: &str, line: usize| -> Result<Vec<usize>, Error> {
        let found: Vec<usize> = match word.strip_prefix('.') {
            Some(tag) => (0..marks.len())
                .filter(|&i| marks[i].tags.iter().any(|t| t == tag))
                .collect(),
            None => (0..marks.len()).filter(|&i| marks[i].id == word).collect(),
        };
        if found.is_empty() {
            let what = match word.strip_prefix('.') {
                Some(tag) => format!("no mark is tagged `{tag}`"),
                None => format!("no mark is named `{word}`"),
            };
            return Err(Error::at(line, 1, format!("`focus {word}`: {what}")));
        }
        Ok(found)
    };
    // 1 while a choice is on an option, and 0 otherwise.
    let chosen = |choice: &str, option: &str, line: usize| -> Result<Expr, Error> {
        let Some(param) = scene
            .params
            .iter()
            .find(|p| p.choice.as_ref().is_some_and(|c| c.of == choice))
        else {
            return Err(Error::at(
                line,
                1,
                format!("`if {choice} = …`: `{choice}` isn't a choice"),
            ));
        };
        let options = &param.choice.as_ref().expect("found by its choice").options;
        let written = |s: &str| s.split_whitespace().collect::<String>();
        let Some(k) = options.iter().position(|o| written(o) == written(option)) else {
            return Err(Error::at(
                line,
                1,
                format!(
                    "`{choice}` has no option \"{option}\": its options are {}",
                    options.join(", ")
                ),
            ));
        };
        let off = Expr::app("Abs", vec![sub(Expr::sym(&param.id), num(k as f64))]);
        Ok(Expr::app(
            "IfNonnegative",
            vec![sub(num(0.5), off), num(1.0), num(0.0)],
        ))
    };
    let mut focuses: Vec<Option<Expr>> = vec![None; marks.len()];
    let mut was: Vec<Expr> = vec![num(1.0); marks.len()];
    for &(k, focus, line) in named {
        if focus.is_empty() {
            continue;
        }
        let mut now: Vec<Expr> = vec![num(0.0); marks.len()];
        for entry in focus {
            let weight = match &entry.when {
                Some((choice, option)) => chosen(choice, option, line)?,
                None => num(1.0),
            };
            for i in find(&entry.word, line)? {
                // Named twice, it's in focus if either says so.
                now[i] = match &now[i] {
                    Expr::Num(n) if *n == 0.0 => weight.clone(),
                    before => Expr::app("Max", vec![before.clone(), weight.clone()]),
                };
            }
        }
        for i in 0..marks.len() {
            if now[i] != was[i] {
                // Worked out here when both are numbers, as they are unless a choice is followed.
                let step = match (&now[i], &was[i]) {
                    (Expr::Num(a), Expr::Num(b)) => num(a - b),
                    (a, b) => sub(a.clone(), b.clone()),
                };
                let change = mul(step, progress(k));
                focuses[i] = Some(match focuses[i].take() {
                    Some(f) => add(f, change),
                    None => add(num(1.0), change),
                });
            }
        }
        was = now;
    }
    Ok(focuses)
}

impl Lowerer {
    /// An end of a param's range: a number, or an expression of params, declared anywhere, as the `q`
    /// of `0..q`. With it comes the furthest that end gets, the least for a start and the most
    /// for an end, found at the ends of the ranges of the params it reads.
    fn limit(&self, e: &Expr, end: bool, scene: &Scene) -> Result<(f64, Option<Expr>), Error> {
        let what = "a param's range";
        let ends = "a param's range is numbers, constants such as π or a constant `let`, and params, declared before or after it";
        let params = &scene.params;
        let mut signal = None;
        e.visit_syms(&mut |s| {
            if SIGNALS.contains(&s) {
                signal = Some(s.to_string());
            }
        });
        if let Some(s) = signal {
            return Err(Error::new(format!(
                "a range's end can't read `{s}`: {ends}, so it's the same each frame unless a param moves it"
            )));
        }
        // A constant `let` is its number, and any other is left to be refused below, with why.
        let mut unsettled = Vec::new();
        let limit = self.folded(scene, &self.number(e, what)?, &mut unsettled);
        let mut read: Vec<&Param> = Vec::new();
        let mut other = None;
        limit.visit_syms(&mut |s| match params.iter().find(|p| p.id == s) {
            Some(param) if !read.iter().any(|known| known.id == param.id) => read.push(param),
            Some(_) => {}
            None if constant_value(s).is_none() => other = Some(s.to_string()),
            None => {}
        });
        if let Some(name) = other {
            // A choice's value is a binding, read through the param that picks it.
            let index = format!("{name}.index");
            if params.iter().any(|p| p.id == index) {
                return Err(Error::new(format!(
                    "`{name}` is a choice, and a range's end can't read its value: {ends}, and the param that picks it is `{index}`"
                )));
            }
            let shown = name.split('.').next().unwrap_or(&name);
            return Err(Error::new(
                match unsettled.into_iter().find(|(n, _)| *n == name) {
                    Some((_, Unsettled::Moves(reason))) => {
                        format!("a range's end can't read `{shown}`, since {reason}: {ends}")
                    }
                    Some((_, Unsettled::Fails(err))) => {
                        format!("a range's end can't read `{shown}`: {}", err.message)
                    }
                    None => format!("a range's end can't read `{shown}`: {ends}"),
                },
            ));
        }
        if read.is_empty() {
            return Ok((self.value(scene, &limit, what, FINITE)?, None));
        }
        // Each corner of the ranges it reads, which finds the furthest of anything that only
        // rises or falls with each param.
        let mut furthest = if end {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
        for corner in 0..1u32 << read.len().min(16) {
            let mut env = Env::new(0.0);
            for (k, param) in read.iter().enumerate() {
                env.set(&param.id, param.range[(corner >> k.min(15) & 1) as usize]);
            }
            let value = eval::real(&limit, &env)
                .map_err(|err| Error::new(format!("{what} has to have a value: {err}")))?;
            furthest = if end {
                furthest.max(value)
            } else {
                furthest.min(value)
            };
        }
        if !furthest.is_finite() {
            return Err(Error::new(format!(
                "{what} must be a finite number at the ends of the ranges it reads, and there it's {furthest}"
            )));
        }
        Ok((furthest, Some(limit)))
    }

    /// `e` with each constant `let` it reads replaced by its number. Any other name stays, and why
    /// it isn't constant goes in `unsettled`.
    fn folded(&self, scene: &Scene, e: &Expr, unsettled: &mut Vec<(String, Unsettled)>) -> Expr {
        match e {
            Expr::Sym(s)
                if !scene.params.iter().any(|p| p.id == *s)
                    && scene.bindings.iter().any(|b| b.id == *s) =>
            {
                match self.settled(scene, e) {
                    Ok(value) => num(value),
                    Err(why) => {
                        unsettled.push((s.clone(), why));
                        e.clone()
                    }
                }
            }
            Expr::App(head, args) => Expr::App(
                head.clone(),
                args.iter()
                    .map(|a| self.folded(scene, a, unsettled))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// A value that holds for the whole figure, as `duration`, a beat's length or a viewport's
    /// bounds are: numbers, constants such as π, `duration`, and the `let`s and functions made only
    /// of those, written anywhere in the figure. Anything the clock or a reader can move would be
    /// frozen where it was at time 0, so that's an error, and it names what moves. It's a finite
    /// number, since a GPU can't be given anything else.
    fn constant(&self, scene: &Scene, e: &Expr, what: &str) -> Result<f64, Error> {
        self.constant_that(scene, e, what, FINITE)
    }

    /// `constant`, held to `need` as well.
    fn constant_that(&self, scene: &Scene, e: &Expr, what: &str, need: Need) -> Result<f64, Error> {
        let mut signal = None;
        e.visit_syms(&mut |s| {
            if SIGNALS.contains(&s) {
                signal = Some(s.to_string());
            }
        });
        if let Some(s) = signal {
            return Err(Error::new(format!(
                "{what} must be constant, and it uses `{s}`"
            )));
        }
        let low = self.number(e, what)?;
        self.value(scene, &low, what, need)
    }

    /// `e` lowered, as long as it's a number.
    fn number(&self, e: &Expr, what: &str) -> Result<Expr, Error> {
        match self.lower(e, &Locals::new(), 0)? {
            Val::Scalar(s) => Ok(s),
            other => Err(Error::new(format!(
                "{what} must be a number, and this is {}",
                other.kind()
            ))),
        }
    }

    /// The value of `low`, an expression already lowered, held to `need`.
    fn value(&self, scene: &Scene, low: &Expr, what: &str, need: Need) -> Result<f64, Error> {
        let value = self.settled(scene, low).map_err(|why| match why {
            Unsettled::Moves(reason) => {
                Error::new(format!("{what} must be constant, and {reason}"))
            }
            Unsettled::Fails(err) => {
                Error::new(format!("{what} can't be worked out: {}", err.message))
            }
        })?;
        let (holds, said) = need;
        if !holds(value) {
            return Err(Error::new(format!(
                "{what} must be {said}, and this is {value}"
            )));
        }
        Ok(value)
    }

    /// The value of `low`, an expression already lowered, or why it has none that holds.
    fn settled(&self, scene: &Scene, low: &Expr) -> Result<f64, Unsettled> {
        let mut env = Env::new(0.0);
        self.settle(scene, low, None, &mut env)?;
        eval::real(low, &env).map_err(Unsettled::Fails)
    }

    /// Works out each binding `e` reads into `env`, as long as nothing that moves is under it.
    /// `via` is the name the constant reads that led here, for the error.
    fn settle(
        &self,
        scene: &Scene,
        e: &Expr,
        via: Option<&str>,
        env: &mut Env,
    ) -> Result<(), Unsettled> {
        let mut names = Vec::new();
        e.visit_syms(&mut |s| names.push(s.to_string()));
        for name in names {
            // What moves, by its own name, as the constant read it, and as read through `via`.
            let moving = |own: &str, is: String, of: String| {
                Unsettled::Moves(match via {
                    Some(via) if via != own => format!("`{via}` depends on {of}"),
                    _ => is,
                })
            };
            if SIGNALS.contains(&name.as_str()) {
                return Err(moving(
                    &name,
                    format!("it uses `{name}`"),
                    format!("`{name}`"),
                ));
            }
            if constant_value(&name).is_some() || env.get(&name).is_some() {
                continue;
            }
            if let Some(param) = scene.params.iter().find(|p| p.id == name) {
                return Err(if let Some(choice) = &param.choice {
                    let of = &choice.of;
                    moving(
                        of,
                        format!("`{of}` is a choice, which a reader can change"),
                        format!("the choice `{of}`"),
                    )
                } else if name == BEAT_PARAM {
                    moving(
                        &name,
                        format!("`{name}` moves as the figure plays"),
                        format!("`{name}`, which moves as the figure plays"),
                    )
                } else if self.bound.contains(&name) {
                    moving(
                        &name,
                        format!("`{name}` is a param, which `bind` drives"),
                        format!("the param `{name}`, which `bind` drives"),
                    )
                } else {
                    moving(
                        &name,
                        format!("`{name}` is a param, which a reader can change"),
                        format!("the param `{name}`"),
                    )
                });
            }
            let Some(binding) = scene.bindings.iter().find(|b| b.id == name) else {
                return Err(Unsettled::Fails(Error::new(format!(
                    "no value for `{name}`"
                ))));
            };
            // A point's fields are bindings of their own, and the error names the point.
            let shown = name.split('.').next().unwrap_or(&name);
            if let Expr::App(head, _) = &binding.expr
                && head == "Solved"
            {
                return Err(moving(
                    shown,
                    format!("`{shown}` comes from a `solve`"),
                    format!("`{shown}`, which comes from a `solve`"),
                ));
            }
            self.settle(scene, &binding.expr, Some(via.unwrap_or(shown)), env)?;
            let value = eval::real(&binding.expr, env).map_err(Unsettled::Fails)?;
            env.set(&name, value);
        }
        Ok(())
    }
}

/// Why a value that has to hold for the whole figure doesn't.
enum Unsettled {
    /// Something under it moves, said as a clause: "`period` depends on the param `a`".
    Moves(String),
    /// Nothing under it moves, and it still has no value.
    Fails(Error),
}

/// What a constant has to be besides constant, and how an error says it.
type Need = (fn(f64) -> bool, &'static str);
/// A list's values, which are numbers that hold for the whole figure. `{0, 1, …, 6}` is the
/// first, the last and each a step between, where the second shows the step.
fn listed_values(
    over: &Listed,
    var: &str,
    constant: impl Fn(&Expr, &str) -> Result<f64, Error>,
) -> Result<Vec<f64>, Error> {
    let most = crate::parse::MAX_TERMS as f64;
    match over {
        Listed::Values(values) => values
            .iter()
            .map(|v| constant(v, &format!("a value `{var}` takes")))
            .collect(),
        Listed::Stepped {
            first,
            second,
            last,
        } => {
            let from = constant(first, &format!("where `{var}` starts"))?;
            let to = constant(last, &format!("where `{var}` ends"))?;
            let step = match second {
                Some(second) => constant(second, &format!("`{var}`'s second value"))? - from,
                None => 1.0,
            };
            if step == 0.0 {
                return Err(Error::new(format!(
                    "`{var}`'s first two values are both {from}, so the list has no step"
                )));
            }
            let steps = (to - from) / step;
            let whole = steps.round();
            if whole < 0.0 {
                return Err(Error::new(format!(
                    "`{var}` steps by {step} from {from}, which is away from {to}"
                )));
            }
            if whole >= most {
                return Err(Error::new(format!(
                    "a list has at most {most} values, and `{var}`'s asks for {}",
                    whole + 1.0
                )));
            }
            // Explicit where it could be quiet: a list that says it ends at a value has it.
            if (steps - whole).abs() > 1e-9 * (1.0 + steps.abs()) {
                let before = from + steps.floor() * step;
                return Err(Error::new(format!(
                    "`{var}` steps by {step} from {from}, which passes {to}: the value before it is {before}. End the list on one of its values"
                )));
            }
            // The last is the one written, not what the steps add up to.
            Ok((0..=whole as usize)
                .map(|k| {
                    if k as f64 == whole {
                        to
                    } else {
                        from + k as f64 * step
                    }
                })
                .collect())
        }
    }
}

const FINITE: Need = (f64::is_finite, "a finite number");
const POSITIVE: Need = (|v| v.is_finite() && v > 0.0, "a positive number");

/// A value that holds for the whole figure, from a sheet, which can't read the figure's names.
/// Evaluating it at time 0 would quietly freeze anything that reads a signal, so that's an
/// error instead.
pub fn constant(e: &Expr, what: &str) -> Result<f64, Error> {
    let mut signal = None;
    e.visit_syms(&mut |s| {
        if SIGNALS.contains(&s) {
            signal = Some(s.to_string());
        }
    });
    if let Some(s) = signal {
        return Err(Error::new(format!(
            "{what} must be constant, and it uses `{s}`"
        )));
    }
    eval::real(e, &Env::new(0.0))
        .map_err(|err| Error::new(format!("{what} must be constant: {err}")))
}

/// Attaches a line number to an error that lacks one.
fn at_line(line: usize) -> impl Fn(Error) -> Error {
    move |mut e| {
        if e.line == 0 {
            e.line = line;
            e.col = 1;
        }
        e
    }
}

fn is_partial(e: &Expr) -> bool {
    match e {
        Expr::App(head, args) => head == "Where" || head == "Exists" || args.iter().any(is_partial),
        _ => false,
    }
}

fn field_form(
    lowerer: &Lowerer,
    vars: &[String; 2],
    field: &Expr,
    exact: bool,
) -> Result<Form, Error> {
    let (field, grad) = lowered_field(lowerer, vars, field, exact, &Locals::new())?;
    Ok(Form::Field {
        vars: vars.clone(),
        field,
        grad,
        exact,
        curvature: None,
        line: None,
        branches: Vec::new(),
    })
}

/// The curve `lhs = rhs`: its field and gradient, and what it's traced as where the two sides
/// can't differ in sign, its branches. Its field is still the one the equation says. `around`
/// is what the equation can read besides its coordinates, as a collection's variables.
fn implicit(
    lowerer: &Lowerer,
    vars: &[String; 2],
    lhs: &Expr,
    rhs: &Expr,
    around: &Locals,
) -> Result<(Expr, [Expr; 2], Vec<Branch>), Error> {
    let whole = sub(lhs.clone(), rhs.clone());
    let (field, grad) = lowered_field(lowerer, vars, &whole, false, around)?;
    // A branch that isn't a number, as `p - q` isn't where `abs(p) = abs(q)` compares two
    // points' lengths, isn't one: the curve is traced as it's written.
    let found = branches(lhs, rhs)
        .into_iter()
        .map(|branch| lowered_field(lowerer, vars, &branch, false, around))
        .collect::<Result<Vec<_>, Error>>()
        .unwrap_or_default();
    let branches = found
        .into_iter()
        .map(|(field, grad)| Branch { field, grad })
        .collect();
    Ok((field, grad, branches))
}

/// What an expression that's never below 0 is the size of: `u` for `abs(u)`, and for `u` to an
/// even power, with the power.
fn magnitude(e: &Expr) -> Option<(&Expr, Option<f64>)> {
    match e {
        Expr::App(head, args) if head == "Abs" && args.len() == 1 => Some((&args[0], None)),
        Expr::App(head, args) if head == "Power" && args.len() == 2 => match &args[1] {
            Expr::Num(n) if *n >= 2.0 && n % 2.0 == 0.0 => Some((&args[0], Some(*n))),
            _ => None,
        },
        _ => None,
    }
}

/// The equations whose curves together are `lhs = rhs`'s, each as what's equal to 0, where
/// neither side can be below 0 and so their difference only touches 0 where it could cross:
/// `abs(u) = abs(v)` and `u² = v²` are `u = v` or `u = -v`, either against 0 is `u = 0`, and
/// against a number above 0 it's `u` equal to that size, or to less than 0 by it. Written as a
/// difference equal to 0, `u² - v² = 0`, it's the same. None for any other equation.
fn branches(lhs: &Expr, rhs: &Expr) -> Vec<Expr> {
    let difference = |e: &Expr| match e {
        Expr::App(head, args) if head == "Subtract" && args.len() == 2 => {
            Some((args[0].clone(), args[1].clone()))
        }
        _ => None,
    };
    let (lhs, rhs) = match (lhs, rhs) {
        (e, zero) | (zero, e) if is_num(zero, 0.0) && difference(e).is_some() => {
            difference(e).expect("just looked")
        }
        _ => (lhs.clone(), rhs.clone()),
    };
    let either = |u: &Expr, v: Expr| vec![sub(u.clone(), v.clone()), add(u.clone(), v)];
    match (magnitude(&lhs), magnitude(&rhs), &lhs, &rhs) {
        (Some((u, a)), Some((v, b)), ..) if a == b => either(u, v.clone()),
        (Some((u, power)), None, _, Expr::Num(n)) | (None, Some((u, power)), Expr::Num(n), _) => {
            match power {
                _ if *n == 0.0 => vec![u.clone()],
                _ if *n < 0.0 => Vec::new(),
                None => either(u, num(*n)),
                Some(power) => either(u, num(n.powf(1.0 / power))),
            }
        }
        _ => Vec::new(),
    }
}

/// A field as it's worked out where the curve is drawn, with its gradient. It reads its
/// coordinates, and what's `around` it.
fn lowered_field(
    lowerer: &Lowerer,
    vars: &[String; 2],
    field: &Expr,
    exact: bool,
    around: &Locals,
) -> Result<(Expr, [Expr; 2]), Error> {
    let mut locals = around.clone();
    let turn = lowerer.turn;
    if !exact && (turn.up_z || turn.yaw || turn.pitch) {
        // An implicit curve is in the plane z = 0, and a turned view draws that plane's point
        // (x, y) at M·(x, y), where M's columns are where it draws (1, 0, 0) and (0, 1, 0). The
        // curve is traced where it's drawn, so its field reads the plane's point under each
        // place on the page, M⁻¹·(X, Y), and its gradient is the page's. Seen edge on, M has no
        // inverse, the field has no value, and nothing is drawn.
        let (zero, one) = (num(0.0), num(1.0));
        let [ax, ay] = projected(&one, &zero, &zero, turn);
        let [bx, by] = projected(&zero, &one, &zero, turn);
        let det = sub(mul(ax.clone(), by.clone()), mul(bx.clone(), ay.clone()));
        let (px, py) = (Expr::sym(&vars[0]), Expr::sym(&vars[1]));
        let x = div(sub(mul(by, px.clone()), mul(bx, py.clone())), det.clone());
        let y = div(sub(mul(ax, py), mul(ay, px)), det);
        locals.insert(vars[0].clone(), Val::Scalar(x));
        locals.insert(vars[1].clone(), Val::Scalar(y));
    } else {
        for v in vars {
            locals.insert(v.clone(), Val::Scalar(Expr::sym(v)));
        }
    }
    let field = lowerer.scalar(field, &locals)?;
    // A field is evaluated per pixel, but whether a value exists is decided once per frame.
    if is_partial(&field) {
        return Err(Error::new(
            "a curve's field can't use `intersect`, `line`, `ray`, `exists` or `otherwise` directly. Name the value with `let` first",
        ));
    }
    // Bindings can't use coordinates, so they're constant here and the derivative
    // treats them as symbols, which keeps the gradient small.
    let grad = [derivative(&field, &vars[0])?, derivative(&field, &vars[1])?];
    Ok((field, grad))
}

/// A circle's exact distance field, in the coordinates `x` and `y`.
fn circle_form(name: &str) -> Result<Form, Error> {
    let vars = ["x".to_string(), "y".to_string()];
    let field = sub(
        sqrt(add(
            square(sub(Expr::sym("x"), Expr::sym(format!("{name}.x")))),
            square(sub(Expr::sym("y"), Expr::sym(format!("{name}.y")))),
        )),
        Expr::sym(format!("{name}.r")),
    );
    let grad = [derivative(&field, "x")?, derivative(&field, "y")?];
    let var = "t";
    let around = |center: &str, wave: &str| {
        add(
            Expr::sym(format!("{name}.{center}")),
            mul(
                Expr::sym(format!("{name}.r")),
                Expr::app(wave, vec![Expr::sym(var)]),
            ),
        )
    };
    Ok(Form::Field {
        vars,
        field,
        grad,
        exact: true,
        curvature: Some(div(num(1.0), Expr::sym(format!("{name}.r")))),
        line: Some(Arc {
            var: var.to_string(),
            point: [around("x", "Cos"), around("y", "Sin")],
            range: [num(0.0), mul(num(2.0), Expr::sym("Pi"))],
            depth: None,
        }),
        branches: Vec::new(),
    })
}

/// An oriented circle's exact signed distance, which a line needs no special case for, since
/// nothing here divides by `a`. Its gradient is a unit vector.
fn cycle_form(name: &str) -> Form {
    let f = |field: &str| Expr::sym(format!("{name}.{field}"));
    let (x, y) = (Expr::sym("x"), Expr::sym("y"));
    let (a, bx, by, c) = (f("a"), f("bx"), f("by"), f("c"));
    let value = add(
        sub(
            mul(a.clone(), add(square(x.clone()), square(y.clone()))),
            mul(
                num(2.0),
                add(mul(bx.clone(), x.clone()), mul(by.clone(), y.clone())),
            ),
        ),
        c,
    );
    let inner = add(num(1.0), mul(a.clone(), value.clone()));
    let field = div(
        value,
        add(
            num(1.0),
            sqrt(Expr::app("Max", vec![inner.clone(), num(0.0)])),
        ),
    );
    // Its center has no direction, and this keeps that from dividing by 0.
    let root = sqrt(Expr::app("Max", vec![inner, num(1e-12)]));
    let grad = [
        div(sub(mul(a.clone(), x), bx), root.clone()),
        div(sub(mul(a.clone(), y), by), root),
    ];
    let var = "t";
    let around = |center: &str, wave: &str| {
        add(
            f(center),
            mul(f("r"), Expr::app(wave, vec![Expr::sym(var)])),
        )
    };
    Form::Field {
        vars: ["x".to_string(), "y".to_string()],
        field,
        grad,
        exact: true,
        curvature: Some(a),
        line: Some(Arc {
            var: var.to_string(),
            point: [around("x", "Cos"), around("y", "Sin")],
            range: [num(0.0), mul(num(2.0), Expr::sym("Pi"))],
            depth: None,
        }),
        branches: Vec::new(),
    }
}

/// Whether a head is one Pencil defines, as opposed to a name a figure wrote.
fn is_built_in(head: &str) -> bool {
    crate::parse::FUNCTIONS.iter().any(|(_, h)| *h == head)
        || matches!(
            head,
            "Add"
                | "Subtract"
                | "Multiply"
                | "Divide"
                | "Power"
                | "Negate"
                | "Tuple"
                | "Pixels"
                | "Ems"
        )
}

/// Below this curvature, an oriented circle has no center or radius of its own.
const STRAIGHT: f64 = 1e-12;
fn cycle_center(a: &Expr, b: &Expr) -> Expr {
    Expr::app(
        "Where",
        vec![
            sub(square(a.clone()), num(STRAIGHT * STRAIGHT)),
            div(b.clone(), a.clone()),
        ],
    )
}
fn cycle_radius(a: &Expr) -> Expr {
    Expr::app(
        "Where",
        vec![
            sub(square(a.clone()), num(STRAIGHT * STRAIGHT)),
            div(num(1.0), Expr::app("Abs", vec![a.clone()])),
        ],
    )
}

/// A line as a long segment through its points, or a ray from its first.
fn line_form(a: [Expr; 2], b: [Expr; 2], ray: bool) -> Form {
    let d = minus(&b, &a);
    let len = length2(&d);
    let unit = [div(d[0].clone(), len.clone()), div(d[1].clone(), len)];
    let far = plus_scaled(&a, &unit, &num(LINE_REACH));
    let start = if ray {
        a
    } else {
        plus_scaled(&a, &unit, &num(-LINE_REACH))
    };
    Form::Polyline {
        points: vec![start, far],
        closed: false,
    }
}

/// One view of a document, as its own scene.
pub struct PanelScene {
    pub id: String,
    pub title: Option<String>,
    pub formula: Option<String>,
    pub scene: Scene,
}

/// A name, with a prefix if a group declared it.
fn rename_name(name: &str, names: &HashMap<String, String>) -> String {
    names.get(name).cloned().unwrap_or_else(|| name.to_string())
}

/// An expression, with the names a group declared given its prefix. `p.x` follows `p`.
fn rename(e: &Expr, names: &HashMap<String, String>) -> Expr {
    match e {
        Expr::Num(_) => e.clone(),
        Expr::Sym(s) => match s.split_once('.') {
            Some((base, field)) if names.contains_key(base) => {
                Expr::sym(format!("{}.{field}", names[base]))
            }
            _ => Expr::sym(rename_name(s, names)),
        },
        Expr::App(head, args) => Expr::App(
            rename_name(head, names),
            args.iter().map(|a| rename(a, names)).collect(),
        ),
    }
}

/// `use g(…) as up`: what the group declares becomes `up_name`, and each mark is tagged with
/// its plain name and `up`, so a style can reach all the copies of something, or one set.
fn prefixed(items: &[Item], prefix: &str, out: &mut Vec<Item>, line: usize) -> Result<(), Error> {
    let mut names = HashMap::new();
    for item in items {
        let declared: Vec<&String> = match item {
            Item::Let { name, .. }
            | Item::Fn { name, .. }
            | Item::Curve { name, .. }
            | Item::Segment { name, .. }
            | Item::Arrow { name, .. }
            | Item::Label { name, .. }
            | Item::ArcSegment { name, .. }
            | Item::Sequence { name, .. }
            | Item::Many { name, .. } => vec![name],
            Item::Solve { unknowns, .. } => unknowns.iter().collect(),
            _ => Vec::new(),
        };
        for name in declared {
            names.insert(name.clone(), format!("{prefix}_{name}"));
        }
    }
    renamed_items(items, &names, Some(prefix), out, line)
}

/// What a label's `{…}` read, after these names change: a name it was already reading by another
/// name follows that one, and any other it wrote follows these.
fn rescoped(scope: &[(String, String)], names: &HashMap<String, String>) -> Scope {
    let mut out: Vec<(String, String)> = scope
        .iter()
        .map(|(written, now)| (written.clone(), rename_name(now, names)))
        .collect();
    let mut more: Vec<(String, String)> = names
        .iter()
        .filter(|(written, _)| !scope.iter().any(|(w, _)| w == *written))
        .map(|(written, now)| (written.clone(), now.clone()))
        .collect();
    more.sort();
    out.extend(more);
    out
}

/// Statements, with these names changed throughout.
fn renamed_items(
    items: &[Item],
    names: &HashMap<String, String>,
    prefix: Option<&str>,
    out: &mut Vec<Item>,
    line: usize,
) -> Result<(), Error> {
    let without = |vars: &[&String]| {
        let mut local = names.clone();
        for var in vars {
            local.remove(*var);
        }
        local
    };
    for item in items {
        let renamed = |name: &String| rename_name(name, names);
        let (next, mark) = match item.clone() {
            Item::Dots { names: dots, line } => (
                Item::Dots {
                    names: dots.iter().map(renamed).collect(),
                    line,
                },
                None,
            ),
            Item::Let {
                name,
                expr,
                text,
                line,
            } => (
                Item::Let {
                    name: renamed(&name),
                    expr: rename(&expr, names),
                    text,
                    line,
                },
                None,
            ),
            Item::Fn {
                name,
                params,
                body,
                line,
            } => {
                let local = without(&params.iter().collect::<Vec<_>>());
                (
                    Item::Fn {
                        name: renamed(&name),
                        params,
                        body: rename(&body, &local),
                        line,
                    },
                    None,
                )
            }
            Item::Curve { name, form, line } => {
                let form = match form {
                    CurveSyntax::Parametric { var, point, range } => {
                        let local = without(&[&var]);
                        CurveSyntax::Parametric {
                            point: rename(&point, &local),
                            range: [rename(&range[0], names), rename(&range[1], names)],
                            var,
                        }
                    }
                    CurveSyntax::Value(e) => CurveSyntax::Value(rename(&e, names)),
                    _ => {
                        return Err(Error::at(
                            line,
                            1,
                            "a group that takes arguments, or `use … as`, can hold parametric curves and constructions for now",
                        ));
                    }
                };
                let tag = name.clone();
                (
                    Item::Curve {
                        name: renamed(&name),
                        form,
                        line,
                    },
                    Some(tag),
                )
            }
            Item::Segment {
                name,
                points,
                closed,
                line,
            } => {
                let tag = name.clone();
                (
                    Item::Segment {
                        name: renamed(&name),
                        points: points.iter().map(|p| rename(p, names)).collect(),
                        closed,
                        line,
                    },
                    Some(tag),
                )
            }
            Item::Arrow {
                name,
                from,
                to,
                line,
            } => {
                let tag = name.clone();
                (
                    Item::Arrow {
                        name: renamed(&name),
                        from: rename(&from, names),
                        to: rename(&to, names),
                        line,
                    },
                    Some(tag),
                )
            }
            Item::Label {
                name,
                text,
                at,
                offset,
                away,
                mapped,
                scope,
                line,
            } => {
                let tag = name.clone();
                (
                    Item::Label {
                        name: renamed(&name),
                        text,
                        at: at.as_ref().map(|at| rename(at, names)),
                        offset: offset.as_ref().map(|o| rename(o, names)),
                        away: away.as_ref().map(|d| rename(d, names)),
                        mapped: mapped.map(|m| Mapped {
                            at: rename(&m.at, names),
                            maps: m.maps.iter().map(|map| rename_name(map, names)).collect(),
                        }),
                        scope: rescoped(&scope, names),
                        line,
                    },
                    Some(tag),
                )
            }
            Item::Many {
                name,
                kind,
                value,
                param,
                equals,
                vars,
                lets,
                line,
            } => {
                let mut bound: Vec<&String> = vars.iter().map(|(v, _)| v).collect();
                bound.extend(lets.iter().map(|(v, _)| v));
                let local = without(&bound);
                // A curve's parameter is only its own, in its point.
                let param = param.map(|(var, range)| {
                    (var, [rename(&range[0], &local), rename(&range[1], &local)])
                });
                // And an equation's coordinates, on both its sides.
                let mut own = bound.clone();
                own.extend(param.iter().map(|(var, _)| var));
                own.extend(equals.iter().flat_map(|(coordinates, _)| coordinates));
                let value = rename(&value, &without(&own));
                let equals = equals
                    .as_ref()
                    .map(|(coordinates, rhs)| (coordinates.clone(), rename(rhs, &without(&own))));
                let tag = name.clone();
                (
                    Item::Many {
                        name: renamed(&name),
                        kind,
                        value,
                        param,
                        equals,
                        vars: vars
                            .iter()
                            .map(|(v, over)| (v.clone(), over.map(|e| rename(e, &local))))
                            .collect(),
                        lets: lets
                            .iter()
                            .map(|(v, e)| (v.clone(), rename(e, &local)))
                            .collect(),
                        line,
                    },
                    Some(tag),
                )
            }
            Item::Text {
                name,
                text,
                scope,
                line,
            } => (
                Item::Text {
                    name: renamed(&name),
                    text,
                    scope: rescoped(&scope, names),
                    line,
                },
                None,
            ),
            Item::DotAt { name, at, line } => {
                let tag = name.clone();
                (
                    // A dot has its point's name, so its own name can't be renamed through `at`.
                    Item::DotAt {
                        name: match prefix {
                            Some(prefix) => format!("{prefix}_{name}"),
                            None => renamed(&name),
                        },
                        at: rename(&at, names),
                        line,
                    },
                    Some(tag),
                )
            }
            Item::ArcSegment {
                name,
                var,
                point,
                line,
            } => {
                let tag = name.clone();
                let local = without(&[&var]);
                (
                    Item::ArcSegment {
                        name: renamed(&name),
                        point: rename(&point, &local),
                        var,
                        line,
                    },
                    Some(tag),
                )
            }
            tags @ Item::Tag(_) => (tags, None),
            Item::Sequence {
                name,
                first,
                last,
                line,
            } => (
                Item::Sequence {
                    name: renamed(&name),
                    first,
                    last,
                    line,
                },
                None,
            ),
            _ => {
                return Err(Error::at(
                    line,
                    1,
                    "a group that takes arguments, or `use … as`, can hold lets, functions, curves, dots, segments, arrows, labels and collections for now",
                ));
            }
        };
        out.push(next);
        if let (Some(tag), Some(prefix)) = (mark, prefix) {
            out.push(Item::Tag(vec![tag, prefix.to_string()]));
        }
    }
    Ok(())
}

/// A variable of ours, which the `#` keeps from ever meeting a name someone wrote.
const SEGMENT_VAR: &str = "segment#t";
/// `pushed#(map, at, direction)`: where a direction at a point goes through a map.
const PUSHED: &str = "pushed#";
const STEP: &str = "step#";

/// What a group declares, drawn through a function. Everything is written in the group's own
/// coordinates, and only marks move: its `let`s stay as they were written. This is what a
/// thing being the same thing in every panel comes down to: one declaration, through a map.
fn through(items: Vec<Item>, map: &str) -> Result<Vec<Item>, Error> {
    let image = |e: Expr| Expr::app(map, vec![e]);
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Let { .. }
            | Item::Fn { .. }
            | Item::Solve { .. }
            | Item::Sequence { .. }
            | Item::Tag(_)
            | Item::Text { .. } => out.push(item),
            Item::Curve {
                name,
                form: CurveSyntax::Parametric { var, point, range },
                line,
            } => out.push(Item::Curve {
                name,
                form: CurveSyntax::Parametric {
                    var,
                    point: image(point),
                    range,
                },
                line,
            }),
            Item::Curve { name, line, .. } => {
                return Err(Error::at(
                    line,
                    1,
                    format!(
                        "`{name}` can't go through `{map}`: the image of a construction isn't one, so write it as a parametric curve"
                    ),
                ));
            }
            Item::Segment {
                name,
                points,
                closed,
                line,
            } => {
                let [a, b] = points.as_slice() else {
                    return Err(Error::at(
                        line,
                        1,
                        format!("`{name}` can't go through `{map}`: only two points can, for now"),
                    ));
                };
                if closed {
                    return Err(Error::at(
                        line,
                        1,
                        format!("`{name}` can't go through `{map}` closed, for now"),
                    ));
                }
                out.push(Item::ArcSegment {
                    name,
                    var: SEGMENT_VAR.to_string(),
                    point: image(add(
                        a.clone(),
                        mul(Expr::sym(SEGMENT_VAR), sub(b.clone(), a.clone())),
                    )),
                    line,
                });
            }
            Item::ArcSegment {
                name,
                var,
                point,
                line,
            } => out.push(Item::ArcSegment {
                name,
                var,
                point: image(point),
                line,
            }),
            Item::Dots { names, line } => {
                for name in names {
                    let at = image(Expr::sym(&name));
                    out.push(Item::DotAt { name, at, line });
                }
            }
            Item::DotAt { name, at, line } => out.push(Item::DotAt {
                name,
                at: image(at),
                line,
            }),
            Item::Label {
                name,
                text,
                at,
                offset,
                away,
                mapped,
                scope,
                line,
            } => out.push(Item::Label {
                name,
                text,
                away: away.and_then(|d| {
                    at.as_ref()
                        .map(|at| Expr::app(PUSHED, vec![Expr::sym(map), at.clone(), d]))
                }),
                // Where the group wrote it, so a label on its own point can say where it's drawn.
                mapped: match (mapped, &at) {
                    (Some(mut mapped), _) => {
                        mapped.maps.push(map.to_string());
                        Some(mapped)
                    }
                    (None, Some(at)) => Some(Mapped {
                        at: at.clone(),
                        maps: vec![map.to_string()],
                    }),
                    (None, None) => None,
                },
                at: at.map(&image),
                offset,
                scope,
                line,
            }),
            Item::Many {
                name,
                kind: kind @ (ManyKind::Dots | ManyKind::Curves),
                value,
                param,
                equals: None,
                vars,
                lets,
                line,
            } => out.push(Item::Many {
                name,
                kind,
                value: image(value),
                param,
                equals: None,
                vars,
                lets,
                line,
            }),
            Item::Many {
                name,
                equals: Some(_),
                line,
                ..
            } => {
                return Err(Error::at(
                    line,
                    1,
                    format!(
                        "`{name}` can't go through `{map}`: a map takes a curve's points one by one, which a parametric curve has and an implicit one doesn't"
                    ),
                ));
            }
            Item::Many {
                name,
                kind: ManyKind::Circles,
                line,
                ..
            } => {
                return Err(Error::at(
                    line,
                    1,
                    format!(
                        "`{name}` can't go through `{map}`: the image of a circle isn't a circle, so map its center"
                    ),
                ));
            }
            _ => {
                return Err(Error::new(format!(
                    "a group drawn through `{map}` can hold lets, functions, parametric curves, segments, dots, labels, and `dots` and `curves` collections for now"
                )));
            }
        }
    }
    Ok(out)
}

/// A readout is said beside the whole figure, so it's written among the figure's own statements,
/// and not in a group, which can be drawn more than once, or in a panel.
fn no_readouts(items: &[Item], within: &str) -> Result<(), Error> {
    for item in items {
        if let Item::Label {
            name,
            at: None,
            line,
            ..
        } = item
        {
            return Err(Error::at(
                *line,
                1,
                format!(
                    "`{name}` has no `at`, so it's a readout, said beside the whole figure: write it outside any {within}, or give it a place with `at`"
                ),
            ));
        }
    }
    Ok(())
}

/// Replaces each `use` with its group's statements, and passes a group's parameters by
/// defining them first.
fn expanded(items: &[Item], doc: &Document, out: &mut Vec<Item>) -> Result<(), Error> {
    for item in items {
        match item {
            Item::Panel { .. } | Item::Group { .. } => {}
            // `files::load` reads these in. One that's left came by a way that has no files.
            Item::UseFile { path, line, col } => {
                return Err(Error::at(*line, *col, format!("no file `{path}`")));
            }
            Item::Use {
                name,
                args,
                through: map,
                alias,
                line,
            } => {
                let Some((params, inner)) = doc.items.iter().find_map(|i| match i {
                    Item::Group {
                        name: n,
                        params,
                        items,
                    } if n == name => Some((params, items)),
                    _ => None,
                }) else {
                    return Err(Error::at(*line, 1, format!("no group named `{name}`")));
                };
                if params.len() != args.len() {
                    return Err(Error::at(
                        *line,
                        1,
                        format!(
                            "`{name}` takes {} arguments, found {}",
                            params.len(),
                            args.len()
                        ),
                    ));
                }
                // A group's parameters are its own, so two groups can both have a `k`. The
                // `#` keeps these from ever meeting a name someone wrote.
                let mut body = Vec::new();
                let mut scoped = HashMap::new();
                for (param, arg) in params.iter().zip(args) {
                    let own = format!("{param}#{}", out.len());
                    scoped.insert(param.clone(), own.clone());
                    body.push(Item::Let {
                        name: own,
                        expr: arg.clone(),
                        text: String::new(),
                        line: *line,
                    });
                }
                no_readouts(inner, "group")?;
                let mut statements = Vec::new();
                expanded(inner, doc, &mut statements)?;
                if scoped.is_empty() {
                    body.append(&mut statements);
                } else {
                    renamed_items(&statements, &scoped, None, &mut body, *line)?;
                }
                if let Some(map) = map {
                    body = through(body, map)?;
                }
                match alias {
                    Some(prefix) => prefixed(&body, prefix, out, *line)?,
                    None => out.append(&mut body),
                }
            }
            other => out.push(other.clone()),
        }
    }
    Ok(())
}

/// Every name an expression refers to, including the functions it calls, and before a `.` for
/// a point's part, so `root.x` is `root`.
fn refers(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Num(_) => {}
        Expr::Sym(s) => out.push(s.split('.').next().unwrap_or(s).to_string()),
        Expr::App(head, args) => {
            out.push(head.clone());
            args.iter().for_each(|a| refers(a, out));
        }
    }
}

/// The names in a label's `{expr}`s.
fn refers_in_text(text: &str, scope: &[(String, String)], out: &mut Vec<String>) {
    let scope = scoped(scope);
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((inner, tail)) = after.split_once('}') else {
            return;
        };
        if let Ok(e) = crate::parse::parse_expression(inner) {
            refers(&rename(&e, &scope), out);
        }
        rest = tail;
    }
}

/// A label's scope, to rename what its `{…}` read by.
fn scoped(scope: &[(String, String)]) -> HashMap<String, String> {
    scope.iter().cloned().collect()
}

/// The name a collection's sign has: 1 for its first branch, where `±` is + and `∓` is −, and
/// −1 for its second. A style reads it as it reads the collection's variables.
pub const SIGN: &str = "self.sign";

/// Whether an expression says `±` or `∓`.
fn says_sign(e: &Expr) -> bool {
    match e {
        Expr::App(head, args) => {
            head == PLUS_MINUS || head == MINUS_PLUS || args.iter().any(says_sign)
        }
        _ => false,
    }
}

/// An expression with its signs written as `self.sign`: `a ± b` is `a + self.sign·b`, and
/// `a ∓ b` is `a - self.sign·b`.
fn unsigned(e: &Expr) -> Expr {
    let Expr::App(head, args) = e else {
        return e.clone();
    };
    let args: Vec<Expr> = args.iter().map(unsigned).collect();
    let signed = |x: Expr| Expr::app("Multiply", vec![Expr::sym(SIGN), x]);
    match (head.as_str(), args.as_slice()) {
        (PLUS_MINUS, [x]) => signed(x.clone()),
        (MINUS_PLUS, [x]) => Expr::app("Negate", vec![signed(x.clone())]),
        (PLUS_MINUS, [a, b]) => Expr::app("Add", vec![a.clone(), signed(b.clone())]),
        (MINUS_PLUS, [a, b]) => Expr::app("Subtract", vec![a.clone(), signed(b.clone())]),
        _ => Expr::App(head.clone(), args),
    }
}

/// A collection's variable over a list of values: a whole-number variable, `{var}.index`, counts
/// through them, and `var` is the value it's at, picked as a choice param picks its option.
/// Numbers go with points as points on the real axis. Returns the value picked, written out.
fn listed(
    var: &str,
    mut values: Vec<Val>,
    vars: &mut Vec<(String, [Expr; 2])>,
    named: &mut Vec<(String, Expr)>,
    locals: &mut Locals,
) -> Result<Val, Error> {
    if values.iter().any(|v| matches!(v, Val::Point(..))) {
        for v in &mut values {
            if let Val::Scalar(x) = v {
                *v = Val::Point(x.clone(), num(0.0));
            }
        }
    }
    if let Some(other) = values.iter().find(|v| !v.same_kind(&values[0])) {
        return Err(Error::new(format!(
            "`{var}` counts over {} and {}, and a list's values have to be of one kind",
            values[0].kind(),
            other.kind()
        )));
    }
    if !matches!(values[0], Val::Scalar(_) | Val::Point(..)) {
        return Err(Error::new(format!(
            "`{var}` counts over {}, and a list holds numbers or points",
            values[0].kind()
        )));
    }
    let index = format!("{var}.index");
    vars.push((index.clone(), [num(0.0), num((values.len() - 1) as f64)]));
    let which = Expr::sym(&index);
    let mut fields = values[0].fields();
    for (k, value) in values.iter().enumerate().skip(1) {
        // From value k on, it's that one.
        let reached = sub(which.clone(), num(k as f64 - 0.5));
        fields = fields
            .into_iter()
            .zip(value.fields())
            .map(|(before, here)| Expr::app("IfNonnegative", vec![reached.clone(), here, before]))
            .collect();
    }
    let picked = values[0].with_fields(fields);
    match &picked {
        Val::Scalar(e) => {
            named.push((var.to_string(), e.clone()));
            locals.insert(var.to_string(), Val::Scalar(Expr::sym(var)));
        }
        Val::Point(x, y) => {
            let (fx, fy) = (format!("{var}.x"), format!("{var}.y"));
            named.push((fx.clone(), x.clone()));
            named.push((fy.clone(), y.clone()));
            locals.insert(var.to_string(), Val::Point(Expr::sym(fx), Expr::sym(fy)));
        }
        _ => unreachable!("a list holds numbers or points"),
    }
    Ok(picked)
}

/// What a statement needs defined first: every name it refers to, less the ones it binds
/// itself, such as a function's parameters. It can name more than it needs, as a loop's own
/// variable, which only ever moves a definition earlier.
fn needs(item: &Item) -> Vec<String> {
    let mut out = Vec::new();
    let all = |es: &mut dyn Iterator<Item = &Expr>, out: &mut Vec<String>| {
        es.for_each(|e| refers(e, out));
    };
    let mut own: Vec<&str> = Vec::new();
    match item {
        Item::Let { expr, .. } | Item::Bind { expr, .. } => refers(expr, &mut out),
        // Its terms, so whatever reads one by an index comes after all of them.
        Item::Sequence {
            name, first, last, ..
        } => out.extend((*first..=*last).map(|i| format!("{name}_{i}"))),
        Item::Fn { params, body, .. } => {
            refers(body, &mut out);
            own.extend(params.iter().map(String::as_str));
        }
        Item::Param {
            default,
            range,
            step,
            ..
        } => all(
            &mut [default].into_iter().chain(range).chain(step),
            &mut out,
        ),
        Item::Choice { options, .. } => all(&mut options.iter().map(|(e, _)| e), &mut out),
        Item::Duration { expr: e, .. } | Item::Pause { expr: e, .. } => refers(e, &mut out),
        Item::Poster { values, .. } => all(&mut values.iter().map(|(_, e)| e), &mut out),
        Item::Direction { .. } => {}
        Item::Curve { form, .. } => match form {
            CurveSyntax::Implicit { lhs, rhs, .. } => all(&mut [lhs, rhs].into_iter(), &mut out),
            CurveSyntax::Sdf { field, .. } => refers(field, &mut out),
            CurveSyntax::Parametric { point, range, .. } => {
                all(&mut [point].into_iter().chain(range), &mut out)
            }
            CurveSyntax::Value(e) => refers(e, &mut out),
        },
        Item::Segment { points, .. } => all(&mut points.iter(), &mut out),
        Item::RightAngle { points, size, .. } => all(&mut points.iter().chain([size]), &mut out),
        Item::Region { parts, .. } => {
            for part in parts {
                match part {
                    PartSyntax::Point(e) => refers(e, &mut out),
                    PartSyntax::Arc { point, range, .. } => {
                        all(&mut [point].into_iter().chain(range), &mut out)
                    }
                    PartSyntax::Each { point, over, .. } => {
                        all(&mut [point].into_iter().chain(over.exprs()), &mut out)
                    }
                }
            }
        }
        Item::Dots { names, .. } => out.extend(names.iter().cloned()),
        Item::Label {
            name,
            text,
            at,
            offset,
            away,
            scope,
            ..
        } => {
            all(&mut at.iter().chain(offset).chain(away), &mut out);
            if let Some(text) = text {
                refers_in_text(text, scope, &mut out);
            }
            // A label named after a value with no text shows it.
            if text.is_none() {
                out.push(name.clone());
            }
        }
        Item::Text { text, scope, .. } => refers_in_text(text, scope, &mut out),
        Item::DotAt { at, .. } => refers(at, &mut out),
        Item::ArcSegment { point, .. } => refers(point, &mut out),
        Item::Solve {
            unknowns,
            start,
            equations,
            ..
        } => {
            all(
                &mut start
                    .iter()
                    .chain(equations.iter().flat_map(|(a, b)| [a, b])),
                &mut out,
            );
            own.extend(unknowns.iter().map(String::as_str));
        }
        Item::Many {
            value,
            param,
            equals,
            vars,
            lets,
            ..
        } => {
            all(
                &mut [value]
                    .into_iter()
                    .chain(equals.iter().map(|(_, rhs)| rhs))
                    .chain(param.iter().flat_map(|(_, r)| r))
                    .chain(vars.iter().flat_map(|(_, over)| over.exprs()))
                    .chain(lets.iter().map(|(_, e)| e)),
                &mut out,
            );
        }
        Item::Place { at, offset, .. } => all(&mut [at].into_iter().chain(offset), &mut out),
        // The beats its states are `on` are looked up once every beat is read, so it needs none
        // of them early.
        Item::Expression { by, .. } => by.iter().for_each(|by| refers(by, &mut out)),
        Item::Arrow { from, to, .. } => all(&mut [from, to].into_iter(), &mut out),
        Item::Move(m) => {
            m.length.iter().for_each(|length| refers(length, &mut out));
            out.extend(
                m.focus
                    .iter()
                    .filter_map(|f| f.when.as_ref().map(|(c, _)| c.clone())),
            );
        }
        Item::Beat { focus, .. } => {
            out.extend(
                focus
                    .iter()
                    .filter_map(|f| f.when.as_ref().map(|(c, _)| c.clone())),
            );
        }
        Item::Handle { sets, .. } | Item::Action { sets, .. } => {
            for set in sets {
                out.push(set.param.clone());
                refers(&set.inverse, &mut out);
            }
        }
        // What a view fits is found at the end, so it needs nothing defined early.
        Item::Viewport {
            x,
            y,
            pad,
            yaw,
            pitch,
            ..
        } => {
            all(
                &mut x
                    .iter()
                    .flatten()
                    .chain(y.iter().flatten())
                    .chain(pad)
                    .chain(yaw)
                    .chain(pitch),
                &mut out,
            );
        }
        Item::Style(rule) => all(&mut rule.decls.iter().map(|(_, e)| e), &mut out),
        Item::Outline { .. }
        | Item::Tag(_)
        | Item::EndBeat
        | Item::Panel { .. }
        | Item::Group { .. }
        | Item::Use { .. }
        | Item::UseFile { .. } => {}
    }
    if let Item::Bind { name, .. } = item {
        out.push(name.clone());
    }
    out.retain(|n| !own.contains(&n.as_str()));
    out
}

/// Whether an expression, as written, reads this step: by itself, or as an index, `x_j`.
fn reads_step(e: &Expr, step: &str) -> bool {
    let mut found = false;
    e.visit_syms(&mut |s| {
        let name = s.split('.').next().unwrap_or(s);
        found |= name == step
            || name
                .rsplit_once('_')
                .is_some_and(|(_, index)| index == step);
    });
    found
}

/// The names a value definition gives: `let`, `fn`, `param`, a choice, `solve`.
fn defines(item: &Item) -> Vec<&str> {
    match item {
        Item::Let { name, .. }
        | Item::Fn { name, .. }
        | Item::Param { name, .. }
        | Item::Choice { name, .. } => vec![name.as_str()],
        Item::Solve { unknowns, .. } => unknowns.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

/// The statements in the order they compile in: as written, except that a value or function
/// used before it's written is defined just before its first use. So a figure can say what it
/// draws first and how the values are worked out after. What's drawn keeps its order, which is
/// what's on top, and so does the timeline.
///
/// A beat's name is how far through it the story is, and a value can read that before the beat
/// is written too, as a part of a figure does when a later part moves what it drew. Beats and
/// pauses can't pass each other, so a beat that's needed early brings along every beat and pause
/// before it. One with a block holds marks, which stay where they are, so it can't come early.
fn in_order(items: Vec<Item>) -> Result<Vec<Item>, Error> {
    let mut definer: HashMap<String, usize> = HashMap::new();
    // For each beat or pause, the one before it.
    let mut earlier: Vec<Option<usize>> = vec![None; items.len()];
    let mut last = None;
    for (i, item) in items.iter().enumerate() {
        for name in defines(item) {
            definer.entry(name.to_string()).or_insert(i);
        }
        if let Item::Move(crate::parse::Move {
            name: Some(name), ..
        }) = item
        {
            definer.entry(name.clone()).or_insert(i);
        }
        if matches!(
            item,
            Item::Move(_) | Item::Pause { .. } | Item::Beat { .. } | Item::EndBeat
        ) {
            earlier[i] = last;
            last = Some(i);
        }
    }
    // `duration` reads the statement, unless the figure takes the name for something of its own.
    if let Some(i) = items
        .iter()
        .position(|item| matches!(item, Item::Duration { .. }))
    {
        definer.entry(DURATION.to_string()).or_insert(i);
    }
    // With no statement it's what the beats and pauses add up to, known after the last of them.
    let mut added = None;
    if let Some(i) = adds_up_at(&items)
        && !definer.contains_key(DURATION)
    {
        definer.insert(DURATION.to_string(), i);
        added = Some(i);
    }
    // A term read by an index, `v_k` or `v_{k+1}`, needs its sequence, which needs every term.
    let sequences: Vec<(usize, &str)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Sequence { name, .. } => Some((i, name.as_str())),
            _ => None,
        })
        .collect();
    if !sequences.is_empty() {
        for item in &items {
            for need in needs(item) {
                // A term by its number is its own `let`, or there's none.
                let stem = match need.rsplit_once('_') {
                    Some((_, index)) if index.parse::<i64>().is_ok() => continue,
                    Some((stem, _)) => stem,
                    None => need.as_str(),
                };
                if let Some((i, _)) = sequences.iter().find(|(_, name)| *name == stem) {
                    definer.entry(need).or_insert(*i);
                }
            }
        }
    }
    if definer.is_empty() {
        return Ok(items);
    }
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Waiting,
        Visiting,
        Done,
    }
    struct Order<'a> {
        items: &'a [Item],
        definer: &'a HashMap<String, usize>,
        earlier: &'a [Option<usize>],
        state: Vec<State>,
        order: Vec<usize>,
        /// The last beat or pause, when `duration` is what they add up to.
        added: Option<usize>,
        /// The statements being put in order, outermost first, and whether each was reached
        /// by reading that `duration`.
        visiting: Vec<(usize, bool)>,
    }
    impl Order<'_> {
        /// Puts statement `i` next, after what it needs. `early` says something written before
        /// it needs it, and `adding` that it was reached by reading a `duration` the beats and
        /// pauses add up to.
        fn visit(&mut self, i: usize, early: bool, adding: bool) -> Result<(), Error> {
            let item = &self.items[i];
            // The statement that read such a `duration` on the way here, if one did.
            let read_it = |visiting: &[(usize, bool)], from: usize| {
                let at = visiting[from..].iter().position(|(_, adding)| *adding)?;
                Some(visiting[(from + at).saturating_sub(1)].0)
            };
            match self.state[i] {
                State::Done => return Ok(()),
                State::Visiting => {
                    // A beat's length or a pause that the sum it reads would have to hold.
                    let from = self.visiting.iter().position(|(j, _)| *j == i);
                    let mut round = self.visiting[from.unwrap_or(0)..].to_vec();
                    round.push((i, adding));
                    if let Some(reader) = read_it(&round, 1) {
                        return Err(Error::at(
                            reader_line(&self.items[reader]),
                            1,
                            DURATION_FROM_ITSELF,
                        ));
                    }
                    let name = match item {
                        Item::Move(crate::parse::Move {
                            name: Some(name), ..
                        }) => name.as_str(),
                        Item::Duration { .. } => DURATION,
                        _ => defines(item).first().copied().unwrap_or_default(),
                    };
                    return Err(Error::new(format!(
                        "`{name}` is defined in terms of itself"
                    )));
                }
                State::Waiting => {}
            }
            let holds_marks = matches!(
                item,
                Item::Move(crate::parse::Move { block: true, .. })
                    | Item::Beat { .. }
                    | Item::EndBeat
            );
            if early && holds_marks {
                let mut round = self.visiting.clone();
                round.push((i, adding));
                return Err(match read_it(&round, 1) {
                    Some(reader) => Error::at(
                        reader_line(&self.items[reader]),
                        1,
                        "this reads `duration`, which with no `duration` statement is what the beats and pauses add up to, and a beat with a block that's written after this can't come early. Say the figure's `duration`, or read it after its beats",
                    ),
                    None => Error::new(
                        "this reads a beat that's written after it, and a beat with a block, or one after it, can't come early",
                    ),
                });
            }
            self.state[i] = State::Visiting;
            self.visiting.push((i, adding));
            let wanted: Vec<(usize, bool)> = needs(item)
                .into_iter()
                .filter_map(|name| {
                    let j = self.definer.get(&name).copied()?;
                    Some((j, name == DURATION && self.added == Some(j)))
                })
                .filter(|(j, _)| *j != i)
                .collect();
            let before = self.earlier[i].map(|j| (j, false));
            for (j, adding) in before.into_iter().chain(wanted) {
                self.visit(j, true, adding).map_err(|e| match e.line {
                    0 => Error {
                        line: line_of(item),
                        col: 1,
                        ..e
                    },
                    _ => e,
                })?;
            }
            self.visiting.pop();
            self.state[i] = State::Done;
            self.order.push(i);
            Ok(())
        }
    }
    let mut order = Order {
        items: &items,
        definer: &definer,
        earlier: &earlier,
        state: vec![State::Waiting; items.len()],
        order: Vec::with_capacity(items.len()),
        added,
        visiting: Vec::new(),
    };
    for (i, item) in items.iter().enumerate() {
        // Whatever went wrong on the way, it's this statement that needed it.
        order
            .visit(i, false, false)
            .map_err(at_line(reader_line(item)))?;
    }
    let order = order.order;
    let mut slots: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .map(|i| slots[i].take().unwrap())
        .collect())
}

fn line_of(item: &Item) -> usize {
    match item {
        Item::Let { line, .. }
        | Item::Fn { line, .. }
        | Item::Param { line, .. }
        | Item::Choice { line, .. }
        | Item::Solve { line, .. }
        | Item::Sequence { line, .. }
        | Item::Duration { line, .. }
        | Item::Direction { line, .. }
        | Item::Bind { line, .. }
        | Item::Poster { line, .. }
        | Item::Curve { line, .. }
        | Item::Segment { line, .. }
        | Item::RightAngle { line, .. }
        | Item::Region { line, .. }
        | Item::Dots { line, .. }
        | Item::Label { line, .. }
        | Item::Text { line, .. }
        | Item::DotAt { line, .. }
        | Item::ArcSegment { line, .. }
        | Item::Many { line, .. }
        | Item::Outline { line, .. }
        | Item::Place { line, .. }
        | Item::Expression { line, .. }
        | Item::Arrow { line, .. }
        | Item::Handle { line, .. }
        | Item::Action { line, .. }
        | Item::Viewport { line, .. } => *line,
        Item::Style(rule) => rule.line,
        // A beat or a pause on the way to another leaves the line to what read it: see
        // `reader_line` for one that's the reader itself.
        _ => 0,
    }
}

/// Where a statement that can read `duration` is written, a beat or a pause included.
fn reader_line(item: &Item) -> usize {
    match item {
        Item::Move(written) => written.line,
        Item::Pause { line, .. } => *line,
        _ => line_of(item),
    }
}

/// The names that hold values: what `let`, `param`, a choice and `solve` define. A label can
/// share one, as that value's label.
fn value_names(items: &[Item]) -> HashSet<&str> {
    let mut names = HashSet::new();
    for item in items {
        match item {
            Item::Let { name, .. } | Item::Param { name, .. } | Item::Choice { name, .. } => {
                names.insert(name.as_str());
            }
            Item::Solve { unknowns, .. } => names.extend(unknowns.iter().map(String::as_str)),
            _ => {}
        }
    }
    names
}

/// Gives each label its text in this panel. A label named after a value needs none: it shows
/// the value, as `label root at P` does. Any other with none is a thing this space has no name
/// for, so it isn't drawn, and the tags written after it go with it.
fn with_texts(items: &[Item]) -> Result<Vec<Item>, Error> {
    let values = value_names(items);
    let texts: HashMap<&str, (&str, &Scope, usize)> = items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                name,
                text,
                scope,
                line,
            } => Some((name.as_str(), (text.as_str(), scope, *line))),
            _ => None,
        })
        .collect();
    for (name, (_, _, line)) in &texts {
        let found = items
            .iter()
            .any(|item| matches!(item, Item::Label { name: n, .. } if n == name));
        if !found {
            return Err(Error::at(*line, 1, format!("no label named `{name}`")));
        }
    }
    let mut out = Vec::with_capacity(items.len());
    let mut dropping = false;
    for item in items {
        match item {
            Item::Text { .. } => continue,
            Item::Tag(_) if dropping => continue,
            Item::Label {
                name,
                text,
                at,
                offset,
                away,
                mapped,
                scope,
                line,
            } => {
                // A panel's text reads names where it was written, as the label's own does.
                let (text, scope) = match texts.get(name.as_str()) {
                    Some((text, scope, _)) => (Some(text.to_string()), (*scope).clone()),
                    None => (text.clone(), scope.clone()),
                };
                // A value's label has something to show without any text.
                dropping = text.is_none() && !values.contains(name.as_str());
                if !dropping {
                    out.push(Item::Label {
                        name: name.clone(),
                        text,
                        at: at.clone(),
                        offset: offset.clone(),
                        away: away.clone(),
                        mapped: mapped.clone(),
                        scope,
                        line: *line,
                    });
                }
                continue;
            }
            _ => {}
        }
        dropping = false;
        out.push(item.clone());
    }
    Ok(out)
}

/// A document with no panels: one scene.
pub fn compile(doc: &Document) -> Result<Scene, Error> {
    if doc.items.iter().any(|i| matches!(i, Item::Panel { .. })) {
        return Err(Error::new("this document has panels, so it's many scenes"));
    }
    let mut items = Vec::new();
    expanded(&doc.items, doc, &mut items)?;
    // With no panels to give it words, a label without text would quietly draw nothing. A
    // `text` for a label that doesn't exist is the clearer mistake, so it's reported first.
    with_texts(&items)?;
    let values = value_names(&items);
    for item in &items {
        if let Item::Label {
            name,
            text: None,
            at,
            line,
            ..
        } = item
            && !values.contains(name.as_str())
            && !items
                .iter()
                .any(|i| matches!(i, Item::Text { name: n, .. } if n == name))
        {
            let place = if at.is_some() { " at …" } else { "" };
            return Err(Error::at(
                *line,
                1,
                format!(
                    "label `{name}` has no text and isn't a value's: write `label {name} = \"…\"{place}`"
                ),
            ));
        }
    }
    compile_flat(doc.name.clone(), &items)
}

/// A document with panels: a scene for each, from what's shared and what's its own.
/// Each has its own shader and its own view, and all of them see the same bindings.
pub fn compile_panels(doc: &Document) -> Result<Vec<PanelScene>, Error> {
    let mut scenes = Vec::new();
    for item in &doc.items {
        let Item::Panel {
            name,
            title,
            formula,
            items,
        } = item
        else {
            continue;
        };
        no_readouts(items, "panel")?;
        let mut flat = Vec::new();
        expanded(&doc.items, doc, &mut flat)?;
        expanded(items, doc, &mut flat)?;
        let mut scene = compile_flat(doc.name.clone(), &flat)?;
        for mark in &mut scene.marks {
            mark.tags.push(name.clone());
        }
        scenes.push(PanelScene {
            id: name.clone(),
            title: title.clone(),
            formula: formula.clone(),
            scene,
        });
    }
    fill_outlines(scenes.iter_mut().map(|p| (&p.id, &mut p.scene)))?;
    Ok(scenes)
}

/// That nothing the view is worked out from reads the view that's shown: what it fits, how it's
/// turned, and a param's range. The view is found first, from those, and what's laid out from
/// it after, so one of them reading it would be reading itself.
fn view_reads_nothing_seen(scene: &Scene) -> Result<(), Error> {
    // What reads the view, straight or through other values, by way of which of its names.
    let mut seen: HashMap<&str, &str> = SEEN.iter().map(|name| (*name, *name)).collect();
    for binding in &scene.bindings {
        let mut via = None;
        binding.expr.visit_syms(&mut |name| {
            via = via.or(seen.get(name).copied());
        });
        if let Some(via) = via {
            seen.insert(&binding.id, via);
        }
    }
    let reads = |exprs: &[&Expr]| {
        let mut via = None;
        for e in exprs {
            e.visit_syms(&mut |name| via = via.or(seen.get(name).copied()));
        }
        via.map(|name| match name {
            VIEW_CENTER_X | VIEW_CENTER_Y => VIEW_CENTER,
            name => name,
        })
    };
    let why = "the view is worked out from it, so it can't be laid out from the view that's shown";
    fn arc(arc: &crate::ir::Arc) -> Vec<&Expr> {
        let parts = arc.point.iter().chain(&arc.range);
        parts.chain(&arc.depth).collect()
    }
    let view = &scene.viewport;
    let mut fitted: Vec<&Expr> = view.fit.iter().flatten().collect();
    fitted.extend(view.at.iter().map(|(_, by)| by));
    fitted.extend(view.fit_curves.iter().flat_map(arc));
    for family in &view.fit_families {
        fitted.extend(family.vars.iter().flat_map(|(_, range)| range));
        fitted.extend(family.lets.iter().map(|(_, e)| e));
        fitted.extend(arc(&family.arc));
    }
    if let Some(name) = reads(&fitted) {
        return Err(Error::new(format!(
            "what a viewport's `fit` names reads `{name}`: {why}"
        )));
    }
    for (id, what) in [(VIEW_YAW, "yaw"), (VIEW_PITCH, "pitch")] {
        if let Some(name) = seen.get(id) {
            let name = reads(&[&Expr::sym(*name)]).unwrap_or(name);
            return Err(Error::new(format!(
                "a viewport's `{what}` reads `{name}`: {why}"
            )));
        }
    }
    for param in &scene.params {
        let limits: Vec<&Expr> = param.limits.iter().flatten().collect();
        let id = Expr::sym(&param.id);
        if let Some(name) = reads(&limits).or(reads(&[&id])) {
            return Err(Error::new(format!(
                "the param `{}` reads `{name}`, and a param is the figure's, whatever view it's shown in",
                param.id
            )));
        }
    }
    Ok(())
}

/// Puts bindings in the order they have to be worked out in. What's written in order stays in
/// order, so this only moves what has to move. A name has to be written before it's read, but a
/// `bind` runs where it's needed, not where its `param` is, so `bind b = grown` can read a
/// `let grown` written after `param b`.
fn in_dependency_order(scene: &mut Scene) -> Result<(), Error> {
    let known: HashSet<String> = scene.bindings.iter().map(|b| b.id.clone()).collect();
    let needs: Vec<Vec<String>> = scene
        .bindings
        .iter()
        .map(|binding| {
            let mut found = Vec::new();
            binding.expr.visit_syms(&mut |name| {
                if known.contains(name) && name != binding.id {
                    found.push(name.to_string());
                }
            });
            if let Expr::App(head, args) = &binding.expr
                && head == "Solved"
                && let Some(Expr::Num(system)) = args.first()
            {
                for name in &scene.systems[*system as usize].depends {
                    if known.contains(name) {
                        found.push(name.clone());
                    }
                }
            }
            found
        })
        .collect();
    let mut done: HashSet<String> = HashSet::with_capacity(known.len());
    let mut order = Vec::with_capacity(needs.len());
    let mut waiting: Vec<usize> = (0..needs.len()).collect();
    while !waiting.is_empty() {
        let before = waiting.len();
        waiting.retain(|&i| {
            let ready = needs[i].iter().all(|name| done.contains(name));
            if ready {
                done.insert(scene.bindings[i].id.clone());
                order.push(i);
            }
            !ready
        });
        if waiting.len() == before {
            let names: Vec<&str> = waiting
                .iter()
                .map(|&i| scene.bindings[i].id.as_str())
                .collect();
            return Err(Error::new(format!(
                "these are defined in terms of each other: {}",
                names.join(", ")
            )));
        }
    }
    let mut old: Vec<Option<Binding>> = std::mem::take(&mut scene.bindings)
        .into_iter()
        .map(Some)
        .collect();
    scene.bindings = order
        .into_iter()
        .map(|i| old[i].take().expect("each once"))
        .collect();
    Ok(())
}

/// An outline shows another panel's view, so it can only be filled in once they all exist,
/// and again once a style has settled what each shows.
pub fn fill_outlines<'a>(
    panels: impl Iterator<Item = (&'a String, &'a mut Scene)>,
) -> Result<(), Error> {
    let mut panels: Vec<_> = panels.collect();
    let views: Vec<(String, Viewport)> = panels
        .iter()
        .map(|(id, scene)| ((*id).clone(), scene.viewport.clone()))
        .collect();
    for (_, scene) in &mut panels {
        for mark in &mut scene.marks {
            if let Form::Outline {
                panel: target,
                view,
            } = &mut mark.form
            {
                let Some((_, found)) = views.iter().find(|(id, _)| id == target) else {
                    return Err(Error::new(format!("no panel named `{target}` to outline")));
                };
                *view = Some(Box::new(found.clone()));
            }
        }
    }
    Ok(())
}

/// A figure says its `duration` once, and once it does, the name is its length: nothing else in
/// the figure can take it, so `duration` never means two things in one figure.
fn one_duration(items: &[Item]) -> Result<(), Error> {
    // Items are in the order the figure reads, with a used file's where its `use` is, so which
    // comes later is by position and not by line, which counts files in the order they're read.
    let mut stated: Option<(usize, usize)> = None;
    for (at, item) in items.iter().enumerate() {
        if let Item::Duration { line, .. } = item {
            if let Some((_, first)) = stated {
                return Err(Error::at(
                    *line,
                    1,
                    format!("`duration` is already set, on {}", Error::line_text(first)),
                )
                .also(first));
            }
            stated = Some((at, *line));
        }
    }
    let Some((statement_at, statement)) = stated else {
        return Ok(());
    };
    for (at, item) in items.iter().enumerate() {
        let line = match item {
            Item::Move(crate::parse::Move {
                name: Some(name),
                line,
                ..
            }) if name == DURATION => *line,
            _ if defines(item).contains(&DURATION) => line_of(item),
            _ => continue,
        };
        return Err(if at > statement_at {
            Error::at(
                line,
                1,
                format!(
                    "`duration` is this figure's length, set by its `duration` statement on {}; give this another name",
                    Error::line_text(statement)
                ),
            )
            .also(statement)
        } else {
            Error::at(
                statement,
                1,
                format!(
                    "`duration` is defined on {}, and it's this figure's length, set by this statement; give that another name",
                    Error::line_text(line)
                ),
            )
            .also(line)
        });
    }
    Ok(())
}

/// What drives an expression whose states each say `on` a beat: how many of those beats are done,
/// and how far the one that's moving has come. That's the sum of their progress, since a beat's
/// name is 0 before it, 1 after, and they run one at a time. A beat no state names leaves the sum
/// alone, so the expression holds through it.
///
/// States are checked in the order they're written, and an error is at the state it's about.
fn on_beats(
    name: &str,
    states: &[crate::parse::State],
    story: &Story,
    scene: &Scene,
) -> Result<Expr, Error> {
    let beats: Vec<&str> = story
        .moves
        .iter()
        .filter_map(|m| m.name.as_deref())
        .collect();
    let mut by = None;
    // The state before this one: its beat, and which beat of the timeline that is.
    let mut before: Option<(&str, usize)> = None;
    let mut named: Vec<(&str, usize)> = Vec::new();
    for state in states {
        let beat = state.on.as_deref().expect("a state with no `by` says `on`");
        let fail = |message: String| Error::at(state.line, 1, message);
        let Some(k) = story
            .moves
            .iter()
            .position(|m| m.name.as_deref() == Some(beat))
        else {
            let reaches = format!("`{name}` reaches a state on `{beat}`");
            return Err(fail(if scene.bindings.iter().any(|b| b.id == beat) {
                format!(
                    "{reaches}, which is a value and not a beat. A state is reached on a beat's name, which a beat has where it's written: `beat {beat}`, or `beat {beat} for 0.5` to say how long it takes"
                )
            } else if beats.is_empty() && !scene.beats.is_empty() {
                format!(
                    "{reaches}, and this figure's beats have no names: each is a step, written `beat \"caption\" {{ … }}`. A beat with a name is written `beat {beat}`, and takes a second or the length it says, and `expression {name} by beat` takes a state for each step"
                )
            } else {
                match crate::suggest::suggestion(beat, beats.iter().copied()) {
                    Some(hint) => {
                        format!("{reaches}, and no beat is named that: did you mean {hint}?")
                    }
                    None => format!(
                        "{reaches}, and no beat is named that. A beat is named where it's written: `beat {beat}`, or `beat {beat} for 0.5` to say how long it takes"
                    ),
                }
            }));
        };
        if let Some((_, line)) = named.iter().find(|(other, _)| *other == beat) {
            return Err(fail(format!(
                "`{beat}` brings `{name}` to a state twice, here and on {}. A beat is one move, so it ends in one state",
                Error::line_text(*line)
            ))
            .also(*line));
        }
        if let Some((earlier, at)) = before
            && k < at
        {
            return Err(fail(format!(
                "`{beat}` comes before `{earlier}` in the timeline, but follows it in `{name}`. Its states are written in the order their beats run"
            )));
        }
        named.push((beat, state.line));
        before = Some((beat, k));
        by = Some(match by {
            Some(sum) => add(sum, Expr::sym(beat)),
            None => Expr::sym(beat),
        });
    }
    Ok(by.unwrap_or_else(|| num(0.0)))
}

fn compile_flat(name: Option<String>, items: &[Item]) -> Result<Scene, Error> {
    let items = with_texts(items)?;
    one_duration(&items)?;
    let items = &in_order(items)?;
    let value_names = value_names(items);
    // How each `let` was written, for a label that shows its expression.
    let written_as: HashMap<&str, &str> = items
        .iter()
        .filter_map(|item| match item {
            Item::Let { name, text, .. } => Some((name.as_str(), text.as_str())),
            _ => None,
        })
        .collect();
    // Labels that share a value's name, which only one label may do.
    let mut value_labels: HashSet<&str> = HashSet::new();
    let mut lowerer = Lowerer {
        turn: Turn::of(items),
        bound: items
            .iter()
            .filter_map(|item| match item {
                Item::Bind { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect(),
        ..Lowerer::default()
    };
    let mut scene = Scene {
        name,
        params: Vec::new(),
        bindings: Vec::new(),
        marks: Vec::new(),
        viewport: Viewport::default(),
        duration: None,
        endless: false,
        direction: Default::default(),
        beats: Vec::new(),
        beat_lengths: Vec::new(),
        handles: Vec::new(),
        actions: Vec::new(),
        spots: Vec::new(),
        expressions: Vec::new(),
        systems: Vec::new(),
        poster: None,
    };
    // A poster's values, and its line, checked against the params once they're all known.
    let mut poster_line = 0;
    let none = Locals::new();
    let mut ids: HashSet<String> = HashSet::new();
    let mut claim = |name: &str, line: usize| -> Result<(), Error> {
        if name == CONTROL {
            return Err(Error::at(line, 1, reserved_control()));
        }
        if SIGNALS.contains(&name)
            || CONSTANTS.contains(&name)
            || name == "ImaginaryUnit"
            || !ids.insert(name.to_string())
        {
            return Err(Error::at(line, 1, format!("`{name}` is already defined")));
        }
        Ok(())
    };
    let mut binds: Vec<(String, Expr, usize)> = Vec::new();
    let mut beat: Option<usize> = None;
    let mut beat_tags: Vec<String> = Vec::new();
    // Beats with lengths, in order with the pauses between them.
    let mut story = Story::default();
    // The marks the latest statement made, for a trailing `tag`.
    let mut last_marks = 0..0;
    // What's fitted resolves at the end, since a viewport comes before what it fits.
    let mut fitted: Vec<crate::parse::Fitted> = Vec::new();
    let mut fitted_at: Option<(String, Expr)> = None;
    let mut fit_line = 0;
    let mut directed: Option<usize> = None;
    // Where each handle and each param it sets are written, checked once every param is known.
    let mut handle_lines: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
    let mut action_lines: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();

    macro_rules! mark {
        ($id:expr, $form:expr, $kind:expr) => {{
            let mut tags = vec![$kind.to_string()];
            tags.extend(beat_tags.iter().cloned());
            scene.marks.push(Mark {
                id: $id,
                form: $form,
                tags,
                beat,
                life: None,
                focus: None,
            });
        }};
    }

    // Expressions whose states are `on` beats: which, its name, and its states as written.
    let mut on_beats_later: Vec<(usize, &str, &[crate::parse::State])> = Vec::new();
    // With no `duration` statement, the beats and pauses add up to it, and until the last of them
    // is read there's no sum to hand out.
    let adds_up_at = adds_up_at(items);
    if adds_up_at.is_some() {
        lowerer.duration = Length::Adding;
    }

    for (at, item) in items.iter().enumerate() {
        let marks_before = scene.marks.len();
        match item {
            Item::Sequence {
                name, first, last, ..
            } => {
                lowerer.sequences.insert(name.clone(), (*first, *last));
            }
            Item::Tag(tags) => {
                for mark in &mut scene.marks[last_marks.clone()] {
                    mark.tags.extend(tags.iter().cloned());
                }
                continue;
            }
            Item::Move(written) => {
                if !scene.beats.is_empty() && story.moves.is_empty() {
                    return Err(Error::at(
                        written.line,
                        1,
                        "a beat with a name or a length can't follow a `beat \"caption\" { … }` step: a figure's beats are all one kind or all the other. Give the steps names",
                    ));
                }
                if scene.beats.is_empty() {
                    claim(BEAT_PARAM, 0)?;
                    declare_beat(&mut scene, &mut lowerer);
                }
                let k = story.moves.len();
                let length = match &written.length {
                    Some(length) => Some(
                        lowerer
                            .constant(&scene, length, "a beat's length")
                            .map_err(at_line(written.line))?,
                    ),
                    None => None,
                };
                if length.is_some_and(|length| length < 0.0) {
                    return Err(Error::at(
                        written.line,
                        1,
                        "a beat can't take less than no time",
                    ));
                }
                if let Some(name) = &written.name {
                    claim(name, written.line)?;
                    lowerer.bind(&mut scene, name, Val::Scalar(progress(k)));
                }
                // A beat with no caption keeps the one before it, and `""` clears it.
                if let Some(caption) = &written.caption {
                    story.caption = caption.clone();
                }
                scene.beats.push(story.caption.clone());
                story.steps.push(Step::Move(length));
                story.moves.push(written.clone());
                if adds_up_at == Some(at) {
                    lowerer.duration = Length::Known(story.length());
                }
                if written.block {
                    beat = Some(k);
                    beat_tags = written.tags.clone();
                    story.open = Some((k, scene.marks.len()));
                } else if !written.tags.is_empty() {
                    return Err(Error::at(
                        written.line,
                        1,
                        "a beat's `tag` is for the marks in its block, and it has none",
                    ));
                }
                continue;
            }
            Item::Pause { expr: e, line } => {
                let length = lowerer
                    .constant(&scene, e, "a pause")
                    .map_err(at_line(*line))?;
                if length < 0.0 {
                    return Err(Error::at(*line, 1, "a pause can't take less than no time"));
                }
                story.steps.push(Step::Pause(length));
                if adds_up_at == Some(at) {
                    lowerer.duration = Length::Known(story.length());
                }
                continue;
            }
            Item::Beat {
                caption,
                tags,
                focus,
            } => {
                if !story.moves.is_empty() {
                    return Err(Error::new(
                        "a `beat \"caption\" { … }` step can't follow a beat with a name or a length: a figure's beats are all one kind or all the other. Give this one a name",
                    ));
                }
                if scene.beats.is_empty() {
                    claim(BEAT_PARAM, 0)?;
                    declare_beat(&mut scene, &mut lowerer);
                }
                beat = Some(scene.beats.len());
                if !focus.is_empty() {
                    story.step_focus.push((scene.beats.len(), focus.clone(), 0));
                }
                scene.beats.push(caption.clone());
                beat_tags = tags.clone();
                continue;
            }
            Item::EndBeat => {
                if let Some((k, start)) = story.open.take() {
                    story.blocks.push((k, start..scene.marks.len()));
                }
                beat = None;
                beat_tags.clear();
                continue;
            }
            Item::Fn {
                name,
                params,
                body,
                line,
            } => {
                if name.starts_with(crate::parse::NABLA) || name.ends_with(crate::parse::PRIME) {
                    let of = name
                        .trim_start_matches(crate::parse::NABLA)
                        .trim_end_matches(crate::parse::PRIME);
                    return Err(Error::at(
                        *line,
                        1,
                        format!(
                            "`{name}` is a derivative of `{of}`, which is worked out from `fn {of}` and isn't written"
                        ),
                    ));
                }
                // A call by a built-in's name is the built-in, so a function can't take one.
                if crate::parse::FUNCTIONS
                    .iter()
                    .any(|(f, _)| crate::parse::subscripted(f) == *name)
                {
                    return Err(Error::at(
                        *line,
                        1,
                        format!("`{name}` is built in, so a function needs another name"),
                    ));
                }
                claim(name, *line)?;
                lowerer.functions.insert(
                    name.clone(),
                    Function {
                        params: params.clone(),
                        body: body.clone(),
                    },
                );
            }
            Item::Bind { name, expr, line } => {
                let low = lowerer.scalar(expr, &none).map_err(at_line(*line))?;
                if binds.iter().any(|(n, ..)| n == name) {
                    return Err(Error::at(*line, 1, format!("`{name}` is already bound")));
                }
                binds.push((name.clone(), low, *line));
            }
            Item::Choice {
                name,
                caption,
                default,
                options,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                let labels: Vec<String> = options.iter().map(|(_, text)| text.clone()).collect();
                let first = match default {
                    None => 0,
                    Some(text) => {
                        let written = |s: &str| s.split_whitespace().collect::<String>();
                        labels
                            .iter()
                            .position(|label| written(label) == written(text))
                            .ok_or_else(|| {
                                Error::at(
                                    *line,
                                    1,
                                    format!(
                                        "`{name}` starts at {text}, which isn't one of its options: {}",
                                        labels.join(", ")
                                    ),
                                )
                            })?
                    }
                };
                let mut values = Vec::new();
                for (option, _) in options {
                    values.push(lowerer.lower(option, &none, 0).map_err(&fail)?);
                }
                // A number is a point on the real axis, so numbers and points can be offered together.
                if values.iter().any(|v| matches!(v, Val::Point(..))) {
                    for v in &mut values {
                        if let Val::Scalar(x) = v {
                            *v = Val::Point(x.clone(), num(0.0));
                        }
                    }
                }
                if let Some(other) = values.iter().find(|v| !v.same_kind(&values[0])) {
                    return Err(Error::at(
                        *line,
                        1,
                        format!(
                            "`{name}` offers {} and {}, and its options have to be of one kind",
                            values[0].kind(),
                            other.kind()
                        ),
                    ));
                }
                // The param is which option, and the name is that option's value.
                let index = format!("{name}.index");
                scene.params.push(Param {
                    id: index.clone(),
                    range: [0.0, (values.len() - 1) as f64],
                    limits: [None, None],
                    step: Some(1.0),
                    bound: false,
                    choice: Some(Choice {
                        of: name.clone(),
                        options: labels,
                    }),
                    caption: caption.clone(),
                });
                scene.bindings.push(Binding {
                    id: index.clone(),
                    expr: num(first as f64),
                });
                lowerer.scalars.insert(index.clone());
                let which = Expr::sym(&index);
                let mut fields = values[0].fields();
                for (k, value) in values.iter().enumerate().skip(1) {
                    // From option k on, it's that one's.
                    let reached = sub(which.clone(), num(k as f64 - 0.5));
                    fields = fields
                        .into_iter()
                        .zip(value.fields())
                        .map(|(before, here)| {
                            Expr::app("IfNonnegative", vec![reached.clone(), here, before])
                        })
                        .collect();
                }
                let chosen = values[0].with_fields(fields);
                lowerer.bind(&mut scene, name, chosen);
            }
            Item::Param {
                name,
                caption,
                default,
                range,
                step,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                let low = lowerer.limit(&range[0], false, &scene).map_err(&fail)?;
                let high = lowerer.limit(&range[1], true, &scene).map_err(&fail)?;
                let (range, limits) = ([low.0, high.0], [low.1, high.1]);
                let step = match step {
                    Some(step) => {
                        let step = lowerer
                            .constant(&scene, step, "a param's step")
                            .map_err(&fail)?;
                        if !(step > 0.0 && step.is_finite()) {
                            return Err(Error::at(
                                *line,
                                1,
                                format!("`{name}` steps by {step}, and a step has to be above 0"),
                            ));
                        }
                        Some(step)
                    }
                    None => None,
                };
                let default = lowerer.scalar(default, &none).map_err(&fail)?;
                scene.params.push(Param {
                    id: name.clone(),
                    range,
                    limits,
                    step,
                    bound: false,
                    choice: None,
                    caption: caption.clone(),
                });
                scene.bindings.push(Binding {
                    id: name.clone(),
                    expr: default,
                });
                lowerer.scalars.insert(name.clone());
            }
            Item::Let {
                name, expr, line, ..
            } => {
                claim(name, *line)?;
                let val = lowerer.lower(expr, &none, 0).map_err(at_line(*line))?;
                lowerer.bind(&mut scene, name, val);
            }
            Item::Duration { expr: e, line } => {
                // Anything that reads `duration` comes after this, so only the statement itself
                // can find it being worked out.
                lowerer.duration = Length::Working;
                // `∞`, or `infinity` where the figure hasn't taken the word: time runs on, as an
                // animation's `duration: Infinity` does on a page.
                let endless = match e {
                    Expr::Sym(s) if s == INFINITY => true,
                    Expr::Sym(s) if s == "infinity" => lowerer
                        .constant_that(&scene, e, "`duration`", POSITIVE)
                        .is_err(),
                    _ => false,
                };
                if endless {
                    lowerer.duration = Length::Endless;
                    scene.endless = true;
                } else {
                    let duration = lowerer
                        .constant_that(&scene, e, "`duration`", POSITIVE)
                        .map_err(at_line(*line))?;
                    lowerer.duration = Length::Known(duration);
                    scene.duration = Some(duration);
                }
            }
            Item::Direction { direction, line } => {
                if let Some(first) = directed {
                    return Err(Error::at(
                        *line,
                        1,
                        format!("`direction` is already set, on {}", Error::line_text(first)),
                    )
                    .also(first));
                }
                directed = Some(*line);
                scene.direction = *direction;
            }
            Item::Poster { values, line } => {
                if scene.poster.is_some() {
                    return Err(Error::at(*line, 1, "a figure has one `poster`"));
                }
                let mut poster = crate::ir::Poster::default();
                for (name, e) in values {
                    let value = lowerer
                        .constant(&scene, e, "a poster's value")
                        .map_err(at_line(*line))?;
                    match name.as_str() {
                        "time" => poster.time = Some(value),
                        _ => poster.params.push((name.clone(), value)),
                    }
                }
                scene.poster = Some(poster);
                poster_line = *line;
            }
            Item::Curve { name, form, line } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                match form {
                    CurveSyntax::Implicit { vars, lhs, rhs } => {
                        let (field, grad, branches) =
                            implicit(&lowerer, vars, lhs, rhs, &none).map_err(fail)?;
                        let form = Form::Field {
                            vars: vars.clone(),
                            field,
                            grad,
                            exact: false,
                            curvature: None,
                            line: None,
                            branches,
                        };
                        mark!(name.clone(), form, "curve");
                    }
                    CurveSyntax::Sdf { vars, field } => {
                        let form = field_form(&lowerer, vars, field, true).map_err(fail)?;
                        mark!(name.clone(), form, "curve");
                    }
                    CurveSyntax::Parametric { var, point, range } => {
                        let form = lowerer.arc(var, point, range).map_err(fail)?;
                        mark!(name.clone(), Form::Parametric(form), "curve");
                    }
                    CurveSyntax::Value(expr) => {
                        // A construction's value: named fields, drawn as its own form.
                        let val = lowerer.lower(expr, &none, 0).map_err(&fail)?;
                        let (form, kind) = match &val {
                            Val::Circle { .. } | Val::Cycle { .. } => (None, "circle"),
                            Val::Line { ray, .. } => (None, if *ray { "ray" } else { "line" }),
                            other => {
                                return Err(fail(Error::new(format!(
                                    "a `curve` can't be {}",
                                    other.kind()
                                ))));
                            }
                        };
                        let _: Option<Form> = form;
                        lowerer.bind(&mut scene, name, val.clone());
                        let form = match lowerer.named(name) {
                            Some(Val::Circle { .. }) => circle_form(name).map_err(&fail)?,
                            Some(Val::Cycle { .. }) => cycle_form(name),
                            Some(Val::Line { a, b, ray }) => line_form(a, b, ray),
                            _ => unreachable!("just bound"),
                        };
                        mark!(name.clone(), form, kind);
                    }
                }
            }
            Item::Segment {
                name,
                points,
                closed,
                line,
            } => {
                claim(name, *line)?;
                let points = points
                    .iter()
                    .map(|p| lowerer.point(p, &none))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(at_line(*line))?;
                mark!(
                    name.clone(),
                    Form::Polyline {
                        points,
                        closed: *closed,
                    },
                    "segment"
                );
            }
            Item::RightAngle {
                name,
                points,
                size,
                line,
            } => {
                claim(name, *line)?;
                // A square at the vertex, a fixed world size along each side.
                let fail = at_line(*line);
                let locals: Locals = [
                    ("from", lowerer.lower(&points[0], &none, 0).map_err(&fail)?),
                    ("at", lowerer.lower(&points[1], &none, 0).map_err(&fail)?),
                    ("to", lowerer.lower(&points[2], &none, 0).map_err(&fail)?),
                    ("size", lowerer.lower(size, &none, 0).map_err(&fail)?),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
                let sym = |name: &str| Expr::sym(name);
                let toward = |end: &str| {
                    let delta = Expr::app("Subtract", vec![sym(end), sym("at")]);
                    let unit =
                        Expr::app("Divide", vec![delta.clone(), Expr::app("Abs", vec![delta])]);
                    Expr::app("Multiply", vec![sym("size"), unit])
                };
                let a = Expr::app("Add", vec![sym("at"), toward("from")]);
                let c = Expr::app("Add", vec![sym("at"), toward("to")]);
                let corner = Expr::app("Add", vec![a.clone(), toward("to")]);
                // With a side of no length there's no angle to mark.
                let side = |end: &str| -> Result<Expr, Error> {
                    let length = Expr::app("Distance", vec![sym(end), sym("at")]);
                    Ok(sub(
                        square(lowerer.scalar(&length, &locals)?),
                        num(COINCIDENT),
                    ))
                };
                let exists = min(side("from").map_err(&fail)?, side("to").map_err(&fail)?);
                let points = [a, corner, c]
                    .iter()
                    .map(|p| {
                        let [x, y] = lowerer.point(p, &locals)?;
                        Ok([
                            Expr::app("Where", vec![exists.clone(), x]),
                            Expr::app("Where", vec![exists.clone(), y]),
                        ])
                    })
                    .collect::<Result<Vec<_>, Error>>()
                    .map_err(&fail)?;
                mark!(
                    name.clone(),
                    Form::Polyline {
                        points,
                        closed: false,
                    },
                    "decoration"
                );
            }
            Item::Region {
                name,
                parts,
                closed,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                let mut pieces = Vec::new();
                for part in parts {
                    match part {
                        PartSyntax::Point(q) => {
                            pieces.push(Part::Point(lowerer.point(q, &none).map_err(&fail)?));
                        }
                        PartSyntax::Arc { var, point, range } => {
                            pieces.push(Part::Arc(lowerer.arc(var, point, range).map_err(&fail)?));
                        }
                        // A point for each of the list's values, which are the figure's own.
                        PartSyntax::Each { var, point, over } => {
                            let values = listed_values(over, var, |e, what| {
                                lowerer.constant(&scene, e, what)
                            })
                            .map_err(&fail)?;
                            for value in values {
                                let at = crate::parse::piece_at(point, var, value);
                                pieces.push(Part::Point(lowerer.point(&at, &none).map_err(&fail)?));
                            }
                        }
                    }
                }
                if *closed {
                    mark!(name.clone(), Form::Region(pieces), "region");
                } else if pieces.iter().all(|p| matches!(p, Part::Point(_))) {
                    // A line through points, whatever wrote them, is a segment's form.
                    let points = pieces
                        .into_iter()
                        .filter_map(|p| match p {
                            Part::Point(q) => Some(q),
                            Part::Arc(_) => None,
                        })
                        .collect();
                    mark!(
                        name.clone(),
                        Form::Polyline {
                            points,
                            closed: false,
                        },
                        "segment"
                    );
                } else {
                    mark!(name.clone(), Form::Path(pieces), "segment");
                }
            }
            Item::Dots { names, line } => {
                for name in names {
                    let p = lowerer
                        .point(&Expr::sym(name), &none)
                        .map_err(at_line(*line))?;
                    mark!(name.clone(), Form::Dot(p), "dot");
                }
            }
            Item::DotAt { name, at, line } => {
                let p = lowerer.point(at, &none).map_err(at_line(*line))?;
                mark!(name.clone(), Form::Dot(p), "dot");
            }
            Item::ArcSegment {
                name,
                var,
                point,
                line,
            } => {
                claim(name, *line)?;
                let form = lowerer
                    .arc(var, point, &[num(0.0), num(1.0)])
                    .map_err(at_line(*line))?;
                mark!(name.clone(), Form::Parametric(form), "segment");
            }
            Item::Label {
                name,
                text,
                at,
                offset,
                away,
                mapped,
                scope,
                line,
            } => {
                // A label can be its value's: `label root at P` shares `root`'s name.
                if !value_names.contains(name.as_str()) {
                    claim(name, *line)?;
                } else if !value_labels.insert(name.as_str()) {
                    return Err(Error::at(*line, 1, format!("`{name}` already has a label")));
                }
                let fail = at_line(*line);
                let at = at
                    .as_ref()
                    .map(|at| lowerer.point(at, &none).map_err(&fail))
                    .transpose()?;
                let offset = match offset {
                    Some(e) => lowerer.point(e, &none).map_err(&fail)?,
                    None => [num(0.0), num(0.0)],
                };
                let away = away
                    .as_ref()
                    .map(|e| lowerer.point(e, &none).map_err(&fail))
                    .transpose()?;
                // `{expr}` in the text is a value, worked out each frame. It reads names where
                // the label was written, so in a group, its parameters and its own names.
                let scope = scoped(scope);
                let read = |source: &str| -> Result<Expr, Error> {
                    let value = crate::parse::parse_expression(source).map_err(&fail)?;
                    Ok(rename(&value, &scope))
                };
                let shown = |value: &Expr| -> Result<Shown, Error> {
                    match lowerer.lower(value, &none, 0).map_err(&fail)? {
                        Val::Scalar(v) => Ok(Shown::Number(v)),
                        Val::Point(x, y) => Ok(Shown::Point([x, y])),
                        other => Err(fail(Error::new(format!(
                            "a label shows a number or a point, not {}",
                            other.kind()
                        )))),
                    }
                };
                let mut written = String::new();
                let mut values = Vec::new();
                let mut sources = Vec::new();
                let mut rest = text.as_deref().unwrap_or_default();
                while let Some((before, after)) = rest.split_once('{') {
                    let Some((inner, tail)) = after.split_once('}') else {
                        return Err(fail(Error::new("a `{` in a label's text isn't closed")));
                    };
                    values.push(shown(&read(inner)?)?);
                    sources.push(inner.trim());
                    written.push_str(before);
                    written.push_str("{}");
                    rest = tail;
                }
                written.push_str(rest);
                crate::formula::check(&written).map_err(|e| fail(Error::new(e)))?;
                // What the label is about, which its style can write as a name, an expression,
                // a value, its image, or an equation of them: the value it's named after, or else
                // the one thing its text shows.
                let about = if value_names.contains(name.as_str()) {
                    Some(Expr::sym(name))
                } else if written == "{}" {
                    Some(read(sources[0])?)
                } else {
                    None
                };
                // A label on the value it's about, in a group drawn through a map, is drawn at
                // that value's image, so that's what it says of where it is. A value it isn't on
                // stays as it is: the map moves places, and a count isn't one.
                let image = match (&about, mapped) {
                    (Some(about), Some(mapped)) if *about == mapped.at => Some(Image {
                        value: shown(
                            &mapped
                                .maps
                                .iter()
                                .fold(about.clone(), |e, map| Expr::app(map, vec![e])),
                        )?,
                        maps: mapped.maps.clone(),
                    }),
                    _ => None,
                };
                let subject = match about {
                    Some(about) if value_names.contains(name.as_str()) => {
                        let expr = match written_as.get(name.as_str()) {
                            Some(text) if !text.is_empty() => text.to_string(),
                            _ => name.clone(),
                        };
                        Some(Subject {
                            name: name.clone(),
                            expr,
                            value: shown(&about)?,
                            image,
                        })
                    }
                    Some(_) => Some(Subject {
                        name: sources[0].to_string(),
                        expr: sources[0].to_string(),
                        value: values[0].clone(),
                        image,
                    }),
                    None => None,
                };
                let readout = at.is_none();
                mark!(
                    name.clone(),
                    Form::Label {
                        text: written,
                        values,
                        subject,
                        at,
                        offset,
                        away,
                    },
                    "label"
                );
                // One with no place is said beside the figure, and a sheet can reach them all.
                if readout && let Some(mark) = scene.marks.last_mut() {
                    mark.tags.insert(1, "readout".to_string());
                }
            }
            Item::Text { .. }
            | Item::Panel { .. }
            | Item::Group { .. }
            | Item::Use { .. }
            | Item::UseFile { .. } => {
                unreachable!("`expanded` took these out")
            }
            Item::Outline { name, panel, line } => {
                claim(name, *line)?;
                mark!(
                    name.clone(),
                    Form::Outline {
                        panel: panel.clone(),
                        view: None,
                    },
                    "outline"
                );
            }
            Item::Solve {
                unknowns,
                start,
                equations,
                line,
            } => {
                let fail = at_line(*line);
                if unknowns.len() != equations.len() || unknowns.len() != start.len() {
                    return Err(fail(Error::new(format!(
                        "`solve` needs a start and an equation for each unknown, and has {} unknowns, {} starts and {} equations",
                        unknowns.len(),
                        start.len(),
                        equations.len()
                    ))));
                }
                let starts = start
                    .iter()
                    .map(|e| lowerer.scalar(e, &none))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(&fail)?;
                let mut locals = Locals::new();
                for unknown in unknowns {
                    claim(unknown, *line)?;
                    locals.insert(unknown.clone(), Val::Scalar(Expr::sym(unknown)));
                }
                let lowered = equations
                    .iter()
                    .map(|(lhs, rhs)| {
                        Ok(sub(
                            lowerer.scalar(lhs, &locals)?,
                            lowerer.scalar(rhs, &locals)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, Error>>()
                    .map_err(&fail)?;
                // The IR is symbolic, so Newton's method gets exact derivatives.
                let mut jacobian = Vec::with_capacity(unknowns.len() * unknowns.len());
                for equation in &lowered {
                    for unknown in unknowns {
                        jacobian.push(derivative(equation, unknown).map_err(&fail)?);
                    }
                }
                let mut depends = Vec::new();
                for e in starts.iter().chain(&lowered) {
                    e.visit_syms(&mut |name| {
                        if !unknowns.iter().any(|u| u == name)
                            && !depends.iter().any(|d: &String| d == name)
                        {
                            depends.push(name.to_string());
                        }
                    });
                }
                let index = scene.systems.len();
                scene.systems.push(System {
                    unknowns: unknowns.clone(),
                    start: starts,
                    equations: lowered,
                    jacobian,
                    depends,
                });
                for (k, unknown) in unknowns.iter().enumerate() {
                    scene.bindings.push(Binding {
                        id: unknown.clone(),
                        expr: Expr::app("Solved", vec![num(index as f64), num(k as f64)]),
                    });
                    lowerer.scalars.insert(unknown.clone());
                }
            }
            Item::Many {
                name,
                kind,
                value,
                param,
                equals,
                vars,
                lets,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                // `±` anywhere in what it draws makes two of each instance, one for each sign:
                // a last variable over `{1, -1}`, which `self.sign` names.
                let signed = [value]
                    .into_iter()
                    .chain(equals.iter().map(|(_, rhs)| rhs))
                    .chain(param.iter().flat_map(|(_, r)| r))
                    .chain(lets.iter().map(|(_, e)| e))
                    .any(says_sign);
                // A style reads the branch as `self.sign`, and an instance's own names as they
                // are, so a name `sign` beside a `±` would read as the same thing.
                if signed
                    && let Some(kind) = vars
                        .iter()
                        .find(|(v, _)| v == "sign")
                        .map(|_| "a variable")
                        .or_else(|| lets.iter().find(|(n, _)| n == "sign").map(|_| "a `with`"))
                {
                    return Err(Error::at(
                        *line,
                        1,
                        format!(
                            "`{name}` has a `±`, whose branch a style reads as `self.sign`, and {kind} named `sign`, which `self.sign` could be taken for: rename `sign`"
                        ),
                    ));
                }
                let (value, param, equals, lets) = if signed {
                    (
                        &unsigned(value),
                        &param
                            .as_ref()
                            .map(|(v, [lo, hi])| (v.clone(), [unsigned(lo), unsigned(hi)])),
                        &equals
                            .as_ref()
                            .map(|(coordinates, rhs)| (coordinates.clone(), unsigned(rhs))),
                        &lets
                            .iter()
                            .map(|(n, e)| (n.clone(), unsigned(e)))
                            .collect::<Vec<_>>(),
                    )
                } else {
                    (value, param, equals, lets)
                };
                // A later variable's range can use an earlier one. What counts the instances sets
                // only the variables, so a list's value is written out there, from its index,
                // where everything after reads it by name.
                let mut locals = Locals::new();
                let mut counting = Locals::new();
                let mut lowered = Vec::with_capacity(vars.len() + usize::from(signed));
                let mut named = Vec::with_capacity(lets.len());
                for (var, over) in vars {
                    match over {
                        Over::Range(range) => {
                            lowered.push((
                                var.clone(),
                                [
                                    lowerer.scalar(&range[0], &counting).map_err(&fail)?,
                                    lowerer.scalar(&range[1], &counting).map_err(&fail)?,
                                ],
                            ));
                            locals.insert(var.clone(), Val::Scalar(Expr::sym(var)));
                            counting.insert(var.clone(), Val::Scalar(Expr::sym(var)));
                        }
                        Over::List(values) => {
                            let values = values
                                .iter()
                                .map(|v| lowerer.lower(v, &counting, 0))
                                .collect::<Result<Vec<_>, Error>>()
                                .map_err(&fail)?;
                            let picked = listed(var, values, &mut lowered, &mut named, &mut locals)
                                .map_err(&fail)?;
                            counting.insert(var.clone(), picked);
                        }
                    }
                }
                if signed {
                    let signs = vec![Val::Scalar(num(1.0)), Val::Scalar(num(-1.0))];
                    listed(SIGN, signs, &mut lowered, &mut named, &mut locals).map_err(&fail)?;
                }
                for (local, e) in lets {
                    match lowerer.lower(e, &locals, 0).map_err(&fail)? {
                        Val::Scalar(e) => {
                            named.push((local.clone(), e));
                            locals.insert(local.clone(), Val::Scalar(Expr::sym(local)));
                        }
                        Val::Point(x, y) => {
                            let (fx, fy) = (format!("{local}.x"), format!("{local}.y"));
                            named.push((fx.clone(), x));
                            named.push((fy.clone(), y));
                            locals.insert(local.clone(), Val::Point(Expr::sym(fx), Expr::sym(fy)));
                        }
                        other => {
                            return Err(fail(Error::new(format!(
                                "`with` names a number or a point, and `{local}` is {}",
                                other.kind()
                            ))));
                        }
                    }
                }
                let curve = param.as_ref().map(|(var, range)| {
                    // Its range can read what counts the curves, but not its own parameter.
                    let range = [
                        lowerer.scalar(&range[0], &locals)?,
                        lowerer.scalar(&range[1], &locals)?,
                    ];
                    let mut own = locals.clone();
                    own.insert(var.clone(), Val::Scalar(Expr::sym(var)));
                    let (point, depth) = lowerer.placed(value, &own)?;
                    Ok::<_, Error>(Arc {
                        var: var.clone(),
                        point,
                        range,
                        depth,
                    })
                });
                // An equation reads its coordinates beside what counts its curves.
                let fields = equals
                    .as_ref()
                    .map(|(coordinates, rhs)| {
                        let (field, grad, branches) =
                            implicit(&lowerer, coordinates, value, rhs, &locals)?;
                        Ok::<_, Error>(crate::ir::Shape::Fields {
                            vars: coordinates.clone(),
                            field,
                            grad,
                            branches,
                        })
                    })
                    .transpose()
                    .map_err(&fail)?;
                let lowered_value = match (&curve, &fields) {
                    (None, None) => lowerer.lower(value, &locals, 0).map_err(&fail)?,
                    _ => Val::Scalar(num(0.0)),
                };
                let curve = curve.transpose().map_err(&fail)?;
                let (shape, tag) = match (kind, lowered_value) {
                    (ManyKind::Curves, _) if fields.is_some() => {
                        (fields.expect("just looked"), "curves")
                    }
                    (ManyKind::Curves, _) => (
                        crate::ir::Shape::Curves(
                            curve.expect("the parser gives `curves` a parameter"),
                        ),
                        "curves",
                    ),
                    // Named, so a style can size a dot by where it is, wherever it was mapped to.
                    (ManyKind::Dots, Val::Point(x, y)) => {
                        named.push(("self.x".to_string(), x));
                        named.push(("self.y".to_string(), y));
                        (
                            crate::ir::Shape::Dots([Expr::sym("self.x"), Expr::sym("self.y")]),
                            "dots",
                        )
                    }
                    // In space, a dot is drawn through the view, and a style can read its `z`.
                    (ManyKind::Dots, Val::Point3(x, y, z)) => {
                        let [across, up] = projected(&x, &y, &z, lowerer.turn);
                        named.push(("self.x".to_string(), across));
                        named.push(("self.y".to_string(), up));
                        named.push((crate::style::SELF_Z.to_string(), z));
                        (
                            crate::ir::Shape::Dots([Expr::sym("self.x"), Expr::sym("self.y")]),
                            "dots",
                        )
                    }
                    (ManyKind::Circles, Val::Circle { x, y, r }) => {
                        (crate::ir::Shape::Circles { center: [x, y], r }, "circles")
                    }
                    (ManyKind::Circles, Val::Cycle { a, bx, by, c }) => {
                        (crate::ir::Shape::Cycles { a, b: [bx, by], c }, "circles")
                    }
                    (ManyKind::Dots, Val::Scalar(x)) => {
                        named.push(("self.x".to_string(), x));
                        named.push(("self.y".to_string(), num(0.0)));
                        (
                            crate::ir::Shape::Dots([Expr::sym("self.x"), Expr::sym("self.y")]),
                            "dots",
                        )
                    }
                    (ManyKind::Dots, other) => {
                        return Err(fail(Error::new(format!(
                            "`dots` needs a point, found {}",
                            other.kind()
                        ))));
                    }
                    (ManyKind::Circles, other) => {
                        return Err(fail(Error::new(format!(
                            "`circles` needs a circle, found {}",
                            other.kind()
                        ))));
                    }
                };
                mark!(
                    name.clone(),
                    Form::Many {
                        vars: lowered,
                        lets: named,
                        shape,
                    },
                    tag
                );
            }
            Item::Place {
                name,
                at,
                offset,
                hang,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                let at = lowerer.point(at, &none).map_err(&fail)?;
                let offset = match offset {
                    Some(e) => lowerer.point(e, &none).map_err(&fail)?,
                    None => [num(0.0), num(0.0)],
                };
                let hang = match hang.as_deref() {
                    None | Some("start") => Hang::Start,
                    Some("middle") => Hang::Middle,
                    Some("end") => Hang::End,
                    Some(other) => {
                        return Err(fail(Error::new(format!(
                            "`hang` is `start`, `middle` or `end`, not `{other}`"
                        ))));
                    }
                };
                scene.spots.push(Spot {
                    id: name.clone(),
                    at,
                    offset,
                    hang,
                });
            }
            Item::Expression {
                name,
                by,
                states,
                line,
            } => {
                claim(name, *line)?;
                // With `by`, each state is written whole. On named beats, a state writes what
                // its beat changes, and `board` is what the expression holds as they add up.
                let on_beats_states = by.is_none();
                let mut board: Vec<Piece> = Vec::new();
                let index = scene.expressions.len();
                let by = match by {
                    Some(by) => lowerer.scalar(by, &none).map_err(at_line(*line))?,
                    // Its beats can be written after it, so they're found at the end.
                    None => {
                        on_beats_later.push((index, name.as_str(), states.as_slice()));
                        num(0.0)
                    }
                };
                let mut written = Vec::with_capacity(states.len());
                let mut seen: Vec<String> = Vec::new();
                // `slow:2ab` is a term named `slow` that prints `2ab`. The name is what it is,
                // so it's what moves between states and what a style or a beat can name.
                let mut printed: HashMap<String, String> = HashMap::new();
                for state in states {
                    let fail = at_line(state.line);
                    let mut pieces = Vec::with_capacity(state.pieces.len());
                    let mut in_state: Vec<String> = Vec::new();
                    for (text, place) in &state.pieces {
                        let Some(spot) = scene.spots.iter().position(|s| s.id == *place) else {
                            let places = scene.spots.iter().map(|s| s.id.as_str());
                            let hint = match crate::suggest::suggestion(place, places) {
                                Some(hint) => format!(": did you mean {hint}?"),
                                None => ". Places come first".to_string(),
                            };
                            return Err(fail(Error::new(format!(
                                "no place named `{place}`{hint}"
                            ))));
                        };
                        // Nothing written at a place would empty it, and how one place is cleared
                        // isn't decided, so it isn't spelled this way by accident.
                        if on_beats_states && text.split_whitespace().next().is_none() {
                            return Err(fail(Error::new(format!(
                                "nothing is written at `{place}`, and a place can't be cleared on its own yet. A term written at another place leaves this one, and `empty` clears every place of `{name}`"
                            ))));
                        }
                        // Two texts at one place would be laid out on top of each other.
                        if pieces.iter().any(|p: &Piece| p.spot == spot) {
                            return Err(fail(Error::new(format!(
                                "`{place}` is written twice in one state of `{name}`. A place holds one line of terms, so write them together"
                            ))));
                        }
                        let mut keys: Vec<String> = Vec::new();
                        for word in text.split_whitespace() {
                            let (key, shown) = match word.split_once(':') {
                                Some((key, shown)) if !key.is_empty() && !shown.is_empty() => {
                                    (key, shown)
                                }
                                _ => (word, crate::terms::base(word)),
                            };
                            if let Some(before) = printed.get(key)
                                && before != shown
                            {
                                return Err(fail(Error::new(format!(
                                    "the term `{key}` prints `{before}` in one state of `{name}` and `{shown}` in another. A term is one thing, so give the other a name of its own"
                                ))));
                            }
                            printed.insert(key.to_string(), shown.to_string());
                            keys.push(key.to_string());
                        }
                        for key in keys.iter().map(String::as_str) {
                            // A term is one thing, so a second one in a state would take the
                            // first's place, and one of them would quietly vanish.
                            if in_state.iter().any(|k| k == key) {
                                let written = |c: &str| {
                                    in_state.iter().any(|k| k == c) || keys.iter().any(|k| k == c)
                                };
                                let copy = (1..)
                                    .map(|k| format!("{}.{k}", crate::terms::base(key)))
                                    .find(|c| !written(c))
                                    .expect("an unused copy");
                                let fix = if crate::terms::base(&copy) == copy {
                                    format!(
                                        ", and `{copy}` would be a number, so a number can't have a copy yet"
                                    )
                                } else {
                                    format!(". Write the second as `{copy}`")
                                };
                                return Err(fail(Error::new(format!(
                                    "`{key}` is written twice in one state of `{name}`, and a term \
                                     can only be in one place{fix}"
                                ))));
                            }
                            in_state.push(key.to_string());
                        }
                        for key in &keys {
                            if !seen.contains(key) {
                                seen.push(key.clone());
                            }
                        }
                        pieces.push(Piece { spot, keys });
                    }
                    if !on_beats_states {
                        written.push(pieces);
                        continue;
                    }
                    // `empty` clears every place.
                    if pieces.is_empty() {
                        board.clear();
                    }
                    for piece in pieces {
                        // A term is in one place, so written at another it leaves where it was.
                        for other in board.iter_mut().filter(|p| p.spot != piece.spot) {
                            other.keys.retain(|key| !piece.keys.contains(key));
                        }
                        // A place that's named is set to what's written, where it already is in
                        // the list, and one that isn't named keeps what it has.
                        match board.iter_mut().find(|p| p.spot == piece.spot) {
                            Some(place) => place.keys = piece.keys,
                            None => board.push(piece),
                        }
                    }
                    board.retain(|p| !p.keys.is_empty());
                    written.push(board.clone());
                }
                scene.expressions.push(Expression {
                    id: name.clone(),
                    by,
                    states: written,
                });
                for key in seen {
                    let text = printed[&key].clone();
                    let mut tags = vec!["term".to_string(), name.clone(), text.clone()];
                    // A named term can be styled and focused by its name, with what it names.
                    let named = crate::terms::base(&key);
                    if named != text {
                        tags.push(named.to_string());
                    }
                    tags.extend(beat_tags.iter().cloned());
                    scene.marks.push(Mark {
                        id: format!("{name}.{key}"),
                        form: Form::Term {
                            expression: index,
                            key,
                            text,
                        },
                        tags,
                        beat,
                        life: None,
                        focus: None,
                    });
                }
            }
            Item::Arrow {
                name,
                from,
                to,
                line,
            } => {
                claim(name, *line)?;
                let fail = at_line(*line);
                let from = lowerer.point(from, &none).map_err(&fail)?;
                let to = lowerer.point(to, &none).map_err(&fail)?;
                mark!(name.clone(), Form::Arrow { from, to }, "arrow");
            }
            Item::Handle { mark, sets, line } => {
                let fail = at_line(*line);
                // `handle view` is the view's own, unless the figure took the name for a value.
                let view = mark == VIEW
                    && lowerer.named(mark).is_none()
                    && !lowerer.scalars.contains(mark);
                let mut locals = Locals::new();
                let at = if view {
                    if !lowerer.turn.yaw && !lowerer.turn.pitch {
                        return Err(fail(Error::new(
                            "`handle view` turns the view, and this figure's viewport has no `yaw` or `pitch` for it to turn",
                        )));
                    }
                    // What a drag asks of the view: the turn it has, moved by the drag.
                    for (asked, there) in [
                        (POINTER_YAW, lowerer.turn.yaw),
                        (POINTER_PITCH, lowerer.turn.pitch),
                    ] {
                        if there {
                            locals.insert(asked.to_string(), Val::Scalar(Expr::sym(asked)));
                        }
                    }
                    [num(0.0), num(0.0)]
                } else {
                    // `pointer` is the pointer's point, as `pointer.x` and `pointer.y` are its
                    // parts, so `real(ln(pointer))` reads it as a complex number.
                    locals.insert(
                        "pointer".to_string(),
                        Val::Point(Expr::sym("pointer.x"), Expr::sym("pointer.y")),
                    );
                    lowerer.point(&Expr::sym(mark), &none).map_err(&fail)?
                };
                let lowered = sets
                    .iter()
                    .map(|set| {
                        let fail = at_line(set.line);
                        // The pointer is one thing on a mark and another on the view, and the
                        // error for the wrong one says which is which.
                        let mut wrong = None;
                        set.inverse.visit_syms(&mut |name| {
                            let turn = name == POINTER_YAW || name == POINTER_PITCH;
                            let place = name == "pointer" || name == "pointer.x" || name == "pointer.y";
                            if wrong.is_some() {
                            } else if view && place {
                                wrong = Some(format!(
                                    "`handle view` turns the view, so it reads `{POINTER_YAW}` and `{POINTER_PITCH}`, the turn a drag asks for, and not `{name}`, where the pointer is"
                                ));
                            } else if view && turn && !locals.contains_key(name) {
                                let angle = name.trim_start_matches("pointer.");
                                wrong = Some(format!(
                                    "`{name}` is the {angle} a drag asks of the view, and this figure's viewport has no `{angle}`"
                                ));
                            } else if !view && turn {
                                wrong = Some(format!(
                                    "`{name}` is the turn a drag asks of the view, for `handle view`: a mark's handle reads `pointer.x` and `pointer.y`"
                                ));
                            }
                        });
                        if let Some(message) = wrong {
                            return Err(fail(Error::new(message)));
                        }
                        let inverse = lowerer.scalar(&set.inverse, &locals).map_err(&fail)?;
                        Ok((set.param.clone(), inverse))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                handle_lines.push((*line, sets.iter().map(|s| (s.line, s.col)).collect()));
                scene.handles.push(Handle {
                    mark: mark.clone(),
                    at,
                    sets: lowered,
                    view,
                });
            }
            Item::Action {
                name,
                caption,
                sets,
                line,
            } => {
                if let Some((_, (first, _))) = scene
                    .actions
                    .iter()
                    .zip(&action_lines)
                    .find(|(other, _)| other.id == *name)
                {
                    return Err(Error::at(
                        *line,
                        1,
                        format!("`action {name}` is written on line {first} already"),
                    ));
                }
                // Each next value reads the figure as it stands, so none sees another's.
                let lowered = sets
                    .iter()
                    .map(|set| {
                        let next = lowerer
                            .scalar(&set.inverse, &none)
                            .map_err(at_line(set.line))?;
                        Ok((set.param.clone(), next))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                action_lines.push((*line, sets.iter().map(|s| (s.line, s.col)).collect()));
                scene.actions.push(crate::ir::Action {
                    id: name.clone(),
                    caption: caption.clone(),
                    sets: lowered,
                });
            }
            Item::Viewport {
                x,
                y,
                fit,
                at,
                pad,
                yaw,
                pitch,
                up: _,
                line,
            } => {
                let fail = at_line(*line);
                for (angle, id) in [(yaw, VIEW_YAW), (pitch, VIEW_PITCH)] {
                    if let Some(angle) = angle {
                        let turn = lowerer.scalar(angle, &none).map_err(&fail)?;
                        scene.bindings.push(Binding {
                            id: id.to_string(),
                            expr: turn,
                        });
                    }
                }
                let bound =
                    |range: &Option<[Expr; 2]>, fallback: [f64; 2]| -> Result<[f64; 2], Error> {
                        match range {
                            Some(r) => {
                                // A fixed window can't follow anything, and `fit` can.
                                let bound = |e| {
                                    lowerer.constant(&scene, e, "a viewport bound").map_err(
                                        |mut err| {
                                            if err.message.contains("must be constant") {
                                                err.message +=
                                                    ". To follow something that moves, `fit` it";
                                            }
                                            err
                                        },
                                    )
                                };
                                Ok([bound(&r[0])?, bound(&r[1])?])
                            }
                            None => Ok(fallback),
                        }
                    };
                let optional = |e: &Option<Expr>, what: &str| -> Result<Option<f64>, Error> {
                    e.as_ref()
                        .map(|e| lowerer.constant(&scene, e, what))
                        .transpose()
                };
                scene.viewport = Viewport {
                    x: bound(x, [-2.0, 2.0]).map_err(&fail)?,
                    y: bound(y, [-2.0, 2.0]).map_err(&fail)?,
                    // A sheet's `style figure` sets these, or a `style panel`.
                    design_width: None,
                    design_height: None,
                    em: crate::ir::DEFAULT_EM,
                    fit: Vec::new(),
                    fit_curves: Vec::new(),
                    fit_families: Vec::new(),
                    at: None,
                    pad: optional(pad, "a viewport's pad")
                        .map_err(&fail)?
                        .unwrap_or(0.1),
                    up_z: lowerer.turn.up_z,
                    transition: None,
                };
                fitted = fit.clone();
                fitted_at = at.clone();
                fit_line = *line;
                let v = &scene.viewport;
                if v.x[0] >= v.x[1] || v.y[0] >= v.y[1] {
                    return Err(fail(Error::new("a viewport's bounds must increase")));
                }
            }
            Item::Style(_) => {}
        }
        last_marks = marks_before..scene.marks.len();
    }

    if let Some(poster) = &scene.poster {
        for (name, _) in &poster.params {
            if !scene.params.iter().any(|p| p.id == *name) {
                let known = scene.params.iter().map(|p| p.id.as_str());
                let hint = match crate::suggest::suggestion(name, known) {
                    Some(hint) => format!(": did you mean {hint}?"),
                    None => String::new(),
                };
                return Err(Error::at(
                    poster_line,
                    1,
                    format!("a poster sets `time` and params, and `{name}` isn't one{hint}"),
                ));
            }
        }
    }
    if let Some(line) = directed
        && scene.endless
        && scene.direction != crate::ir::Direction::Normal
    {
        return Err(Error::at(
            line,
            1,
            format!(
                "this figure's time runs on, as `duration ∞` says, so it has no end to turn at or start from, and no `direction {}`",
                scene.direction.word()
            ),
        ));
    }
    // What's fitted can read the step it's fitted at, which is no value anywhere else.
    let mut around = Locals::new();
    if let Some((step, by)) = &fitted_at {
        let by = lowerer.scalar(by, &none).map_err(at_line(fit_line))?;
        around.insert(step.clone(), Val::Scalar(Expr::sym(step)));
        let reads = fitted.iter().any(|item| match item {
            crate::parse::Fitted::Point(e) => reads_step(e, step),
            crate::parse::Fitted::Name(_) => false,
        });
        if !reads {
            return Err(Error::at(
                fit_line,
                1,
                format!(
                    "nothing this view fits reads `{step}`, so it's the same at every step: write the points that change in the `fit`, as `fit: (x_{step}, 0) at {step} = s`"
                ),
            ));
        }
        scene.viewport.at = Some((step.clone(), by));
    }
    for item in fitted {
        let name = match item {
            crate::parse::Fitted::Name(name) => name,
            crate::parse::Fitted::Point(e) => {
                let point = lowerer.point(&e, &around).map_err(at_line(fit_line))?;
                let [x, y] = point;
                scene.viewport.fit.push([x, y, num(0.0)]);
                continue;
            }
        };
        let curve = scene.marks.iter().find_map(|m| match &m.form {
            Form::Parametric(arc) if m.id == name => Some(arc.clone()),
            _ => None,
        });
        if let Some(arc) = curve {
            scene.viewport.fit_curves.push(arc);
            continue;
        }
        let family = scene.marks.iter().find_map(|m| match &m.form {
            Form::Many {
                vars,
                lets,
                shape: crate::ir::Shape::Curves(arc),
            } if m.id == name => Some(crate::ir::Family {
                vars: vars.clone(),
                lets: lets.clone(),
                arc: arc.clone(),
            }),
            _ => None,
        });
        if let Some(family) = family {
            scene.viewport.fit_families.push(family);
            continue;
        }
        let entry = match lowerer.named(&name) {
            Some(Val::Circle { x, y, r }) => [x, y, r],
            // What doesn't exist has no bounds, so a line doesn't add any.
            Some(Val::Cycle { .. }) => [
                Expr::sym(format!("{name}.x")),
                Expr::sym(format!("{name}.y")),
                Expr::sym(format!("{name}.r")),
            ],
            Some(Val::Point(x, y)) => [x, y, num(0.0)],
            // A point in space, where the view draws it.
            Some(Val::Point3(x, y, z)) => {
                let [x, y] = projected(&x, &y, &z, lowerer.turn);
                [x, y, num(0.0)]
            }
            _ => {
                return Err(Error::new(format!(
                    "`fit: {name}` needs a point, circle or parametric curve named `{name}`"
                )));
            }
        };
        scene.viewport.fit.push(entry);
    }
    // Every beat is read now, wherever it was written, so each state's beat can be found.
    for (index, name, states) in on_beats_later {
        scene.expressions[index].by = on_beats(name, states, &story, &scene)?;
    }
    if !story.moves.is_empty() {
        finish_story(&mut scene, &story)?;
    } else if !scene.beats.is_empty() {
        // A step with no length is on from when `beat` reaches it, all at once.
        let named: Vec<(usize, &[crate::parse::Focus], usize)> = story
            .step_focus
            .iter()
            .map(|(k, focus, line)| (*k, focus.as_slice(), *line))
            .collect();
        let reached = |k: usize| {
            Expr::app(
                "Clamp",
                vec![
                    add(sub(Expr::sym(BEAT_PARAM), num(k as f64)), num(1.0)),
                    num(0.0),
                    num(1.0),
                ],
            )
        };
        let focuses = focus_over(&scene, &named, reached)?;
        for (mark, focus) in scene.marks.iter_mut().zip(focuses) {
            mark.focus = focus;
        }
        // Steps with no lengths: `beat` is which one it's on, a whole number.
        let count = scene.beats.len() as f64;
        if let Some(param) = scene.params.iter_mut().find(|p| p.id == BEAT_PARAM) {
            param.range = [0.0, count - 1.0];
        }
        // With a duration, they share it evenly and follow time, so the timing is said once.
        // Without one there's no clock, and a reader steps through them.
        if let Some(duration) = scene.duration {
            let share = duration / count;
            if let Some(binding) = scene.bindings.iter_mut().find(|b| b.id == BEAT_PARAM) {
                binding.expr = Expr::app(
                    "Clamp",
                    vec![
                        Expr::app("Floor", vec![div(Expr::sym("time"), num(share))]),
                        num(0.0),
                        num(count - 1.0),
                    ],
                );
            }
        }
    }
    // Bind expressions were lowered where they were written, and only here replace
    // the param's default.
    for (name, expr, line) in binds {
        let Some(binding) = scene.bindings.iter_mut().find(|b| b.id == name) else {
            return Err(Error::at(
                line,
                1,
                format!("`bind {name}`: no param named `{name}`"),
            ));
        };
        let Some(param) = scene.params.iter_mut().find(|p| p.id == name) else {
            return Err(Error::at(
                line,
                1,
                format!("`bind {name}`: `{name}` isn't a param"),
            ));
        };
        param.bound = true;
        binding.expr = expr;
    }
    for (k, (handle, (line, _))) in scene.handles.iter().zip(&handle_lines).enumerate() {
        // A grab takes one handle, so a second on the same mark could only be reached by keys.
        if let Some((_, (first, _))) = scene.handles[..k]
            .iter()
            .zip(&handle_lines)
            .find(|(other, _)| other.mark == handle.mark)
        {
            return Err(Error::at(
                *line,
                1,
                format!(
                    "`{0}` has a handle on line {first} already, and this is a second, on line {line}: a drag takes one. To drag `{0}` in two dimensions, one handle sets both: `handle {0} sets a = …, b = …`",
                    handle.mark
                ),
            ));
        }
    }
    for (handle, (line, at)) in scene.handles.iter().zip(&handle_lines) {
        for ((param, _), (line, col)) in handle.sets.iter().zip(at) {
            if !scene.params.iter().any(|p| p.id == *param) {
                // A name that's a `let` or a binding's is defined, but only a param can be set.
                return Err(Error::at(
                    *line,
                    *col,
                    format!(
                        "`handle {}` sets `{param}`, which isn't a param: only a `param` can be set",
                        handle.mark
                    ),
                ));
            }
        }
        if !handle.view && !scene.marks.iter().any(|m| m.id == handle.mark) {
            return Err(Error::at(
                *line,
                1,
                format!(
                    "`handle {0}`: nothing draws `{0}`, so it can't be grabbed",
                    handle.mark
                ),
            ));
        }
    }
    for (action, (_, at)) in scene.actions.iter().zip(&action_lines) {
        for ((param, _), (line, col)) in action.sets.iter().zip(at) {
            if !scene.params.iter().any(|p| p.id == *param) {
                return Err(Error::at(
                    *line,
                    *col,
                    format!(
                        "`action {}` sets `{param}`, which isn't a param: only a `param` can be set",
                        action.id
                    ),
                ));
            }
        }
    }
    // Whatever a mark came to be called or tagged, `control` is a param's control's.
    if let Some(mark) = scene
        .marks
        .iter()
        .find(|m| m.id == CONTROL || m.tags.iter().any(|t| t == CONTROL))
    {
        return Err(Error::new(format!("`{}`: {}", mark.id, reserved_control())));
    }
    if lowerer.seen.get() {
        scene.bindings.extend(SEEN.map(|id| Binding {
            id: id.to_string(),
            expr: Expr::app(SHOWN, Vec::new()),
        }));
    }
    in_dependency_order(&mut scene)?;
    if lowerer.seen.get() {
        view_reads_nothing_seen(&scene)?;
    }
    // Time and a reader's hand take turns on a param, and a still is one moment, so it has one
    // of them. Checked here, where the bindings are in order and a `bind` is in its param.
    if let Some(poster) = &scene.poster
        && poster.time.is_some()
    {
        let driven = crate::clock::time_driven(&scene);
        if let Some((name, _)) = poster.params.iter().find(|(n, _)| driven.contains(n)) {
            return Err(Error::at(
                poster_line,
                1,
                format!(
                    "a poster says `time` or holds `{name}`, and not both: `{name}` follows time, which gives it its value there"
                ),
            ));
        }
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    /// A poster is one moment, so a param that follows time is held or left to the time.
    #[test]
    fn a_poster_holds_a_param_that_follows_time_or_says_the_time() {
        let figure = |poster: &str| {
            let src = format!(
                "param a in 0..1\nparam n = 2 in 1..3\nlet half = time / 2\nbind a = half\nposter {{ {poster} }}"
            );
            parse(&src).and_then(|doc| compile(&doc))
        };
        // Through a `let`, and with the `bind` written after its param.
        let err = figure("time: 1, a: 0.5").unwrap_err();
        assert_eq!(
            err.message,
            "a poster says `time` or holds `a`, and not both: `a` follows time, which gives it its value there"
        );
        assert_eq!(err.line, 5);
        // Either alone, and a time with a param that time doesn't drive.
        for poster in ["time: 1", "a: 0.5", "time: 1, n: 3", "a: 0.5, n: 3"] {
            assert!(figure(poster).is_ok(), "{poster}");
        }
    }

    fn scene(src: &str) -> Result<Scene, Error> {
        compile(&parse(src)?)
    }

    fn field(s: &Scene, i: usize) -> (&Expr, &[Expr; 2]) {
        match &s.marks[i].form {
            Form::Field { field, grad, .. } => (field, grad),
            other => panic!("{other:?}"),
        }
    }

    /// Evaluates a scene's bindings at a time.
    fn env_of(s: &Scene, time: f64) -> Env {
        eval::scene_env(s, &crate::frame::Inputs::at(time), None).unwrap()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// How many branches each curve of a scene is traced as: none where it's traced as written.
    fn branch_counts(src: &str) -> Vec<usize> {
        let marks = scene(src).unwrap().marks;
        let count = |m: &Mark| match &m.form {
            Form::Field { branches, .. } => branches.len(),
            other => panic!("{other:?}"),
        };
        marks.iter().map(count).collect()
    }

    #[test]
    fn an_equation_of_two_sizes_is_traced_as_its_branches() {
        // Each side a size, or one against 0 or a number above it, and a difference against 0.
        let found = branch_counts(
            "param k = 1 in -2..2
             curve a = implicit (x, y): abs(x + y) = abs(k)
             curve b = implicit (x, y): (x - y)² = k²
             curve c = implicit (x, y): (x - y)^4 = k^4
             curve d = implicit (x, y): (x - y)² = 0
             curve e = implicit (x, y): 0 = abs(x + y)
             curve f = implicit (x, y): (x - y)² - k² = 0
             curve g = implicit (x, y): 0 = abs(x) - abs(y)
             curve h = implicit (x, y): abs(x) = 2
             curve j = implicit (x, y): 4 = y²",
        );
        assert_eq!(found, [2, 2, 2, 1, 1, 2, 2, 2, 2]);
        // And nothing else: a sum, a side that could be below 0, sizes of two kinds, an odd
        // power, the lengths of two points, and a size that would have to be below 0.
        let found = branch_counts(
            "param k = 1 in -2..2
             let P = (1, 2)
             curve a = implicit (x, y): x² + y² = 1
             curve b = implicit (x, y): abs(x) = k
             curve c = implicit (x, y): abs(x) = y²
             curve d = implicit (x, y): x² = y^4
             curve e = implicit (x, y): x³ = y³
             curve f = implicit (x, y): abs((x, y)) = abs(P)
             curve g = implicit (x, y): abs(x) = -1",
        );
        assert_eq!(found, [0; 7]);

        // The branches are `u - v` and `u + v`, with their own gradients, and the field is
        // still the equation's.
        let s = scene("curve c = implicit (x, y): (x - 3·y)² = 4").unwrap();
        let Form::Field {
            field, branches, ..
        } = &s.marks[0].form
        else {
            panic!("not a field");
        };
        let mut env = env_of(&s, 0.0);
        env.set("x", 5.0);
        env.set("y", 1.0);
        let at = |e: &Expr| eval::real(e, &env).unwrap();
        assert!(near(at(field), 0.0));
        let values: Vec<[f64; 3]> = branches
            .iter()
            .map(|b| [at(&b.field), at(&b.grad[0]), at(&b.grad[1])])
            .collect();
        assert_eq!(values, [[0.0, 1.0, -3.0], [4.0, 1.0, -3.0]]);
    }

    /// A collection's variables with how many values each counts, and its implicit shape.
    fn fields_of<'a>(s: &'a Scene, id: &str) -> (Vec<&'a str>, &'a crate::ir::Shape) {
        let mark = s.marks.iter().find(|m| m.id == id).unwrap();
        match &mark.form {
            Form::Many { vars, shape, .. } => {
                (vars.iter().map(|(v, _)| v.as_str()).collect(), shape)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn curves_can_be_implicit() {
        let s = scene(
            "param k = 1 in -2..2
             let B = (-1.5, 2)
             let C = (-1.5, -2)
             curves level = implicit (x, y): x·y = c / 2 for c in -4..4
             curves either = implicit (x, y): dist((x, y), B) - dist((x, y), C) = s·k for s in {-1, 1}
             curves both = implicit (x, y): dist((x, y), B) - dist((x, y), C) = ±k
             curves rings = implicit (x, y): (x - a)² + y² = r² for a in -3..3 with r = 0.2 + 0.05·a
             curves pairs = implicit (x, y): abs(x - y) = abs(n) for n in 0..2",
        )
        .unwrap();
        let counted = |id: &str| fields_of(&s, id).0;
        assert_eq!(counted("level"), ["c"]);
        assert_eq!(counted("either"), ["s.index"]);
        // With a `±` and no `for`, it's a collection of two.
        assert_eq!(counted("both"), ["self.sign.index"]);
        assert_eq!(counted("rings"), ["a"]);
        for id in ["level", "either", "both", "rings", "pairs"] {
            let mark = s.marks.iter().find(|m| m.id == id).unwrap();
            assert!(mark.tags.contains(&"curves".to_string()), "{id}");
            let crate::ir::Shape::Fields {
                vars,
                field,
                grad,
                branches,
            } = fields_of(&s, id).1
            else {
                panic!("{id} isn't implicit");
            };
            assert_eq!(vars, &["x".to_string(), "y".to_string()]);
            // Each curve is an equation of two sizes, so each is its two branches.
            assert_eq!(branches.len(), if id == "pairs" { 2 } else { 0 }, "{id}");
            // The field reads what counts the curves and its `with` names as it finds them.
            let mut env = env_of(&s, 0.0);
            for (name, value) in [("x", 2.0), ("y", 0.5), ("c", 2.0), ("a", 1.0), ("r", 0.25)] {
                env.set(name, value);
            }
            for (name, value) in [("s", 1.0), ("self.sign", 1.0), ("n", 1.5)] {
                env.set(name, value);
            }
            let at = |e: &Expr| eval::real(e, &env).unwrap();
            match id {
                "level" => assert_eq!([at(field), at(&grad[0]), at(&grad[1])], [0.0, 0.5, 2.0]),
                "rings" => assert!(near(at(field), 1.0 + 0.25 - 0.0625)),
                "pairs" => assert_eq!(
                    branches.iter().map(|b| at(&b.field)).collect::<Vec<_>>(),
                    [0.0, 3.0]
                ),
                _ => assert!(at(field).is_finite()),
            }
        }
    }

    #[test]
    fn an_implicit_collection_says_what_it_cant_be() {
        for (doc, says) in [
            (
                "curves c = sdf (x, y): x - s for s in 0..1",
                "`curves` draws `parametric` or `implicit` curves",
            ),
            ("curves c = implicit (x, y): x = 1", "expected `for`"),
            (
                "fn f(w) = w
                 group g() { curves c = implicit (x, y): x = s for s in 0..1 }
                 use g() through f",
                "an implicit one doesn't",
            ),
            (
                "let P = (1, 2)
                 curves c = implicit (x, y): (x, y) = s·P for s in 0..1",
                "expected a number",
            ),
        ] {
            let err = scene(doc).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {err}");
        }
        // A group's arguments and its `as` reach both sides of the equation, and leave its
        // coordinates alone.
        let s = scene(
            "group g(k) { curves c = implicit (x, y): x·y = k·n for n in 1..2 }
             use g(3) as up",
        )
        .unwrap();
        let crate::ir::Shape::Fields { field, .. } = fields_of(&s, "up_c").1 else {
            panic!("not implicit");
        };
        let mut env = env_of(&s, 0.0);
        for (name, value) in [("x", 2.0), ("y", 4.0), ("n", 2.0)] {
            env.set(name, value);
        }
        assert_eq!(eval::real(field, &env).unwrap(), 2.0);
    }

    #[test]
    fn gradients_treat_bindings_as_constant() {
        let s = scene(
            "let k = 3
             let r = k + time
             curve c = implicit (x, y): r * x^2 = 1",
        )
        .unwrap();
        let mut env = Env::new(2.0);
        env.set("r", 5.0);
        env.set("x", 4.0);
        env.set("y", 0.0);
        // ∂/∂x of r·x² − 1.
        assert_eq!(eval::real(&field(&s, 0).1[0], &env).unwrap(), 40.0);
    }

    #[test]
    fn coordinates_shadow_lets() {
        let s = scene(
            "let x = 100
             curve c = implicit (x, y): x^2 + y^2 = 1",
        )
        .unwrap();
        let mut env = Env::new(0.0);
        env.set("x", 3.0);
        env.set("y", 0.0);
        assert_eq!(eval::real(&field(&s, 0).1[0], &env).unwrap(), 6.0);
    }

    #[test]
    fn rejects_unknown_and_duplicate_names() {
        let err = scene("curve c = implicit (x, y): x = q").unwrap_err();
        assert!(err.message.contains("unknown name `q`"), "{err}");
        let err = scene("let a = 1\nlet a = 2").unwrap_err();
        assert!(err.message.contains("already defined"), "{err}");
        // Coordinates aren't ambient: they only exist in their curve.
        let err = scene("let a = x").unwrap_err();
        assert!(err.message.contains("unknown name `x`"), "{err}");
    }

    #[test]
    fn a_whole_figure_value_cannot_read_time() {
        // Evaluated once, at time 0, it would stay there without a word.
        let err = scene("viewport { x: -2 - time..2 + time, y: -2..2 }").unwrap_err();
        assert!(err.message.contains("uses `time`"), "{err}");
        assert!(err.message.contains("`fit` it"), "{err}");
        let err = scene("let zoom = 2 + time\nviewport { x: -zoom..zoom, y: -2..2 }").unwrap_err();
        assert!(err.message.contains("must be constant"), "{err}");
        let err = scene("duration time").unwrap_err();
        assert!(err.message.contains("uses `time`"), "{err}");
        let err = scene("param a in 0..time").unwrap_err();
        assert!(err.message.contains("can't read `time`"), "{err}");
        assert!(
            scene("viewport { x: -2·pi..2·pi, y: -2..2 } style figure { width: 640px }").is_ok()
        );
    }

    #[test]
    fn a_named_constant_is_a_constant() {
        use std::f64::consts::PI;
        // The number is said once, and the bind reads the same name.
        let s = scene(
            "let period = 12\nduration period\nparam theta in 0..2·π\nbind theta = mod(time, period) / period·2·π",
        )
        .unwrap();
        assert_eq!(s.duration, Some(12.0));
        assert!((at_time(&s, 3.0, &Expr::sym("theta")) - PI / 2.0).abs() < 1e-12);
        // Built from another constant `let` and from π, both written after it's used.
        let s = scene("duration half\nlet half = whole / 2\nlet whole = 2·π").unwrap();
        assert_eq!(s.duration, Some(PI));
        // A document's function of constants is one.
        let s = scene("fn twice(x) = 2·x\nduration twice(3)").unwrap();
        assert_eq!(s.duration, Some(6.0));
        // A beat's length, a pause, a param's step, a poster's time and a viewport's bounds.
        let s = scene(
            "let len = 1.5\nlet gap = len / 3\nlet fine = 0.25\nlet still = 2·gap\nlet r = 3
             pause gap
             beat grow for len
             param p in 0..1 step fine
             poster { time: still }
             viewport { x: -r..r, y: -r..r }",
        )
        .unwrap();
        assert_eq!(s.beat_lengths, vec![1.5]);
        assert_eq!(s.duration, Some(2.0), "the pause and the beat");
        assert_eq!(
            s.params.iter().find(|p| p.id == "p").unwrap().step,
            Some(0.25)
        );
        assert_eq!(s.poster.unwrap().time, Some(1.0));
        assert_eq!(s.viewport.x, [-3.0, 3.0]);
    }

    #[test]
    fn what_moves_is_not_a_constant() {
        let message = |src: &str| scene(src).unwrap_err().message;
        let cases = [
            (
                "param a in 0..1\nlet period = 2 + a\nduration period",
                "`duration` must be constant, and `period` depends on the param `a`",
            ),
            (
                "let period = 2 + time\nduration period",
                "`duration` must be constant, and `period` depends on `time`",
            ),
            (
                "param theta in 0..1\nbind theta = time\nlet k = 2·theta\npause k",
                "a pause must be constant, and `k` depends on the param `theta`, which `bind` drives",
            ),
            // A param has a default, and it's still the reader's to change.
            (
                "param a = 3 in 0..5\nduration a",
                "`duration` must be constant, and `a` is a param, which a reader can change",
            ),
            (
                "param c in {1, 2}\nduration c",
                "`duration` must be constant, and `c` is a choice, which a reader can change",
            ),
            (
                "param c in {1, 2}\nlet k = c + 1\nposter { time: k }",
                "a poster's value must be constant, and `k` depends on the choice `c`",
            ),
            (
                "beat grow for 1\nlet k = grow\npause k",
                "a pause must be constant, and `k` depends on `beat`, which moves as the figure plays",
            ),
            (
                "let r = 1 + time\nparam p in 0..1 step r",
                "a param's step must be constant, and `r` depends on `time`",
            ),
        ];
        for (src, want) in cases {
            let got = message(src);
            assert!(got.contains(want), "{src}\n{got}");
        }
    }

    #[test]
    fn an_expression_can_read_duration() {
        use std::f64::consts::PI;
        // In a bind, where it's the number the statement says.
        let s = scene(
            "duration 12\nparam theta in 0..2·π\nbind theta = mod(time, duration) / duration·2·π",
        )
        .unwrap();
        assert!((at_time(&s, 3.0, &Expr::sym("theta")) - PI / 2.0).abs() < 1e-12);
        let theta = s.bindings.iter().find(|b| b.id == "theta").unwrap();
        let mut named = false;
        theta.expr.visit_syms(&mut |n| named |= n == DURATION);
        assert!(
            !named,
            "folded to a number before anything downstream sees it"
        );
        // In a `let`, written before the statement, and where a constant is demanded.
        let s = scene(
            "let fifth = duration / 5\nposter { time: fifth }\nduration 10\npause duration / 2",
        )
        .unwrap();
        assert_eq!(s.poster.unwrap().time, Some(2.0));
        assert_eq!(s.duration, Some(10.0));
        // With a duration, beats with lengths can take a share of it.
        let s = scene("duration 6\nbeat a for duration / 3\nbeat b for duration / 3").unwrap();
        assert_eq!(s.beat_lengths, vec![2.0, 2.0]);
    }

    #[test]
    fn duration_needs_a_statement_and_cannot_read_itself() {
        let message = |src: &str| scene(src).unwrap_err().message;
        for src in [
            "let a = duration",
            "param a in 0..1\nbind a = time / duration",
            // A pause alone, and steps, add up to nothing.
            "pause 2\nlet a = duration",
            "let P = (0, 0)\nbeat \"One.\" {\n  dot P\n}\nlet a = duration",
        ] {
            let got = message(src);
            assert!(got.contains(NO_DURATION), "{src}\n{got}");
        }
        let got = message("duration duration");
        assert!(
            got.contains("`duration` can't be worked out from itself"),
            "{got}"
        );
        for src in [
            "duration p\nlet p = duration / 2",
            "let p = duration / 2\nduration p",
        ] {
            let got = message(src);
            assert!(
                got.contains("is defined in terms of itself"),
                "{src}\n{got}"
            );
        }
        // A beat's length can't push past the duration it reads.
        let got = message("duration 4\nbeat a for duration\nbeat b for 1");
        assert!(got.contains("more than the `duration` of 4"), "{got}");
    }

    #[test]
    fn a_duration_of_infinity_is_time_that_runs_on() {
        for src in [
            "duration ∞",
            "duration infinity",
            "duration ∞\nlet a = time",
        ] {
            let s = scene(src).unwrap();
            assert!(s.endless, "{src}");
            assert_eq!(s.duration, None, "{src}");
        }
        // A figure that names something `infinity` reads its own.
        let s = scene("let infinity = 5\nduration infinity").unwrap();
        assert!(!s.endless);
        assert_eq!(s.duration, Some(5.0));
        // There's no length to read, and `∞` is a duration and nothing else.
        let message = |src: &str| scene(src).unwrap_err().message;
        for src in [
            "duration ∞\nlet a = duration",
            "let a = duration\nduration ∞",
        ] {
            let got = message(src);
            assert!(got.contains(ENDLESS_DURATION), "{src}\n{got}");
        }
        let got = message("let a = ∞");
        assert!(got.contains(INFINITY_ONLY_DURATION), "{got}");
        // Beats that are moves play once and hold, and add up to no length.
        let s = scene("duration ∞\nbeat a for 2\nbeat b for 1").unwrap();
        assert!(s.endless);
        assert_eq!(s.duration, None);
        assert_eq!(s.beat_lengths, vec![2.0, 1.0]);
        assert_eq!(at_time(&s, 100.0, &Expr::sym(BEAT_PARAM)), 2.0);
        // The IR says so only for such a figure.
        assert_eq!(s.to_json()["endless"], serde_json::json!(true));
        assert!(
            scene("duration 3")
                .unwrap()
                .to_json()
                .get("endless")
                .is_none()
        );
    }

    #[test]
    fn duration_is_what_beats_with_lengths_add_up_to_when_none_is_stated() {
        let value = |s: &Scene, id: &str| {
            let binding = s.bindings.iter().find(|b| b.id == id).unwrap();
            binding.expr.clone()
        };
        // Read after the beats, before them, and between them: the same number, the scene's own.
        for src in [
            "pause 0.5\nbeat a for 1\npause 0.25\nbeat b for 2\nlet half = duration / 2",
            "let half = duration / 2\npause 0.5\nbeat a for 1\npause 0.25\nbeat b for 2",
            "pause 0.5\nbeat a for 1\nlet half = duration / 2\npause 0.25\nbeat b for 2",
            // A pause can be the last of them.
            "let half = duration / 2\npause 0.5\nbeat a for 1\nbeat b for 2\npause 0.25",
        ] {
            let s = scene(src).unwrap();
            assert_eq!(s.duration, Some(3.75), "{src}");
            assert_eq!(value(&s, "half"), div(num(3.75), num(2.0)), "{src}");
            // Reading it early doesn't move a beat: `a` is still the first.
            assert_eq!(value(&s, "a"), progress(0), "{src}");
        }
        // A beat's progress still reads as itself beside it.
        let s = scene("beat a for 2\nparam p in 0..9\nbind p = a·duration").unwrap();
        assert_eq!(s.duration, Some(2.0));
        // A statement wins, and what's left over is a hold at the end.
        let s = scene("duration 6\nbeat a for 2\nlet d = duration").unwrap();
        assert_eq!(value(&s, "d"), num(6.0));
        // And a figure's own `duration` is still the figure's.
        let s = scene("let duration = 9\nbeat a for 2\nlet d = duration").unwrap();
        assert_eq!(s.duration, Some(2.0));
        assert_eq!(value(&s, "d"), Expr::sym("duration"));
    }

    #[test]
    fn a_length_cannot_read_the_duration_it_adds_up_to() {
        let from_itself = "is working it out from itself";
        for (src, line) in [
            // The last beat, an earlier one, and a pause.
            ("beat a for 1\nbeat b for duration", 2),
            ("beat a for duration\nbeat b for 1", 1),
            ("beat a for 1\npause duration / 4\nbeat b for 1", 2),
            ("beat a for 1\npause duration / 4", 2),
            // Through a `let`, written before or after, the error is where `duration` is read.
            (
                "let quarter = duration / 4\nbeat a for quarter\nbeat b for 1",
                1,
            ),
            (
                "beat a for quarter\nbeat b for 1\nlet quarter = duration / 4",
                3,
            ),
        ] {
            let err = scene(src).unwrap_err();
            assert!(err.message.contains(from_itself), "{src}\n{err}");
            assert_eq!(err.line, line, "{src}\n{err}");
        }
        // A beat with a block holds marks, so it can't come early for a `let` above it.
        let err =
            scene("let P = (0, 0)\nlet d = duration\nbeat a for 1 {\n  dot P\n}").unwrap_err();
        assert!(
            err.message
                .contains("Say the figure's `duration`, or read it after its beats"),
            "{err}"
        );
        assert_eq!(err.line, 2);
        // A mark that reads it says where it is, as a `let` does.
        let err = scene(
            "let P = (0, 0)\nbeat a for 1 {\n  label c = \"x\" at (duration, 0)\n}\nbeat b for 1 {\n  dot P\n}",
        )
        .unwrap_err();
        assert!(
            err.message
                .contains("Say the figure's `duration`, or read it after its beats"),
            "{err}"
        );
        assert_eq!(err.line, 3);
        // Read after the block, it's the sum.
        let s = scene("let P = (0, 0)\nbeat a for 1 {\n  dot P\n}\nlet d = duration").unwrap();
        assert_eq!(s.duration, Some(1.0));
    }

    #[test]
    fn a_figure_can_take_the_name_duration() {
        // With no `duration` statement, the name is free for a figure's own value, as `pi` is.
        let s = scene("let duration = 3\nposter { time: duration }").unwrap();
        assert_eq!(s.duration, None);
        assert_eq!(s.poster.unwrap().time, Some(3.0));
        let s = scene("param duration = 2 in 0..5\nlet twice = 2·duration").unwrap();
        assert!(s.params.iter().any(|p| p.id == DURATION));
        let s = scene("fn duration(x) = 2·x\nlet four = duration(2)").unwrap();
        assert!(s.bindings.iter().any(|b| b.id == "four"));
        // With one, the name is the figure's length, and taking it is an error at the later of the two.
        let after = "`duration` is this figure's length, set by its `duration` statement on line 1; give this another name";
        for src in [
            "duration 12\nlet duration = 3",
            "duration 12\nparam duration = 2 in 0..5",
            "duration 12\nfn duration(x) = x",
            "duration 12\nbeat duration for 1",
        ] {
            let err = scene(src).unwrap_err();
            assert!(err.message.contains(after), "{src}\n{err}");
            assert_eq!(err.line, 2, "{src}");
        }
        let err = scene("let duration = 3\nposter { time: 1 }\nduration 12").unwrap_err();
        assert!(
            err.message.contains(
                "`duration` is defined on line 1, and it's this figure's length, set by this statement; give that another name"
            ),
            "{err}"
        );
        assert_eq!(err.line, 3);
    }

    #[test]
    fn a_constant_is_a_finite_number() {
        let message = |src: &str| scene(src).unwrap_err();
        // `duration` is more: a positive number, said at its statement's line.
        for (src, this) in [
            ("let a = 1\nduration 0/0", "NaN"),
            ("let a = 1\nduration 1/0", "inf"),
            ("let a = 1\nduration sqrt(-1)", "NaN"),
            ("let a = 1\nduration 0", "0"),
            ("let a = 1\nduration -3", "-3"),
        ] {
            let err = message(src);
            assert_eq!(
                err.message,
                format!("`duration` must be a positive number, and this is {this}"),
                "{src}"
            );
            assert_eq!(err.line, 2, "{src}");
        }
        // So nothing downstream, a mark or a style, is handed one that isn't.
        let err = message("duration 0/0\ncurve c = implicit (x, y): x² + y² = 1 + 0·duration");
        assert!(err.message.contains("positive number"), "{err}");
        let cases = [
            (
                "duration (1, 2)",
                "`duration` must be a number, and this is a point",
            ),
            (
                "pause sqrt(-1)",
                "a pause must be a finite number, and this is NaN",
            ),
            (
                "beat a for 1/0",
                "a beat's length must be a finite number, and this is inf",
            ),
            (
                "param p in 0..1 step sqrt(-1)",
                "a param's step must be a finite number, and this is NaN",
            ),
            (
                "poster { time: 1/0 }",
                "a poster's value must be a finite number, and this is inf",
            ),
            (
                "viewport { x: -1..sqrt(-1), y: -1..1 }",
                "a viewport bound must be a finite number, and this is NaN",
            ),
            (
                "let P = (1, 1)\nviewport { fit: P, pad: 1/0 }",
                "a viewport's pad must be a finite number, and this is inf",
            ),
        ];
        for (src, want) in cases {
            let err = message(src);
            assert_eq!(err.message, want, "{src}");
        }
    }

    #[test]
    fn an_error_through_a_let_has_the_line_of_what_needs_the_constant() {
        let err = scene("param a in 0..1\nlet k = a\n\npause k").unwrap_err();
        assert_eq!(err.line, 4, "{err}");
        let err =
            scene("param a in 0..1\nlet P = (1, 1)\nviewport { fit: P, pad: a }").unwrap_err();
        assert_eq!(err.line, 3, "{err}");
        assert!(
            err.message
                .contains("a viewport's pad must be constant, and `a` is a param"),
            "{err}"
        );
        let err = scene("param a in 0..1\n\nviewport { x: -a..1, y: -1..1 }").unwrap_err();
        assert_eq!(err.line, 3, "{err}");
    }

    #[test]
    fn a_local_name_can_be_duration() {
        // A function's parameter is local, as any parameter is, and shadows the figure's.
        let s = scene("duration 3\nfn f(duration) = 2·duration\nposter { time: f(5) }").unwrap();
        assert_eq!(s.poster.unwrap().time, Some(10.0));
        // So is a group's.
        let s =
            scene("duration 3\ngroup g(duration) {\n  let P = (duration, 0)\n  dot P\n}\nuse g(2)")
                .unwrap();
        let x = s.bindings.iter().find(|b| b.id.ends_with("P.x")).unwrap();
        assert_eq!(at_time(&s, 0.0, &Expr::sym(&x.id)), 2.0);
    }

    #[test]
    fn a_figure_says_its_duration_once() {
        let err = scene("duration 12\nlet a = 1\nduration 6").unwrap_err();
        assert!(
            err.message.contains("`duration` is already set, on line 1"),
            "{err}"
        );
        assert_eq!(err.line, 3);
    }

    #[test]
    fn errors_name_their_line() {
        let err = scene("let a = 1\nlet b = frob(1)").unwrap_err();
        assert!(err.message.contains("unknown function `frob`"), "{err}");
        assert_eq!(err.line, 2);
        let err = scene("fn f(x) = f(x)\nlet a = f(1)").unwrap_err();
        assert!(err.message.contains("recurse"), "{err}");
    }

    #[test]
    fn point_algebra_expands_symbolically() {
        let s = scene(
            "let P = (1, 2)
             let Q = 2 * P + (P.y, -P.x)",
        )
        .unwrap();
        let ids: Vec<&str> = s.bindings.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["P.x", "P.y", "Q.x", "Q.y"]);
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("Q.x"), Some(4.0));
        assert_eq!(env.get("Q.y"), Some(3.0));
    }

    #[test]
    fn functions_inline_with_their_own_scope() {
        let s = scene(
            "fn on(t) = (cos(t), sin(t))
             fn scale(p, k) = p * k
             let P = scale(on(0), 3)",
        )
        .unwrap();
        assert_eq!(env_of(&s, 0.0).get("P.x"), Some(3.0));
        let err = scene("fn f(x) = y\nlet y = 1\nlet a = f(1)").err();
        // Bodies see globals known when they're called, not the caller's locals.
        assert!(err.is_none());
    }

    #[test]
    fn a_bind_replaces_the_default_with_a_time_expression() {
        let s = scene("param a = 1 in 0..2\nbind a = time * 2").unwrap();
        assert_eq!(s.params[0].range, [0.0, 2.0]);
        assert_eq!(env_of(&s, 0.75).get("a"), Some(1.5));
        // Time drives it as far as its range goes, as a reader's hand would.
        assert_eq!(env_of(&s, 3.0).get("a"), Some(2.0));
        let err = scene("let a = 1\nbind a = time").unwrap_err();
        assert!(err.message.contains("isn't a param"), "{err}");
    }

    #[test]
    fn each_form_keeps_its_own_representation() {
        let s = scene(
            "curve a = implicit (x, y): x = 0
             curve b = sdf (x, y): x
             curve c = parametric (t): (t, t) for t in 0..1
             segment d = (0, 0), (1, 1)
             region e = (0, 0), (t, 1) for t in 0..1
             path g = (0, 0), (t, 1) for t in 0..1
             let P = (0, 0)
             dot P
             label f = \"F\" at P",
        )
        .unwrap();
        let kinds: Vec<&str> = s
            .marks
            .iter()
            .map(|m| match m.form {
                Form::Field { exact: false, .. } => "implicit",
                Form::Field { exact: true, .. } => "sdf",
                Form::Parametric(_) => "parametric",
                Form::Polyline { .. } => "polyline",
                Form::Region(_) => "region",
                Form::Path(_) => "path",
                Form::Dot(_) => "dot",
                Form::Arrow { .. } => "arrow",
                Form::Many { .. } => "many",
                Form::Outline { .. } => "outline",
                Form::Term { .. } => "term",
                Form::Label { .. } => "label",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "implicit",
                "sdf",
                "parametric",
                "polyline",
                "region",
                "path",
                "dot",
                "label"
            ]
        );
    }

    /// A path's points as numbers, when it's a line through points.
    fn line_through(s: &Scene, id: &str) -> Vec<[f64; 2]> {
        let env = env_with(s, &[]);
        let mark = s.marks.iter().find(|m| m.id == id).unwrap();
        let Form::Polyline { points, closed } = &mark.form else {
            panic!("{id} is {:?}", mark.form);
        };
        assert!(!closed);
        points
            .iter()
            .map(|p| {
                [
                    eval::real(&p[0], &env).unwrap(),
                    eval::real(&p[1], &env).unwrap(),
                ]
            })
            .collect()
    }

    #[test]
    fn a_path_is_open_unless_it_says_closed() {
        let s = scene(
            "let A = (0, 0)
             let B = (1, 0)
             let closed = (2, 2)
             path line = A, B, (1, 1)
             path named = A, B,
               closed, A
             path mixed = A, (cos(t), sin(t)) for t in 0..1, B
             path shut = A, (cos(t), sin(t)) for t in 0..1, closed
             path corners = A, B, (1, 1),
               closed
             region r = A, (cos(t), sin(t)) for t in 0..1",
        )
        .unwrap();
        let form = |id: &str| &s.marks.iter().find(|m| m.id == id).unwrap().form;
        // A line through points keeps the form a segment has.
        assert_eq!(line_through(&s, "line").len(), 3);
        // A point can be named `closed`: the word ends a path only as the last thing on its line.
        assert_eq!(line_through(&s, "named")[2], [2.0, 2.0]);
        assert!(matches!(form("mixed"), Form::Path(parts) if parts.len() == 3));
        // Closed, it's what a region is, with or without an arc.
        assert_eq!(form("shut"), form("r"));
        assert!(matches!(form("corners"), Form::Region(parts) if parts.len() == 3));
        // A path's type is the one its form has.
        let is = |id: &str, kind: &str| {
            let mark = s.marks.iter().find(|m| m.id == id).unwrap();
            mark.tags.iter().any(|t| t == kind)
        };
        assert!(is("line", "segment") && is("mixed", "segment"));
        assert!(is("shut", "region") && is("r", "region"));
        let err = scene("region r = (0, 0), (1, 0), (1, 1), closed").unwrap_err();
        assert!(err.message.contains("closed already"), "{err}");
    }

    #[test]
    fn a_paths_piece_can_be_a_point_for_each_value_of_a_list() {
        let s = scene(
            "let N = 3
             sequence v_0 = (1, 0), v_{n+1} = 2·v_n for n in 0..N-1
             path terms = v_j for j in {0, 1, …, N}
             path typed = v_j for j in {0, ..., N}
             path evens = (k, k²) for k in {0, 2, …, 6}
             path down = (k, 0) for k in {1, 0.5, …, -1}
             path turns = (cos(a), sin(a)) for a in {0, π/2, …, 2·π}
             path picked = (k, 1) for k in {5, -1, 2}
             path between = (9, 9), v_j for j in {1, …, 2}, (8, 8)",
        )
        .unwrap();
        // Each term of the sequence by its own name, not a choice among them all.
        let Form::Polyline { points, .. } = &s.marks[0].form else {
            panic!()
        };
        assert_eq!(points[2][0], Expr::sym("v_2.x"));
        assert_eq!(
            line_through(&s, "terms"),
            [[1.0, 0.0], [2.0, 0.0], [4.0, 0.0], [8.0, 0.0]]
        );
        assert_eq!(line_through(&s, "typed"), line_through(&s, "terms"));
        assert_eq!(
            line_through(&s, "evens"),
            [[0.0, 0.0], [2.0, 4.0], [4.0, 16.0], [6.0, 36.0]]
        );
        let xs = |id: &str| -> Vec<f64> { line_through(&s, id).iter().map(|p| p[0]).collect() };
        assert_eq!(xs("down"), [1.0, 0.5, 0.0, -0.5, -1.0]);
        // A step that isn't a whole number, with no index to convert: the last value is the one
        // written, so the circle comes back to where it began as nearly as cos can say.
        let turns = line_through(&s, "turns");
        assert_eq!(turns.len(), 5);
        assert!(near(turns[4][0], 1.0) && near(turns[1][1], 1.0));
        assert_eq!(xs("picked"), [5.0, -1.0, 2.0]);
        assert_eq!(xs("between"), [9.0, 2.0, 4.0, 8.0]);
    }

    #[test]
    fn a_list_that_cannot_be_counted_says_why() {
        let message = |doc: &str| scene(doc).unwrap_err().message;
        // A list ends on one of its values, and says so where it wouldn't.
        let short = message("path p = (k, 0) for k in {0, 0.4, …, 1}");
        assert!(
            short.contains("passes 1") && short.contains("0.8"),
            "{short}"
        );
        let away = message("path p = (k, 0) for k in {0, 1, …, -3}");
        assert!(away.contains("away from -3"), "{away}");
        let still = message("path p = (k, 0) for k in {2, 2, …, 5}");
        assert!(still.contains("no step"), "{still}");
        // What a reader can change isn't a list's value: the path would have to change its form.
        let moved = message("param n = 3 in 1..5\npath p = (k, 0) for k in {0, 1, …, n}");
        assert!(
            moved.contains("must be constant") || moved.contains("`n`"),
            "{moved}"
        );
        // A range is every value between its ends, so it's an arc and has no braces.
        let ranged = message("path p = (k, 0) for k in {0..3}");
        assert!(ranged.contains("A range has no braces"), "{ranged}");
        let shape = message("path p = (k, 0) for k in {0, 1, 2, …, 9}");
        assert!(shape.contains("the second value shows the step"), "{shape}");
        let open = message("path p = (k, 0) for k in {0, 1, …}");
        assert!(open.contains("the second value shows the step"), "{open}");
        // A sequence has only the terms it has.
        let past = message(
            "sequence v_0 = (1, 0), v_{n+1} = 2·v_n for n in 0..2\n\
             path p = v_j for j in {0, …, 5}",
        );
        assert!(past.contains("terms 0 to 3"), "{past}");
    }

    #[test]
    fn constructions_lower_to_named_scalars() {
        let s = scene(
            "let O = (0, 0)
             let A = (1, 0)
             let B = midpoint(O, A)
             curve c = circle(O, A)
             curve g = ray(O, B)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("B.x"), Some(0.5));
        assert_eq!(env.get("c.r"), Some(1.0));
        assert_eq!(env.get("g.bx"), Some(0.5));
        // A circle is drawn as an exact field, and a ray as a line.
        assert!(matches!(s.marks[0].form, Form::Field { exact: true, .. }));
        assert!(matches!(s.marks[1].form, Form::Polyline { .. }));
        assert!(s.marks[0].tags.contains(&"circle".to_string()));
        assert!(s.marks[1].tags.contains(&"ray".to_string()));
    }

    fn point_at(env: &Env, name: &str) -> (f64, f64) {
        (
            env.get(&format!("{name}.x")).unwrap(),
            env.get(&format!("{name}.y")).unwrap(),
        )
    }

    fn absent(env: &Env, name: &str) -> bool {
        env.is_absent(&format!("{name}.x")) && env.is_absent(&format!("{name}.y"))
    }

    #[test]
    fn intersections_follow_the_documented_order() {
        let s = scene(
            "let O = (0, 0)
             let R = (3, 0)
             curve c = circle(O, (1, 0))
             curve a = line((-3, 0), R)
             curve g = ray(O, R)
             let first = intersect(c, a)
             let second = intersect(c, a, 1)
             let behind = intersect(c, g, 0)
             let from_inside = intersect(c, g, 1)
             curve d = circle((1, 0), (1, 1))
             let left = intersect(c, d, 0)
             let right = intersect(c, d, 1)
             let meet = intersect(line((0, -1), (0, 1)), a)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(point_at(&env, "first"), (-1.0, 0.0));
        assert_eq!(point_at(&env, "second"), (1.0, 0.0));
        // A ray from inside meets the circle once: root 1. Root 0 is behind its start.
        assert!(absent(&env, "behind"));
        assert_eq!(point_at(&env, "from_inside"), (1.0, 0.0));
        // Left of the line between the centers (from c's center, facing +x) is up.
        assert!(point_at(&env, "left").1 > 0.0 && point_at(&env, "right").1 < 0.0);
        assert!(near(point_at(&env, "left").0, 0.5));
        assert!(near(point_at(&env, "meet").0, 0.0) && near(point_at(&env, "meet").1, 0.0));
    }

    #[test]
    fn a_line_that_misses_a_circle_has_no_points() {
        let s = scene(
            "curve c = circle((0, 0), (1, 0))
             curve l = line((-2, 2), (2, 2))
             let a = intersect(c, l, 0)
             let b = intersect(c, l, 1)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert!(absent(&env, "a") && absent(&env, "b"));
    }

    /// Tangent by construction, at many angles, so rounding lands on both sides of zero.
    #[test]
    fn a_tangent_line_touches_at_every_angle() {
        let s = scene(
            "param a in 0..7
             let O = (0, 0)
             let T = (cos(a), sin(a))
             curve c = circle(O, T)
             curve r = line(O, T)
             curve t = perpendicular(T, r)
             let first = intersect(c, t, 0)
             let second = intersect(c, t, 1)",
        )
        .unwrap();
        for i in 0..2000 {
            let mut env = Env::new(0.0);
            env.set("a", i as f64 * 0.0035);
            for b in s.bindings.iter().filter(|b| b.id != "a") {
                env.set(&b.id, eval::real(&b.expr, &env).unwrap());
            }
            for name in ["first", "second"] {
                let (x, y) = point_at(&env, name);
                let (tx, ty) = point_at(&env, "T");
                assert!((x - tx).hypot(y - ty) < 1e-6, "{name} at step {i}");
            }
        }
    }

    /// As a ray's start passes into a circle, root 0 goes and root 1 stays put.
    #[test]
    fn roots_keep_their_place_as_a_rays_start_moves() {
        let s = scene(
            "param a in -3..3
             curve c = circle((0, 0), (1, 0))
             curve g = ray((a, 0), (a + 1, 0))
             let near = intersect(c, g, 0)
             let far = intersect(c, g, 1)",
        )
        .unwrap();
        let at = |a: f64| {
            let mut env = Env::new(0.0);
            env.set("a", a);
            for b in s.bindings.iter().filter(|b| b.id != "a") {
                match eval::real(&b.expr, &env) {
                    Ok(v) => env.set(&b.id, v),
                    Err(_) => env.set_absent(&b.id),
                }
            }
            env
        };
        let outside = at(-2.0);
        assert_eq!(point_at(&outside, "near"), (-1.0, 0.0));
        assert_eq!(point_at(&outside, "far"), (1.0, 0.0));
        let inside = at(0.0);
        assert!(absent(&inside, "near"));
        assert_eq!(point_at(&inside, "far"), (1.0, 0.0));
        let past = at(2.0);
        assert!(absent(&past, "near") && absent(&past, "far"));
        // A start exactly on the circle still counts.
        assert_eq!(point_at(&at(-1.0), "near"), (-1.0, 0.0));
    }

    #[test]
    fn rays_only_meet_what_is_ahead_of_them() {
        let s = scene(
            "curve up = line((0, -1), (0, 1))
             curve away = ray((1, 0), (2, 0))
             curve toward = ray((1, 0), (0.5, 0))
             let missed = intersect(away, up)
             let hit = intersect(toward, up)
             let other_order = intersect(up, away)
             let as_line = intersect(line((1, 0), (2, 0)), up)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert!(absent(&env, "missed") && absent(&env, "other_order"));
        assert_eq!(point_at(&env, "hit"), (0.0, 0.0));
        assert_eq!(point_at(&env, "as_line"), (0.0, 0.0));
    }

    #[test]
    fn parallel_lines_do_not_meet() {
        let s = scene(
            "let a = intersect(line((0, 0), (1, 1)), line((0, 1), (3, 4)))
             let b = intersect(line((0, 0), (1, 1)), line((0, 1), (3, 4.001)))",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert!(absent(&env, "a"));
        assert!(!absent(&env, "b"));
    }

    #[test]
    fn circles_meet_only_when_they_cross_or_touch() {
        let s = scene(
            "let O = (0, 0)
             curve c = circle(O, (1, 0))
             let apart = intersect(c, circle((3, 0), (4, 0)))
             let nested = intersect(c, circle((0.1, 0), (0.3, 0)))
             let same = intersect(c, circle(O, (0, 1)))
             let outer = intersect(c, circle((2, 0), (3, 0)))
             let inner = intersect(c, circle((0.5, 0), (1, 0)), 1)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        for name in ["apart", "nested", "same"] {
            assert!(absent(&env, name), "{name}");
        }
        assert_eq!(point_at(&env, "outer"), (1.0, 0.0));
        assert_eq!(point_at(&env, "inner"), (1.0, 0.0));
    }

    #[test]
    fn two_points_in_one_place_make_no_line() {
        let s = scene(
            "let A = (1, 1)
             curve l = line(A, A)
             let across = mirror((0, 0), l)
             curve square_corner = line((0, 0), (1, 0))
             rightangle m = A, A, (2, 2) size 0.1",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert!(env.is_absent("l.ax"));
        // Whatever is built from something absent is absent.
        assert!(absent(&env, "across"));
        assert!(!env.is_absent("square_corner.ax"));
        match &s.marks[2].form {
            Form::Polyline { points, .. } => {
                assert!(eval::real(&points[0][0], &env).unwrap_err().absent);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn exists_and_otherwise_see_absence() {
        let s = scene(
            "curve c = circle((0, 0), (1, 0))
             curve l = line((-2, 2), (2, 2))
             curve h = line((-2, 0), (2, 0))
             let none = intersect(c, l)
             let some = intersect(c, h, 1)
             let a = exists(none)
             let b = exists(some)
             let c_x = exists(c)
             let d = dist(none, some)
             let e = exists(d)
             let f = otherwise(none, (7, 8))
             let g = otherwise(some, (7, 8))
             let half = otherwise((none.x, 2), (7, 8))
             let number = otherwise(d, 9)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("a"), Some(0.0));
        assert_eq!(env.get("b"), Some(1.0));
        assert_eq!(env.get("c_x"), Some(1.0));
        assert!(env.is_absent("d"));
        assert_eq!(env.get("e"), Some(0.0));
        assert_eq!(point_at(&env, "f"), (7.0, 8.0));
        assert_eq!(point_at(&env, "g"), (1.0, 0.0));
        // A value is all there or not: no mix of one's x and the other's y.
        assert_eq!(point_at(&env, "half"), (7.0, 8.0));
        assert_eq!(env.get("number"), Some(9.0));
        let err = scene("let a = otherwise((0, 0), 1)").unwrap_err();
        assert!(err.message.contains("two of one kind"), "{err}");
    }

    #[test]
    fn a_field_needs_partial_values_named_first() {
        let err = scene(
            "curve c = circle((0, 0), (1, 0))
             curve l = line((0, 0), (1, 0))
             curve f = sdf (x, y): x - intersect(c, l).x",
        );
        // `.x` on a call isn't syntax, so a function carries it, as a figure would write it.
        assert!(err.is_err());
        let err = scene(
            "fn first(p) = p.x
             curve c = circle((0, 0), (1, 0))
             curve f = sdf (x, y): x - first(intersect(c, line((0, 0), (1, 0))))",
        )
        .unwrap_err();
        assert!(err.message.contains("with `let` first"), "{err}");
        assert_eq!(err.line, 3);
        let named = scene(
            "curve c = circle((0, 0), (1, 0))
             let P = intersect(c, line((0, 0), (1, 0)))
             curve f = sdf (x, y): x - P.x",
        );
        assert!(named.is_ok());
    }

    #[test]
    fn solve_finds_one_unknown() {
        let s = scene(
            "solve x from 1: cos(x) = x
             let twice = 2·x",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        let x = env.get("x").unwrap();
        assert!((x - 0.7390851332151607).abs() < 1e-12, "{x}");
        assert!((env.get("twice").unwrap() - 2.0 * x).abs() < 1e-15);
    }

    /// The unknowns are the right point of two: which one is the start's business.
    #[test]
    fn solve_finds_several_unknowns_from_a_start() {
        let doc = |start: &str| {
            format!(
                "fn circle_eq(x, y) = x² + y²
                 solve (a, b) from {start}: circle_eq(a, b) = 4, a = b"
            )
        };
        let env = env_of(&scene(&doc("1, 2")).unwrap(), 0.0);
        let root = 2f64.sqrt();
        assert!(near(env.get("a").unwrap(), root) && near(env.get("b").unwrap(), root));
        let env = env_of(&scene(&doc("-1, -2")).unwrap(), 0.0);
        assert!(near(env.get("a").unwrap(), -root) && near(env.get("b").unwrap(), -root));
    }

    #[test]
    fn solve_follows_a_param() {
        let s = scene(
            "param c = 2 in 0..9
             solve x from 1: x² = c",
        )
        .unwrap();
        for value in [2.0, 9.0, 0.25] {
            let inputs = crate::frame::Inputs {
                time: 0.0,
                params: vec![("c".to_string(), value)],
            };
            let x = eval::scene_env(&s, &inputs, None)
                .unwrap()
                .get("x")
                .unwrap();
            assert!(near(x, value.sqrt()), "{value}: {x}");
        }
    }

    /// No answer isn't a number: what depends on it just isn't there.
    #[test]
    fn a_system_with_no_solution_is_absent() {
        let s = scene(
            "solve x from 1: x² = -1
             let y = x + 1
             let there = exists(y)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert!(env.is_absent("x") && env.is_absent("y"));
        assert_eq!(env.get("there"), Some(0.0));
        // Singular at its start, as x = 0 is for x² = 1, it has nowhere to go.
        let s = scene("solve x from 0: x² = 1").unwrap();
        assert!(env_of(&s, 0.0).is_absent("x"));
    }

    #[test]
    fn solve_says_what_is_wrong() {
        let err = scene("solve (a, b) from 1, 2: a = 1").unwrap_err();
        assert!(err.message.contains("for each unknown"), "{err}");
        let err = scene("solve a from 1, 2: a = 1").unwrap_err();
        assert!(err.message.contains("for each unknown"), "{err}");
        let err = scene("let a = 1\nsolve a from 1: a = 2").unwrap_err();
        assert!(err.message.contains("already defined"), "{err}");
        let err = scene("solve a from nope: a = 2").unwrap_err();
        assert!(err.message.contains("unknown name"), "{err}");
        let err = scene("solve a from 1: snap(a) = 0.5").unwrap_err();
        assert!(err.message.contains("can't differentiate `Snap`"), "{err}");
    }

    #[test]
    fn collections_are_one_mark_with_their_own_variables() {
        let s = scene(
            "param n = 3 in 0..9
             fn at(i, j) = (i, j)
             dots d = at(i, j) for i in 1..n, j in 0..i
             circles c = circle(at(i, 0), at(i, 1)) for i in 0..n",
        )
        .unwrap();
        assert_eq!(s.marks.len(), 2);
        assert!(s.marks[0].tags.contains(&"dots".to_string()));
        assert!(s.marks[1].tags.contains(&"circles".to_string()));
        let Form::Many { vars, .. } = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(vars.len(), 2);
        let s = scene("dots d = z·2 for i in 0..3 with z = (i, 0)\ncircles c = circle((0, 0), (k, 0)) for i in 0..3 with k = i + 1").unwrap();
        let Form::Many { lets, .. } = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(
            lets.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["z.x", "z.y", "self.x", "self.y"]
        );
        let err =
            scene("dots d = (0, 0) for i in 0..1 with c = circle((0, 0), (1, 0))").unwrap_err();
        assert!(err.message.contains("names a number or a point"), "{err}");
        // Variables only exist in their own collection.
        assert!(scene("dots d = (n, 0) for n in 0..1\nlet x = n").is_err());
        let err = scene("dots d = circle((0, 0), (1, 0)) for i in 0..1").unwrap_err();
        assert!(err.message.contains("needs a point"), "{err}");
        let err = scene("circles c = (i, 0) for i in 0..1").unwrap_err();
        assert!(err.message.contains("needs a circle"), "{err}");
    }

    /// The value of `P` in a figure, as (re, im).
    fn complex_value(expr: &str) -> (f64, f64) {
        let s = scene(&format!(
            "let z = (3, 4)
             let w = (-2, 0.5)
             let t = 0.7
             let P = {expr}"
        ))
        .unwrap_or_else(|e| panic!("{expr}: {e}"));
        let env = env_of(&s, 0.0);
        (env.get("P.x").unwrap(), env.get("P.y").unwrap())
    }

    /// Each worked out here by hand, independently of how the compiler does it.
    #[test]
    fn a_point_is_a_complex_number() {
        let close = |expr: &str, want: (f64, f64)| {
            let got = complex_value(expr);
            assert!(
                (got.0 - want.0).abs() < 1e-12 && (got.1 - want.1).abs() < 1e-12,
                "{expr}: {got:?}, wanted {want:?}"
            );
        };
        close("i", (0.0, 1.0));
        close("i·i", (-1.0, 0.0));
        close("i²", (-1.0, 0.0));
        close("i·z", (-4.0, 3.0));
        close("z·w", (3.0 * -2.0 - 4.0 * 0.5, 3.0 * 0.5 + 4.0 * -2.0));
        close("z·w / w", (3.0, 4.0));
        close("1 / i", (0.0, -1.0));
        close("1 / z", (3.0 / 25.0, -4.0 / 25.0));
        close("z / 2", (1.5, 2.0));
        close("1 + i", (1.0, 1.0));
        close("i + 1", (1.0, 1.0));
        close("1 - i", (1.0, -1.0));
        close("z - 1", (2.0, 4.0));
        close("2 + 3·i", (2.0, 3.0));
        close("conj(z)", (3.0, -4.0));
        close("z·conj(z)", (25.0, 0.0));
        close("z²", (3.0 * 3.0 - 4.0 * 4.0, 2.0 * 3.0 * 4.0));
        close("z³", (-117.0, 44.0));
        close("z^-1", (3.0 / 25.0, -4.0 / 25.0));
        close("z^0", (1.0, 0.0));
        close("exp(i·pi)", (-1.0, 0.0));
        close("exp(i·t)", (0.7f64.cos(), 0.7f64.sin()));
        close("exp(1 + i·pi / 2)", (0.0, std::f64::consts::E));
        close("exp(ln(z))", (3.0, 4.0));
        close("ln(z)", (5f64.ln(), 4f64.atan2(3.0)));
        close("ln(i)", (0.0, std::f64::consts::FRAC_PI_2));
        close("sqrt(i)", (0.5f64.sqrt(), 0.5f64.sqrt()));
        close("sqrt(z)", (2.0, 1.0));
        close("sqrt(conj(z))", (2.0, -1.0));
        close("sqrt((-4, 0))", (0.0, 2.0));
        close(
            "z^2.5",
            (
                5f64.powf(2.5) * (2.5 * 4f64.atan2(3.0)).cos(),
                5f64.powf(2.5) * (2.5 * 4f64.atan2(3.0)).sin(),
            ),
        );
        close(
            "z^i",
            (
                (-(4f64.atan2(3.0))).exp() * 5f64.ln().cos(),
                (-(4f64.atan2(3.0))).exp() * 5f64.ln().sin(),
            ),
        );
        close("2^i", (2f64.ln().cos(), 2f64.ln().sin()));
        // Scaling and adding points still mean what they did.
        close("z·2", (6.0, 8.0));
        close("z + w", (1.0, 4.5));
    }

    #[test]
    fn a_value_before_parentheses_multiplies_them() {
        let number = |expr: &str| {
            let doc = format!("let a = 5\nfn f(x) = x + 1\nlet v = {expr}");
            let s = scene(&doc).unwrap_or_else(|e| panic!("{expr}: {e}"));
            env_of(&s, 0.0).get("v").unwrap()
        };
        let near = |expr: &str, want: f64| {
            let got = number(expr);
            assert!((got - want).abs() < 1e-12, "{expr}: {got}, wanted {want}");
        };
        use std::f64::consts::{E, PI};
        near("π(1 + 2)", 3.0 * PI);
        near("π (1 + 2)", 3.0 * PI);
        near("2π(1 + 2)", 6.0 * PI);
        near("pi(2)", 2.0 * PI);
        near("e(2)", 2.0 * E);
        near("a(1 + 2)", 15.0);
        near("2 a (3)", 30.0);
        // A power is the parentheses' own.
        near("a(1 + 2)²", 45.0);
        near("a(2)^3", 40.0);
        // Still tighter than `/` when nothing separates them.
        near("1/a(2)", 0.1);
        // A function is still called, with a space or without.
        near("f(2)", 3.0);
        near("f (2)", 3.0);
        near("a f(2)", 15.0);
        // A value times a point scales it.
        let scaled = complex_value("t(3, 4)");
        assert!((scaled.0 - 2.1).abs() < 1e-12 && (scaled.1 - 2.8).abs() < 1e-12);
        assert_eq!(complex_value("i(2)"), (0.0, 2.0));
        // A name that is nothing is still an unknown function.
        let err = scene("let v = sine(2)").unwrap_err().to_string();
        assert!(err.contains("unknown function `sine`"), "{err}");
    }

    /// The numbers against Rust's own functions, and the complex values against Python's `cmath`,
    /// which is how their branches were chosen.
    #[test]
    fn the_standard_functions_take_numbers_and_complex_numbers() {
        let number = |expr: &str| {
            let s = scene(&format!("let v = {expr}")).unwrap_or_else(|e| panic!("{expr}: {e}"));
            env_of(&s, 0.0).get("v").unwrap()
        };
        let near = |expr: &str, want: f64| {
            let got = number(expr);
            assert!((got - want).abs() < 1e-12, "{expr}: {got}, wanted {want}");
        };
        use std::f64::consts::PI;
        near("sec(0.7)", 1.0 / 0.7f64.cos());
        near("csc(0.7)", 1.0 / 0.7f64.sin());
        near("cot(0.7)", 1.0 / 0.7f64.tan());
        for x in [-1.0, -0.6, 0.0, 1e-9, 0.6, 1.0f64] {
            near(&format!("arcsin({x})"), x.asin());
            near(&format!("asin({x})"), x.asin());
        }
        for x in [-30.0, -0.6, 0.0, 0.6, 30.0f64] {
            near(&format!("arctan({x})"), x.atan());
            near(&format!("atan({x})"), x.atan());
            // Between 0 and π, with no jump at 0.
            near(&format!("arccot({x})"), PI / 2.0 - x.atan());
            near(&format!("arcsinh({x})"), x.asinh());
            near(&format!("arsinh({x})"), x.asinh());
        }
        near("arcsec(-2.5)", (1.0 / -2.5f64).acos());
        near("arccsc(-2.5)", (1.0 / -2.5f64).asin());
        near("arccosh(2.5)", 2.5f64.acosh());
        near("arcosh(1)", 0.0);
        near("arccoth(2.5)", (1.0 / 2.5f64).atanh());
        near("arcoth(-2.5)", (1.0 / -2.5f64).atanh());
        near("log(1000)", 3.0);
        near("log(8, 2)", 3.0);
        for (x, up, nearest) in [
            (2.5, 3.0, 3.0),
            (-2.5, -2.0, -3.0),
            (2.4, 3.0, 2.0),
            (-2.4, -2.0, -2.0),
            (7.0, 7.0, 7.0),
            (0.0, 0.0, 0.0),
        ] {
            near(&format!("ceil({x})"), up);
            near(&format!("round({x})"), nearest);
        }
        // Outside its domain a number has no answer, as `sqrt(-1)` has none.
        assert!(number("arcsin(2)").is_nan());
        assert!(number("arccosh(0.5)").is_nan());

        let close = |expr: &str, want: (f64, f64)| {
            let got = complex_value(expr);
            assert!(
                (got.0 - want.0).abs() < 1e-11 && (got.1 - want.1).abs() < 1e-11,
                "{expr}: {got:?}, wanted {want:?}"
            );
        };
        close("sin(z)", (3.853738037919377, -27.016813258003936));
        close("cos(w)", (-0.4692579782290534, 0.473830620416407));
        close("tan(w)", (0.8508781211449379, 1.3212865837711916));
        close("sec(w)", (-1.0551797842192612, -1.0654618887767002));
        close("csc(w)", (-0.9335239832066441, 0.19743230162838601));
        close("cot(w)", (0.3445141070170653, -0.5349789308356446));
        close("arcsin(z)", (0.6339838656391767, 2.305509031243477));
        close("arcsin(w)", (-1.2930420702371825, 1.3618009008578458));
        close("arccos(z)", (0.9368124611557198, -2.305509031243477));
        close("arccos(w)", (2.863838397032079, -1.3618009008578458));
        close("arctan(z)", (1.4483069952314644, 0.15899719167999918));
        close("arctan(w)", (-1.1265564408348223, 0.09641562020299617));
        close("arccot(w)", (2.697352767629719, -0.09641562020299617));
        close("arcsec(w)", (2.056103667268239, 0.13261586085051183));
        close("arccsc(w)", (-0.4853073404733425, -0.13261586085051183));
        close("arcsinh(z)", (2.2999140408792695, 0.9176168533514786));
        close("arcsinh(w)", (-1.4657153519472905, 0.22101863562288385));
        close("arccosh(z)", (2.305509031243477, 0.9368124611557198));
        close("arccosh(w)", (1.3618009008578458, 2.863838397032079));
        close("arccoth(w)", (-0.500370000052531, -0.14924946579308962));
        close("log(z)", (0.6989700043360187, 0.4027191962733731));
        // A number that leaves the real line has to be written as a complex one, as with `sqrt`.
        // Right of 1 is arcsin's cut, and on it the value is the one just below the real axis.
        close("arcsin(2 + 0·i)", (PI / 2.0, -(2f64.acosh())));
        // And each undoes its function.
        close("sin(arcsin(w))", (-2.0, 0.5));
        close("tan(arctan(z))", (3.0, 4.0));
        close("cosh(arccosh(w))", (-2.0, 0.5));
    }

    #[test]
    fn hyperbolic_functions_take_numbers_and_complex_numbers() {
        let number = |expr: &str| {
            let s = scene(&format!("let v = {expr}")).unwrap();
            env_of(&s, 0.0).get("v").unwrap()
        };
        let near = |a: f64, b: f64, what: &str| assert!((a - b).abs() < 1e-12, "{what}: {a} {b}");
        near(number("sinh(0.7)"), 0.7f64.sinh(), "sinh");
        near(number("cosh(0.7)"), 0.7f64.cosh(), "cosh");
        near(number("tanh(0.7)"), 0.7f64.tanh(), "tanh");
        near(number("coth(0.7)"), 1.0 / 0.7f64.tanh(), "coth");
        near(number("sech(0.7)"), 1.0 / 0.7f64.cosh(), "sech");
        near(number("csch(0.7)"), 1.0 / 0.7f64.sinh(), "csch");
        near(number("arctanh(0.7)"), 0.7f64.atanh(), "arctanh");
        // cosh(iy) = cos y, sinh(iy) = i·sin y, and coth(iy) = −i·cot y.
        let close = |expr: &str, want: (f64, f64)| {
            let got = complex_value(expr);
            assert!(
                (got.0 - want.0).abs() < 1e-12 && (got.1 - want.1).abs() < 1e-12,
                "{expr}: {got:?}, wanted {want:?}"
            );
        };
        close("cosh(i·t)", (0.7f64.cos(), 0.0));
        close("sinh(i·t)", (0.0, 0.7f64.sin()));
        close("coth(i·t)", (0.0, -1.0 / 0.7f64.tan()));
        // cosh² − sinh² = 1, and arctanh undoes tanh.
        close("cosh(z)² - sinh(z)²", (1.0, 0.0));
        close("tanh(arctanh(w / 9))", (-2.0 / 9.0, 0.5 / 9.0));
    }

    #[test]
    fn real_imag_abs_and_arg_read_a_complex_number() {
        let number = |expr: &str| {
            let s = scene(&format!("let z = (3, 4)\nlet v = {expr}")).unwrap();
            env_of(&s, 0.0).get("v").unwrap()
        };
        assert_eq!(number("real(z)"), 3.0);
        assert_eq!(number("imag(z)"), 4.0);
        assert_eq!(number("abs(z)"), 5.0);
        assert_eq!(number("abs(-5)"), 5.0);
        assert_eq!(number("arg(z)"), 4f64.atan2(3.0));
        assert_eq!(number("real(2)"), 2.0);
        assert_eq!(number("imag(2)"), 0.0);
        assert_eq!(number("arg(-2)"), std::f64::consts::PI);
    }

    #[test]
    fn i_gives_way_to_anything_named_i() {
        let s = scene("let i = 5\nlet v = i·2").unwrap();
        assert_eq!(env_of(&s, 0.0).get("v"), Some(10.0));
        let s = scene("dots d = (i, 0) for i in 1..2").unwrap();
        assert!(matches!(s.marks[0].form, Form::Many { .. }));
        let s = scene("fn f(i) = i·2\nlet v = f(3)").unwrap();
        assert_eq!(env_of(&s, 0.0).get("v"), Some(6.0));
    }

    #[test]
    fn a_number_is_a_point_on_the_real_axis() {
        let s = scene("curve c = parametric (t): -t for t in 0..1\nlabel n = \"N\" at 2").unwrap();
        let Form::Parametric(arc) = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(arc.point[1], num(0.0));
        let Form::Label { at: Some(at), .. } = &s.marks[1].form else {
            panic!();
        };
        assert_eq!(at, &[num(2.0), num(0.0)]);
        // It answers as a point does, whether it's passed in or named.
        let s = scene("fn f(w) = (w.y, w.x)\nlet k = 3\nlet P = f(2)\nlet a = k.x\nlet b = k.y")
            .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!((env.get("P.x"), env.get("P.y")), (Some(0.0), Some(2.0)));
        assert_eq!((env.get("a"), env.get("b")), (Some(3.0), Some(0.0)));
    }

    #[test]
    fn constructions_take_numbers_as_points() {
        let s =
            scene("curve c = circle(0, 2)\nlet d = dist(1, 4)\nlet m = midpoint(0, 4)").unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("c.r"), Some(2.0));
        assert_eq!(env.get("d"), Some(3.0));
        assert_eq!(env.get("m.x"), Some(2.0));
    }

    #[test]
    fn where_a_declaration_is_written_doesnt_matter() {
        // `bind` reads a `let` written after its `param`, and another `let` reads the param.
        let s = scene(
            "param b = 0 in 0..9
             let twice = b·2
             let later = 3
             bind b = later + 1",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("b"), Some(4.0));
        assert_eq!(env.get("twice"), Some(8.0));
        // What's already in order stays in order.
        let s = scene("let a = 1\nlet b = a + 1\nlet c = 2").unwrap();
        let ids: Vec<&str> = s.bindings.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        // A solve's answers wait for what its equations read.
        let s = scene(
            "param q = 1 in 0..9
             solve (u) from 1: u² = q
             let later = 4
             bind q = later",
        )
        .unwrap();
        assert!((env_of(&s, 0.0).get("u").unwrap() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_circle_of_definitions_is_a_mistake_when_compiled() {
        let err = scene(
            "param a = 0 in 0..9
             param b = 0 in 0..9
             bind a = b + 1
             bind b = a + 1",
        )
        .unwrap_err();
        assert!(err.message.contains("in terms of each other"), "{err}");
    }

    #[test]
    fn what_a_complex_number_cant_do_says_so() {
        let err = scene("let v = floor((1, 2))").unwrap_err();
        assert!(
            err.message.contains("needs a number, found a point"),
            "{err}"
        );
        let err = scene("let v = min((1, 2), 3)").unwrap_err();
        assert!(err.message.contains("needs a number"), "{err}");
    }

    #[test]
    fn logs_at_zero_dont_exist() {
        let s = scene("let z = (0, 0)\nlet P = ln(z)\nlet Q = otherwise(P, (7, 8))").unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("Q.x"), Some(7.0));
    }

    /// Exact derivatives have to see through what complex arithmetic writes.
    #[test]
    fn complex_values_can_be_solved_and_pushed_through_maps() {
        let s = scene(
            "fn square(w) = w²
             solve (u) from 1: abs(exp(i·u) + 1)² = 2
             group g() { label n = \"N\" at (1, 1) away (1, 0) }
             use g() through square",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        // |e^{iu} + 1|² = 2 + 2cos u, so u is π/2.
        assert!((env.get("u").unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        let Form::Label {
            at: Some(at), away, ..
        } = &s.marks[0].form
        else {
            panic!();
        };
        // (1 + i)² = 2i, and the derivative of w² along 1 is 2w.
        assert_eq!(crate::eval::real(&at[1], &env).unwrap(), 2.0);
        let away = away.as_ref().unwrap();
        assert_eq!(crate::eval::real(&away[0], &env).unwrap(), 2.0);
        assert_eq!(crate::eval::real(&away[1], &env).unwrap(), 2.0);
    }

    #[test]
    fn groups_take_values() {
        let s = scene(
            "group view(k) {
               let P = (k, 0)
             }
             use view(3)",
        )
        .unwrap();
        assert_eq!(env_of(&s, 0.0).get("P.x"), Some(3.0));
        let err = scene("use nothing()").unwrap_err();
        assert!(err.message.contains("no group named"), "{err}");
        let err = scene("group g(a) { let b = a }\nuse g()").unwrap_err();
        assert!(err.message.contains("takes 1 arguments"), "{err}");
    }

    const MAPPED: &str = "fn twice(w) = 2·w
         fn bend(w) = (w.x, w.x² + w.y)
         let O = (1, 2)
         group things() {
           curve c = parametric (t): (t, 0) for t in 0..1
           segment s = O, (3, 2)
           dots d = (i, 0) for i in 1..2
           dot O
           label n = \"N\" at O away (1, 0)
         }\n";

    /// Evaluates a point of a mark, with this value for its variable.
    fn mark_point(s: &crate::ir::Scene, id: &str, var: f64) -> (f64, f64) {
        let mut env = env_of(s, 0.0);
        let pair = |p: &[Expr; 2], env: &crate::eval::Env| {
            (
                crate::eval::real(&p[0], env).unwrap(),
                crate::eval::real(&p[1], env).unwrap(),
            )
        };
        let mark = s.marks.iter().find(|m| m.id == id).unwrap();
        match &mark.form {
            Form::Parametric(arc) => {
                env.set(&arc.var, var);
                pair(&arc.point, &env)
            }
            Form::Dot(at) => pair(at, &env),
            Form::Label { at: Some(at), .. } => pair(at, &env),
            Form::Many { lets, shape, .. } => {
                env.set("i", var);
                for (name, e) in lets {
                    let value = crate::eval::real(e, &env).unwrap();
                    env.set(name, value);
                }
                let crate::ir::Shape::Dots(at) = shape else {
                    panic!();
                };
                pair(at, &env)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn through_sends_every_kind_of_mark_through_a_map() {
        let s = scene(&format!("{MAPPED}use things() through twice")).unwrap();
        assert_eq!(mark_point(&s, "c", 0.5), (1.0, 0.0));
        assert_eq!(mark_point(&s, "s", 0.5), (4.0, 4.0));
        assert_eq!(mark_point(&s, "d", 2.0), (4.0, 0.0));
        assert_eq!(mark_point(&s, "O", 0.0), (2.0, 4.0));
        assert_eq!(mark_point(&s, "n", 0.0), (2.0, 4.0));
        // Only marks move: the point itself is still what was written.
        assert_eq!(env_of(&s, 0.0).get("O.x"), Some(1.0));
        // A segment keeps its type, so style for curves doesn't reach it.
        let segment = s.marks.iter().find(|m| m.id == "s").unwrap();
        assert!(segment.tags.contains(&"segment".to_string()));
        assert!(!segment.tags.contains(&"curve".to_string()));
    }

    /// `use` brings a group's lets in as they're written, and `through` maps what it draws: the
    /// dot named after a point is at its image, and the point is still what the group wrote.
    #[test]
    fn a_group_s_lets_come_in_as_written_through_a_map() {
        let s = scene(
            "fn twice(w) = 2·w
             group g() {
               let val = (1, 2)
               dot val
             }
             use g() through twice as up
             let beside = up_val + (1, 0)",
        )
        .unwrap();
        assert_eq!(mark_point(&s, "up_val", 0.0), (2.0, 4.0));
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("up_val.x"), Some(1.0));
        assert_eq!(env.get("beside.x"), Some(2.0));
    }

    #[test]
    fn through_bends_a_segment() {
        let s = scene(&format!("{MAPPED}use things() through bend")).unwrap();
        // Halfway along, from (1, 2) to (3, 2), is (2, 2): straight lines don't stay straight.
        assert_eq!(mark_point(&s, "s", 0.5), (2.0, 6.0));
    }

    #[test]
    fn a_direction_goes_through_a_map_exactly() {
        let s = scene(&format!("{MAPPED}use things() through bend")).unwrap();
        let Form::Label { away, .. } = &s.marks.iter().find(|m| m.id == "n").unwrap().form else {
            panic!();
        };
        let env = env_of(&s, 0.0);
        let away = away.as_ref().unwrap();
        // At x = 1, a step along x moves bend's image by (1, 2x).
        assert_eq!(crate::eval::real(&away[0], &env).unwrap(), 1.0);
        assert_eq!(crate::eval::real(&away[1], &env).unwrap(), 2.0);
    }

    #[test]
    fn maps_compose_when_groups_nest() {
        let s = scene(
            "fn twice(w) = 2·w
             fn shift(w) = w + (1, 0)
             group inner() {
               label n = \"N\" at (1, 1) away (0, 1)
               curve c = parametric (t): (t, 0) for t in 0..1
             }
             group outer() { use inner() through shift }
             use outer() through twice",
        )
        .unwrap();
        // twice(shift(1, 1)), not shift(twice(1, 1)).
        assert_eq!(mark_point(&s, "n", 0.0), (4.0, 2.0));
        assert_eq!(mark_point(&s, "c", 1.0), (4.0, 0.0));
        let Form::Label { away, .. } = &s.marks[0].form else {
            panic!();
        };
        let env = env_of(&s, 0.0);
        assert_eq!(
            crate::eval::real(&away.as_ref().unwrap()[1], &env).unwrap(),
            2.0
        );
    }

    #[test]
    fn through_can_be_drawn_more_than_once() {
        let s = scene(&format!(
            "{MAPPED}use things() through twice as up
             use things() through bend"
        ))
        .unwrap();
        assert_eq!(mark_point(&s, "up_c", 1.0), (2.0, 0.0));
        assert_eq!(mark_point(&s, "c", 1.0), (1.0, 1.0));
        let copy = s.marks.iter().find(|m| m.id == "up_d").unwrap();
        assert!(copy.tags.contains(&"d".to_string()) && copy.tags.contains(&"up".to_string()));
    }

    #[test]
    fn what_has_no_image_says_so() {
        for (group, says) in [
            ("curve c = circle((0, 0), (1, 0))", "isn't one"),
            (
                "circles c = circle((i, 0), (i, 1)) for i in 0..1",
                "isn't a circle",
            ),
            ("segment s = (0, 0), (1, 0), (1, 1)", "only two points"),
        ] {
            let err = scene(&format!(
                "fn f(w) = w\ngroup g() {{ {group} }}\nuse g() through f"
            ))
            .unwrap_err();
            assert!(err.message.contains(says), "{group}: {err}");
        }
        let err =
            scene("group g() { dots d = (i, 0) for i in 0..1 }\nuse g() through nope").unwrap_err();
        assert!(err.message.contains("nope"), "{err}");
    }

    #[test]
    fn a_label_says_what_this_panel_calls_it() {
        let doc = parse(
            "group names() {
               label n at (0, 0) tag first
               label m at (1, 0) tag second
             }
             panel a {
               viewport { x: 0..1, y: 0..1 }
               use names()
               text n = \"0\"
             }
             panel b {
               viewport { x: 0..1, y: 0..1 }
               use names()
               text n = \"1\"
               text m = \"{1 + 1}\"
             }",
        )
        .unwrap();
        let panels = compile_panels(&doc).unwrap();
        let text = |s: &crate::ir::Scene, id: &str| {
            s.marks.iter().find(|m| m.id == id).map(|m| match &m.form {
                Form::Label { text, .. } => text.clone(),
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(text(&panels[0].scene, "n").as_deref(), Some("0"));
        assert_eq!(text(&panels[1].scene, "n").as_deref(), Some("1"));
        assert_eq!(text(&panels[1].scene, "m").as_deref(), Some("{}"));
        // This space has no name for `m`, so it isn't drawn, and its tag doesn't land on `n`.
        assert_eq!(text(&panels[0].scene, "m"), None);
        let n = panels[0].scene.marks.iter().find(|m| m.id == "n").unwrap();
        assert!(n.tags.contains(&"first".to_string()));
        assert!(!n.tags.contains(&"second".to_string()));

        let err = scene("label n at (0, 0)\ntext nope = \"x\"").unwrap_err();
        assert!(err.message.contains("no label named `nope`"), "{err}");
    }

    #[test]
    fn panels_share_what_is_outside_them_and_keep_their_own_marks() {
        let doc = parse(
            "param a = 2 in 0..9
             group view(k) {
               let P = (k·a, 0)
               dot P
             }
             panel one \"First\" {
               use view(1)
               segment extra = (0, 0), (1, 1)
             }
             panel two {
               use view(2)
             }",
        )
        .unwrap();
        let panels = compile_panels(&doc).unwrap();
        assert_eq!(panels.len(), 2);
        assert_eq!(panels[0].title.as_deref(), Some("First"));
        assert_eq!(panels[1].title, None);
        assert_eq!(env_of(&panels[0].scene, 0.0).get("P.x"), Some(2.0));
        assert_eq!(env_of(&panels[1].scene, 0.0).get("P.x"), Some(4.0));
        // Each knows only its own marks, and they carry the panel's name to style by.
        assert_eq!(panels[0].scene.marks.len(), 2);
        assert_eq!(panels[1].scene.marks.len(), 1);
        assert!(panels[1].scene.marks[0].tags.contains(&"two".to_string()));
        assert!(compile(&doc).is_err());
    }

    #[test]
    fn a_group_can_be_drawn_more_than_once_under_a_prefix() {
        let s = scene(
            "group edge(height) {
               let P = (1, height)
               curve side = parametric (t): (t, height) for t in 0..1
               dots steps = z for i in 0..2 with z = (i, height)
               label name = \"n\" at P
             }
             use edge(0)
             use edge(10) as above",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("P.y"), Some(0.0));
        assert_eq!(env.get("above_P.y"), Some(10.0));
        let ids: Vec<&str> = s.marks.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "side",
                "steps",
                "name",
                "above_side",
                "above_steps",
                "above_name"
            ]
        );
        // A style can reach both copies by the plain name, or one set by the prefix.
        let copy = &s.marks[3];
        assert!(copy.tags.contains(&"side".to_string()));
        assert!(copy.tags.contains(&"above".to_string()));
    }

    #[test]
    fn a_groups_parameters_are_its_own() {
        let s = scene(
            "group one(k) { let P = k }
             group two(k) { let Q = k }
             use one(2)
             use two(3)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("P"), Some(2.0));
        assert_eq!(env.get("Q"), Some(3.0));
    }

    /// A choice is one of its values: the param is which one, and a page gets each as written.
    #[test]
    fn a_choice_is_one_of_its_values() {
        let s = scene(
            "let ω = -1 / 2 + sqrt(3) / 2·i
             param axis in {ω, 1, 1 + ω}
             param k = 3 in {2, 3,  5}
             let P = 2·axis",
        )
        .unwrap();
        let index = s.params.iter().find(|p| p.id == "axis.index").unwrap();
        assert_eq!(index.range, [0.0, 2.0]);
        assert_eq!(index.step, Some(1.0));
        let choice = index.choice.as_ref().unwrap();
        assert_eq!(choice.of, "axis");
        assert_eq!(choice.options, ["ω", "1", "1 + ω"]);
        let at = |which: f64| {
            let inputs = crate::frame::Inputs {
                time: 0.0,
                params: vec![("axis.index".into(), which), ("k.index".into(), which)],
            };
            let env = eval::scene_env(&s, &inputs, None).unwrap();
            [
                env.get("P.x").unwrap(),
                env.get("P.y").unwrap(),
                env.get("k").unwrap(),
            ]
        };
        let h = 3f64.sqrt();
        // The number 1 is a point on the real axis, offered alongside ω.
        for (which, want) in [
            (0.0, [-1.0, h, 2.0]),
            (1.0, [2.0, 0.0, 3.0]),
            (2.0, [1.0, h, 5.0]),
        ] {
            let got = at(which);
            assert!(
                got.iter().zip(want).all(|(g, w)| near(*g, w)),
                "{which}: {got:?}"
            );
        }
        // Between options, a reader's value goes to the nearest.
        assert!(near(at(1.4)[0], 2.0));
        // The default is named by an option, as written, and spaces don't matter.
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("axis.index"), Some(0.0));
        assert_eq!(env.get("k"), Some(3.0));
    }

    /// An option can have a name, which a page shows, while the math gets its value.
    #[test]
    fn a_choices_options_can_have_names() {
        let s = scene(
            "param q = 6 in 4..12 step 1
             param case = \"q = 2p\" in {\"p = 0\": 2·π / q, \"q = 2p\": 2·acos((sqrt(5 + 4·cos(2·π / q)) - 1) / 2), q}",
        )
        .unwrap();
        let index = s.params.iter().find(|p| p.id == "case.index").unwrap();
        // An option with no name shows as written.
        assert_eq!(
            index.choice.as_ref().unwrap().options,
            ["p = 0", "q = 2p", "q"]
        );
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("case.index"), Some(1.0));
        let tau = std::f64::consts::TAU;
        let c = ((5.0 + 4.0 * (tau / 6.0).cos()).sqrt() - 1.0) / 2.0;
        assert!(near(env.get("case").unwrap(), 2.0 * c.acos()));
        let err = scene("param n = \"one\" in 0..1").unwrap_err().to_string();
        assert!(
            err.contains("names an option, which only a choice has"),
            "{err}"
        );
    }

    #[test]
    fn a_choice_says_what_went_wrong() {
        let err = scene("param k = 4 in {2, 3, 5}").unwrap_err().to_string();
        assert!(
            err.contains("starts at 4, which isn't one of its options: 2, 3, 5"),
            "{err}"
        );
        let err = scene("let c = circle((0, 0), 1)\nparam k in {c, 1}")
            .unwrap_err()
            .to_string();
        assert!(err.contains("offers a circle and a number"), "{err}");
    }

    #[test]
    fn a_labels_text_can_hold_values() {
        let s = scene(
            "param q = 7 in 0..9
             label n = \"−{q} and {q - 1}\" at (0, 0)",
        )
        .unwrap();
        let Form::Label { text, values, .. } = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(text, "−{} and {}");
        assert_eq!(values.len(), 2);
        let err = scene("label n = \"{q\" at (0, 0)").unwrap_err();
        assert!(err.message.contains("isn't closed"), "{err}");
        let err = scene("label n = \"{nope}\" at (0, 0)").unwrap_err();
        assert!(err.message.contains("unknown name"), "{err}");
        // A point is a value too, which the label's style writes.
        let s = scene("let z = (1, 2)\nlabel n = \"{z}\" at (0, 0)").unwrap();
        let Form::Label { values, .. } = &s.marks[0].form else {
            panic!();
        };
        assert!(matches!(values[0], Shown::Point(_)), "{values:?}");
    }

    #[test]
    fn a_label_named_after_a_value_is_its_label() {
        // It's about that value: its name, how it was written, and what it comes to.
        let s = scene("let root = 2·3 // six\nlabel root at (0, 0)").unwrap();
        let Form::Label { text, subject, .. } = &s.marks[0].form else {
            panic!();
        };
        let subject = subject.as_ref().unwrap();
        assert_eq!(
            (text.as_str(), subject.name.as_str(), subject.expr.as_str()),
            ("", "root", "2·3")
        );
        // So is a label whose text is one value.
        let s = scene("param q = 3 in 1..9\nlabel n = \"{q - 1}\" at (0, 0)").unwrap();
        let Form::Label { subject, .. } = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(subject.as_ref().unwrap().expr, "q - 1");
        // A `place` is not a label, and keeps a name of its own.
        let err = scene("let P = (1, 2)\nplace P = P").unwrap_err();
        assert!(err.message.contains("already defined"), "{err}");
        // With text, it's that value's label, saying whatever it says.
        scene("let P = (1, 2)\nlabel P = \"P\" at P").unwrap();
        let err = scene("let P = (1, 2)\nlabel P at P\nlabel P = \"P\" at P").unwrap_err();
        assert!(err.message.contains("already has a label"), "{err}");
        // Like a dot, it takes its point's name, so one rule styles both.
        let s = scene("let P = (1, 2)\ndot P\nlabel P = \"P\" at P").unwrap();
        assert!(s.marks.iter().all(|m| m.id == "P"), "{:?}", s.marks);
    }

    /// The big picture first, and how its values are worked out after.
    #[test]
    fn a_value_or_function_can_be_written_after_its_use() {
        let s = scene(
            "dot root
             label root at root away (0, -1)
             let root = σ(2)
             fn σ(n) = exp(2πi·(n/q))
             param q = 3 in 1..9",
        )
        .unwrap();
        let ids: Vec<&str> = s.marks.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["root", "root"]);
        assert_eq!(s.params[0].id, "q");
        // What's drawn keeps its order, which is what's on top.
        let s = scene("dot P\ndot Q\nlet Q = (1, 0)\nlet P = Q").unwrap();
        let ids: Vec<&str> = s.marks.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["P", "Q"]);
        // A function's parameter isn't the value of the same name.
        scene("let x = f(2)\nfn f(x) = x^2").unwrap();
        let err = scene("let a = b + 1\nlet b = a").unwrap_err();
        assert!(err.message.contains("in terms of itself"), "{err}");
    }

    #[test]
    fn a_value_can_read_a_beat_written_after_it() {
        // As one part of a figure does when a later part moves what it drew.
        let early = "beat arrive for 1 show P
             let P = (leave, 0)
             dot P
             pause 0.5
             beat leave for 2 drop P";
        let late = "beat arrive for 1 show P
             pause 0.5
             beat leave for 2 drop P
             let P = (leave, 0)
             dot P";
        let (early, late) = (scene(early).unwrap(), scene(late).unwrap());
        // The same story, in the same order, with the pause still between its beats.
        assert_eq!(early.beat_lengths, late.beat_lengths);
        assert_eq!(early.to_json()["marks"], late.to_json()["marks"]);
        assert_eq!(early.to_json()["duration"], late.to_json()["duration"]);

        // A beat's length can't wait on a value that waits on the beat.
        let err = scene("let a = b\nbeat b for a").unwrap_err();
        assert!(err.message.contains("in terms of itself"), "{err}");
        // A beat with a block holds marks, which stay where they're written.
        let err = scene("let a = b\nlet O = (0, 0)\nbeat b for 1 {\n  dot O\n}").unwrap_err();
        assert!(err.message.contains("can't come early"), "{err}");
        assert_eq!(err.line, 1);
    }

    /// Where the scene's first dot is drawn.
    fn dot_at(s: &Scene) -> (f64, f64) {
        let env = env_of(s, 0.0);
        let Some(Form::Dot(at)) = s
            .marks
            .iter()
            .map(|m| &m.form)
            .find(|f| matches!(f, Form::Dot(_)))
        else {
            panic!("no dot");
        };
        (
            eval::real(&at[0], &env).unwrap(),
            eval::real(&at[1], &env).unwrap(),
        )
    }

    #[test]
    fn a_point_in_space_is_drawn_looking_down_z() {
        // With no view, its x and y are where it is, so nothing with only two parts changes.
        let s = scene("let P = (1, 2, 3)\ndot P").unwrap();
        assert_eq!(dot_at(&s), (1.0, 2.0));
        assert_eq!(
            s.to_json()["marks"][0]["form"]["at"],
            serde_json::json!(["P.x", "P.y"])
        );
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("P.z"), Some(3.0));

        // A view turned about its vertical axis brings z round toward x, and leaves y alone.
        let turned = "viewport { x: -4..4, y: -4..4, yaw: a }\nparam a = 0.3 in 0..1\n\
                      let P = (1, 2, 3)\ndot P";
        let (x, y) = dot_at(&scene(turned).unwrap());
        assert!(near(x, 0.3f64.cos() + 3.0 * 0.3f64.sin()), "{x}");
        assert_eq!(y, 2.0);
        // A quarter turn puts what was toward the reader on the right.
        let side = "viewport { x: -4..4, y: -4..4, yaw: π / 2 }\nlet P = (1, 2, 3)\ndot P";
        let (x, _) = dot_at(&scene(side).unwrap());
        assert!(near(x, 3.0), "{x}");
    }

    /// Where a view with z up draws a point, worked out apart from the compiler, as the site's
    /// `wire3d.ts` does it: turned about z, then the far side tilted up.
    fn wire3d(p: [f64; 3], yaw: f64, pitch: f64) -> (f64, f64) {
        let across = p[0] * yaw.cos() - p[1] * yaw.sin();
        let away = p[0] * yaw.sin() + p[1] * yaw.cos();
        (across, p[2] * pitch.cos() + away * pitch.sin())
    }

    #[test]
    fn a_view_with_z_up_turns_about_the_height_and_tilts_the_far_side_up() {
        let view = |inside: &str| {
            let doc = format!(
                "viewport {{ x: -4..4, y: -4..4, {inside} }}\nparam a = -0.5 in -4..4\n\
                 param b = 0.55 in 0..2\nlet P = (1, 2, 3)\ndot P"
            );
            dot_at(&scene(&doc).unwrap())
        };
        let close = |got: (f64, f64), want: (f64, f64)| {
            assert!(
                near(got.0, want.0) && near(got.1, want.1),
                "{got:?}, not {want:?}"
            );
        };
        let p = [1.0, 2.0, 3.0];
        // Level and not turned, x is across and z is up: the plane is seen edge on.
        close(view("up: z"), (1.0, 3.0));
        close(view("up: z, yaw: a, pitch: b"), wire3d(p, -0.5, 0.55));
        close(view("up: z, yaw: 2, pitch: 1.45"), wire3d(p, 2.0, 1.45));
        // Either angle can be left out, and is then no turn.
        close(view("up: z, yaw: a"), wire3d(p, -0.5, 0.0));
        close(view("up: z, pitch: b"), wire3d(p, 0.0, 0.55));
        // From straight above it's the plane as a figure without a height draws it.
        close(view("up: z, pitch: π / 2"), (1.0, 2.0));
        // A quarter turn brings the y axis round to point left, and a pitch of a quarter turn
        // then has x pointing up.
        close(view("up: z, yaw: π / 2"), (-2.0, 3.0));
        close(view("up: z, yaw: π / 2, pitch: π / 2"), (-2.0, 1.0));
    }

    #[test]
    fn a_view_with_y_up_pitches_too_and_is_the_other_with_its_axes_renamed() {
        let at = |inside: &str, point: &str| {
            let doc =
                format!("viewport {{ x: -4..4, y: -4..4, {inside} }}\nlet P = {point}\ndot P");
            dot_at(&scene(&doc).unwrap())
        };
        // Tilting the far side up brings what's toward the reader down the page.
        let (x, y) = at("pitch: 0.4", "(1, 2, 3)");
        assert!(near(x, 1.0), "{x}");
        assert!(near(y, 2.0 * 0.4f64.cos() - 3.0 * 0.4f64.sin()), "{y}");
        // `up: y` is what a view has with nothing said.
        assert_eq!(at("up: y, pitch: 0.4", "(1, 2, 3)"), (x, y));
        // With z up, y runs away from the reader, so the same view sees (x, y, z) where the
        // other sees (x, z, −y).
        for (yaw, pitch) in [(0.3, 0.0), (0.0, 0.7), (-1.1, 0.9), (2.5, 1.45)] {
            let turn = format!("yaw: {yaw}, pitch: {pitch}");
            let y_up = at(&turn, "(1, 3, -2)");
            let z_up = at(&format!("up: z, {turn}"), "(1, 2, 3)");
            assert!(near(y_up.0, z_up.0) && near(y_up.1, z_up.1), "{turn}");
            let wire = wire3d([1.0, 2.0, 3.0], yaw, pitch);
            assert!(near(z_up.0, wire.0) && near(z_up.1, wire.1), "{turn}");
        }
        // A view turns a point about the origin, so it's never drawn further out than it is.
        let (x, y) = at("up: z, yaw: 0.8, pitch: 1.1", "(1, 2, 3)");
        assert!(x.hypot(y) <= 14f64.sqrt());

        let err = scene("viewport { x: -1..1, y: -1..1, up: x }").unwrap_err();
        assert!(
            err.message.contains("`up` is `y` or `z`"),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_view_that_only_yaws_compiles_as_it_did() {
        // No pitch and y up: the expressions are the ones a yaw alone always made.
        let s = scene(
            "viewport { x: -4..4, y: -4..4, yaw: a }\nparam a = 0.3 in 0..1\n\
             let P = (1, 2, 3)\ndot P",
        )
        .unwrap();
        assert_eq!(
            s.to_json()["marks"][0]["form"]["at"].to_string(),
            r#"[["Add",["Multiply","P.x",["Cos","view.yaw"]],["Multiply","P.z",["Sin","view.yaw"]]],"P.y"]"#
        );
        assert!(s.bindings.iter().all(|b| b.id != VIEW_PITCH));
    }

    const TURNED: &str = "viewport { x: -4..4, y: -4..4, up: z, yaw: turn, pitch: tilt }
        param turn = 0 in -π..π
        param tilt = 0.5 in 0.1..1.45
        let P = (1, 2, 3)
        dot P\n";

    /// A scene's bindings with params held, as a reader holds them.
    fn env_with(s: &Scene, params: &[(&str, f64)]) -> Env {
        let mut inputs = crate::frame::Inputs::at(0.0);
        inputs.params = params.iter().map(|(n, v)| (n.to_string(), *v)).collect();
        eval::scene_env(s, &inputs, None).unwrap()
    }

    #[test]
    fn a_sequence_is_a_value_for_each_term_from_the_ones_before() {
        // Newton's method for √a, worked out here beside it.
        let s = scene(
            "param a = 2 in 1..9\n\
             fn next(x) = x - (x² - a) / (2·x)\n\
             sequence x_0 = 3, x_{n+1} = next(x_n) for n in 0..5\n\
             let last = x_6",
        )
        .unwrap();
        for a in [2.0, 7.0] {
            let env = env_with(&s, &[("a", a)]);
            let mut x: f64 = 3.0;
            for n in 0..=6 {
                assert!(
                    near(env.get(&format!("x_{n}")).unwrap(), x),
                    "x_{n} at a = {a}"
                );
                x -= (x * x - a) / (2.0 * x);
            }
            assert!((env.get("last").unwrap() - a.sqrt()).abs() < 1e-12);
        }
        // A term reads the one before by name, so a step is written into the figure once.
        let x_3 = s.bindings.iter().find(|b| b.id == "x_3").unwrap();
        let mut reads = Vec::new();
        x_3.expr
            .visit_syms(&mut |name| reads.push(name.to_string()));
        assert!(
            reads.iter().all(|name| name == "x_2" || name == "a"),
            "{reads:?}"
        );

        // Two terms back, `n` itself in a term, and the index written the other way round.
        let s = scene(
            "sequence F_0 = 0, F_1 = 1, F_{n+2} = F_{n+1} + F_n for n in 0..8\n\
             sequence t_0 = 0, t_n = t_{n-1} + n for n in 1..10\n\
             let both = F_10 + t_10",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(env.get("F_10"), Some(55.0));
        assert_eq!(env.get("t_10"), Some(55.0));
        assert_eq!(env.get("both"), Some(110.0));

        // Two sequences that read each other, in one statement: the arithmetic-geometric mean.
        let s = scene(
            "sequence a_0 = 1, g_0 = 2, a_{n+1} = (a_n + g_n) / 2, g_{n+1} = sqrt(a_n·g_n) for n in 0..4",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        let (mut a, mut g) = (1.0_f64, 2.0_f64);
        for _ in 0..5 {
            (a, g) = ((a + g) / 2.0, (a * g).sqrt());
        }
        assert!(near(env.get("a_5").unwrap(), a) && near(env.get("g_5").unwrap(), g));
        assert!((a - g).abs() < 1e-12);
    }

    #[test]
    fn a_sequences_term_is_read_by_an_index_that_changes() {
        let s = scene(
            "param k = 2 in 0..9 step 1\n\
             sequence v_0 = (1, 2), v_{n+1} = (v_n.y, v_n.x + v_n.y) for n in 0..3\n\
             let now = v_k\n\
             let across = v_k.x\n\
             let after = v_{k+1}.y\n\
             dots every = v_j for j in 0..4",
        )
        .unwrap();
        // (1, 2), (2, 3), (3, 5), (5, 8), (8, 13)
        let terms = [(1.0, 2.0), (2.0, 3.0), (3.0, 5.0), (5.0, 8.0), (8.0, 13.0)];
        for (k, (x, y)) in terms.iter().enumerate() {
            let env = env_with(&s, &[("k", k as f64)]);
            assert_eq!(
                (env.get("now.x"), env.get("now.y")),
                (Some(*x), Some(*y)),
                "k = {k}"
            );
            assert_eq!(env.get("across"), Some(*x));
            // One past the last term there's no term, and so no value.
            assert_eq!(env.get("after"), terms.get(k + 1).map(|t| t.1), "k = {k}");
        }
        let past = env_with(&s, &[("k", 7.0)]);
        assert_eq!(past.get("now.x"), None);
        // Between two whole numbers it's the nearer one's.
        assert_eq!(env_with(&s, &[("k", 2.4)]).get("across"), Some(3.0));
        assert_eq!(env_with(&s, &[("k", 2.6)]).get("across"), Some(5.0));
    }

    #[test]
    fn a_derivative_is_worked_out_from_what_the_function_says() {
        let s = scene(
            "param a = 1.3 in -3..3\n\
             param b = 0.7 in -3..3\n\
             let c = a²\n\
             fn f(x) = x³ - 2·x + c·sin(x)\n\
             fn g(x) = f(x)² / (1 + x²)\n\
             fn Z(t) = (cos(t), sin(2·t))\n\
             fn F(p) = p.x²·p.y + sin(p.y)\n\
             fn H(m, n) = m·exp(n) - n³\n\
             fn S(q) = q.x·q.y + q.z²\n\
             let df = f'(a)\n\
             let ddf = f''(a)\n\
             let ddf_typed = f″(a)\n\
             let df_typed = f′(a)\n\
             let dg = g'(b)\n\
             let dz = Z'(a)\n\
             let ddz = Z''(a)\n\
             let dF = ∇F((a, b))\n\
             let dFy = ∇F((a, b)).y\n\
             let dH = ∇H(a, b)\n\
             let dS = ∇S((a, b, 2))\n\
             let area = det((a, b), (3, 4))\n\
             let flat = det((a, b), (2·a, 2·b))\n\
             let part = Z(a).y",
        )
        .unwrap();
        for (a, b) in [(1.3_f64, 0.7_f64), (-2.1, 1.9)] {
            let env = env_with(&s, &[("a", a), ("b", b)]);
            let c = a * a;
            let f = |x: f64| x.powi(3) - 2.0 * x + c * x.sin();
            let g = |x: f64| f(x).powi(2) / (1.0 + x * x);
            let slope = |f: &dyn Fn(f64) -> f64, x: f64| (f(x + 1e-6) - f(x - 1e-6)) / 2e-6;
            let get = |name: &str| env.get(name).unwrap_or_else(|| panic!("no `{name}`"));
            let close = |name: &str, want: f64| {
                let got = get(name);
                assert!(
                    (got - want).abs() < 1e-6 * (1.0 + want.abs()),
                    "{name} at ({a}, {b}): {got}, and by hand {want}"
                );
            };
            // By the rules, by hand.
            close("df", 3.0 * a * a - 2.0 + c * a.cos());
            close("ddf", 6.0 * a - c * a.sin());
            close("df_typed", get("df"));
            close("ddf_typed", get("ddf"));
            // Through another function, against a difference.
            close("dg", slope(&g, b));
            close("dz.x", -a.sin());
            close("dz.y", 2.0 * (2.0 * a).cos());
            close("ddz.x", -a.cos());
            close("ddz.y", -4.0 * (2.0 * a).sin());
            close("dF.x", 2.0 * a * b);
            close("dF.y", a * a + b.cos());
            close("dFy", a * a + b.cos());
            close("dH.x", b.exp());
            close("dH.y", a * b.exp() - 3.0 * b * b);
            close("dS.x", b);
            close("dS.y", a);
            close("dS.z", 4.0);
            close("area", 4.0 * a - 3.0 * b);
            close("flat", 0.0);
            close("part", (2.0 * a).sin());
        }
    }

    #[test]
    fn newtons_step_is_written_with_the_functions_own_derivative() {
        // The step names no slope: change `f` and nothing else changes.
        let s = scene(
            "param a = 2 in 1..9\n\
             fn f(x) = x² - a\n\
             fn next(x) = x - f(x) / f'(x)\n\
             sequence x_0 = 3, x_{n+1} = next(x_n) for n in 0..5",
        )
        .unwrap();
        for a in [2.0, 7.0] {
            let env = env_with(&s, &[("a", a)]);
            let mut x: f64 = 3.0;
            for n in 0..=6 {
                assert!(near(env.get(&format!("x_{n}")).unwrap(), x), "x_{n}");
                x -= (x * x - a) / (2.0 * x);
            }
        }
    }

    #[test]
    fn a_derivative_that_cannot_be_taken_says_why() {
        for (doc, says) in [
            ("let y = f'(2)", "there's no `fn f`"),
            (
                "fn h(m, n) = m·n\nlet y = h'(1, 2)",
                "`h'` is the derivative of a function of one number: for more, `∇h` is its gradient",
            ),
            (
                "fn f(x) = x²\nlet y = ∇f(2)",
                "`∇f` is the gradient of a function of a point, or of two or three numbers",
            ),
            (
                "fn Z(p) = (p.x, p.y)\nlet y = ∇Z((1, 2))",
                "`∇Z` is the gradient of a function whose value is a number",
            ),
            (
                "fn f(x) = smoothstep(0, 1, x)\nlet y = f'(2)",
                "`f'`: can't differentiate",
            ),
            (
                "fn f(x) = x²\nfn f'(x) = 2·x",
                "`f'` is a derivative of `f`, which is worked out from `fn f` and isn't written",
            ),
            (
                "fn det(m, n) = m·n",
                "`det` is built in, so a function needs another name",
            ),
            (
                "fn Z(t) = (t, t²)\nlet y = Z(1).q",
                "this value has no part `q`",
            ),
        ] {
            let err = scene(doc).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {err}");
        }
    }

    #[test]
    fn a_sequences_count_can_be_a_named_constant() {
        // The count is a `let`, written after the sequence here, and one worked out from another.
        let s = scene(
            "sequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..N-1\n\
             let N = 2·half\n\
             let half = 3\n\
             let last = x_N",
        )
        .unwrap();
        let env = env_with(&s, &[]);
        assert!(near(env.get("last").unwrap(), 64.0));
        assert!(s.bindings.iter().all(|b| b.id != "x_7"));
        // In a panel, the count can be the panel's own or the document's.
        let doc = parse(
            "let N = 4\n\
             panel one {\n\
               viewport { x: -1..1, y: -1..1 }\n\
               let M = 2\n\
               sequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..N-1\n\
               sequence y_0 = 1, y_{n+1} = 3·y_n for n in 0..M-1\n\
               let P = (x_4, y_2)\n\
               dot P\n\
             }",
        )
        .unwrap();
        let panels = compile_panels(&doc).unwrap();
        let env = env_with(&panels[0].scene, &[]);
        assert!(near(env.get("x_4").unwrap(), 16.0));
        assert!(near(env.get("y_2").unwrap(), 9.0));
        // A count that a reader can change isn't one.
        let err = scene(
            "param m = 3 in 1..5\nlet N = m + 1\nsequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..N",
        )
        .unwrap_err();
        assert!(
            err.message.contains("where a sequence's index ends"),
            "{err}"
        );
    }

    #[test]
    fn a_sequence_that_cannot_be_written_out_says_why() {
        for (doc, says) in [
            (
                "sequence x_0 = 1, x_{n+1} = 2·x_n",
                "Say what the index counts over, as `for n in 0..5`",
            ),
            (
                "sequence x_0 = 1, x_1 = 2, x_{n+1} = 2·x_n for n in 0..3",
                "`x_1` is defined twice",
            ),
            (
                "sequence x_0 = 1, x_3 = 2",
                "sequence `x` has terms 0 to 3, and none at 1",
            ),
            (
                "sequence x_0 = 1, x_{n-1} = 2 for n in 0..3",
                "a sequence's terms count from 0",
            ),
            (
                "sequence x_0 = 1, x_{n/2} = 2 for n in 1..3",
                "`x`'s index is a whole number, and this is 0.5",
            ),
            (
                "param m = 3 in 1..5\nsequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..m",
                "where a sequence's index ends",
            ),
            ("sequence 3 = 1", "a sequence defines its terms"),
            (
                "sequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..3\nlet y = x_9",
                "`x` has terms 0 to 4, and none at 9",
            ),
            (
                "sequence x_0 = 1, x_{n+1} = 2·x_n for n in 0..3\nlet y = x_{1/2}",
                "an index is a whole number, not 0.5",
            ),
            (
                "let q = 1\nparam k = 0 in 0..3\nlet y = q_{k+1}",
                "`q` isn't a sequence",
            ),
            (
                "sequence x_0 = 1, x_{n+1} = x_{n+2} for n in 0..3",
                "unknown name `x_5`",
            ),
        ] {
            let err = scene(doc).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {err}");
        }
    }

    #[test]
    fn the_views_handle_is_the_view_and_reads_the_turn_a_drag_asks_for() {
        let doc = format!("{TURNED}handle view sets turn = pointer.yaw, tilt = pointer.pitch");
        let s = scene(&doc).unwrap();
        let [handle] = &s.handles[..] else { panic!() };
        assert!(handle.view);
        assert_eq!(
            handle.sets[0].1.to_mathjson().to_string(),
            r#""pointer.yaw""#
        );
        assert_eq!(s.to_json()["handles"][0]["view"], serde_json::json!(true));
        // A mark's handle says nothing of it, so no other figure's IR changed.
        let marked = format!(
            "{TURNED}param a = 1 in 0..2\nlet Q = (a, 0)\ndot Q\nhandle Q sets a = pointer.x"
        );
        let marked = scene(&marked).unwrap();
        assert!(!marked.handles[0].view);
        assert!(marked.to_json()["handles"][0].get("view").is_none());

        // One angle is enough, and only that one can be read.
        scene("viewport { x: -1..1, y: -1..1, yaw: turn }\nparam turn = 0 in -1..1\nhandle view sets turn = pointer.yaw").unwrap();
        for (doc, says) in [
            (
                "viewport { x: -1..1, y: -1..1 }\nparam turn = 0 in -1..1\nhandle view sets turn = pointer.yaw".to_string(),
                "has no `yaw` or `pitch` for it to turn",
            ),
            (
                "viewport { x: -1..1, y: -1..1, yaw: turn }\nparam turn = 0 in -1..1\nhandle view sets turn = pointer.pitch".to_string(),
                "this figure's viewport has no `pitch`",
            ),
            (
                format!("{TURNED}handle view sets turn = pointer.x"),
                "and not `pointer.x`, where the pointer is",
            ),
            (
                format!("{TURNED}handle view sets turn = abs(pointer)"),
                "and not `pointer`, where the pointer is",
            ),
            (
                format!("{TURNED}param a = 1 in 0..2\nlet Q = (a, 0)\ndot Q\nhandle Q sets a = pointer.yaw"),
                "a mark's handle reads `pointer.x` and `pointer.y`",
            ),
            (
                format!("{TURNED}handle view sets turn = pointer.yaw\nhandle view sets tilt = pointer.pitch"),
                "handle",
            ),
        ] {
            let err = scene(&doc).unwrap_err();
            assert!(err.message.contains(says), "{doc}: {}", err.message);
        }
    }

    #[test]
    fn a_figure_that_names_something_view_keeps_the_name() {
        let s = scene(
            "viewport { x: -4..4, y: -4..4 }\nparam a = 1 in 0..2\nlet view = (a, 0)\n\
             dot view\nhandle view sets a = pointer.x",
        )
        .unwrap();
        assert!(!s.handles[0].view);
        assert_eq!(s.handles[0].at[0].to_mathjson().to_string(), r#""view.x""#);
        assert!(s.to_json()["handles"][0].get("view").is_none());
    }

    #[test]
    fn points_in_space_add_and_scale_and_arent_complex_numbers() {
        let s = scene(
            "fn lifted(w, h) = (w.x, w.y, h)
             let P = lifted((1, 2), 3) + 2·(1, 0, -1) - (0, 1, 0) / 2
             let Q = -P
             let depth = P.z",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        let at = |name: &str| ["x", "y", "z"].map(|f| env.get(&format!("{name}.{f}")).unwrap());
        assert_eq!(at("P"), [3.0, 1.5, 1.0]);
        assert_eq!(at("Q"), [-3.0, -1.5, -1.0]);
        assert_eq!(env.get("depth"), Some(1.0));

        for wrong in [
            "(1, 2, 3)·(1, 2, 3)",
            "(1, 2, 3) + (1, 2)",
            "(1, 2, 3) + 1",
            "exp((1, 2, 3))",
        ] {
            let err = scene(&format!("let P = {wrong}")).unwrap_err();
            assert!(
                err.message.contains("a point in space"),
                "{wrong}: {}",
                err.message
            );
        }
    }

    #[test]
    fn a_curve_in_space_keeps_its_depth_for_a_style() {
        let s = scene("curve c = parametric (u): (cos(u), u, sin(u)) for u in 0..1").unwrap();
        let Form::Parametric(arc) = &s.marks[0].form else {
            panic!();
        };
        assert_eq!(
            arc.depth.as_ref().unwrap().to_mathjson().to_string(),
            r#"["Sin","u"]"#
        );
        assert_eq!(
            s.to_json()["marks"][0]["form"]["arc"]["depth"].to_string(),
            r#"["Sin","u"]"#
        );
        // A curve in the plane has none, and its IR says nothing of one.
        let flat = scene("curve c = parametric (u): (cos(u), u) for u in 0..1").unwrap();
        assert!(
            flat.to_json()["marks"][0]["form"]["arc"]
                .get("depth")
                .is_none()
        );

        // A sheet can read it there, and nowhere else.
        let space = "curve c = parametric (u): (cos(u), u, sin(u)) for u in 0..1";
        let plane = "curve c = parametric (u): (cos(u), u) for u in 0..1";
        let sheet = "style c { stroke: black; opacity: 0.6 + 0.4·sign(self.z); width: 1px + 1px·sign(self.z) }";
        crate::build(space, &[sheet]).unwrap();
        let err = crate::build(plane, &[sheet]).unwrap_err();
        assert!(err.message.contains("self.z"), "{}", err.message);
    }

    #[test]
    fn dots_in_space_name_their_depth() {
        let s = scene("dots d = (k, 0, k - 2) for k in 0..4").unwrap();
        let Form::Many { lets, .. } = &s.marks[0].form else {
            panic!();
        };
        let names: Vec<&str> = lets.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["self.x", "self.y", "self.z"]);
        // So a sheet can size each by it: the two behind have no size, and aren't drawn.
        let figure = crate::build(
            "viewport { x: -1..5, y: -1..1 }\ndots d = (k, 0, k - 2.5) for k in 0..4",
            &["style d { fill: black; radius: 2px + 2px·sign(self.z) }"],
        )
        .unwrap();
        let prepared =
            crate::frame::prepare(&figure, &crate::frame::Inputs::at(0.0), 300, 100, 1.0).unwrap();
        assert_eq!(
            prepared.strokes[0].len() / crate::stroke::FLOATS_PER_SEGMENT,
            2
        );
    }

    #[test]
    fn a_figure_names_its_poster() {
        let s = scene("param roll = 1 in 0..1\nposter { time: 3.5, roll: 0.6 }").unwrap();
        let poster = s.poster.clone().unwrap();
        assert_eq!(
            (poster.time, &poster.params[..]),
            (Some(3.5), &[("roll".to_string(), 0.6)][..])
        );
        assert_eq!(
            s.to_json()["poster"].to_string(),
            r#"{"params":[["roll",0.6]],"time":3.5}"#
        );
        // It can come before the param it holds, and take any constant.
        let s = scene("poster { roll: 1 / 4 }\nparam roll = 1 in 0..1").unwrap();
        assert_eq!(s.poster.unwrap().params, [("roll".to_string(), 0.25)]);
        // A figure that names none says nothing of one, so its IR is as it was.
        let plain = scene("param roll = 1 in 0..1").unwrap();
        assert!(plain.poster.is_none() && plain.to_json().get("poster").is_none());

        let err = scene("param roll = 1 in 0..1\nposter { rol: 0.6 }").unwrap_err();
        assert_eq!(
            (err.line, err.message.contains("did you mean `roll`")),
            (2, true),
            "{}",
            err.message
        );
        let err = scene("param roll = 1 in 0..1\nposter { roll: time }").unwrap_err();
        assert_eq!(err.line, 2, "{}", err.message);
        let err = scene("poster { time: 1 }\nposter { time: 2 }").unwrap_err();
        assert!(err.message.contains("one `poster`"), "{}", err.message);
    }

    #[test]
    fn a_label_without_text_in_a_figure_without_panels_is_a_mistake() {
        let err = scene("let a = 2\nlabel n at (0, 0)").unwrap_err();
        assert!(err.message.contains("has no text"), "{err}");
        assert_eq!(err.line, 2);
        scene("label n at (0, 0)\ntext n = \"P\"").unwrap();
    }

    #[test]
    fn an_outline_needs_a_panel_that_exists() {
        let doc = parse(
            "panel a { viewport { x: 0..1, y: 0..1 } style figure { width: 10px; height: 10px } outline o = b }
             panel b { viewport { x: 1..2, y: 3..4 } style figure { width: 10px; height: 10px } }",
        )
        .unwrap();
        let panels = compile_panels(&doc).unwrap();
        let Form::Outline {
            view: Some(view), ..
        } = &panels[0].scene.marks[0].form
        else {
            panic!();
        };
        assert_eq!(view.x, [1.0, 2.0]);
        let doc = parse("panel a { outline o = b }").unwrap();
        assert!(compile_panels(&doc).is_err());
    }

    #[test]
    fn a_view_can_fit_a_curve() {
        let s = scene(
            "viewport { fit: c, pad: 0 }
             curve c = parametric (t): (t, 0) for t in 0..3",
        )
        .unwrap();
        assert_eq!(s.viewport.fit_curves.len(), 1);
    }

    #[test]
    fn mirrors_and_perpendiculars() {
        let s = scene(
            "let O = (0, 0)
             let A = (1, 0)
             curve f = line(O, A)
             let P = (2, 3)
             let flipped = mirror(P, f)
             let through = mirror(A, O)
             curve c = circle(P, (2, 4))
             curve m = mirror(c, f)
             curve h = perpendicular(P, f)
             let foot = intersect(f, h)",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        assert_eq!(point_at(&env, "flipped"), (2.0, -3.0));
        assert_eq!(point_at(&env, "through"), (-1.0, 0.0));
        assert_eq!(point_at(&env, "m"), (2.0, -3.0));
        assert_eq!(env.get("m.r"), Some(1.0));
        assert_eq!(point_at(&env, "foot"), (2.0, 0.0));
    }

    #[test]
    fn wrong_construction_arguments_say_what_they_got() {
        let err = scene("let a = circle(1, line((0, 0), (1, 1)))").unwrap_err();
        assert!(
            err.message.contains("`Circle` can't take a point, a line"),
            "{err}"
        );
        let err = scene("let a = intersect((0, 0), (1, 1))").unwrap_err();
        assert!(
            err.message.contains("can't take a point and a point"),
            "{err}"
        );
        let err = scene("curve a = intersect(line((0,0),(1,0)), line((0,0),(0,1)))").unwrap_err();
        assert!(err.message.contains("can't be a point"), "{err}");
    }

    #[test]
    fn beats_declare_a_param_and_group_marks() {
        let s = scene(
            "let P = (0, 0)
             beat \"One\" tag blue {
               dot P
             }
             beat \"Two\" {
               curve c = circle(P, (1, 0)) tag aux
             }",
        )
        .unwrap();
        assert_eq!(s.beats, ["One", "Two"]);
        assert_eq!(s.params[0].id, BEAT_PARAM);
        assert_eq!(s.params[0].range, [0.0, 1.0]);
        assert_eq!(s.marks[0].beat, Some(0));
        assert!(s.marks[0].tags.contains(&"blue".to_string()));
        assert_eq!(s.marks[1].beat, Some(1));
        assert!(s.marks[1].tags.contains(&"aux".to_string()));
        assert!(!s.marks[1].tags.contains(&"blue".to_string()));
    }

    /// A beat can say what it's about, with or without a length, and it can follow a choice: the
    /// last beat is about whichever flower the reader picked.
    #[test]
    fn a_focus_can_follow_a_choice() {
        let s = scene(
            "param case in {\"a\": 1, \"b\": 2}
             let A = (0, 0)
             let B = (1, 0)
             let C = (2, 0)
             beat \"One\" tag first {
               dot A
             }
             beat \"Two\" tag second {
               dot B
             }
             beat \"Three\" focus C, .first if case = \"a\", .second if case = \"b\" {
               dot C
             }",
        )
        .unwrap();
        let focus = |id: &str, beat: f64, which: f64| {
            let inputs = crate::frame::Inputs {
                time: 0.0,
                params: vec![(BEAT_PARAM.into(), beat), ("case.index".into(), which)],
            };
            let env = eval::scene_env(&s, &inputs, None).unwrap();
            let mark = s.marks.iter().find(|m| m.id == id).unwrap();
            mark.focus
                .as_ref()
                .map_or(1.0, |f| eval::real(f, &env).unwrap())
        };
        // Until the beat that names it, everything is in focus.
        for id in ["A", "B", "C"] {
            assert_eq!(focus(id, 1.0, 0.0), 1.0, "{id}");
        }
        assert_eq!(
            [
                focus("A", 2.0, 0.0),
                focus("B", 2.0, 0.0),
                focus("C", 2.0, 0.0)
            ],
            [1.0, 0.0, 1.0]
        );
        assert_eq!(
            [
                focus("A", 2.0, 1.0),
                focus("B", 2.0, 1.0),
                focus("C", 2.0, 1.0)
            ],
            [0.0, 1.0, 1.0]
        );
        let err = scene(
            "param k = 1 in 0..2\nlet A = (0, 0)\nbeat \"One\" focus A if k = \"x\" {\n dot A\n}",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`k` isn't a choice"), "{err}");
    }

    /// Beats with no lengths share a figure's duration, so its timing is said once, and with no
    /// duration they're steps for a reader. `beat` gets their range wherever it's declared.
    #[test]
    fn beats_with_no_lengths_share_the_duration() {
        let doc = |head: &str| {
            scene(&format!(
                "{head}
                 param q = 6 in 4..12 step 1
                 let A = (0, 0)
                 let B = (1, 0)
                 let C = (2, 0)
                 beat \"One\" {{
                   dot A
                 }}
                 beat \"Two\" {{
                   dot B
                 }}
                 beat \"Three\" {{
                   dot C
                 }}"
            ))
            .unwrap()
        };
        let s = doc("duration 12");
        let range = |s: &Scene, id: &str| s.params.iter().find(|p| p.id == id).unwrap().range;
        assert_eq!(range(&s, "q"), [4.0, 12.0]);
        assert_eq!(range(&s, BEAT_PARAM), [0.0, 2.0]);
        let beat = Expr::sym(BEAT_PARAM);
        for (time, want) in [(0.0, 0.0), (3.9, 0.0), (4.0, 1.0), (11.9, 2.0), (12.0, 2.0)] {
            assert_eq!(at_time(&s, time, &beat), want, "at {time} s");
        }
        // A longer duration spreads them out, rather than leaving the last one to hold.
        assert_eq!(at_time(&doc("duration 30"), 10.0, &beat), 1.0);
        // No duration, no clock.
        assert_eq!(at_time(&doc(""), 20.0, &beat), 0.0);
        // Something else can still drive them.
        assert_eq!(at_time(&doc("duration 12\nbind beat = 2"), 0.0, &beat), 2.0);
    }

    #[test]
    fn a_duration_can_be_written_with_pi() {
        for written in ["2·π", "2·pi"] {
            let s = scene(&format!("duration {written}")).unwrap();
            assert_eq!(
                s.duration,
                Some(std::f64::consts::TAU),
                "duration {written}"
            );
        }
    }

    /// τ is a variable too often to be a constant, as in bipolar coordinates' (σ, τ).
    #[test]
    fn tau_is_a_name_a_figure_can_take() {
        for name in ["tau", "τ"] {
            scene(&format!("param {name} in 0..1")).unwrap();
        }
    }

    /// A name is only ever itself, but an error says what was likely meant.
    #[test]
    fn an_unknown_name_suggests_what_was_meant() {
        for (doc, wanted) in [
            (
                "let one = 3\nlet two = 10\nlet a = onetwo",
                "did you mean `one two`?",
            ),
            ("let radius = 1\nlet a = raduis", "did you mean `radius`?"),
            (
                "fn ToCoords(z) = z\nlet a = ToCo(1)",
                "did you mean `ToCoords`?",
            ),
            ("let a = smoothstp(0, 1, 0.5)", "did you mean `smoothstep`?"),
            // A built-in that can't take what it's given says so, whatever else is close.
            (
                "fn Floor2(z) = z\nlet P = (1, 2)\nlet a = floor(P)",
                "Floor needs a number",
            ),
        ] {
            let err = scene(doc).unwrap_err().to_string();
            assert!(err.contains(wanted), "{doc}: {err}");
        }
    }

    /// The constants have MathJSON's names, and Euler's identity holds exactly.
    #[test]
    fn eulers_identity_holds() {
        let s = scene(
            "let z = e^(iπ) + 1
             let w = ℯ^(ⅈ·Pi) + 1
             let g = GoldenRatio
             let d = 30·Degrees
             let k = imag(conj(2 + 3i))",
        )
        .unwrap();
        let env = env_of(&s, 0.0);
        for name in ["z.x", "z.y", "w.x", "w.y"] {
            assert!(
                env.get(name).unwrap().abs() < 1e-15,
                "{name}: {:?}",
                env.get(name)
            );
        }
        assert!(near(env.get("g").unwrap(), 1.618_033_988_749_895));
        assert!(near(env.get("d").unwrap(), std::f64::consts::PI / 6.0));
        assert_eq!(env.get("k"), Some(-3.0));
        // e^w goes straight to exp, with no logarithm of e.
        let z = &s.bindings.iter().find(|b| b.id == "z.x").unwrap().expr;
        assert!(!format!("{z:?}").contains("Ln"), "{z:?}");
        for name in ["ImaginaryUnit", "GoldenRatio"] {
            assert!(scene(&format!("let {name} = 1")).is_err(), "{name}");
        }
    }

    /// A constant is a default: a figure that takes its name gets its own value, everywhere.
    #[test]
    fn a_figure_can_take_a_constants_name() {
        for name in ["pi", "π", "e", "ℯ"] {
            let s = scene(&format!("param {name} = 3 in 0..5\nlet c = 2{name}")).unwrap();
            assert_eq!(env_of(&s, 0.0).get("c"), Some(6.0), "{name}");
            assert!(
                !crate::wgsl::emit_expr(&Expr::sym(name)).contains("3.14"),
                "{name}"
            );
        }
        let s = scene("let c = 2π + 0·pi").unwrap();
        assert!(near(
            env_of(&s, 0.0).get("c").unwrap(),
            std::f64::consts::TAU
        ));
        let c = &s.bindings.iter().find(|b| b.id == "c").unwrap().expr;
        assert_eq!(
            c.to_mathjson().to_string(),
            r#"["Add",["Multiply",2.0,"Pi"],["Multiply",0.0,"Pi"]]"#
        );
        assert!(scene("let Pi = 3").is_err());
        // Euler's number, as pasted, and `2e3` is still a thousand times 2.
        let s = scene("let c = e^2 + ℯ\nlet d = 2e\nlet k = 2e3").unwrap();
        let env = env_of(&s, 0.0);
        let e = std::f64::consts::E;
        assert!(near(env.get("c").unwrap(), e * e + e));
        assert!(near(env.get("d").unwrap(), 2.0 * e));
        assert_eq!(env.get("k"), Some(2000.0));
    }

    /// A scene's value for `name` at a time, with every binding worked out in order.
    fn at_time(s: &Scene, time: f64, e: &Expr) -> f64 {
        let mut env = Env::new(time);
        for binding in &s.bindings {
            if let Ok(v) = eval::real(&binding.expr, &env) {
                env.set(&binding.id, v);
            }
        }
        eval::real(e, &env).unwrap()
    }

    const STORY: &str = "
        pause 0.5
        beat grow \"A circle.\" for 1 show c
        beat spin for 2 show P focus P
        pause 1
        beat gone \"\" for 0.5 drop c, P
        let P = (cos(2·π·spin), sin(2·π·spin))
        curve c = circle((0, 0), (grow, 0))
        dot P
        segment axis = (-1, 0), (1, 0)";

    #[test]
    fn beats_with_lengths_are_timed_from_them() {
        let s = scene(STORY).unwrap();
        assert_eq!(s.duration, Some(5.0));
        assert_eq!(s.params[0].range, [0.0, 3.0]);
        assert_eq!(s.beat_lengths, [1.0, 2.0, 0.5]);
        // No caption keeps the one before, and `""` clears it.
        assert_eq!(s.beats, ["A circle.", "A circle.", ""]);
        let beat = Expr::sym(BEAT_PARAM);
        let cases = [
            (0.0, 0.0),
            (0.5, 0.0),
            (1.0, 0.5),
            (1.5, 1.0),
            (2.5, 1.5),
            (4.0, 2.0),
            (4.25, 2.0),
            (4.75, 2.5),
            (5.0, 3.0),
        ];
        for (time, want) in cases {
            assert!((at_time(&s, time, &beat) - want).abs() < 1e-12, "at {time}");
        }
        // A beat's name is its progress, which holds at 1 once it's done.
        let spin = Expr::sym("spin");
        assert_eq!(at_time(&s, 1.0, &spin), 0.0);
        assert!((at_time(&s, 2.5, &spin) - 0.5).abs() < 1e-12);
        assert_eq!(at_time(&s, 4.0, &spin), 1.0);
    }

    #[test]
    fn beats_show_and_drop_marks_and_say_what_they_are_about() {
        let s = scene(STORY).unwrap();
        let mark = |id: &str| s.marks.iter().find(|m| m.id == id).unwrap();
        let life = |id: &str, t: f64| at_time(&s, t, mark(id).life.as_ref().unwrap());
        // Not there until shown, arriving as its beat moves, and leaving as the dropping one does.
        assert_eq!(life("c", 0.0), 0.0);
        assert!((life("c", 1.0) - 0.5).abs() < 1e-12);
        assert_eq!(life("c", 3.0), 1.0);
        assert_eq!(life("c", 4.25), 1.0);
        assert!((life("c", 4.75) - 0.5).abs() < 1e-12);
        assert_eq!(life("c", 5.0), 0.0);
        assert_eq!(life("P", 1.5), 0.0);
        assert_eq!(life("P", 4.0), 1.0);
        // A mark no beat names is always there.
        assert!(mark("axis").life.is_none());
        // Focus starts on everything and holds once a beat names it.
        let focus = |id: &str, t: f64| at_time(&s, t, mark(id).focus.as_ref().unwrap());
        assert_eq!(focus("c", 1.5), 1.0);
        assert!((focus("c", 2.5) - 0.5).abs() < 1e-12);
        assert_eq!(focus("c", 5.0), 0.0);
        assert_eq!(focus("axis", 5.0), 0.0);
        assert!(mark("P").focus.is_none());
    }

    #[test]
    fn a_beats_block_shows_its_marks() {
        let s = scene(
            "beat first for 1
             beat second for 1 tag late {
               segment s = (0, 0), (1, 0)
             }",
        )
        .unwrap();
        let m = &s.marks[0];
        assert_eq!(m.beat, Some(1));
        assert!(m.tags.contains(&"late".to_string()));
        let life = m.life.as_ref().unwrap();
        assert_eq!(at_time(&s, 1.0, life), 0.0);
        assert!((at_time(&s, 1.5, life) - 0.5).abs() < 1e-12);
        assert_eq!(at_time(&s, 2.0, life), 1.0);
    }

    #[test]
    fn a_story_that_cannot_be_told_is_an_error() {
        let cases = [
            ("beat a for 1 show nothing", "no mark is named `nothing`"),
            ("beat a for 1 focus .nothing", "no mark is tagged `nothing`"),
            (
                "let P = (0, 0)\ndot P\nbeat a for 1 show P\nbeat b for 1 show P",
                "already there",
            ),
            (
                "let P = (0, 0)\ndot P\nbeat a for 1 drop P\nbeat b for 1 drop P",
                "isn't there",
            ),
            (
                "let P = (0, 0)\ndot P\nbeat a for 1 show P drop P",
                "twice in one beat",
            ),
            ("duration 1\nbeat a for 2", "more than the `duration`"),
            ("beat a for -1", "less than no time"),
            ("beat a for time", "uses `time`"),
            ("beat a for 1 tag t", "has none"),
            ("beat \"old\" { }\nbeat a for 1", "Give the steps names"),
            ("beat a for 1\nbeat \"old\" { }", "Give this one a name"),
            // A name is enough to make a beat a move, with no length written.
            ("beat \"old\" { }\nbeat a", "Give the steps names"),
            ("beat a\nbeat \"old\" { }", "Give this one a name"),
            ("let a = 1\nbeat a for 1", "already defined"),
        ];
        for (src, want) in cases {
            let err = scene(src).unwrap_err();
            assert!(err.message.contains(want), "{src}: {err}");
        }
    }

    #[test]
    fn handles_need_a_param_and_a_drawn_mark() {
        let ok = scene(
            "param a in 0..1
             let P = (a, 0)
             dot P
             handle P sets a = pointer.x",
        )
        .unwrap();
        assert_eq!(ok.handles[0].params().collect::<Vec<_>>(), ["a"]);
        let err = scene("let P = (0, 0)\ndot P\nhandle P sets a = pointer.x").unwrap_err();
        assert!(err.message.contains("isn't a param"), "{err}");
        let err =
            scene("param a in 0..1\nlet P = (a, 0)\nhandle P sets a = pointer.x").unwrap_err();
        assert!(err.message.contains("nothing draws"), "{err}");
    }

    #[test]
    fn a_mark_has_one_handle() {
        let err = scene(
            "param a in -1..1
             param b in -1..1
             let z = a + b·i
             dot z
             handle z sets a = pointer.x
             handle z sets b = pointer.y",
        )
        .unwrap_err();
        assert_eq!((err.line, err.col), (6, 1));
        assert!(
            err.message.starts_with(
                "`z` has a handle on line 5 already, and this is a second, on line 6: a drag takes one."
            ),
            "{err}"
        );
        assert!(
            err.message.contains("`handle z sets a = …, b = …`"),
            "{err}"
        );
        // Handles on different marks are fine, even setting the same param.
        scene(
            "param a in -1..1
             let P = (a, 0)
             let Q = (0, a)
             dot P, Q
             handle P sets a = pointer.x
             handle Q sets a = pointer.y",
        )
        .unwrap();
    }

    #[test]
    fn a_two_param_handle_lowers_both_and_names_what_isnt_a_param() {
        let ok = scene(
            "param a in -1..1
             param b in -1..1
             let z = a + b·i
             dot z
             handle z sets a = pointer.x, b = real(conj(pointer)·i)",
        )
        .unwrap();
        let handle = &ok.handles[0];
        assert_eq!(handle.params().collect::<Vec<_>>(), ["a", "b"]);
        assert!(handle.sets("b") && !handle.sets("z"));
        assert_eq!(handle.sets[0].1, Expr::sym("pointer.x"));
        // conj(x + yi)·i = y + xi, whose real part is y.
        let b = handle.sets[1].1.to_mathjson().to_string();
        assert!(b.contains("pointer.y") && !b.contains("pointer.x"), "{b}");

        // Each name it sets has to be a param, and the error points at the one that isn't.
        let err = scene(
            "param a in -1..1
             let b = 0.5
             let z = a + b·i
             dot z
             handle z sets a = pointer.x, b = pointer.y",
        )
        .unwrap_err();
        assert_eq!((err.line, err.col), (5, 43));
        assert!(
            err.message
                .contains("`handle z` sets `b`, which isn't a param: only a `param` can be set"),
            "{err}"
        );
        let err = scene(
            "param a in -1..1
             let z = a + i
             dot z
             handle z sets a = pointer.x, nothing = pointer.y",
        )
        .unwrap_err();
        assert_eq!((err.line, err.col), (4, 43));
        assert!(
            err.message.contains("`nothing`, which isn't a param"),
            "{err}"
        );
    }

    #[test]
    fn a_fit_viewport_resolves_later_names() {
        let s = scene(
            "viewport { fit: c P, pad: 0.05 }
             let P = (5, 5)
             curve c = circle((0, 0), (1, 0))",
        )
        .unwrap();
        assert_eq!(s.viewport.fit.len(), 2);
        assert_eq!(s.viewport.pad, 0.05);
        let err = scene("viewport { fit: nope }").unwrap_err();
        assert!(err.message.contains("needs a point, circle"), "{err}");
    }
}
