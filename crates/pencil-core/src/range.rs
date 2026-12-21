//! What a number can be over a block of the plane, for telling that a field has no zero in a
//! block without working it out at every point there.
//!
//! A `Range` holds a step's value two ways. One is an interval, `lo` to `hi`, which every value
//! the expression takes over the block is in, and every value the floating point steps of a tape
//! make of it there: each bound is moved outward by more than a step can round. The other is a
//! straight-line form, `mid + along·ε ± rest`, ε being where in the block a point is, from -1 to
//! 1 each way. An interval forgets what a value leans on, so a quotient of two things that rise
//! and fall together, or their difference, comes out many times too wide, and a field such as
//! the Doyle spiral's is made of those. A form keeps the lean, so what's shared cancels, and
//! only what bends is left over, in `rest`: a quarter as much for a block half the size. (It's
//! affine arithmetic, kept to the two variables.) Each tightens the other.
//!
//! Beside them is `err`, the most that what a tape works out can differ from the expression
//! itself, anywhere in the block. That's what lets the form, which is of the exact value, speak
//! for the floats.
//!
//! Each rule is `None` where it can't say: where the value isn't a number somewhere in the block,
//! where it jumps, or where its slope has no bound, as a quotient's has across a zero of what
//! divides. A block that can't be bounded is one whose points are all worked out, as before.

use std::f64::consts::{PI, TAU};

/// How far a correctly rounded step can be from what it rounds, as a part of its size, and twice
/// that. `+`, `-`, `×`, `÷` and a square root are correctly rounded.
const ROUNDED: f64 = 1.0;
/// The same for `exp`, `ln`, `sin`, `cos` and a power, which a library works out to within an
/// ulp or so, and not always the nearest.
const LIBRARY: f64 = 4.0;

/// A value over a block as a straight line across it, and how far it can be from that line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Form {
    mid: f64,
    along: [f64; 2],
    rest: f64,
}

impl Form {
    fn flat(v: f64) -> Form {
        Form {
            mid: v,
            along: [0.0; 2],
            rest: 0.0,
        }
    }

    /// All that's known of a value that's somewhere between two numbers.
    fn span(lo: f64, hi: f64) -> Form {
        let mid = (lo + hi) / 2.0;
        Form::made(
            mid,
            [0.0; 2],
            (hi - mid).max(mid - lo),
            lo.abs().max(hi.abs()),
        )
    }

    /// A form whose parts were worked out in floats, from terms whose sizes come to `terms`:
    /// what rounding them can have lost goes into `rest`.
    fn made(mid: f64, along: [f64; 2], rest: f64, terms: f64) -> Form {
        Form {
            mid,
            along,
            rest: rest * (1.0 + 1e-12) + 8.0 * f64::EPSILON * terms + f64::MIN_POSITIVE,
        }
    }

    fn lean(self) -> f64 {
        self.along[0].abs() + self.along[1].abs()
    }

    /// The most the value is from `mid`.
    fn reach(self) -> f64 {
        self.lean() + self.rest
    }

    /// The sizes of its parts, added up.
    fn size(self) -> f64 {
        self.mid.abs() + self.reach()
    }

    fn negate(self) -> Form {
        Form {
            mid: -self.mid,
            along: self.along.map(|a| -a),
            rest: self.rest,
        }
    }

    fn plus(self, b: Form) -> Form {
        Form::made(
            self.mid + b.mid,
            [self.along[0] + b.along[0], self.along[1] + b.along[1]],
            self.rest + b.rest,
            self.size() + b.size(),
        )
    }

    fn subtract(self, b: Form) -> Form {
        self.plus(b.negate())
    }

