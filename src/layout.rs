//! Priority-aware placement for the right side of the bar.
//!
//! Workspace cells keep their configured width. Everything to their right is
//! optional: when the bar is narrow, low-priority modules are removed and an
//! overflow indicator keeps their summaries reachable. The layout is pure so
//! the 800/1366/1920 and multi-output cases can be tested without X.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    /// Caller's index, used to find the text and module again.
    pub(crate) index: usize,
    pub(crate) width: i16,
    pub(crate) priority: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    pub(crate) index: usize,
    pub(crate) x: i16,
    pub(crate) width: i16,
}

#[derive(Clone, Debug)]
pub(crate) struct Fit {
    /// Visible modules, left to right, with their actual hit boxes.
    pub(crate) visible: Vec<Placement>,
    /// Indexes into `items`, in configuration order.
    pub(crate) hidden: Vec<usize>,
    /// Overflow indicator hit box when at least one item is hidden.
    pub(crate) overflow: Option<(i16, i16)>,
}

/// Fit optional items into `left .. right`, preserving their order.
///
/// Each item consumes its text width plus two gaps. The overflow indicator is
/// reserved on the right. Items are removed lowest-priority first; ties remove
/// the later configured item so the leftmost reading order is stable.
pub(crate) fn fit(left: i16, right: i16, gap: i16, overflow_width: i16, items: &[Item]) -> Fit {
    let available = (right - left).max(0);
    let cost = |width: i16| width.max(0) + gap.max(0) * 2;
    let total: i16 = items.iter().map(|item| cost(item.width)).sum();
    if total <= available {
        let visible = (0..items.len()).collect::<Vec<_>>();
        return Fit {
            visible: place(&visible, items, right, gap),
            hidden: Vec::new(),
            overflow: None,
        };
    }

    let reserve = cost(overflow_width);
    let mut visible: Vec<usize> = (0..items.len()).collect();
    let mut hidden = Vec::new();
    loop {
        let used: i16 = visible.iter().map(|slot| cost(items[*slot].width)).sum();
        if used + reserve <= available {
            break;
        }
        if visible.is_empty() {
            return Fit {
                visible: Vec::new(),
                hidden: (0..items.len()).collect(),
                overflow: None,
            };
        }
        // Lowest priority goes first; for a tie, the later item goes first.
        let drop = visible
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| (items[**slot].priority, std::cmp::Reverse(**slot)))
            .map(|(position, _)| position)
            .expect("visible is not empty");
        hidden.push(visible.remove(drop));
    }
    // Dropping a wide item can free more room than the narrow ones dropped
    // before it took: give that room back, highest priority first, so one
    // long text never leaves a gap with several modules behind the overflow.
    let mut by_priority = hidden.clone();
    by_priority.sort_by_key(|slot| (std::cmp::Reverse(items[*slot].priority), *slot));
    for slot in by_priority {
        let used: i16 = visible.iter().map(|v| cost(items[*v].width)).sum();
        let rest = hidden.len() > 1;
        let need = used + cost(items[slot].width) + if rest { reserve } else { 0 };
        if need <= available {
            hidden.retain(|h| *h != slot);
            let at = visible.partition_point(|v| *v < slot);
            visible.insert(at, slot);
        }
    }
    hidden.sort_unstable();
    let reserve = if hidden.is_empty() { 0 } else { reserve };
    let modules_right = right - reserve;
    let visible = place(&visible, items, modules_right, gap);
    let overflow = if hidden.is_empty() {
        None
    } else {
        Some((right - overflow_width.max(0), overflow_width.max(0)))
    };
    Fit {
        visible,
        hidden,
        overflow,
    }
}

/// The widest one module may be on a bar whose module area is `available`
/// wide: a third of it, but never less than `floor` (a few characters).
pub(crate) fn item_cap(available: i16, floor: i16) -> i16 {
    (available.max(0) / 3).max(floor)
}

