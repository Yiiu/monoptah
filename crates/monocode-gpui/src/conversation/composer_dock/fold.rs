//! Nominal heights for the sections above the composer field.

pub(in crate::conversation) const STATUS_HEIGHT: f32 = 30.;
pub(in crate::conversation) const ALERT_HEIGHT: f32 = 32.;
pub(in crate::conversation) const GOAL_HEIGHT: f32 = 32.;
pub(in crate::conversation) const HEADER_HEIGHT: f32 = 28.;
pub(in crate::conversation) const QUEUE_ROW_HEIGHT: f32 = 32.;
pub(in crate::conversation) const BACKGROUND_ROW_HEIGHT: f32 = 38.;
pub(in crate::conversation) const MORE_HEIGHT: f32 = 20.;

#[derive(Clone, Copy)]
pub(super) struct DockSizes {
    pub(super) status: bool,
    pub(super) alerts: usize,
    pub(super) goal: bool,
    pub(super) queue: usize,
    pub(super) background: usize,
}

#[derive(Default, PartialEq, Eq)]
pub(in crate::conversation) struct DockOverrides {
    pub(in crate::conversation) queue_expanded: Option<bool>,
    pub(in crate::conversation) background_expanded: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::conversation) enum QueueFold {
    Expanded,
    Next,
    Header,
}

pub(super) struct FoldState {
    pub(super) queue: QueueFold,
    pub(super) background_expanded: bool,
}

pub(super) fn dock_budget(pane_height: f32) -> f32 {
    (pane_height * 0.4).min(280.)
}

pub(super) fn fold(sizes: &DockSizes, budget: f32, overrides: &DockOverrides) -> FoldState {
    let fixed = if sizes.status { STATUS_HEIGHT } else { 0. }
        + sizes.alerts as f32 * ALERT_HEIGHT
        + if sizes.goal { GOAL_HEIGHT } else { 0. }
        + if sizes.queue > 0 { HEADER_HEIGHT } else { 0. }
        + if sizes.background > 0 {
            HEADER_HEIGHT
        } else {
            0.
        };

    let queue_expanded = sizes.queue as f32 * QUEUE_ROW_HEIGHT;
    let queue_preview = if sizes.queue > 1 {
        QUEUE_ROW_HEIGHT + MORE_HEIGHT
    } else {
        queue_expanded
    };
    let background = sizes.background as f32 * BACKGROUND_ROW_HEIGHT;
    let queue_height = if overrides.queue_expanded == Some(false) {
        0.
    } else {
        queue_expanded
    };
    let background_expanded = overrides
        .background_expanded
        .unwrap_or(fixed + queue_height + background <= budget);
    let remaining = budget - fixed - if background_expanded { background } else { 0. };
    let queue = if sizes.queue == 0
        || overrides
            .queue_expanded
            .unwrap_or(queue_expanded <= remaining)
    {
        QueueFold::Expanded
    } else if overrides.queue_expanded.is_none() && queue_preview <= remaining {
        QueueFold::Next
    } else {
        QueueFold::Header
    };
    FoldState {
        queue,
        background_expanded,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const BUSY_DOCK: DockSizes = DockSizes {
        status: true,
        alerts: 1,
        goal: true,
        queue: 4,
        background: 2,
    };

    #[test]
    fn tall_panes_fold_background_before_the_queue() {
        let state = fold(&BUSY_DOCK, dock_budget(900.), &DockOverrides::default());
        assert_eq!(state.queue, QueueFold::Expanded);
        assert!(!state.background_expanded);
    }

    #[test]
    fn short_panes_keep_the_next_queued_message_visible() {
        let state = fold(&BUSY_DOCK, dock_budget(600.), &DockOverrides::default());
        assert_eq!(state.queue, QueueFold::Next);
        assert!(!state.background_expanded);
    }

    #[test]
    fn exhausted_budget_leaves_just_the_queue_and_background_headers() {
        let state = fold(&BUSY_DOCK, dock_budget(375.), &DockOverrides::default());
        assert_eq!(state.queue, QueueFold::Header);
        assert!(!state.background_expanded);
    }

    #[test]
    fn manual_expansion_survives_more_content_and_a_smaller_budget() {
        let overrides = DockOverrides {
            queue_expanded: Some(true),
            background_expanded: Some(true),
        };
        let mut sizes = BUSY_DOCK;
        sizes.alerts = 4;
        let state = fold(&sizes, dock_budget(600.), &overrides);
        assert_eq!(state.queue, QueueFold::Expanded);
        assert!(state.background_expanded);
    }

    #[test]
    fn manual_collapse_shows_only_the_queue_header_even_when_there_is_room() {
        let overrides = DockOverrides {
            queue_expanded: Some(false),
            background_expanded: Some(false),
        };
        let state = fold(&BUSY_DOCK, dock_budget(900.), &overrides);
        assert_eq!(state.queue, QueueFold::Header);
        assert!(!state.background_expanded);
    }
}