    /// `(m₁ + L₁ ± r₁)(m₂ + L₂ ± r₂)`: the straight part is `m₁L₂ + m₂L₁`, and the rest is all
    /// that's left. Of that, `aε·bε` is between 0 and `ab`, so half of it goes to the middle.
    fn multiply(self, b: Form) -> Form {
        let same = [self.along[0] * b.along[0], self.along[1] * b.along[1]];
        Form::made(
            self.mid * b.mid + (same[0] + same[1]) / 2.0,
            [
                self.mid * b.along[0] + b.mid * self.along[0],
                self.mid * b.along[1] + b.mid * self.along[1],
            ],
            self.mid.abs() * b.rest + b.mid.abs() * self.rest + self.reach() * b.reach()
                - (same[0].abs() + same[1].abs()) / 2.0,
            self.size() * b.size(),
        )
    }

    /// A function of a value that's between `lo` and `hi`, as the line that touches it at a
    /// point `x0` there: `f` gives the function and its slope at a point, and `bend` is the
    /// most its second derivative is in size between `lo` and `hi`, which is how far the
    /// function can leave that line.
    fn curve(self, [lo, hi]: [f64; 2], f: impl Fn(f64) -> (f64, f64), bend: f64) -> Form {
        let x0 = self.mid.clamp(lo, hi);
        let (f0, slope) = f(x0);
        let (shift, far) = (self.mid - x0, (hi - x0).max(x0 - lo));
        let off = bend * far * far / 2.0;
        Form::made(
            f0 + slope * shift,
            self.along.map(|a| slope * a),
            slope.abs() * self.rest + off,
            f0.abs() + slope.abs() * (shift.abs() + self.reach()) + off,
        )
    }
}

/// The values a step takes over a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub lo: f64,
    pub hi: f64,
    /// The most a tape's value can differ from the exact one.
    pub err: f64,
    /// The exact value, as a line across the block.
    form: Form,
}

impl Range {
    /// Zero, all over the block.
    pub const ZERO: Range = Range {
        lo: 0.0,
        hi: 0.0,
        err: 0.0,
        form: Form {
            mid: 0.0,
            along: [0.0; 2],
            rest: 0.0,
        },
    };

    /// No value: what isn't a number, which nothing is between.
    pub const NONE: Range = Range {
        lo: f64::NAN,
        hi: f64::NAN,
        ..Range::ZERO
    };

    /// A value that is the same all over the block, and taken as exact.
    pub fn point(v: f64) -> Option<Range> {
        v.is_finite().then_some(Range {
            lo: v,
            hi: v,
            err: 0.0,
            form: Form::flat(v),
        })
    }

    /// A variable anywhere between two values, which are exact: the block's first variable or
    /// its second, by `which`.
    pub fn between(a: f64, b: f64, which: usize) -> Option<Range> {
        let (lo, hi) = (a.min(b), a.max(b));
        let [mid, half] = Range::place(lo, hi);
        // A point of it is `mid + half·ε` to within what rounding the two has lost.
        let form = match which {
            0 | 1 => {
                let mut along = [0.0; 2];
                along[which] = half;
                Form::made(mid, along, 0.0, mid.abs() + half)
            }
            _ => Form::span(lo, hi),
        };
        (lo.is_finite() && hi.is_finite() && form.rest.is_finite()).then_some(Range {
            lo,
            hi,
            err: 0.0,
            form,
        })
    }

    /// The middle of a variable's span and half its length, as `between` and `sided` take them.
    fn place(lo: f64, hi: f64) -> [f64; 2] {
        [(lo + hi) / 2.0, (hi - lo) / 2.0]
    }

    /// Whether the value keeps one sign over a part of the block, and whether that's below
    /// zero: a tape's value, at every point of the part. `whole` is what each variable was
    /// `between`, and `part` what it's between there.
    pub fn sided(&self, whole: &[[f64; 2]; 2], part: &[[f64; 2]; 2]) -> Option<bool> {
        let (mut mid, mut spread) = (self.form.mid, 0.0);
        for k in 0..2 {
            let [c, h] = Range::place(whole[k][0].min(whole[k][1]), whole[k][0].max(whole[k][1]));
            let (a, b) = ((part[k][0] - c) / h, (part[k][1] - c) / h);
            mid += self.form.along[k] * (a + b) / 2.0;
            spread += self.form.along[k].abs() * (b - a).abs() / 2.0;
        }
        // What rounding these few steps can have lost, with a great deal to spare.
        let lost = 1e-12 * self.form.size();
        let reach = spread + self.form.rest + self.err + lost;
        if mid - reach > 0.0 {
            Some(false)
        } else if mid + reach < 0.0 {
            Some(true)
        } else {
            None
        }
    }

