//! LaTeX, as Desmos and MathLive copy it, read as Pencil text, so a formula pasted from either
//! lands on the names and products Pencil reads when it's typed: `\frac{1}{2}x^{2}` is
//! `1/2·x^2`, `\theta_{1}` is `θ_1`, and `\left|z\right|` is `abs(z)`.
//!
//! LaTeX runs single letters together as a product, `xy` being x·y, where Pencil reads one name,
//! so they come out apart. A letter before parentheses multiplies them too, unless the letter
//! is a function: a built-in, one the figure defines, or the one a line defines, as in
//! `f\left(x\right)=x^{2}`. What has no Pencil form yet, such as Desmos's piecewise braces or a
//! comparison, is an error that says so, rather than something close.

use crate::Error;
use crate::parse::{FUNCTIONS, subscripted};

/// Whether pasted text is LaTeX rather than Pencil: Pencil never writes a backslash, `^{`, or a
/// line that starts with `$`.
pub fn is_latex(text: &str) -> bool {
    text.contains('\\') || text.contains("^{") || text.trim_start().starts_with('$')
}

/// Each line of `latex` as a line of Pencil text. `functions` are the names a figure defines
/// with `fn`, which a letter before parentheses calls rather than multiplies. So are the
/// functions the pasted lines define themselves, on whichever line.
pub fn read(latex: &str, functions: &[&str]) -> Result<String, Error> {
    let defined = definitions(latex);
    let mut known: Vec<&str> = functions.to_vec();
    known.extend(defined.iter().map(String::as_str));
    let lines: Result<Vec<String>, Error> = latex
        .lines()
        .enumerate()
        .map(|(n, line)| {
            if line.trim().is_empty() {
                return Ok(String::new());
            }
            Reader::new(line, n + 1, &known)?.line()
        })
        .collect();
    // Lines copied whole end with a line break, and so does what they paste as.
    let end = if latex.ends_with('\n') { "\n" } else { "" };
    Ok(lines?.join("\n") + end)
}

/// The functions a line `read` wrote calls that Pencil doesn't have yet, as `gcd`. `read` keeps a
/// name LaTeX has and Pencil lacks, so that a figure's error names it, and this says so ahead of
/// that. `defined` are the names the figure or the pasted lines define, which are theirs.
pub fn lacking(text: &str, defined: &[&str]) -> Vec<&'static str> {
    let named = OPERATORS.iter().map(|name| pencil_function(name));
    let inverses = INVERSES.iter().map(|(_, inverse)| *inverse);
    let mut found: Vec<&'static str> = Vec::new();
    for name in named.chain(inverses) {
        let has = FUNCTIONS.iter().any(|(known, _)| *known == name) || defined.contains(&name);
        let call = format!("{name}(");
        // A call of it, and not the end of a longer name's, as `sec(` is of `arcsec(`.
        let called = text.match_indices(&call).any(|(at, _)| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        });
        if !has && called && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

/// The functions that lines of LaTeX define, as `f\left(x\right)=x^{2}` defines `f`.
pub fn definitions(latex: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in latex.lines() {
        let Ok(mut reader) = Reader::new(line, 1, &[]) else {
            continue;
        };
        reader.defining = reader.toks.iter().any(|(t, _)| *t == T::Ch('='));
        // Only its left side matters, and whatever it finds before anything it can't read.
        let _ = reader.expr();
        names.append(&mut reader.functions);
    }
    names
}

// ---- Tokens ----

#[derive(Clone, Debug, PartialEq)]
enum T {
    /// `\name`, or a backslash and one other character, as `\{`.
    Cmd(String),
    /// Digits, with a decimal point if it has one.
    Num(String),
    /// An opening delimiter: `(`, `[`, or one sized with `\left`, as `|` for `\left|`.
    Open(char),
    Close(char),
    Ch(char),
    End,
}

/// Commands that only space things out.
const SPACING: [&str; 10] = [
    ",",
    ":",
    ";",
    "!",
    " ",
    "quad",
    "qquad",
    "displaystyle",
    "textstyle",
    "limits",
];

fn lex(line: &str) -> Result<Vec<(T, usize)>, Error> {
    let mut chars: Vec<char> = line.chars().collect();
    // Math delimiters around the whole line, as MathLive copies it: `$$…$$`, `$…$`, `\[…\]`
    // and `\(…\)` become spaces, so columns still count from the line as pasted.
    let text: String = chars.iter().collect();
    let (start, end) = (
        text.len() - text.trim_start().len(),
        text.trim_end().chars().count(),
    );
    let start = text[..start].chars().count();
    for (open, close) in [("$$", "$$"), ("$", "$"), ("\\[", "\\]"), ("\\(", "\\)")] {
        let body: String = chars[start..end].iter().collect();
        if body.len() >= open.len() + close.len() && body.starts_with(open) && body.ends_with(close)
        {
            for i in 0..open.chars().count() {
                chars[start + i] = ' ';
            }
            for i in 0..close.chars().count() {
                chars[end - 1 - i] = ' ';
            }
            break;
        }
    }

    let word = |i: usize| -> (String, usize) {
        let mut j = i;
        while j < chars.len() && chars[j].is_ascii_alphabetic() {
            j += 1;
        }
        (chars[i..j].iter().collect(), j)
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (c, col) = (chars[i], i + 1);
        if c.is_whitespace() || c == '~' {
            i += 1;
        } else if c == '\\' {
            let (name, next) = match chars.get(i + 1) {
                Some(c) if c.is_ascii_alphabetic() => word(i + 1),
                Some(c) => (c.to_string(), i + 2),
                None => return Err(Error::at(0, col, "a backslash with nothing after it")),
            };
            i = next;
            if SPACING.contains(&name.as_str()) {
                continue;
            }
            // `\left(` and `\right|` are their delimiter, marked as opening or closing.
            if name == "left" || name == "right" {
                while chars.get(i).is_some_and(|c| c.is_whitespace()) {
                    i += 1;
                }
                let (delimiter, next) = match chars.get(i) {
                    Some('\\') if chars.get(i + 1).is_some_and(char::is_ascii_alphabetic) => {
                        word(i + 1)
                    }
                    Some('\\') => (
                        chars.get(i + 1).map_or(String::new(), char::to_string),
                        i + 2,
                    ),
                    Some(c) => (c.to_string(), i + 1),
                    None => (String::new(), i),
                };
                i = next;
                let Some(d) = delimiter_char(&delimiter) else {
                    return Err(Error::at(
                        0,
                        col,
                        format!("unexpected `\\{name}{delimiter}`"),
                    ));
                };
                out.push((
                    if name == "left" {
                        T::Open(d)
                    } else {
                        T::Close(d)
                    },
                    col,
                ));
                continue;
            }
            out.push((
                match name.as_str() {
                    "lvert" => T::Open('|'),
                    "rvert" => T::Close('|'),
                    "lfloor" => T::Open('⌊'),
                    "rfloor" => T::Close('⌋'),
                    "lceil" => T::Open('⌈'),
                    "rceil" => T::Close('⌉'),
                    "{" | "lbrace" => T::Open('{'),
                    "}" | "rbrace" => T::Close('}'),
                    "vert" | "mid" | "|" => T::Ch('|'),
                    _ => T::Cmd(name),
                },
                col,
            ));
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if chars.get(j) == Some(&'.') && chars.get(j + 1).is_some_and(char::is_ascii_digit) {
                j += 1;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
            }
            out.push((T::Num(chars[i..j].iter().collect()), col));
            i = j;
        } else {
            out.push((
                match c {
                    '(' | '[' => T::Open(c),
                    ')' | ']' => T::Close(c),
                    '·' | '×' => T::Cmd("cdot".into()),
                    '−' => T::Ch('-'),
                    _ => T::Ch(c),
                },
                col,
            ));
            i += 1;
        }
    }
    out.push((T::End, chars.len() + 1));
    Ok(out)
}