/// `text` cut to at most `cap` wide, ending in an ellipsis when it was cut.
/// `measure` is the renderer's width, so icons count as they are drawn.
pub(crate) fn clip(text: &str, cap: i16, measure: impl Fn(&str) -> i16) -> String {
    if measure(text) <= cap {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate = format!("{}…", chars.iter().collect::<String>().trim_end());
        if measure(&candidate) <= cap {
            return candidate;
        }
    }
    String::from("…")
}

fn place(slots: &[usize], items: &[Item], right: i16, gap: i16) -> Vec<Placement> {
    let mut x = right;
    let mut placements = Vec::with_capacity(slots.len());
    for slot in slots.iter().rev() {
        let item = &items[*slot];
        x -= item.width.max(0);
        placements.push(Placement {
            index: item.index,
            x,
            width: item.width.max(0),
        });
        x -= gap.max(0) * 2;
    }
    placements.reverse();
    placements
}

#[cfg(test)]
mod tests {
    use super::{fit, Item};

    fn items() -> Vec<Item> {
        vec![
            Item {
                index: 0,
                width: 90,
                priority: 90,
            },
            Item {
                index: 1,
                width: 60,
                priority: 40,
            },
            Item {
                index: 2,
                width: 110,
                priority: 70,
            },
            Item {
                index: 3,
                width: 70,
                priority: 30,
            },
            Item {
                index: 4,
                width: 120,
                priority: 100,
            },
            Item {
                index: 5,
                width: 80,
                priority: 60,
            },
        ]
    }

    #[test]
    fn widths_800_1366_1920_keep_workspaces_stable() {
        for (width, expected_hidden) in [(800, true), (1366, false), (1920, false)] {
            let workspace = 270;
            let fit = fit(workspace, width - 10, 10, 30, &items());
            assert_eq!(!fit.hidden.is_empty(), expected_hidden, "width {width}");
            for placement in &fit.visible {
                assert!(
                    placement.x >= workspace,
                    "module {} overlaps workspace cells at {width}",
                    placement.index
                );
                assert!(placement.x + placement.width <= width);
            }
            if expected_hidden {
                assert!(fit.overflow.is_some());
            }
        }
    }

    #[test]
    fn hitboxes_do_not_overlap_and_overflow_is_reachable() {
        let fit = fit(270, 790, 10, 30, &items());
        let mut previous_end = 270;
        for placement in &fit.visible {
            assert!(placement.x >= previous_end, "overlapping hitboxes");
            previous_end = placement.x + placement.width;
        }
        let (x, width) = fit.overflow.expect("narrow layout needs overflow");
        assert!(x >= previous_end);
        assert_eq!(x + width, 790);
        assert!(!fit.hidden.is_empty());
    }

    #[test]
    fn a_wider_screen_moves_the_modules_to_its_new_right_edge() {
        // A laptop panel (1920) swapped for a 3440 wide screen: the same
        // modules end at the new right edge, all of them past the panel's.
        let panel = fit(270, 1910, 10, 30, &items());
        let wide = fit(270, 3430, 10, 30, &items());
        let end = |f: &super::Fit| f.visible.last().map(|p| p.x + p.width).unwrap();
        assert_eq!(end(&panel), 1910);
        assert_eq!(end(&wide), 3430);
        assert!(
            wide.visible.iter().all(|p| p.x > 1920),
            "{:?}",
            wide.visible
        );
        assert_eq!(panel.visible.len(), wide.visible.len());
    }

    #[test]
    fn two_outputs_choose_independently() {
        let narrow = fit(270, 790, 10, 30, &items());
        let wide = fit(270, 1910, 10, 30, &items());
        assert!(!narrow.hidden.is_empty());
        assert!(wide.hidden.is_empty());
        assert!(wide.visible.len() > narrow.visible.len());
    }

