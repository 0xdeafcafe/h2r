//! A tag page's width class, which `tag.view` answers.

/// The page widths where the classes change.
pub const MEDIUM_FROM: f32 = 960.0;
pub const WIDE_FROM: f32 = 1700.0;

/// The page's width class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Under 960.
    Narrow,
    /// 960 to below 1700.
    Medium,
    /// 1700 and up.
    Wide,
}

impl Class {
    pub fn of(width: f32) -> Self {
        if width >= WIDE_FROM {
            Class::Wide
        } else if width >= MEDIUM_FROM {
            Class::Medium
        } else {
            Class::Narrow
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Class::Narrow => "narrow",
            Class::Medium => "medium",
            Class::Wide => "wide",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_width_has_its_class() {
        let classes = [860.0, 960.0, 1240.0, 1700.0].map(Class::of);
        assert_eq!(classes, [Class::Narrow, Class::Medium, Class::Medium, Class::Wide]);
    }
}