fn delimiter_char(written: &str) -> Option<char> {
    Some(match written {
        "(" | ")" | "[" | "]" | "|" | "." => written.chars().next()?,
        "{" | "lbrace" => '{',
        "}" | "rbrace" => '}',
        "vert" | "lvert" | "rvert" => '|',
        "lfloor" => '⌊',
        "rfloor" => '⌋',
        "lceil" => '⌈',
        "rceil" => '⌉',
        "langle" => '⟨',
        "rangle" => '⟩',
        _ => return None,
    })
}

// ---- Reading ----

/// What a formula is, as far as printing it back needs.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Num(String),
    Name(String),
    /// `+`, `-`, `±`, `∓`, `·`, `/`, `^`, or `neg`, `pm` or `mp` with one operand.
    Op(&'static str, Vec<Node>),
    Call(String, Vec<Node>),
    Tuple(Vec<Node>),
}

fn op(name: &'static str, args: Vec<Node>) -> Node {
    Node::Op(name, args)
}

pub(crate) const GREEK: [(&str, &str); 40] = [
    ("alpha", "α"),
    ("beta", "β"),
    ("gamma", "γ"),
    ("delta", "δ"),
    // `\epsilon` is drawn ϵ and `\varepsilon` ε, but a keyboard types ε, so both are that name.
    ("epsilon", "ε"),
    ("varepsilon", "ε"),
    ("zeta", "ζ"),
    ("eta", "η"),
    ("theta", "θ"),
    ("vartheta", "θ"),
    ("iota", "ι"),
    ("kappa", "κ"),
    ("lambda", "λ"),
    ("mu", "μ"),
    ("nu", "ν"),
    ("xi", "ξ"),
    ("pi", "π"),
    ("rho", "ρ"),
    ("varrho", "ρ"),
    ("sigma", "σ"),
    ("tau", "τ"),
    ("upsilon", "υ"),
    // Likewise `\phi` is drawn ϕ, and both are the φ a keyboard types.
    ("phi", "φ"),
    ("varphi", "φ"),
    ("chi", "χ"),
    ("psi", "ψ"),
    ("omega", "ω"),
    ("Gamma", "Γ"),
    ("Delta", "Δ"),
    ("Theta", "Θ"),
    ("Lambda", "Λ"),
    ("Xi", "Ξ"),
    ("Pi", "Π"),
    ("Sigma", "Σ"),
    ("Upsilon", "Υ"),
    ("Phi", "Φ"),
    ("Psi", "Ψ"),
    ("Omega", "Ω"),
    ("ell", "ℓ"),
    // MathLive writes Euler's number and the imaginary unit as commands of their own.
    ("exponentialE", "e"),
];

/// LaTeX's named operators, and the few whose Pencil name differs. The rest keep their names,
/// so one Pencil lacks, as `arcsin`, is an unknown function with a suggestion, not a guess.
const OPERATORS: [&str; 31] = [
    "sin", "cos", "tan", "sec", "csc", "cot", "sinh", "cosh", "tanh", "coth", "sech", "csch",
    "arcsin", "arccos", "arctan", "arcsinh", "arccosh", "arctanh", "ln", "log", "lg", "exp", "arg",
    "min", "max", "gcd", "lcm", "det", "sgn", "Re", "Im",
];

fn pencil_function(latex: &str) -> &str {
    match latex {
        "sgn" => "sign",
        "Re" => "real",
        "Im" => "imag",
        other => other,
    }
}

/// The inverse a `^{-1}` on a function means, by the name Pencil or MathJSON gives it.
const INVERSES: [(&str, &str); 10] = [
    ("sin", "arcsin"),
    ("cos", "arccos"),
    ("tan", "arctan"),
    ("sec", "arcsec"),
    ("csc", "arccsc"),
    ("cot", "arccot"),
    ("sinh", "arsinh"),
    ("cosh", "arcosh"),
    ("tanh", "artanh"),
    ("coth", "arcoth"),
];

fn inverse_function(name: &str) -> Option<&'static str> {
    INVERSES
        .iter()
        .find(|(of, _)| *of == name)
        .map(|(_, inverse)| *inverse)
}

struct Reader<'a> {
    toks: Vec<(T, usize)>,
    pos: usize,
    line: usize,
    functions: Vec<String>,
    known: &'a [&'a str],
    /// How many `|…|` are open, so a bare `|` closes one rather than opening another.
    bars: usize,
    /// Whether the line's first name, if parentheses follow it, is a function it defines.
    defining: bool,
}

