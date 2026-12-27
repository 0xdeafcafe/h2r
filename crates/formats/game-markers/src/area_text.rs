//! An [`Area`] as one line of text, as a level document keeps a flag's
//! (docs/tools/scenario-edit/level-document.md, "Areas of the flags"):
//!
//! ```text
//! radius 3 below 0.5 above 1.5
//! box 2,1.5 below 0.5 above 1.5
//! path 0,0 4,0 4,3 below 0.5 above 1.5
//! sphere 2.5
//! ```
//!
//! Each number is the shortest that reads back to the same `f32`.
use std::fmt;
use std::str::FromStr;

use crate::area::{Area, Shape};

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.shape {
            Shape::Sphere(r) => return write!(f, "sphere {r}"),
            Shape::Radius(r) => write!(f, "radius {r}")?,
            Shape::Box { half: [x, y] } => write!(f, "box {x},{y}")?,
            Shape::Path(points) => {
                f.write_str("path")?;
                for [x, y] in points {
                    write!(f, " {x},{y}")?;
                }
            }
        }
        write!(f, " below {} above {}", self.below, self.above)
    }
}

fn number(word: &str) -> Result<f32, String> {
    word.parse().map_err(|_| format!("{word:?} is not a number"))
}

fn point(word: &str) -> Result<[f32; 2], String> {
    let (x, y) = word.split_once(',').ok_or_else(|| format!("{word:?} is not x,y"))?;
    Ok([number(x)?, number(y)?])
}

impl FromStr for Area {
    type Err = String;

    /// The area `text` says. One the tools may not store is refused, with
    /// [`Area::validate`]'s sentence.
    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("{text:?} is not an area");
        let words: Vec<&str> = text.split_whitespace().collect();
        let (kind, rest) = words.split_first().ok_or_else(bad)?;
        let (outline, below, above) = match rest {
            [outline @ .., "below", b, "above", a] => (outline, number(b)?, number(a)?),
            outline if *kind == "sphere" => (outline, 0.0, 0.0),
            _ => return Err(bad()),
        };
        let shape = match (*kind, outline) {
            ("radius", [r]) => Shape::Radius(number(r)?),
            ("sphere", [r]) if rest.len() == 1 => Shape::Sphere(number(r)?),
            ("box", [half]) => Shape::Box { half: point(half)? },
            ("path", points) => Shape::Path(points.iter().map(|p| point(p)).collect::<Result<_, _>>()?),
            _ => return Err(bad()),
        };
        let area = Area { shape, below, above };
        area.validate().map_err(|e| e.to_string())?;
        Ok(area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_reads_back_as_it_was_written() {
        let mut odd = Area::radius(1.0 / 3.0);
        odd.below = 0.1;
        for area in [
            odd,
            Area::boxed([2.0, 1.5]),
            Area::sphere(2.5),
            Area::path(vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.1], [-0.7, 3.0]]),
        ] {
            let text = area.to_string();
            assert_eq!(text.parse(), Ok(area), "{text}");
        }
        assert_eq!(Area::boxed([2.0, 1.5]).to_string(), "box 2,1.5 below 0.5 above 1.5");
        assert_eq!(Area::sphere(2.5).to_string(), "sphere 2.5");
    }

    #[test]
    fn what_is_no_area_is_refused() {
        for bad in [
            "",
            "radius",
            "radius 3",
            "radius x below 0.5 above 1.5",
            "radius NaN below 0.5 above 1.5",
            "radius 3 below 0.5 above 1.5 more",
            "radius 900 below 0.5 above 1.5",
            "box 2 below 0.5 above 1.5",
            "path 0,0 1,1 below 0.5 above 1.5",
            "sphere 2 below 0 above 0",
            "ring 3 below 0.5 above 1.5",
        ] {
            assert!(bad.parse::<Area>().is_err(), "{bad:?}");
        }
    }
}
