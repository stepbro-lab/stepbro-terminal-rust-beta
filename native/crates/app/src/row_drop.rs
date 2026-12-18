use std::path::Path;

use crate::layout::Layout;

/// What dropping a session on a sidebar row does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RowDrop {
    /// The two share one view, side by side.
    Join,
    /// The session leaves its view; `beside` puts it next to the row, otherwise it stays where its view is.
    Leave { after: bool, beside: bool },
    /// The session's view moves before or after the row's.
    Move { after: bool },
}

/// The middle of a row joins; the top and bottom edges reorder.
const JOIN_BAND: (f32, f32) = (0.3, 0.7);

/// Where `from` lands when dropped at `rel` (0 at the top of the row, 1 at the bottom) on `to`.
/// `row` gives a session's folder and whether it is pinned. None means the drop does nothing.
pub fn plan<'a>(views: &[Layout], from: &str, to: &str, rel: f32, join: bool, row: &dyn Fn(&str) -> Option<(&'a Path, bool)>) -> Option<RowDrop> {
    let source = views.iter().position(|v| v.contains(from))?;
    let target = views.iter().position(|v| v.contains(to))?;
    let (from_project, from_pinned) = row(from)?;
    let (to_project, to_pinned) = row(to)?;
    if join && from != to && source != target && (JOIN_BAND.0..=JOIN_BAND.1).contains(&rel) {
        return Some(RowDrop::Join);
    }
    let after = rel > 0.5;
    let same_line = from_project == to_project && from_pinned == to_pinned;
    if views[source].is_split() && source != target {
        return Some(RowDrop::Leave { after, beside: same_line && !views[target].is_split() });
    }
    // Inside one view the rows follow its panes, so reordering them would move the panes.
    if !same_line || source == target {
        return None;
    }
    if views[target].is_split() {
        let leaves = views[target].leaves();
        let edge = if after { leaves.last() } else { leaves.first() };
        if edge.map(String::as_str) != Some(to) {
            return None;
        }
    }
    Some(RowDrop::Move { after })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(id: &str) -> Layout {
        Layout::Leaf(id.into())
    }

    fn pair(a: &str, b: &str) -> Layout {
        Layout::Split { row: true, ratio: 0.5, a: Box::new(leaf(a)), b: Box::new(leaf(b)) }
    }

    fn rows(id: &str) -> Option<(&'static Path, bool)> {
        match id {
            "p1" => Some((Path::new("/p"), true)),
            "o" => Some((Path::new("/q"), false)),
            _ => Some((Path::new("/p"), false)),
        }
    }

    fn at(views: &[Layout], from: &str, to: &str, rel: f32) -> Option<RowDrop> {
        plan(views, from, to, rel, true, &rows)
    }

    #[test]
    fn joins_in_the_middle_and_reorders_at_the_edges() {
        let views = [leaf("a"), leaf("b"), leaf("c")];
        assert_eq!(at(&views, "a", "b", 0.5), Some(RowDrop::Join));
        assert_eq!(at(&views, "a", "c", 0.9), Some(RowDrop::Move { after: true }));
        assert_eq!(at(&views, "c", "a", 0.1), Some(RowDrop::Move { after: false }));
        assert_eq!(plan(&views, "a", "c", 0.5, false, &rows), Some(RowDrop::Move { after: false }));
        assert_eq!(at(&views, "a", "a", 0.5), None);
    }

    #[test]
    fn does_not_join_sessions_that_share_a_view() {
        let views = [pair("a", "b"), leaf("c")];
        assert_ne!(at(&views, "a", "b", 0.5), Some(RowDrop::Join));
    }

    #[test]
    fn keeps_the_pinned_line() {
        let views = [leaf("p1"), leaf("a")];
        assert_eq!(plan(&views, "a", "p1", 0.9, false, &rows), None);
    }

    #[test]
    fn lets_a_session_out_of_its_view() {
        let views = [pair("x", "y"), leaf("z"), leaf("o")];
        assert_eq!(at(&views, "x", "z", 0.9), Some(RowDrop::Leave { after: true, beside: true }));
        assert_eq!(at(&views, "x", "o", 0.9), Some(RowDrop::Leave { after: true, beside: false }));
        assert_eq!(at(&views, "x", "y", 0.9), None);
    }

    #[test]
    fn a_loose_session_drops_only_at_the_edges_of_a_view() {
        let views = [pair("x", "y"), leaf("z")];
        assert_eq!(at(&views, "z", "x", 0.1), Some(RowDrop::Move { after: false }));
        assert_eq!(at(&views, "z", "x", 0.9), None);
        assert_eq!(at(&views, "z", "y", 0.9), Some(RowDrop::Move { after: true }));
    }

    #[test]
    fn crosses_folders_only_to_join() {
        let views = [leaf("a"), leaf("o")];
        assert_eq!(at(&views, "a", "o", 0.5), Some(RowDrop::Join));
        assert_eq!(at(&views, "a", "o", 0.9), None);
    }
}