impl<'a> Reader<'a> {
    fn new(line: &str, number: usize, known: &'a [&'a str]) -> Result<Self, Error> {
        let toks = lex(line).map_err(|e| Error::at(number, e.col, e.message))?;
        Ok(Reader {
            toks,
            pos: 0,
            line: number,
            functions: Vec::new(),
            known,
            bars: 0,
            defining: false,
        })
    }

    fn peek(&self) -> &T {
        &self.toks[self.pos].0
    }

    fn bump(&mut self) -> T {
        let t = self.toks[self.pos].0.clone();
        if t != T::End {
            self.pos += 1;
        }
        t
    }

    fn eat(&mut self, t: &T) -> bool {
        if self.peek() == t {
            self.bump();
            return true;
        }
        false
    }

    fn error(&self, message: impl Into<String>) -> Error {
        Error::at(self.line, self.toks[self.pos].1, message)
    }

    fn expect(&mut self, t: T, what: &str) -> Result<(), Error> {
        if self.eat(&t) {
            return Ok(());
        }
        Err(self.error(format!("expected {what}, found {}", shown(self.peek()))))
    }

    /// A line: an expression, or two either side of `=`, as Desmos copies a definition. A name
    /// with parentheses that starts a line with `=` in it is the function the line defines, as
    /// `f\left(x\right)=x^{2}`, so it's called on the right too.
    fn line(mut self) -> Result<String, Error> {
        self.defining = self.toks.iter().any(|(t, _)| *t == T::Ch('='));
        let left = self.expr()?;
        self.defining = false;
        let text = if self.eat(&T::Ch('=')) {
            let right = self.expr()?;
            format!("{} = {}", print(&left).0, print(&right).0)
        } else {
            print(&left).0
        };
        match self.peek() {
            T::End => Ok(text),
            t if comparison(t) => Err(self.error(
                "a comparison has no Pencil form yet: Pencil's expressions are numbers and points",
            )),
            T::Ch(',') => {
                Err(self.error("a list has no Pencil form yet; paste one formula per line"))
            }
            other => Err(self.error(format!("expected the end, found {}", shown(other)))),
        }
    }

    fn is_function(&self, name: &str) -> bool {
        self.functions.iter().any(|f| f == name)
            || self.known.contains(&name)
            || FUNCTIONS.iter().any(|(f, _)| subscripted(f) == name)
    }

    fn expr(&mut self) -> Result<Node, Error> {
        let mut left = self.term()?;
        loop {
            let name = match self.peek() {
                T::Ch('+') => "+",
                T::Ch('-') => "-",
                // Both signs. Where the formula goes decides whether Pencil takes it: in what
                // a collection draws it's two branches, and as a whole range an interval.
                T::Cmd(c) if c == "pm" => "±",
                T::Cmd(c) if c == "mp" => "∓",
                _ => return Ok(left),
            };
            self.bump();
            left = op(name, vec![left, self.term()?]);
        }
    }

    fn term(&mut self) -> Result<Node, Error> {
        let mut left = self.signed()?;
        loop {
            let name = match self.peek() {
                T::Ch('*') => "·",
                T::Cmd(c) if c == "cdot" || c == "times" || c == "ast" => "·",
                T::Ch('/') => "/",
                T::Cmd(c) if c == "div" => "/",
                _ => return Ok(left),
            };
            self.bump();
            left = op(name, vec![left, self.signed()?]);
        }
    }

    fn signed(&mut self) -> Result<Node, Error> {
        if self.eat(&T::Ch('-')) {
            return Ok(op("neg", vec![self.signed()?]));
        }
        if self.eat(&T::Ch('+')) {
            return self.signed();
        }
        if self.eat(&T::Cmd("pm".into())) {
            return Ok(op("pm", vec![self.signed()?]));
        }
        if self.eat(&T::Cmd("mp".into())) {
            return Ok(op("mp", vec![self.signed()?]));
        }
        self.run(false)
    }

    /// Factors side by side, which multiply. As a function's argument written without
    /// parentheses, as `\sin 2x`, the run stops at the next function, so `\sin x\cos x` is
    /// sin(x)·cos(x).
    fn run(&mut self, argument: bool) -> Result<Node, Error> {
        let mut left = self.power()?;
        while self.starts_factor(argument) {
            left = op("·", vec![left, self.power()?]);
        }
        Ok(left)
    }

    fn starts_factor(&self, argument: bool) -> bool {
        match self.peek() {
            T::Num(_) | T::Open(_) => true,
            T::Ch('{') => true,
            T::Ch('|') => self.bars == 0,
            T::Ch(c) => c.is_alphabetic(),
            T::Cmd(c) => {
                let function = OPERATORS.contains(&c.as_str()) || c == "operatorname";
                let operator = matches!(
                    c.as_str(),
                    "cdot" | "times" | "ast" | "div" | "pm" | "mp" | "circ" | "degree"
                );
                !(argument && function || operator || comparison(self.peek()))
            }
            _ => false,
        }
    }

    fn power(&mut self) -> Result<Node, Error> {
        let mut base = self.primary()?;
        loop {
            if self.eat(&T::Cmd("degree".into())) {
                base = op("·", vec![base, Node::Name("Degrees".into())]);
            } else if *self.peek() == T::Ch('^') {
                self.bump();
                if self.degrees_follow() {
                    base = op("·", vec![base, Node::Name("Degrees".into())]);
                    continue;
                }
                base = op("^", vec![base, self.argument()?]);
            } else if *self.peek() == T::Ch('.') {
                // A part of anything but a name, as `T\left(t\right).y`: Pencil's `imag(T(t))`.
                let part = match self.part_name()? {
                    "x" | "real" => "real",
                    _ => "imag",
                };
                base = Node::Call(part.into(), vec![base]);
            } else if *self.peek() == T::Ch('_') {
                return Err(self.error("a subscript can only follow a name, as in `x_{1}`"));
            } else if matches!(self.peek(), T::Ch('!' | '\'')) {
                return Err(self.error(format!("{} has no Pencil form yet", shown(self.peek()))));
            } else {
                return Ok(base);
            }
        }
    }

    /// `^{\circ}` or `^\circ`, a degree sign, which is MathJSON's `Degrees`.
    fn degrees_follow(&mut self) -> bool {
        let circ = T::Cmd("circ".into());
        if self.eat(&circ) {
            return true;
        }
        if *self.peek() == T::Ch('{')
            && self.toks[self.pos + 1].0 == circ
            && self
                .toks
                .get(self.pos + 2)
                .is_some_and(|t| t.0 == T::Ch('}'))
        {
            self.pos += 3;
            return true;
        }
        false
    }

    /// A command's argument: a group in braces, or one token, so `x^23` is x²·3 as in LaTeX.
    fn argument(&mut self) -> Result<Node, Error> {
        match self.peek().clone() {
            T::Ch('{') => {
                self.bump();
                let inner = self.expr()?;
                self.expect(T::Ch('}'), "`}`")?;
                Ok(inner)
            }
            T::Num(digits) => {
                let mut rest = digits.chars();
                let first = rest.next().unwrap();
                let rest: String = rest.collect();
                if rest.is_empty() {
                    self.bump();
                } else {
                    let col = self.toks[self.pos].1;
                    self.toks[self.pos] = (T::Num(rest), col + 1);
                }
                Ok(Node::Num(normal_number(&first.to_string())))
            }
            T::Ch(c) if c.is_alphabetic() => {
                self.bump();
                Ok(Node::Name(c.to_string()))
            }
            T::Cmd(_) => self.primary(),
            other => Err(self.error(format!("expected an argument, found {}", shown(&other)))),
        }
    }

    fn primary(&mut self) -> Result<Node, Error> {
        let token = self.peek().clone();
        match token {
            T::Num(digits) => {
                self.bump();
                Ok(Node::Num(normal_number(&digits)))
            }
            T::Ch(c) if c.is_alphabetic() => {
                let first = self.pos == 0;
                self.bump();
                let name = self.subscript(c.to_string())?;
                self.name_or_call(name, first)
            }
            T::Cmd(command) => self.command(&command),
            T::Open('(') => {
                self.bump();
                let first = self.expr()?;
                let node = if self.eat(&T::Ch(',')) {
                    let second = self.expr()?;
                    if *self.peek() == T::Ch(',') {
                        return Err(self.error("a point in Pencil has two coordinates"));
                    }
                    Node::Tuple(vec![first, second])
                } else {
                    first
                };
                self.expect(T::Close(')'), "`)`")?;
                Ok(node)
            }
            T::Open('|') | T::Ch('|') => {
                self.bump();
                self.bars += 1;
                let inner = self.expr();
                self.bars -= 1;
                let inner = inner?;
                if !self.eat(&T::Close('|')) {
                    self.expect(T::Ch('|'), "a closing `|`")?;
                }
                Ok(Node::Call("abs".into(), vec![inner]))
            }
            T::Open('⌊') => {
                self.bump();
                let inner = self.expr()?;
                self.expect(T::Close('⌋'), "`\\rfloor`")?;
                Ok(Node::Call("floor".into(), vec![inner]))
            }
            T::Open('⌈') => {
                self.bump();
                let inner = self.expr()?;
                self.expect(T::Close('⌉'), "`\\rceil`")?;
                Ok(Node::Call("ceil".into(), vec![inner]))
            }
            T::Ch('{') => {
                self.bump();
                let inner = self.expr()?;
                self.expect(T::Ch('}'), "`}`")?;
                Ok(inner)
            }
            T::Open('{') => {
                Err(self.error("Desmos's piecewise `{condition: value}` has no Pencil form yet"))
            }
            T::Open('[') => Err(self.error("a list has no Pencil form yet")),
            other if comparison(&other) => Err(self.error(
                "a comparison has no Pencil form yet: Pencil's expressions are numbers and points",
            )),
            other => Err(self.error(format!("expected an expression, found {}", shown(&other)))),
        }
    }

    fn command(&mut self, command: &str) -> Result<Node, Error> {
        let first = self.pos == 0;
        if let Some((_, letter)) = GREEK.iter().find(|(c, _)| *c == command) {
            self.bump();
            let name = self.subscript(letter.to_string())?;
            return self.name_or_call(name, first);
        }
        if OPERATORS.contains(&command) {
            self.bump();
            return self.function(pencil_function(command).to_string());
        }
        match command {
            "imaginaryI" => {
                self.bump();
                Ok(Node::Name("i".into()))
            }
            "operatorname" => {
                let col = self.toks[self.pos].1;
                self.bump();
                let word = self.word()?;
                if word == "with" || word == "for" {
                    return Err(Error::at(
                        self.line,
                        col,
                        format!(
                            "Desmos's `{word}` has no Pencil form yet: name the value with `let`"
                        ),
                    ));
                }
                self.function(pencil_function(&word).to_string())
            }
            "mathrm" | "mathit" | "text" | "textrm" | "textit" | "mathbf" => {
                self.bump();
                let word = self.word()?;
                let name = self.subscript(word)?;
                self.name_or_call(name, first)
            }
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                self.bump();
                let col = self.toks[self.pos - 1].1;
                let top = self.argument()?;
                let bottom = self.argument()?;
                // `\frac{d}{dx}` is the derivative, not d over d·x.
                let d = Node::Name("d".into());
                if top == d && matches!(&bottom, Node::Op("·", f) if f[0] == d) {
                    return Err(Error::at(
                        self.line,
                        col,
                        "a derivative has no Pencil form yet",
                    ));
                }
                Ok(op("/", vec![top, bottom]))
            }
            "sqrt" => {
                self.bump();
                if matches!(self.peek(), T::Open('[')) {
                    return Err(self.error(
                        "an n-th root has no Pencil form yet: `x^(1/n)` differs from it for negative x",
                    ));
                }
                Ok(Node::Call("sqrt".into(), vec![self.argument()?]))
            }
            "infty" => Err(self.error("infinity has no Pencil form")),
            _ => Err(self.error(format!("`\\{command}` has no Pencil form yet"))),
        }
    }

    /// `_1` or `_{12}` after a name, which joins it: `\theta_{1}` is the name `θ_1`.
    fn subscript(&mut self, name: String) -> Result<String, Error> {
        if !self.eat(&T::Ch('_')) {
            return Ok(name);
        }
        let text = match self.peek().clone() {
            T::Ch('{') => self.word()?,
            T::Num(digits) => {
                // One token, as with a power: `x_12` is x₁·2.
                let first = digits.chars().next().unwrap().to_string();
                let rest: String = digits.chars().skip(1).collect();
                if rest.is_empty() {
                    self.bump();
                } else {
                    let col = self.toks[self.pos].1;
                    self.toks[self.pos] = (T::Num(rest), col + 1);
                }
                first
            }
            T::Ch(c) if c.is_alphanumeric() => {
                self.bump();
                c.to_string()
            }
            other => {
                return Err(self.error(format!("expected a subscript, found {}", shown(&other))));
            }
        };
        Ok(subscripted(&format!("{name}_{text}")))
    }

    /// Letters and digits in braces, as in `\operatorname{mod}` or `x_{12}`.
    fn word(&mut self) -> Result<String, Error> {
        self.expect(T::Ch('{'), "`{`")?;
        let mut word = String::new();
        loop {
            match self.peek().clone() {
                T::Ch('}') if !word.is_empty() => {
                    self.bump();
                    return Ok(word);
                }
                T::Ch(c) if c.is_alphanumeric() || c == '_' => word.push(c),
                T::Num(digits) => word.push_str(&digits),
                _ => return Err(self.error("expected letters and digits in braces")),
            }
            self.bump();
        }
    }

    /// A name, called if it's a function and parentheses follow it. `first` is whether it
    /// starts the line. Three or more things in the parentheses make it a call whatever it is,
    /// since a point has two coordinates.
    fn name_or_call(&mut self, name: String, first: bool) -> Result<Node, Error> {
        if *self.peek() == T::Ch('.') {
            return self.part(name);
        }
        // `f'\left(x\right)`: primes before parentheses are a derivative, and so a call.
        let primes = self.toks[self.pos..]
            .iter()
            .take_while(|t| t.0 == T::Ch('\''))
            .count();
        if primes > 0
            && matches!(
                self.toks.get(self.pos + primes).map(|t| &t.0),
                Some(T::Open('('))
            )
        {
            self.pos += primes;
            let args = self.arguments()?;
            return Ok(Node::Call(format!("{name}{}", "'".repeat(primes)), args));
        }
        if !matches!(self.peek(), T::Open('(')) {
            return Ok(Node::Name(name));
        }
        if first && self.defining {
            self.functions.push(name.clone());
        }
        if self.is_function(&name) || self.commas_ahead() >= 2 {
            let args = self.arguments()?;
            return Ok(Node::Call(name, args));
        }
        Ok(Node::Name(name))
    }

    /// A point's part, as Desmos writes it: `A.x` and `A.y`, which Pencil writes the same way,
    /// and `A.\operatorname{real}` and `.imag`, which are `real(A)` and `imag(A)`.
    fn part(&mut self, name: String) -> Result<Node, Error> {
        Ok(match self.part_name()? {
            part @ ("x" | "y") => Node::Name(format!("{name}.{part}")),
            part => Node::Call(part.into(), vec![Node::Name(name)]),
        })
    }

    /// The part after a `.`: `x`, `y`, `real` or `imag`.
    fn part_name(&mut self) -> Result<&'static str, Error> {
        let part = match self.toks.get(self.pos + 1).map(|t| t.0.clone()) {
            Some(T::Ch('x')) => "x",
            Some(T::Ch('y')) => "y",
            Some(T::Ch('z')) => {
                return Err(
                    self.error("`.z` has no Pencil form: a point in Pencil has two coordinates")
                );
            }
            Some(T::Cmd(c)) if c == "operatorname" => {
                self.pos += 2;
                let word = self.word()?;
                return match word.as_str() {
                    "real" => Ok("real"),
                    "imag" => Ok("imag"),
                    _ => Err(self.error(format!("`.{word}` has no Pencil form yet"))),
                };
            }
            _ => {
                return Err(
                    self.error("expected a point's part after `.`: `x`, `y`, `real` or `imag`")
                );
            }
        };
        self.pos += 2;
        Ok(part)
    }

    /// How many commas the parentheses that start here hold, between their own two ends.
    fn commas_ahead(&self) -> usize {
        let (mut depth, mut commas) = (0usize, 0);
        for (t, _) in &self.toks[self.pos..] {
            match t {
                T::Open(_) => depth += 1,
                T::Close(_) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                T::Ch(',') if depth == 1 => commas += 1,
                _ => {}
            }
        }
        commas
    }

    /// A function written as an operator, `\sin`, with its argument in parentheses or not:
    /// `\sin\left(x\right)`, `\sin x`, `\sin^{2}x`.
    fn function(&mut self, name: String) -> Result<Node, Error> {
        let mut name = name;
        // `\log_{2}`: a logarithm's base. Without one, `\log` is base 10, in Desmos and MathLive.
        let mut base = None;
        if name == "log" {
            base = Some(if self.eat(&T::Ch('_')) {
                self.argument()?
            } else {
                Node::Num("10".into())
            });
        }
        let mut power = None;
        if self.eat(&T::Ch('^')) {
            let p = self.argument()?;
            // `\tan^{-1}` is the inverse, which is how Desmos writes arctan.
            if p == op("neg", vec![Node::Num("1".into())]) {
                let Some(inverse) = inverse_function(&name) else {
                    return Err(self.error(format!(
                        "`\\{name}^{{-1}}` is an inverse, which has no Pencil form yet"
                    )));
                };
                name = inverse.to_string();
            } else {
                power = Some(p);
            }
        }
        let args = if matches!(self.peek(), T::Open('(')) {
            self.arguments()?
        } else if self.starts_factor(true) {
            vec![self.run(true)?]
        } else {
            return Err(self.error(format!("`{name}` needs an argument")));
        };
        let call = match (base, args.as_slice()) {
            // log_b(x) is ln(x)/ln(b).
            (Some(base), [x]) => op(
                "/",
                vec![
                    Node::Call("ln".into(), vec![x.clone()]),
                    Node::Call("ln".into(), vec![base]),
                ],
            ),
            _ => Node::Call(name, args),
        };
        Ok(match power {
            Some(p) => op("^", vec![call, p]),
            None => call,
        })
    }

    fn arguments(&mut self) -> Result<Vec<Node>, Error> {
        self.bump();
        let mut args = Vec::new();
        if self.eat(&T::Close(')')) {
            return Ok(args);
        }
        loop {
            args.push(self.expr()?);
            if self.eat(&T::Close(')')) {
                return Ok(args);
            }
            self.expect(T::Ch(','), "`,` or `)`")?;
        }
    }
}

