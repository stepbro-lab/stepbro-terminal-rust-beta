use serde::{Deserialize, Serialize};

/// The panes of one view: a session, or two parts side by side (`row`) or stacked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Layout {
    Leaf(String),
    Split { row: bool, ratio: f32, a: Box<Layout>, b: Box<Layout> },
}

impl Layout {
    pub fn contains(&self, id: &str) -> bool {
        match self {
            Layout::Leaf(leaf) => leaf == id,
            Layout::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    pub fn leaves(&self) -> Vec<String> {
        match self {
            Layout::Leaf(leaf) => vec![leaf.clone()],
            Layout::Split { a, b, .. } => {
                let mut out = a.leaves();
                out.extend(b.leaves());
                out
            }
        }
    }

    pub fn is_split(&self) -> bool {
        matches!(self, Layout::Split { .. })
    }

    /// Puts `new` next to `target`, after it.
    pub fn split(&mut self, target: &str, new: &str, row: bool) -> bool {
        match self {
            Layout::Leaf(leaf) if leaf == target => {
                *self = Layout::Split {
                    row,
                    ratio: 0.5,
                    a: Box::new(Layout::Leaf(leaf.clone())),
                    b: Box::new(Layout::Leaf(new.to_string())),
                };
                true
            }
            Layout::Leaf(_) => false,
            Layout::Split { a, b, .. } => a.split(target, new, row) || b.split(target, new, row),
        }
    }

    /// Puts `new` next to `target`, before it (left or above) or after it.
    pub fn place(&mut self, target: &str, new: &str, row: bool, before: bool) -> bool {
        if !self.split(target, new, row) {
            return false;
        }
        if before {
            self.swap_last_split(target, new);
        }
        true
    }

    fn swap_last_split(&mut self, target: &str, new: &str) {
        if let Layout::Split { a, b, .. } = self {
            if matches!((a.as_ref(), b.as_ref()), (Layout::Leaf(x), Layout::Leaf(y)) if x == target && y == new) {
                std::mem::swap(a, b);
                return;
            }
            a.swap_last_split(target, new);
            b.swap_last_split(target, new);
        }
    }

    /// Takes a session out; None when nothing is left.
    pub fn remove(self, id: &str) -> Option<Layout> {
        match self {
            Layout::Leaf(leaf) if leaf == id => None,
            Layout::Leaf(_) => Some(self),
            Layout::Split { row, ratio, a, b } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Layout::Split { row, ratio, a: Box::new(a), b: Box::new(b) }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
        }
    }

    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Layout::Split { ratio: r, a, b, .. } = self {
            match path.split_first() {
                None => *r = ratio.clamp(0.12, 0.88),
                Some((false, rest)) => a.set_ratio(rest, ratio),
                Some((true, rest)) => b.set_ratio(rest, ratio),
            }
        }
    }

    /// Keeps only the sessions `alive` says exist.
    pub fn retain(self, alive: &dyn Fn(&str) -> bool) -> Option<Layout> {
        let gone: Vec<String> = self.leaves().into_iter().filter(|id| !alive(id)).collect();
        gone.iter().try_fold(self, |layout, id| layout.remove(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_before_or_after() {
        let mut layout = Layout::Leaf("a".into());
        assert!(layout.place("a", "b", true, true));
        assert_eq!(layout.leaves(), vec!["b".to_string(), "a".to_string()]);
        assert!(layout.place("a", "c", false, false));
        assert_eq!(layout.leaves(), vec!["b".to_string(), "a".to_string(), "c".to_string()]);
    }

    #[test]
    fn split_and_remove_collapse_back() {
        let mut layout = Layout::Leaf("a".into());
        assert!(layout.split("a", "b", true));
        assert!(layout.split("b", "c", false));
        assert_eq!(layout.leaves(), vec!["a", "b", "c"]);
        let layout = layout.remove("b").unwrap();
        assert_eq!(layout.leaves(), vec!["a", "c"]);
        let layout = layout.remove("a").unwrap();
        assert_eq!(layout, Layout::Leaf("c".into()));
        assert!(layout.remove("c").is_none());
    }

    #[test]
    fn ratio_follows_the_path() {
        let mut layout = Layout::Leaf("a".into());
        layout.split("a", "b", true);
        layout.split("b", "c", false);
        layout.set_ratio(&[true], 0.3);
        let Layout::Split { b, .. } = &layout else { panic!() };
        let Layout::Split { ratio, .. } = **b else { panic!() };
        assert!((ratio - 0.3).abs() < 1e-6);
    }
}
