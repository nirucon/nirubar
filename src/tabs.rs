//! The tab row: the windows of a monocle or deck workspace, drawn in the
//! space between the workspace cells and the status modules (where the
//! window title otherwise goes).
//!
//! The geometry is pure so it can be tested without X: every tab gets the
//! same width, between a floor (a few characters) and a ceiling (so two tabs
//! do not stretch across a wide screen). When even the floor does not fit,
//! a window of tabs that keeps the focused one in view is shown; the wheel
//! still moves through all of them.

/// One placed tab: which window (index into the list) and its hit box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: usize,
    pub x: i16,
    pub width: i16,
}

/// Place `count` tabs in `start .. end`, `focused` kept visible.
pub fn place(start: i16, end: i16, count: usize, focused: usize, min: i16, max: i16) -> Vec<Slot> {
    let available = (end - start).max(0);
    if count == 0 || available < min.max(1) {
        return Vec::new();
    }
    let min = min.max(1);
    let fits = (available / min).max(1) as usize;
    let shown = count.min(fits);
    // The window of tabs: centred on the focused one where it can be.
    let focused = focused.min(count - 1);
    let first = focused.saturating_sub(shown / 2).min(count - shown);
    let width = (available / shown as i16).clamp(min, max.max(min));
    (0..shown)
        .map(|i| Slot {
            index: first + i,
            x: start + i as i16 * width,
            width,
        })
        .collect()
}

/// The tab under `x`.
pub fn hit(slots: &[Slot], x: i16) -> Option<usize> {
    slots
        .iter()
        .find(|s| x >= s.x && x < s.x + s.width)
        .map(|s| s.index)
}

/// The tab the wheel moves to: `delta` steps from `focused`, round the end.
pub fn step(count: usize, focused: usize, delta: i32) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let n = count as i64;
    Some(((focused as i64 + delta as i64).rem_euclid(n)) as usize)
}

/// Where `delta` wheel steps lead. They count from the tab the bar asked
/// to focus last (`last`, while it is still listed), not the focused one:
/// the window manager may not have reported that focus yet, and steps
/// counted from the old focus would be lost.
pub fn wheel_target(ids: &[&str], focused: usize, last: Option<&str>, delta: i32) -> Option<usize> {
    let base = last
        .and_then(|id| ids.iter().position(|candidate| *candidate == id))
        .unwrap_or(focused);
    step(ids.len(), base, delta)
}

/// A tab's label: the window title, or its class when it has none.
pub fn label(title: &str, class: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        class.trim().to_string()
    } else {
        title.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_share_the_space_up_to_a_ceiling() {
        let slots = place(100, 1100, 2, 0, 60, 300);
        assert_eq!(slots.len(), 2);
        assert_eq!(
            slots[0],
            Slot {
                index: 0,
                x: 100,
                width: 300
            }
        );
        assert_eq!(slots[1].x, 400);
        let slots = place(100, 1100, 5, 0, 60, 300);
        assert!(slots.iter().all(|s| s.width == 200));
        assert_eq!(slots.last().unwrap().x + 200, 1100);
    }

    #[test]
    fn hit_boxes_do_not_overlap_or_leave_the_area() {
        for count in 1..20 {
            let slots = place(50, 777, count, count / 2, 48, 260);
            let mut end = 50;
            for s in &slots {
                assert!(s.x >= end);
                end = s.x + s.width;
            }
            assert!(end <= 777, "count {count}");
        }
    }

    #[test]
    fn too_many_tabs_keep_the_focused_one_in_view() {
        // Room for 4 at the floor, 10 windows.
        let slots = place(0, 200, 10, 9, 50, 300);
        assert_eq!(slots.len(), 4);
        assert!(slots.iter().any(|s| s.index == 9));
        let slots = place(0, 200, 10, 0, 50, 300);
        assert_eq!(slots[0].index, 0);
        let slots = place(0, 200, 10, 5, 50, 300);
        assert!(slots.iter().any(|s| s.index == 5));
    }

    #[test]
    fn no_room_or_no_tabs_draws_nothing() {
        assert!(place(0, 30, 3, 0, 50, 300).is_empty());
        assert!(place(0, 300, 0, 0, 50, 300).is_empty());
        assert!(place(300, 100, 3, 0, 50, 300).is_empty());
    }

    #[test]
    fn clicks_and_wheel() {
        let slots = place(0, 300, 3, 0, 50, 100);
        assert_eq!(hit(&slots, 0), Some(0));
        assert_eq!(hit(&slots, 150), Some(1));
        assert_eq!(hit(&slots, 299), Some(2));
        assert_eq!(hit(&slots, 300), None);
        assert_eq!(step(3, 2, 1), Some(0));
        assert_eq!(step(3, 0, -1), Some(2));
        assert_eq!(step(0, 0, 1), None);
    }

    #[test]
    fn summed_wheel_steps_count_from_the_last_request() {
        let ids = ["a", "b", "c"];
        assert_eq!(wheel_target(&ids, 0, None, 1), Some(1));
        // b was asked for but the focus still says a: two more steps reach a.
        assert_eq!(wheel_target(&ids, 0, Some("b"), 2), Some(0));
        assert_eq!(wheel_target(&ids, 0, Some("b"), -1), Some(0));
        // A closed window is no base any more.
        assert_eq!(wheel_target(&ids, 2, Some("gone"), 1), Some(0));
        assert_eq!(wheel_target(&[], 0, None, 1), None);
    }

    #[test]
    fn a_window_without_a_title_shows_its_class() {
        assert_eq!(label("  ", "kitty"), "kitty");
        assert_eq!(label("Docs", "Helium"), "Docs");
    }
}