fn comparison(t: &T) -> bool {
    match t {
        T::Ch(c) => matches!(c, '<' | '>' | '≤' | '≥' | '≠'),
        T::Cmd(c) => matches!(
            c.as_str(),
            "le" | "leq" | "ge" | "geq" | "ne" | "neq" | "lt" | "gt" | "approx"
        ),
        _ => false,
    }
}

fn normal_number(digits: &str) -> String {
    if digits.starts_with('.') {
        format!("0{digits}")
    } else {
        digits.to_string()
    }
}

fn shown(t: &T) -> String {
    match t {
        T::Cmd(c) => format!("`\\{c}`"),
        T::Num(n) => format!("`{n}`"),
        T::Open(c) | T::Close(c) | T::Ch(c) => format!("`{c}`"),
        T::End => "the end".into(),
    }
}

// ---- Printing ----

/// Glyphs Pencil reads as a name by themselves, so a product can be written beside them.
const GLYPHS: [char; 4] = ['π', 'ℯ', 'ⅈ', 'ⅇ'];

// How tightly printed text holds together, as Pencil's grammar reads it.
const SUM: u8 = 1;
const TERM: u8 = 2;
const SIDE_BY_SIDE: u8 = 3;
const UNARY: u8 = 4;
const POWER: u8 = 5;
const ATOM: u8 = 6;