    #[test]
    fn highest_priority_is_kept_longest() {
        let fit = fit(0, 200, 10, 30, &items());
        let visible: Vec<usize> = fit.visible.iter().map(|p| p.index).collect();
        assert!(
            visible.contains(&4),
            "clock/highest priority stayed visible"
        );
        assert!(!visible.contains(&3), "lowest priority was hidden first");
    }

    #[test]
    fn sparse_module_indexes_keep_the_clock_visible() {
        // Empty modules are omitted before layout, so indexes can have gaps.
        // The old by-index table dropped anything beyond the item count.
        let sparse = vec![
            Item {
                index: 0,
                width: 50,
                priority: 70,
            },
            Item {
                index: 3,
                width: 50,
                priority: 85,
            },
            Item {
                index: 5,
                width: 60,
                priority: 90,
            },
            Item {
                index: 6,
                width: 80,
                priority: 100,
            },
        ];
        let fit = fit(270, 1910, 10, 30, &sparse);
        let visible: Vec<usize> = fit.visible.iter().map(|p| p.index).collect();
        assert!(visible.contains(&6), "clock index 6 must be placed");
        assert_eq!(fit.visible.len(), 4);
    }

    /// niruxwork 2026-12-08: in frugal mode a long media title was drawn
    /// whole. Before it was dropped, every lower-priority module went
    /// first, and none came back: "+7" beside ~900 px of empty bar.
    fn crowded() -> Vec<Item> {
        let mut items: Vec<Item> = [
            (30, 75),
            (60, 72),
            (80, 80),
            (80, 82),
            (30, 84),
            (80, 90),
            (110, 76),
            (30, 73),
            (170, 100),
        ]
        .iter()
        .enumerate()
        .map(|(i, (width, priority))| Item {
            index: i,
            width: *width,
            priority: *priority,
        })
        .collect();
        // The long media title and the small low-priority modules.
        items.push(Item {
            index: 20,
            width: 1100,
            priority: 70,
        });
        for (i, (width, priority)) in [(60, 55), (50, 50), (50, 10), (30, 10), (30, 10), (40, 60)]
            .iter()
            .enumerate()
        {
            items.push(Item {
                index: 30 + i,
                width: *width,
                priority: *priority,
            });
        }
        items
    }

    #[test]
    fn one_wide_item_does_not_evict_the_narrow_ones_for_good() {
        let fit = fit(300, 1910, 4, 27, &crowded());
        let hidden: Vec<usize> = fit.hidden.clone();
        assert_eq!(hidden.len(), 1, "only the wide title is hidden: {hidden:?}");
        let visible: Vec<usize> = fit.visible.iter().map(|p| p.index).collect();
        assert!(!visible.contains(&20));
        for index in 30..36 {
            assert!(visible.contains(&index), "module {index} came back");
        }
        // Order and hit boxes stay sane.
        let mut previous_end = 300;
        for placement in &fit.visible {
            assert!(placement.x >= previous_end);
            previous_end = placement.x + placement.width;
        }
        let (x, _) = fit.overflow.expect("the title is still reachable");
        assert!(x >= previous_end);
    }

    #[test]
    fn a_capped_wide_item_fits_with_everything_else() {
        let cap = super::item_cap(1910 - 300, 90);
        let items: Vec<Item> = crowded()
            .into_iter()
            .map(|item| Item {
                width: item.width.min(cap),
                ..item
            })
            .collect();
        let fit = fit(300, 1910, 4, 27, &items);
        assert!(fit.hidden.is_empty(), "{:?}", fit.hidden);
        assert!(fit.overflow.is_none());
    }

    #[test]
    fn clip_adds_an_ellipsis_within_the_cap() {
        let measure = |s: &str| s.chars().count() as i16 * 10;
        assert_eq!(super::clip("short", 100, measure), "short");
        let cut = super::clip("Riks - Morgongänget: Centern rasar", 100, measure);
        assert!(measure(&cut) <= 100, "{cut}");
        assert!(cut.ends_with('…'));
        assert_eq!(super::clip("abc", 0, measure), "…");
    }
}
