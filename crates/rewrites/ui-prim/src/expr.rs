//! Lengths and values (docs/rewrites/ui-prim/ui-primitives.md, "Lengths and values"):
//! a number, a percentage of the parent's extent, a bound `$point`, and
//! `+ - * /`, `min`, `max` and `clamp` over them (Decisions on the base set,
//! row 3).

/// What an expression reads its `$names` from.
pub trait Scope {
    /// A number bound to `name` (`position`, `range.in`, `index`), or
    /// `None` when nothing binds it.
    fn number(&self, name: &str) -> Option<f32>;
}

/// No names bound.
pub struct Empty;

impl Scope for Empty {
    fn number(&self, _: &str) -> Option<f32> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Min,
    Max,
    Clamp,
}

impl Func {
    fn arity(self) -> usize {
        match self {
            Func::Min | Func::Max => 2,
            Func::Clamp => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f32),
    /// A fraction of the parent's extent on its axis: `50%` is `Percent(0.5)`.
    Percent(f32),
    /// `$name` or `$name.field`, by its whole name without the `$`.
    Point(String),
    Neg(Box<Expr>),
    Bin(Box<Expr>, BinOp, Box<Expr>),
    Call(Func, Vec<Expr>),
}

/// A `$name` an expression read that nothing binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unbound(pub String);

impl Expr {
    /// `src` as an expression, or why it is not one.
    pub fn parse(src: &str) -> Result<Expr, String> {
        let mut p = Parser { s: src.as_bytes(), at: 0 };
        let e = p.sum()?;
        p.ws();
        if p.at != p.s.len() {
            return Err(format!("`{src}`: unexpected `{}`", &src[p.at..]));
        }
        Ok(e)
    }

    /// The value, percentages of `extent`.
    pub fn eval(&self, extent: f32, scope: &dyn Scope) -> Result<f32, Unbound> {
        Ok(match self {
            Expr::Num(n) => *n,
            Expr::Percent(p) => p * extent,
            Expr::Point(name) => scope.number(name).ok_or_else(|| Unbound(name.clone()))?,
            Expr::Neg(e) => -e.eval(extent, scope)?,
            Expr::Bin(a, op, b) => {
                let (a, b) = (a.eval(extent, scope)?, b.eval(extent, scope)?);
                match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => a / b,
                }
            }
            Expr::Call(f, args) => {
                let mut v = Vec::with_capacity(args.len());
                for a in args {
                    v.push(a.eval(extent, scope)?);
                }
                match f {
                    Func::Min => v[0].min(v[1]),
                    Func::Max => v[0].max(v[1]),
                    // Not f32::clamp: a low bound above the high one is the
                    // package's mistake, never a panic.
                    Func::Clamp => v[0].max(v[1]).min(v[2]),
                }
            }
        })
    }

    /// Every `$name` the expression reads, in order.
    pub fn points<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Expr::Num(_) | Expr::Percent(_) => {}
            Expr::Point(name) => out.push(name),
            Expr::Neg(e) => e.points(out),
            Expr::Bin(a, _, b) => {
                a.points(out);
                b.points(out);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| a.points(out)),
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut e = self.product()?;
        loop {
            let op = if self.eat(b'+') {
                BinOp::Add
            } else if self.eat(b'-') {
                BinOp::Sub
            } else {
                return Ok(e);
            };
            e = Expr::Bin(Box::new(e), op, Box::new(self.product()?));
        }
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            let op = if self.eat(b'*') {
                BinOp::Mul
            } else if self.eat(b'/') {
                BinOp::Div
            } else {
                return Ok(e);
            };
            e = Expr::Bin(Box::new(e), op, Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat(b'-') {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.atom()
    }

    fn ident(&mut self) -> &str {
        let start = self.at;
        while self.s.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(*c, b'_' | b'.')) {
            self.at += 1;
        }
        std::str::from_utf8(&self.s[start..self.at]).unwrap_or("")
    }

    fn atom(&mut self) -> Result<Expr, String> {
        self.ws();
        let Some(&c) = self.s.get(self.at) else {
            return Err("an expression ends early".into());
        };
        if c == b'(' {
            self.at += 1;
            let e = self.sum()?;
            if !self.eat(b')') {
                return Err("a `(` is not closed".into());
            }
            return Ok(e);
        }
        if c == b'$' {
            self.at += 1;
            let name = self.ident().to_owned();
            if name.is_empty() {
                return Err("`$` names nothing".into());
            }
            return Ok(Expr::Point(name));
        }
        if c.is_ascii_digit() || c == b'.' {
            let start = self.at;
            while self.s.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                self.at += 1;
            }
            let text = std::str::from_utf8(&self.s[start..self.at]).unwrap_or("");
            let n: f32 = text.parse().map_err(|_| format!("`{text}` is not a number"))?;
            if self.s.get(self.at) == Some(&b'%') {
                self.at += 1;
                return Ok(Expr::Percent(n / 100.0));
            }
            return Ok(Expr::Num(n));
        }
        if c.is_ascii_alphabetic() {
            let name = self.ident().to_owned();
            let f = match name.as_str() {
                "min" => Func::Min,
                "max" => Func::Max,
                "clamp" => Func::Clamp,
                _ => return Err(format!("`{name}` is not min, max or clamp (a point is `${name}`)")),
            };
            if !self.eat(b'(') {
                return Err(format!("`{name}` takes its arguments in brackets"));
            }
            let mut args = vec![self.sum()?];
            while self.eat(b',') {
                args.push(self.sum()?);
            }
            if !self.eat(b')') {
                return Err(format!("`{name}(` is not closed"));
            }
            if args.len() != f.arity() {
                return Err(format!("`{name}` takes {} arguments, not {}", f.arity(), args.len()));
            }
            return Ok(Expr::Call(f, args));
        }
        Err(format!("unexpected `{}`", c as char))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bound;
    impl Scope for Bound {
        fn number(&self, name: &str) -> Option<f32> {
            match name {
                "position" => Some(0.25),
                "range.in" => Some(0.5),
                _ => None,
            }
        }
    }

    fn eval(src: &str, extent: f32) -> Result<f32, Unbound> {
        Expr::parse(src).unwrap().eval(extent, &Bound)
    }

    #[test]
    fn lengths_take_numbers_percentages_points_and_arithmetic() {
        for (src, extent, want) in [
            ("12", 100.0, 12.0),
            ("50%", 640.0, 320.0),
            ("$position * 100% - 2", 400.0, 98.0),
            ("($range.in - $position) * 100%", 400.0, 100.0),
            ("-4 + 2 * 3", 0.0, 2.0),
            ("min(10, 5) + max(1, 2)", 0.0, 7.0),
            ("clamp($position, 0.5, 1)", 0.0, 0.5),
            ("clamp(2, 1, 0)", 0.0, 0.0),
        ] {
            assert_eq!(eval(src, extent), Ok(want), "{src}");
        }
    }

    #[test]
    fn an_unbound_name_and_a_bad_expression_are_named() {
        assert_eq!(eval("$time + 1", 0.0), Err(Unbound("time".into())));
        for bad in ["", "1 +", "(1", "$", "sin(1)", "min(1)", "1 2"] {
            assert!(Expr::parse(bad).is_err(), "{bad}");
        }
        let e = Expr::parse("$a * min($b.c, 2)").unwrap();
        let mut names = vec![];
        e.points(&mut names);
        assert_eq!(names, ["a", "b.c"]);
    }
}