/// Pencil text for a node, and how tightly it holds together.
fn print(node: &Node) -> (String, u8) {
    let at_least = |node: &Node, min: u8| {
        let (text, prec) = print(node);
        if prec < min {
            format!("({text})")
        } else {
            text
        }
    };
    match node {
        Node::Num(n) => (n.clone(), ATOM),
        Node::Name(n) => (n.clone(), ATOM),
        Node::Call(f, args) => {
            let args: Vec<String> = args.iter().map(|a| print(a).0).collect();
            (format!("{f}({})", args.join(", ")), ATOM)
        }
        Node::Tuple(items) => {
            let items: Vec<String> = items.iter().map(|a| print(a).0).collect();
            (format!("({})", items.join(", ")), ATOM)
        }
        Node::Op(name, args) => match (*name, args.as_slice()) {
            ("+" | "-" | "±" | "∓", [a, b]) => (
                format!("{} {name} {}", at_least(a, SUM), at_least(b, TERM)),
                SUM,
            ),
            ("·", [a, b]) => {
                if side_by_side(a, b) {
                    (format!("{}{}", print(a).0, print(b).0), SIDE_BY_SIDE)
                } else {
                    (
                        format!("{}·{}", at_least(a, TERM), at_least(b, SIDE_BY_SIDE)),
                        TERM,
                    )
                }
            }
            // A denominator that's a product is bracketed, as `1/(2π)`: Pencil would read
            // `1/2π` the same way, but a reader can't be sure.
            ("/", [a, b]) => (
                format!("{}/{}", at_least(a, TERM), at_least(b, UNARY)),
                TERM,
            ),
            ("^", [a, b]) => (
                format!("{}^{}", at_least(a, ATOM), at_least(b, UNARY)),
                POWER,
            ),
            ("neg", [a]) => {
                // -(a·b) and -(a/b) are (-a)·b and (-a)/b, so the sign can lead a term.
                let (text, prec) = print(a);
                match prec {
                    TERM | SIDE_BY_SIDE => (format!("-{text}"), TERM),
                    p if p >= UNARY => (format!("-{text}"), UNARY),
                    _ => (format!("-({text})"), UNARY),
                }
            }
            // A sign is Pencil's own unary, which binds as tightly as `-`, so a product or a
            // quotient after it is bracketed: `±(2x)`, not `±2·x`.
            ("pm" | "mp", [a]) => {
                let sign = if *name == "pm" { "±" } else { "∓" };
                (format!("{sign}{}", at_least(a, UNARY)), UNARY)
            }
            _ => unreachable!("{name} with {} operands", args.len()),
        },
    }
}