    /// How much of the value's spread over the block each variable accounts for, as the line
    /// has it: what tells which of them to halve.
    pub fn leans(&self) -> [f64; 2] {
        self.form.along.map(f64::abs)
    }

    /// The largest size a value has.
    pub fn mag(self) -> f64 {
        self.lo.abs().max(self.hi.abs())
    }

    /// The smallest size a value has, for a range that doesn't hold zero.
    fn mig(self) -> f64 {
        self.lo.abs().min(self.hi.abs())
    }

    fn holds_zero(self) -> bool {
        self.lo <= 0.0 && self.hi >= 0.0
    }

    fn span(self) -> [f64; 2] {
        [self.lo, self.hi]
    }

    /// A step's range from the exact bounds of its result, moved outward by `ulps` of rounding,
    /// with the error its operands brought and the rounding's own, and its form, each bound
    /// taken from whichever of the two is nearer.
    fn made(lo: f64, hi: f64, err: f64, ulps: f64, form: Form) -> Option<Range> {
        let slack = |v: f64| v.abs() * (ulps * f64::EPSILON) + f64::MIN_POSITIVE;
        let (mut lo, mut hi) = (lo - slack(lo), hi + slack(hi));
        // What the operands brought is itself worked out in floats, so it's rounded up.
        let err = err * (1.0 + 16.0 * f64::EPSILON) + slack(lo.abs().max(hi.abs()));
        // The form is of the exact value, and a tape's is within `err` of that.
        let reach = (form.reach() + err) * (1.0 + 1e-12) + 4.0 * f64::EPSILON * form.mid.abs();
        let (low, high) = (form.mid - reach, form.mid + reach);
        if low.max(lo) <= high.min(hi) {
            (lo, hi) = (lo.max(low), hi.min(high));
        }
        // A sum is a number only if each part is, or it would be an infinity or none at all.
        let all = lo + hi + err + form.mid + form.along[0] + form.along[1] + form.rest;
        (all.is_finite() && lo <= hi).then_some(Range { lo, hi, err, form })
    }

    /// A range that's known not to go below `least`, as a square doesn't go below zero.
    fn at_least(self, least: f64) -> Range {
        Range {
            lo: self.lo.max(least),
            hi: self.hi.max(least),
            ..self
        }
    }

    pub fn negate(self) -> Option<Range> {
        Some(Range {
            lo: -self.hi,
            hi: -self.lo,
            err: self.err,
            form: self.form.negate(),
        })
    }

    pub fn plus(self, b: Range) -> Option<Range> {
        let form = self.form.plus(b.form);
        Range::made(
            self.lo + b.lo,
            self.hi + b.hi,
            self.err + b.err,
            ROUNDED,
            form,
        )
    }

    pub fn subtract(self, b: Range) -> Option<Range> {
        let form = self.form.subtract(b.form);
        Range::made(
            self.lo - b.hi,
            self.hi - b.lo,
            self.err + b.err,
            ROUNDED,
            form,
        )
    }

    pub fn multiply(self, b: Range) -> Option<Range> {
        let p = [
            self.lo * b.lo,
            self.lo * b.hi,
            self.hi * b.lo,
            self.hi * b.hi,
        ];
        let lo = p.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = p.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        // ãb̃ − ab = ã(b̃ − b) + b(ã − a), and ã is in this range as a is.
        let err = self.mag() * b.err + b.mag() * self.err;
        Range::made(lo, hi, err, ROUNDED, self.form.multiply(b.form))
    }

