use std::time::{Duration, Instant};

use iced::window;
use iced::{Point, Size};

pub const GEOMETRY_SAMPLE_DEBOUNCE: Duration = Duration::from_millis(350);
pub const CLOSE_SAMPLE_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometrySamplePurpose {
    Debounced,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GeometrySamplePart {
    Size(Size),
    Position(Option<Point>),
    Maximized(bool),
    Mode(window::Mode),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompletedGeometrySample {
    pub purpose: GeometrySamplePurpose,
    pub size: Size,
    pub position: Option<Point>,
    pub maximized: bool,
    pub mode: window::Mode,
}

#[derive(Clone, Copy, Debug)]
struct PendingGeometrySample {
    generation: u64,
    purpose: GeometrySamplePurpose,
    size: Option<Size>,
    position: Option<Option<Point>>,
    maximized: Option<bool>,
    mode: Option<window::Mode>,
    timeout: Option<Instant>,
}

impl PendingGeometrySample {
    fn completed(self) -> Option<CompletedGeometrySample> {
        Some(CompletedGeometrySample {
            purpose: self.purpose,
            size: self.size?,
            position: self.position?,
            maximized: self.maximized?,
            mode: self.mode?,
        })
    }
}

#[derive(Debug, Default)]
pub struct WindowStateController {
    active_window: Option<window::Id>,
    sample_due: Option<Instant>,
    next_generation: u64,
    pending: Option<PendingGeometrySample>,
}

impl WindowStateController {
    pub fn opened(&mut self, id: window::Id, now: Instant) {
        self.active_window = Some(id);
        self.schedule(now);
    }

    pub fn active_window(&self) -> Option<window::Id> {
        self.active_window
    }

    pub fn schedule(&mut self, now: Instant) {
        if self.pending.is_none() {
            self.sample_due = Some(now + GEOMETRY_SAMPLE_DEBOUNCE);
        }
    }

    pub fn has_pending_timer(&self) -> bool {
        self.sample_due.is_some() || self.pending.is_some_and(|sample| sample.timeout.is_some())
    }

    pub fn debounced_sample_due(&self, now: Instant) -> bool {
        self.pending.is_none() && self.sample_due.is_some_and(|due| now >= due)
    }

    pub fn begin_sample(
        &mut self,
        purpose: GeometrySamplePurpose,
        now: Instant,
    ) -> Option<(window::Id, u64)> {
        let id = self.active_window?;
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        self.sample_due = None;
        self.pending = Some(PendingGeometrySample {
            generation,
            purpose,
            size: None,
            position: None,
            maximized: None,
            mode: None,
            timeout: (purpose == GeometrySamplePurpose::Close)
                .then_some(now + CLOSE_SAMPLE_TIMEOUT),
        });
        Some((id, generation))
    }

    pub fn accept(
        &mut self,
        generation: u64,
        part: GeometrySamplePart,
    ) -> Option<CompletedGeometrySample> {
        let pending = self.pending.as_mut()?;
        if pending.generation != generation {
            return None;
        }
        match part {
            GeometrySamplePart::Size(size) => pending.size = Some(size),
            GeometrySamplePart::Position(position) => pending.position = Some(position),
            GeometrySamplePart::Maximized(maximized) => pending.maximized = Some(maximized),
            GeometrySamplePart::Mode(mode) => pending.mode = Some(mode),
        }
        let completed = (*pending).completed();
        if completed.is_some() {
            self.pending = None;
        }
        completed
    }

    pub fn close_sample_timed_out(&self, now: Instant) -> bool {
        self.pending
            .is_some_and(|sample| sample.timeout.is_some_and(|timeout| now >= timeout))
    }

    pub fn abandon_pending(&mut self) {
        self.pending = None;
        self.sample_due = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_changes_share_one_debounced_sample() {
        let now = Instant::now();
        let mut controller = WindowStateController::default();
        controller.opened(window::Id::unique(), now);
        controller.schedule(now + Duration::from_millis(100));

        assert!(!controller.debounced_sample_due(now + Duration::from_millis(449)));
        assert!(controller.debounced_sample_due(now + Duration::from_millis(450)));
    }

    #[test]
    fn samples_complete_only_after_all_native_parts_arrive() {
        let now = Instant::now();
        let mut controller = WindowStateController::default();
        controller.opened(window::Id::unique(), now);
        let (_, generation) = controller
            .begin_sample(GeometrySamplePurpose::Debounced, now)
            .unwrap();

        assert!(
            controller
                .accept(
                    generation,
                    GeometrySamplePart::Size(Size::new(1440.0, 900.0))
                )
                .is_none()
        );
        assert!(
            controller
                .accept(
                    generation,
                    GeometrySamplePart::Position(Some(Point::new(-1200.0, 80.0))),
                )
                .is_none()
        );
        assert!(
            controller
                .accept(generation, GeometrySamplePart::Maximized(false))
                .is_none()
        );
        let completed = controller
            .accept(generation, GeometrySamplePart::Mode(window::Mode::Windowed))
            .unwrap();
        assert_eq!(completed.position, Some(Point::new(-1200.0, 80.0)));
        assert_eq!(completed.size, Size::new(1440.0, 900.0));
    }

    #[test]
    fn stale_sample_parts_are_ignored() {
        let now = Instant::now();
        let mut controller = WindowStateController::default();
        controller.opened(window::Id::unique(), now);
        let (_, first) = controller
            .begin_sample(GeometrySamplePurpose::Debounced, now)
            .unwrap();
        controller.abandon_pending();
        let (_, second) = controller
            .begin_sample(GeometrySamplePurpose::Debounced, now)
            .unwrap();
        assert_ne!(first, second);
        assert!(
            controller
                .accept(first, GeometrySamplePart::Maximized(false))
                .is_none()
        );
    }

    #[test]
    fn close_sample_has_a_bounded_fallback() {
        let now = Instant::now();
        let mut controller = WindowStateController::default();
        controller.opened(window::Id::unique(), now);
        controller
            .begin_sample(GeometrySamplePurpose::Close, now)
            .unwrap();
        assert!(!controller.close_sample_timed_out(now + CLOSE_SAMPLE_TIMEOUT / 2));
        assert!(controller.close_sample_timed_out(now + CLOSE_SAMPLE_TIMEOUT));
    }
}