/// Whether `a b` can be written side by side, as `2x`, `2πr`, `iπ` or `2sin(x)`: the right is a
/// one-letter name, a call, or a power of one, and Pencil's lexer will still see two factors
/// (a number before a letter, or a glyph on either side). `x y` would be one name, `xy`.
fn side_by_side(a: &Node, b: &Node) -> bool {
    let letter = |n: &str| {
        n.split('_')
            .next()
            .is_some_and(|stem| stem.chars().count() == 1)
    };
    let right = match b {
        Node::Name(n) => letter(n),
        Node::Call(..) => true,
        Node::Op("^", parts) => match &parts[0] {
            Node::Name(n) => letter(n),
            Node::Call(..) => true,
            _ => false,
        },
        _ => false,
    };
    let (left_text, left_prec) = print(a);
    let right_text = print(b).0;
    let left = match a {
        Node::Num(_) => !right_text.starts_with("px") && !right_text.starts_with("em"),
        Node::Name(_) => true,
        Node::Op("·", _) => left_prec == SIDE_BY_SIDE,
        _ => false,
    };
    let glyph = left_text.ends_with(GLYPHS) || right_text.starts_with(GLYPHS);
    right && left && (matches!(a, Node::Num(_)) || glyph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_whole_expression;

    fn pencil(latex: &str) -> String {
        read(latex, &[]).unwrap_or_else(|e| panic!("{latex}: {e}"))
    }

    fn error(latex: &str) -> String {
        read(latex, &[]).unwrap_err().message
    }

    #[test]
    fn what_desmos_copies_reads_as_pencil() {
        assert_eq!(pencil(r"y=\frac{1}{2}x^{2}"), "y = 1/2·x^2");
        assert_eq!(pencil(r"f\left(x\right)=x^{2}+1"), "f(x) = x^2 + 1");
        assert_eq!(pencil(r"\sin\left(2x\right)"), "sin(2x)");
        assert_eq!(pencil(r"\left|z\right|^{2}"), "abs(z)^2");
        assert_eq!(pencil(r"\sqrt{x^{2}+y^{2}}"), "sqrt(x^2 + y^2)");
        assert_eq!(pencil(r"\operatorname{mod}\left(x,2\right)"), "mod(x, 2)");
        assert_eq!(pencil(r"\left(1,2\right)"), "(1, 2)");
        assert_eq!(pencil(r"a=3"), "a = 3");
        assert_eq!(pencil("a=3\n\nb=\\frac{a}{2}\n"), "a = 3\n\nb = a/2\n");
        // Only a name with parentheses defines a function: `xy=3` is still a product.
        assert_eq!(pencil(r"xy=3"), "x·y = 3");
        assert_eq!(
            pencil(r"g\left(t\right)=2g\left(t-1\right)"),
            "g(t) = 2g(t - 1)"
        );
    }

    #[test]
    fn what_mathlive_copies_reads_as_pencil() {
        assert_eq!(
            pencil(r"$$\exponentialE^{\imaginaryI\pi}+1=0$$"),
            "e^(iπ) + 1 = 0"
        );
        assert_eq!(pencil(r"\mathrm{e}^{x}"), "e^x");
        assert_eq!(pencil(r"\frac12"), "1/2");
        assert_eq!(pencil(r"30^{\circ}"), "30·Degrees");
        assert_eq!(pencil(r"\lvert z\rvert"), "abs(z)");
    }

    #[test]
    fn letters_run_together_are_a_product_and_subscripts_join_their_name() {
        assert_eq!(pencil(r"xy"), "x·y");
        assert_eq!(pencil(r"2\pi r"), "2πr");
        assert_eq!(pencil(r"\theta_{1}"), "θ_1");
        assert_eq!(pencil(r"x_{1}y"), "x_1·y");
        assert_eq!(pencil(r"x_12"), "x_1·2");
        assert_eq!(pencil(r"x^23"), "x^2·3");
        assert_eq!(pencil(r"\varphi+\phi"), "φ + φ");
    }

    #[test]
    fn a_letter_before_parentheses_is_a_call_only_if_its_a_function() {
        assert_eq!(pencil(r"a\left(x+1\right)"), "a·(x + 1)");
        assert_eq!(read(r"a\left(x+1\right)", &["a"]).unwrap(), "a(x + 1)");
        assert_eq!(pencil(r"\sin x\cos x"), "sin(x)·cos(x)");
        assert_eq!(pencil(r"2\sin x"), "2sin(x)");
        assert_eq!(pencil(r"\sin^{2}x+1"), "sin(x)^2 + 1");
        assert_eq!(pencil(r"\sin 2x+1"), "sin(2x) + 1");
    }

    /// Forms that only showed up in real graphs: 10,000 expressions from Desmos states.
    #[test]
    fn what_real_desmos_graphs_write_reads_as_pencil() {
        // A point's parts.
        assert_eq!(pencil(r"a_{2}=C.y-A.y"), "a_2 = C.y - A.y");
        assert_eq!(pencil(r"x_{0}.x+P.\operatorname{real}"), "x_0.x + real(P)");
        assert_eq!(
            pencil(r"\left(\sqrt{z_{1}}\right).\operatorname{real}"),
            "real(sqrt(z_1))"
        );
        assert_eq!(read(r"T\left(t\right).y", &["T"]).unwrap(), "imag(T(t))");
        assert!(error(r"p.z").contains("two coordinates"));
        // Desmos writes an inverse as a power of −1.
        assert_eq!(pencil(r"\tan^{-1}\left(x\right)"), "arctan(x)");
        assert_eq!(lacking("arctan(x) + arcsec(x)·sec(x)", &[]), [""; 0]);
        // Pencil has no `gcd` yet, and the name is kept so that a figure's error says so.
        assert_eq!(lacking("gcd(a, b) + lg(x)·log(x)", &[]), ["lg", "gcd"]);
        assert_eq!(lacking("gcd(a, b)", &["gcd"]), [""; 0]);
        assert_eq!(pencil(r"\tanh^{-1}x"), "artanh(x)");
        // A logarithm is base 10 unless it says.
        assert_eq!(pencil(r"\log_{2}\left(x\right)"), "ln(x)/ln(2)");
        assert_eq!(pencil(r"\log x"), "ln(x)/ln(10)");
        // Three things in parentheses are arguments, whatever the name is.
        assert_eq!(pencil(r"E\left(tw,u_{0},v_{0}\right)"), "E(t·w, u_0, v_0)");
        // A function one line defines is a call on every line.
        assert_eq!(
            pencil("G\\left(x,y\\right)^{2}\nG\\left(u,v\\right)=u+v"),
            "G(x, y)^2\nG(u, v) = u + v"
        );
        assert_eq!(
            definitions("f\\left(x\\right)=x\ny=2x\ng_{1}\\left(t\\right)=t"),
            ["f", "g_1"]
        );
    }

    #[test]
    fn brackets_go_where_pencil_needs_them() {
        assert_eq!(pencil(r"\frac{1}{2\pi}"), "1/(2π)");
        assert_eq!(pencil(r"-\frac{b}{2a}"), "-b/(2a)");
        assert_eq!(
            pencil(r"\frac{-b+\sqrt{b^{2}-4ac}}{2a}"),
            "(-b + sqrt(b^2 - 4a·c))/(2a)"
        );
        assert_eq!(pencil(r"\left(x+1\right)^{-1}"), "(x + 1)^-1");
        assert_eq!(pencil(r"\left(-2\right)^{2}"), "(-2)^2");
        assert_eq!(pencil(r"a-\left(b-c\right)"), "a - (b - c)");
        assert_eq!(pencil(r"x^{2n}"), "x^(2n)");
        assert_eq!(pencil(r".5x"), "0.5x");
    }

    /// Whatever is printed reads back, in Pencil, as the formula that was pasted.
    #[test]
    fn the_text_reads_back_as_the_formula() {
        let cases = [
            (
                r"\frac{1}{2}x^{2}",
                r#"["Multiply",["Divide",1.0,2.0],["Power","x",2.0]]"#,
            ),
            (r"\frac{1}{2\pi}", r#"["Divide",1.0,["Multiply",2.0,"π"]]"#),
            (r"e^{i\pi}", r#"["Power","e",["Multiply","i","π"]]"#),
            (r"2\pi r", r#"["Multiply",["Multiply",2.0,"π"],"r"]"#),
            (r"x^{2}y", r#"["Multiply",["Power","x",2.0],"y"]"#),
        ];
        for (latex, expected) in cases {
            let text = pencil(latex);
            let read = parse_whole_expression(&text)
                .unwrap()
                .to_mathjson()
                .to_string();
            assert_eq!(read, expected, "{latex} printed {text}");
        }
    }

    /// The tree Pencil should read from a node's text: MathJSON, with built-ins by their heads, and
    /// a sign folded in the ways Pencil's parser folds it.
    fn expected(node: &Node) -> serde_json::Value {
        use serde_json::json;
        let negate = |inner: serde_json::Value| -> serde_json::Value {
            match inner {
                serde_json::Value::Number(n) => json!(-n.as_f64().unwrap()),
                serde_json::Value::Array(ref parts)
                    if parts[0] == "Multiply" || parts[0] == "Divide" =>
                {
                    let mut parts = parts.clone();
                    let first = parts[1].take();
                    parts[1] = match first {
                        serde_json::Value::Number(n) => json!(-n.as_f64().unwrap()),
                        other => json!(["Negate", other]),
                    };
                    serde_json::Value::Array(parts)
                }
                other => json!(["Negate", other]),
            }
        };
        match node {
            Node::Num(n) => json!(n.parse::<f64>().unwrap()),
            Node::Name(n) => json!(n),
            Node::Call(f, args) => {
                let head = FUNCTIONS
                    .iter()
                    .find(|(w, _)| w == f)
                    .map_or(f.as_str(), |(_, h)| h);
                let mut parts = vec![json!(head)];
                parts.extend(args.iter().map(expected));
                serde_json::Value::Array(parts)
            }
            Node::Tuple(items) => {
                let mut parts = vec![json!("Tuple")];
                parts.extend(items.iter().map(expected));
                serde_json::Value::Array(parts)
            }
            Node::Op("neg", args) => negate(expected(&args[0])),
            Node::Op("pm", args) => json!(["PlusMinus", expected(&args[0])]),
            Node::Op("mp", args) => json!(["MinusPlus", expected(&args[0])]),
            Node::Op(name, args) => {
                let head = match *name {
                    "+" => "Add",
                    "-" => "Subtract",
                    "±" => "PlusMinus",
                    "∓" => "MinusPlus",
                    "·" => "Multiply",
                    "/" => "Divide",
                    _ => "Power",
                };
                json!([head, expected(&args[0]), expected(&args[1])])
            }
        }
    }

    /// Every formula in these tests, printed, reads back in Pencil as the tree it was read as.
    #[test]
    fn every_printed_formula_reads_back_as_its_tree() {
        let formulas = [
            r"\frac{1}{2}x^{2}",
            r"\sin\left(2x\right)",
            r"\left|z\right|^{2}",
            r"\sqrt{x^{2}+y^{2}}",
            r"\operatorname{mod}\left(x,2\right)",
            r"\left(1,2\right)",
            r"\exponentialE^{\imaginaryI\pi}+1",
            r"\frac12",
            r"30^{\circ}",
            r"xy",
            r"2\pi r",
            r"\theta_{1}",
            r"x_{1}y",
            r"x_12",
            r"x^23",
            r"a\left(x+1\right)",
            r"\sin x\cos x",
            r"2\sin x",
            r"\sin^{2}x+1",
            r"\sin 2x+1",
            r"\frac{1}{2\pi}",
            r"-\frac{b}{2a}",
            r"\frac{-b+\sqrt{b^{2}-4ac}}{2a}",
            r"\left(x+1\right)^{-1}",
            r"\left(-2\right)^{2}",
            r"a-\left(b-c\right)",
            r"x^{2n}",
            r".5x",
            r"-2x^{2}-x",
            r"\frac{a}{b}\cdot\frac{c}{d}",
            r"a\div b\div c",
            r"a-b-c",
            r"a-\left(-b\right)",
            r"2^{-x^{2}}",
            r"-\left(a+b\right)c",
            r"\pi_{1}r",
            r"\frac{x}{y}z",
            r"e^{-\frac{x^{2}}{2}}",
            r"\frac{-b\pm\sqrt{b^{2}-4ac}}{2a}",
            r"\pm\sqrt{x}",
            r"\left(\pm\cosh t,\sinh t\right)",
            r"\left(\pm a,\mp b\right)",
            r"\pm2x",
            r"\mp\frac{1}{2}",
            r"x^{2}\pm1",
            r"5\pm2",
        ];
        for latex in formulas {
            let mut reader = Reader::new(latex, 1, &[]).unwrap();
            let node = reader.expr().unwrap();
            let text = print(&node).0;
            let read = parse_whole_expression(&text)
                .unwrap_or_else(|e| panic!("{latex} printed {text}, which doesn't parse: {e}"));
            assert_eq!(
                read.to_mathjson(),
                expected(&node),
                "{latex} printed {text}"
            );
        }
    }

    /// `\pm` and `\mp` come through as Pencil's `±` and `∓`, for wherever the formula goes: in
    /// what a collection draws they're two branches, and as a whole range an interval.
    #[test]
    fn both_signs_come_through() {
        for (latex, text) in [
            (
                r"\frac{-b\pm\sqrt{b^{2}-4ac}}{2a}",
                "(-b ± sqrt(b^2 - 4a·c))/(2a)",
            ),
            (r"y=\pm\sqrt{1-x^{2}}", "y = ±sqrt(1 - x^2)"),
            (r"\left(\pm\cosh t,\sinh t\right)", "(±cosh(t), sinh(t))"),
            (r"\left(\pm a,\mp b\right)", "(±a, ∓b)"),
            (r"\pm2x", "±(2x)"),
            (r"\mp\frac{1}{2}", "∓(1/2)"),
            (r"5\pm2", "5 ± 2"),
        ] {
            assert_eq!(pencil(latex), text, "{latex}");
        }
        // Pasted where Pencil takes it, it's a figure.
        let doc = format!(
            "param a = 1 in {}\ncurves h = parametric (t): {} for t in -2..2\ndots d = ({}, 0)",
            pencil(r"1\pm0.5"),
            pencil(r"\left(\pm\cosh t,\sinh t\right)"),
            pencil(r"a\pm\frac{1}{2}"),
        );
        crate::build(&doc, &[]).unwrap_or_else(|e| panic!("{doc}: {e}"));
    }

    #[test]
    fn primes_before_parentheses_are_a_derivative() {
        assert_eq!(pencil(r"f'\left(x\right)"), "f'(x)");
        assert_eq!(
            pencil(r"X'\left(t\right)Y''\left(t\right)-Y'\left(t\right)X''\left(t\right)"),
            "X'(t)·Y''(t) - Y'(t)·X''(t)"
        );
        // Anywhere else a prime has no Pencil form.
        assert!(error(r"x'+1").contains("no Pencil form"));
    }

    #[test]
    fn what_has_no_pencil_form_says_so() {
        assert!(error(r"\left\{x<0:-x,x\right\}").contains("piecewise"));
        assert!(error(r"x\le1").contains("comparison"));
        assert!(error(r"\sqrt[3]{x}").contains("n-th root"));
        assert!(error(r"\ln^{-1}x").contains("inverse"));
        assert!(error(r"\frac{d}{dx}f\left(x\right)").contains("derivative"));
        assert!(error(r"x^{2}\operatorname{with}x=3").contains("`with`"));
        assert!(error(r"A.\operatorname{count}").contains("`.count`"));
        let e = read("x\n2\\foo", &[]).unwrap_err();
        assert_eq!((e.line, e.col), (2, 2), "{e}");
    }

    #[test]
    fn pencil_text_isnt_mistaken_for_latex() {
        assert!(is_latex(r"\frac{1}{2}"));
        assert!(is_latex("x^{2}"));
        assert!(is_latex("$x$"));
        assert!(!is_latex("let a = 2·π\nlet b = x_{1}"));
    }
}