    pub fn divide(self, b: Range) -> Option<Range> {
        if b.holds_zero() {
            return None;
        }
        let q = [
            self.lo / b.lo,
            self.lo / b.hi,
            self.hi / b.lo,
            self.hi / b.hi,
        ];
        let lo = q.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = q.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        // ã/b̃ − a/b = (ã − a)/b̃ + a(b − b̃)/(b·b̃).
        let least = b.mig();
        let err = (self.err + self.mag() / least * b.err) / least;
        // 1/x bends by 2/x³, and the quotient is the product with it.
        let over = b.form.curve(
            b.span(),
            |x| (1.0 / x, -1.0 / (x * x)),
            2.0 / (least * least * least),
        );
        Range::made(lo, hi, err, ROUNDED, self.form.multiply(over))
    }

    pub fn square(self) -> Option<Range> {
        let (a, b) = (self.lo * self.lo, self.hi * self.hi);
        let (lo, hi) = if self.holds_zero() {
            (0.0, a.max(b))
        } else {
            (a.min(b), a.max(b))
        };
        let form = self.form.multiply(self.form);
        // A float times itself is never below zero.
        Range::made(lo, hi, 2.0 * self.mag() * self.err, ROUNDED, form).map(|r| r.at_least(0.0))
    }

    pub fn sqrt(self) -> Option<Range> {
        // At zero its slope has no bound.
        if self.lo <= 0.0 {
            return None;
        }
        let low = self.lo.sqrt();
        let form = self.form.curve(
            self.span(),
            |x| (x.sqrt(), 0.5 / x.sqrt()),
            0.25 / (self.lo * low),
        );
        Range::made(low, self.hi.sqrt(), self.err / (2.0 * low), ROUNDED, form)
    }

    pub fn exp(self) -> Option<Range> {
        let top = self.hi.exp();
        let form = self.form.curve(self.span(), |x| (x.exp(), x.exp()), top);
        Range::made(self.lo.exp(), top, 2.0 * top * self.err, LIBRARY, form)
            .map(|r| r.at_least(0.0))
    }

    pub fn ln(self) -> Option<Range> {
        if self.lo <= 0.0 {
            return None;
        }
        let form = self.form.curve(
            self.span(),
            |x| (x.ln(), 1.0 / x),
            1.0 / (self.lo * self.lo),
        );
        Range::made(
            self.lo.ln(),
            self.hi.ln(),
            self.err / self.lo,
            LIBRARY,
            form,
        )
    }

    pub fn sin(self) -> Option<Range> {
        self.wave(f64::sin, PI / 2.0, |x| (x.sin(), x.cos()))
    }

    pub fn cos(self) -> Option<Range> {
        self.wave(f64::cos, 0.0, |x| (x.cos(), -x.sin()))
    }

    /// A sine or a cosine, which is 1 at `peak` and every turn from it, and -1 half a turn on.
    /// `slope` gives it and its slope at a point. Neither bends by more than 1.
    fn wave(self, f: fn(f64) -> f64, peak: f64, slope: fn(f64) -> (f64, f64)) -> Option<Range> {
        let (a, b) = (f(self.lo), f(self.hi));
        let (mut lo, mut hi) = (a.min(b), a.max(b));
        // Where the peaks are is known only as well as π is, so the range is looked at a little
        // wider than it is, and far from zero, where that's worse, it's taken to hold them all.
        let reach = 1e-9 * (1.0 + self.mag());
        let holds = |at: f64| {
            let next = at + TAU * ((self.lo - reach - at) / TAU).ceil();
            next <= self.hi + reach
        };
        let wide = self.mag() > 1e6 || self.hi - self.lo >= TAU;
        if wide || holds(peak) {
            hi = 1.0;
        }
        if wide || holds(peak + PI) {
            lo = -1.0;
        }
        let form = if wide {
            Form::span(-1.0, 1.0)
        } else {
            self.form.curve(self.span(), slope, 1.0)
        };
        let r = Range::made(lo, hi, self.err, LIBRARY, form)?;
        Some(Range {
            lo: r.lo.max(-1.0),
            hi: r.hi.min(1.0),
            ..r
        })
    }

