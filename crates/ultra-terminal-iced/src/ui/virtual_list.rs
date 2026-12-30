use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualListItem {
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VirtualListPlan {
    pub range: Range<usize>,
    pub leading_space: f32,
    pub trailing_space: f32,
    pub total_height: f32,
}

impl VirtualListPlan {
    pub fn resolve_uniform(
        item_count: usize,
        item_height: f32,
        spacing: f32,
        scroll_offset: f32,
        viewport_height: f32,
    ) -> Self {
        Self::resolve_uniform_with_overrides(
            item_count,
            item_height,
            spacing,
            &[],
            scroll_offset,
            viewport_height,
        )
    }

    pub fn resolve_uniform_with_overrides(
        item_count: usize,
        item_height: f32,
        spacing: f32,
        overrides: &[(usize, f32)],
        scroll_offset: f32,
        viewport_height: f32,
    ) -> Self {
        if item_count == 0 {
            return Self::default();
        }
        let item_height = item_height.max(1.0);
        let viewport_height = viewport_height.max(1.0);
        let overscan = viewport_height;
        let visible_start = (scroll_offset - overscan).max(0.0);
        let visible_end = scroll_offset + viewport_height + overscan;
        let row_start = |index: usize| {
            index as f32 * (item_height + spacing)
                + overrides
                    .iter()
                    .filter(|(override_index, _)| *override_index < index)
                    .map(|(_, height)| (height.max(item_height) - item_height).max(0.0))
                    .sum::<f32>()
        };
        let row_height = |index: usize| {
            overrides
                .iter()
                .find(|(override_index, _)| *override_index == index)
                .map_or(item_height, |(_, height)| height.max(item_height))
        };
        let lower_bound = |target: f32| {
            let mut low = 0;
            let mut high = item_count;
            while low < high {
                let middle = low + (high - low) / 2;
                if row_start(middle) + row_height(middle) < target {
                    low = middle + 1;
                } else {
                    high = middle;
                }
            }
            low.min(item_count.saturating_sub(1))
        };
        let upper_bound = |target: f32| {
            let mut low = 0;
            let mut high = item_count;
            while low < high {
                let middle = low + (high - low) / 2;
                if row_start(middle) <= target {
                    low = middle + 1;
                } else {
                    high = middle;
                }
            }
            low.min(item_count)
        };
        let start = lower_bound(visible_start);
        let end = upper_bound(visible_end).max(start + 1).min(item_count);
        let total_height =
            row_start(item_count.saturating_sub(1)) + row_height(item_count.saturating_sub(1));
        let leading_space = row_start(start);
        let rendered_height = if end == item_count {
            total_height - leading_space
        } else {
            row_start(end) - leading_space - spacing
        };
        Self {
            range: start..end,
            leading_space,
            trailing_space: (total_height - leading_space - rendered_height).max(0.0),
            total_height,
        }
    }

    pub fn resolve(
        items: &[VirtualListItem],
        spacing: f32,
        scroll_offset: f32,
        viewport_height: f32,
    ) -> Self {
        if items.is_empty() {
            return Self::default();
        }
        let viewport_height = viewport_height.max(1.0);
        let overscan = viewport_height;
        let visible_start = (scroll_offset - overscan).max(0.0);
        let visible_end = scroll_offset + viewport_height + overscan;
        let mut cursor = 0.0;
        let mut start = None;
        let mut end = items.len();
        for (index, item) in items.iter().enumerate() {
            let row_start = cursor;
            let row_end = row_start + item.height.max(1.0);
            if start.is_none() && row_end >= visible_start {
                start = Some(index);
            }
            if row_start > visible_end {
                end = index;
                break;
            }
            cursor = row_end + spacing;
        }
        let start = start.unwrap_or(items.len().saturating_sub(1));
        let total_height = items.iter().map(|item| item.height.max(1.0)).sum::<f32>()
            + spacing * items.len().saturating_sub(1) as f32;
        let leading_space = items[..start]
            .iter()
            .map(|item| item.height.max(1.0) + spacing)
            .sum();
        let rendered_height = items[start..end]
            .iter()
            .map(|item| item.height.max(1.0))
            .sum::<f32>()
            + spacing * end.saturating_sub(start + 1) as f32;
        Self {
            range: start..end,
            leading_space,
            trailing_space: (total_height - leading_space - rendered_height).max(0.0),
            total_height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_only_viewport_and_one_viewport_of_overscan() {
        let items = vec![VirtualListItem { height: 50.0 }; 20_000];
        let plan = VirtualListPlan::resolve(&items, 4.0, 500_000.0, 800.0);

        assert!(plan.range.len() < 64);
        assert!(plan.leading_space > 0.0);
        assert!(plan.trailing_space > 0.0);
        assert!(plan.total_height > 1_000_000.0);
    }

    #[test]
    fn first_viewport_starts_at_the_first_item() {
        let items = vec![VirtualListItem { height: 64.0 }; 100];
        let plan = VirtualListPlan::resolve(&items, 8.0, 0.0, 640.0);

        assert_eq!(plan.range.start, 0);
        assert!(plan.range.end < items.len());
        assert_eq!(plan.leading_space, 0.0);
    }

    #[test]
    fn uniform_resolution_handles_large_lists_without_item_vectors() {
        let plan = VirtualListPlan::resolve_uniform(20_000, 50.0, 4.0, 500_000.0, 800.0);

        assert!(plan.range.len() < 64);
        assert!(plan.leading_space > 0.0);
        assert!(plan.trailing_space > 0.0);
        assert!(plan.total_height > 1_000_000.0);
    }

    #[test]
    fn uniform_resolution_accounts_for_sparse_expanded_rows() {
        let plan = VirtualListPlan::resolve_uniform_with_overrides(
            100,
            50.0,
            4.0,
            &[(0, 250.0), (50, 150.0)],
            0.0,
            800.0,
        );

        assert_eq!(plan.range.start, 0);
        assert!(plan.total_height > 5_600.0);
        assert!(plan.range.end < 30);
    }
}