    pub fn abs(self) -> Option<Range> {
        if self.lo >= 0.0 {
            Some(self)
        } else if self.hi <= 0.0 {
            self.negate()
        } else {
            // It turns a corner at zero, which no one line follows.
            Range::made(0.0, self.mag(), self.err, 0.0, Form::span(0.0, self.mag()))
        }
    }

    pub fn min(self, b: Range) -> Option<Range> {
        if self.hi <= b.lo {
            return Some(self);
        }
        if b.hi <= self.lo {
            return Some(b);
        }
        let (lo, hi) = (self.lo.min(b.lo), self.hi.min(b.hi));
        Range::made(lo, hi, self.err.max(b.err), 0.0, Form::span(lo, hi))
    }

    pub fn max(self, b: Range) -> Option<Range> {
        if self.lo >= b.hi {
            return Some(self);
        }
        if b.lo >= self.hi {
            return Some(b);
        }
        let (lo, hi) = (self.lo.max(b.lo), self.hi.max(b.hi));
        Range::made(lo, hi, self.err.max(b.err), 0.0, Form::span(lo, hi))
    }

    /// A whole number only where it's the same one all over the block: it jumps between them.
    pub fn floor(self) -> Option<Range> {
        (self.lo.floor() == self.hi.floor())
            .then(|| Range::point(self.lo.floor()))
            .flatten()
    }

    /// A sign only where zero isn't in the block, since it jumps there.
    pub fn sign(self) -> Option<Range> {
        if self.lo > 0.0 {
            Range::point(1.0)
        } else if self.hi < 0.0 {
            Range::point(-1.0)
        } else {
            None
        }
    }

    /// A power whose exponent is one number all over the block: a whole one of 1 or more, or any
    /// at all of a base that's above zero. `power` is what a tape works it out with.
    pub fn power(self, exponent: Range, power: fn(f64, f64) -> f64) -> Option<Range> {
        if exponent.lo != exponent.hi || exponent.err != 0.0 {
            return None;
        }
        let n = exponent.lo;
        if n == 2.0 {
            return self.square();
        }
        let whole = n.fract() == 0.0 && (1.0..=64.0).contains(&n);
        if !(whole || self.lo > 0.0) {
            return None;
        }
        if n == 1.0 {
            return Some(self);
        }
        let (a, b) = (power(self.lo, n), power(self.hi, n));
        let even = whole && n % 2.0 == 0.0;
        let (lo, hi) = if even && self.holds_zero() {
            (0.0, a.max(b))
        } else {
            (a.min(b), a.max(b))
        };
        // Its slope, n·xⁿ⁻¹, and its bend, n(n-1)·xⁿ⁻², are each largest in size at one end.
        let most = |p: f64| power(self.lo, p).abs().max(power(self.hi, p).abs());
        let form = self.form.curve(
            self.span(),
            |x| (power(x, n), n * power(x, n - 1.0)),
            (n * (n - 1.0)).abs() * most(n - 2.0),
        );
        let err = 2.0 * n.abs() * most(n - 1.0) * self.err;
        let r = Range::made(lo, hi, err, LIBRARY, form)?;
        Some(if even { r.at_least(0.0) } else { r })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(lo: f64, hi: f64) -> Range {
        Range::between(lo, hi, 0).unwrap()
    }

    /// Every value a rule's function takes over its ranges is in the range the rule gives.
    #[test]
    fn a_range_holds_every_value() {
        let ends = [-7.5, -2.0, -0.3, 0.0, 0.4, 1.0, 3.25, 9.0, 40.0];
        let mut pairs = Vec::new();
        for (i, &lo) in ends.iter().enumerate() {
            for &hi in &ends[i..] {
                pairs.push((r(lo, hi), Range::between(lo, hi, 1).unwrap()));
            }
        }
        let inside = |a: Range| {
            (0..=16).map(move |k| (a.lo + (a.hi - a.lo) * f64::from(k) / 16.0).clamp(a.lo, a.hi))
        };
        let holds = |got: Option<Range>, v: f64, what: &str, a: Range| {
            if let Some(got) = got {
                assert!(
                    got.lo <= v && v <= got.hi,
                    "{what} of {a:?}: {v} not in {got:?}"
                );
            }
        };
        type One = (&'static str, fn(Range) -> Option<Range>, fn(f64) -> f64);
        let ones: [One; 10] = [
            ("square", Range::square, |x| x * x),
            ("sqrt", Range::sqrt, f64::sqrt),
            ("exp", Range::exp, f64::exp),
            ("ln", Range::ln, f64::ln),
            ("sin", Range::sin, f64::sin),
            ("cos", Range::cos, f64::cos),
            ("abs", Range::abs, f64::abs),
            ("negate", Range::negate, |x| -x),
            ("cube", |a| a.power(r(3.0, 3.0), f64::powf), |x| x.powf(3.0)),
            (
                "a root",
                |a| a.power(r(0.3, 0.3), f64::powf),
                |x| x.powf(0.3),
            ),
        ];
        for &(a, _) in &pairs {
            for (what, rule, f) in ones {
                let got = rule(a);
                for x in inside(a) {
                    holds(got, f(x), what, a);
                }
            }
        }
        type Two = (
            &'static str,
            fn(Range, Range) -> Option<Range>,
            fn(f64, f64) -> f64,
        );
        let twos: [Two; 6] = [
            ("add", Range::plus, |x, y| x + y),
            ("subtract", Range::subtract, |x, y| x - y),
            ("multiply", Range::multiply, |x, y| x * y),
            ("divide", Range::divide, |x, y| x / y),
            ("min", Range::min, f64::min),
            ("max", Range::max, f64::max),
        ];
        for &(a, _) in &pairs {
            for &(_, b) in &pairs {
                for (what, rule, f) in twos {
                    let got = rule(a, b);
                    for x in inside(a) {
                        for y in inside(b) {
                            holds(got, f(x, y), what, a);
                        }
                    }
                }
            }
        }
    }

    /// Where a value is on its form's line, to within the form's `rest` and the tape's `err`:
    /// at each of a grid of points of a block, the value there is that near the line there.
    fn on_its_line(
        what: &str,
        block: [[f64; 2]; 2],
        rule: impl Fn(Range, Range) -> Option<Range>,
        f: impl Fn(f64, f64) -> f64,
    ) -> Range {
        let x = Range::between(block[0][0], block[0][1], 0).unwrap();
        let y = Range::between(block[1][0], block[1][1], 1).unwrap();
        let got = rule(x, y).unwrap_or_else(|| panic!("{what} has no range"));
        for i in 0..=12 {
            for j in 0..=12 {
                let e = [f64::from(i) / 6.0 - 1.0, f64::from(j) / 6.0 - 1.0];
                let at = |k: usize| {
                    let [c, h] = Range::place(block[k][0], block[k][1]);
                    (c + h * e[k]).clamp(block[k][0], block[k][1])
                };
                let v = f(at(0), at(1));
                let line = got.form.mid + got.form.along[0] * e[0] + got.form.along[1] * e[1];
                let off = (v - line).abs();
                // The point is where ε says to within rounding, which the line's slope scales.
                let near = got.form.rest + got.err + 1e-12 * got.form.size();
                assert!(
                    off <= near,
                    "{what} at {e:?}: {v} is {off} from its line, past {near}"
                );
                assert!(
                    got.lo <= v && v <= got.hi,
                    "{what} at {e:?}: {v} not in {got:?}"
                );
            }
        }
        got
    }

    #[test]
    fn a_form_is_a_line_the_value_stays_by() {
        let block = [[0.3, 0.9], [-1.4, -0.8]];
        on_its_line("a sum", block, |x, y| x.plus(y), |x, y| x + y);
        on_its_line("a product", block, |x, y| x.multiply(y), |x, y| x * y);
        on_its_line("a quotient", block, |x, y| x.divide(y), |x, y| x / y);
        on_its_line(
            "a square",
            block,
            |x, y| x.plus(y)?.square(),
            |x, y| (x + y) * (x + y),
        );
        on_its_line(
            "a root",
            block,
            |x, y| x.subtract(y)?.sqrt(),
            |x, y| (x - y).sqrt(),
        );
        on_its_line(
            "exp",
            block,
            |x, y| x.multiply(y)?.exp(),
            |x, y| (x * y).exp(),
        );
        on_its_line("ln", block, |x, y| x.subtract(y)?.ln(), |x, y| (x - y).ln());
        on_its_line(
            "sin",
            block,
            |x, y| x.multiply(y)?.sin(),
            |x, y| (x * y).sin(),
        );
        on_its_line("cos", block, |x, y| x.plus(y)?.cos(), |x, y| (x + y).cos());
        on_its_line(
            "a cube",
            block,
            |x, y| x.plus(y)?.power(r(3.0, 3.0), f64::powf),
            |x, y| (x + y).powf(3.0),
        );
        on_its_line(
            "a power of a base above zero",
            block,
            |x, y| x.subtract(y)?.power(r(-1.5, -1.5), f64::powf),
            |x, y| (x - y).powf(-1.5),
        );
        // A corner, which no line follows, is still held.
        on_its_line("abs", block, |x, y| x.plus(y)?.abs(), |x, y| (x + y).abs());
        on_its_line("min", block, |x, y| x.min(y.negate()?), |x, y| x.min(-y));
    }

    /// What an interval loses, a form keeps: the quotient of two things that rise together, and
    /// the difference of two such, which is what a field such as a Doyle spiral's is made of.
    #[test]
    fn what_rises_together_cancels() {
        let block = [[1.0, 1.05], [0.6, 0.63]];
        // (e^x·y + 1)² / (e^x·y + 2)²: top and bottom both grow with x and with y.
        let rule = |x: Range, y: Range| {
            let c = x.exp()?.multiply(y)?;
            let (one, two) = (Range::point(1.0)?, Range::point(2.0)?);
            c.plus(one)?.square()?.divide(c.plus(two)?.square()?)
        };
        let f = |x: f64, y: f64| {
            let c = x.exp() * y;
            (c + 1.0) * (c + 1.0) / ((c + 2.0) * (c + 2.0))
        };
        let got = on_its_line("a quotient of squares", block, rule, f);
        let (low, high) = (f(1.0, 0.6), f(1.05, 0.63));
        eprintln!("{} wide for what's {} wide", got.hi - got.lo, high - low);
        assert!(
            got.hi - got.lo < 3.0 * (high - low),
            "{got:?} for what's between {low} and {high}"
        );
        // Without the form it's several times as wide.
        let plain = |x: Range, y: Range| {
            let flat = |r: Range| Range {
                form: Form::span(r.lo, r.hi),
                ..r
            };
            rule(flat(x), flat(y))
        };
        let wide = plain(
            Range::between(1.0, 1.05, 0).unwrap(),
            Range::between(0.6, 0.63, 1).unwrap(),
        )
        .unwrap();
        eprintln!("{} wide without the form", wide.hi - wide.lo);
        assert!(wide.hi - wide.lo > 6.0 * (high - low), "{wide:?}");
        // And at half the size the form's rest is a quarter of what it was.
        let half = on_its_line(
            "the same at half the size",
            [[1.0, 1.025], [0.6, 0.615]],
            rule,
            f,
        );
        assert!(
            half.form.rest < 0.3 * got.form.rest,
            "{half:?} after {got:?}"
        );
    }

    /// A form says where in the block a value has a sign, without being worked out again.
    #[test]
    fn a_part_of_a_block_has_a_sign_where_the_line_says() {
        let whole = [[0.0, 1.0], [0.0, 1.0]];
        let x = Range::between(0.0, 1.0, 0).unwrap();
        let y = Range::between(0.0, 1.0, 1).unwrap();
        // x + y - 1 is zero along the diagonal.
        let v = x
            .plus(y)
            .unwrap()
            .subtract(Range::point(1.0).unwrap())
            .unwrap();
        assert_eq!(v.sided(&whole, &whole), None);
        assert_eq!(v.sided(&whole, &[[0.0, 0.4], [0.0, 0.5]]), Some(true));
        assert_eq!(v.sided(&whole, &[[0.6, 1.0], [0.5, 1.0]]), Some(false));
        assert_eq!(v.sided(&whole, &[[0.4, 0.6], [0.4, 0.6]]), None);
        // Up to the line itself, nothing is said.
        assert_eq!(v.sided(&whole, &[[0.0, 0.5], [0.0, 0.5]]), None);
    }

    #[test]
    fn a_wave_reaches_its_peaks_only_where_they_are() {
        let s = r(0.1, 1.0).sin().unwrap();
        assert!(s.hi < 0.85 && s.lo > 0.09, "{s:?}");
        assert_eq!(r(1.0, 2.0).sin().unwrap().hi, 1.0);
        assert_eq!(r(4.0, 5.0).sin().unwrap().lo, -1.0);
        assert_eq!(r(-0.5, 0.5).cos().unwrap().hi, 1.0);
        assert_eq!(r(3.0, 3.5).cos().unwrap().lo, -1.0);
        let c = r(0.5, 1.0).cos().unwrap();
        assert!(c.hi < 0.88 && c.lo > 0.54, "{c:?}");
        // Many turns from zero, and across more than a turn.
        assert_eq!(r(98.5, 99.5).sin().unwrap().lo, -1.0);
        assert!(r(100.0, 100.5).sin().unwrap().lo > -0.51);
        let far = r(-20.0, 20.0).cos().unwrap();
        assert_eq!((far.lo, far.hi), (-1.0, 1.0));
    }

    #[test]
    fn what_jumps_or_has_no_slope_has_no_range() {
        assert!(r(1.0, 2.0).divide(r(-1.0, 1.0)).is_none());
        assert!(r(1.0, 2.0).divide(r(0.0, 1.0)).is_none());
        assert!(r(0.0, 2.0).sqrt().is_none());
        assert!(r(-1.0, 2.0).ln().is_none());
        assert!(r(0.5, 1.5).floor().is_none());
        assert_eq!(r(1.25, 1.75).floor(), Range::point(1.0));
        assert!(r(-1.0, 1.0).sign().is_none());
        assert_eq!(r(-3.0, -1.0).sign(), Range::point(-1.0));
        assert!(r(-1.0, 2.0).power(r(0.5, 0.5), f64::powf).is_none());
        assert!(r(1.0, 2.0).power(r(1.0, 2.0), f64::powf).is_none());
        assert!(Range::point(f64::NAN).is_none());
        assert!(r(700.0, 800.0).exp().is_none());
    }

    /// What rounding costs a step is counted: a float's sum is within `err` of the exact one.
    #[test]
    fn a_steps_rounding_is_within_its_error() {
        // 0.1 + 0.2 isn't 0.3, by 5.6e-17.
        let sum = r(0.1, 0.1).plus(r(0.2, 0.2)).unwrap();
        assert!(sum.err >= 5.6e-17 && sum.err < 1e-15, "{sum:?}");
        // An error is carried, and a product scales it by the other side.
        let scaled = sum.multiply(r(1e6, 1e6)).unwrap();
        assert!(
            scaled.err >= sum.err * 1e6 && scaled.err < 1e-9,
            "{scaled:?}"
        );
        // Dividing by something small scales it up by as much.
        let over = sum.divide(r(1e-6, 1e-6)).unwrap();
        assert!(over.err >= sum.err * 1e6, "{over:?}");
    }
}
