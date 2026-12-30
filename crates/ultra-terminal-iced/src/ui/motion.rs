use std::time::{Duration, Instant};

pub const SHELL_MOTION_DURATION: Duration = Duration::from_millis(160);
pub const SLIDE_DURATION: Duration = SHELL_MOTION_DURATION;

#[derive(Clone, Debug)]
pub struct MotionValue {
    value: f32,
    start_value: f32,
    target: f32,
    started_at: Option<Instant>,
    awaiting_first_frame: bool,
    duration: Duration,
    reduced: bool,
}

impl MotionValue {
    pub fn new(value: f32, duration: Duration, reduced: bool) -> Self {
        let value = value.clamp(0.0, 1.0);
        Self {
            value,
            start_value: value,
            target: value,
            started_at: None,
            awaiting_first_frame: false,
            duration,
            reduced,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        let target = target.clamp(0.0, 1.0);
        if self.target == target {
            return;
        }
        self.target = target;
        if self.reduced || (self.value - target).abs() <= f32::EPSILON {
            self.value = target;
            self.start_value = target;
            self.started_at = None;
            self.awaiting_first_frame = false;
        } else {
            // The current value is the last value that was actually rendered.
            // Anchor a new transition to the next compositor frame instead of
            // consuming wall-clock time before Iced can present the motion.
            self.start_value = self.value;
            self.started_at = None;
            self.awaiting_first_frame = true;
        }
    }

    pub fn snap_to(&mut self, value: f32) {
        let value = value.clamp(0.0, 1.0);
        self.value = value;
        self.start_value = value;
        self.target = value;
        self.started_at = None;
        self.awaiting_first_frame = false;
    }

    pub fn tick(&mut self, now: Instant) {
        if self.awaiting_first_frame {
            self.started_at = Some(now);
            self.awaiting_first_frame = false;
            return;
        }
        let Some(started_at) = self.started_at else {
            return;
        };
        let elapsed = now.saturating_duration_since(started_at);
        let linear = if self.duration.is_zero() {
            1.0
        } else {
            (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        let eased = ease_in_out_cubic(linear);
        self.value = self.start_value + (self.target - self.start_value) * eased;
        if linear >= 1.0 {
            self.value = self.target;
            self.start_value = self.target;
            self.started_at = None;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.awaiting_first_frame || self.started_at.is_some()
    }

    pub fn value(&self) -> f32 {
        self.value.clamp(0.0, 1.0)
    }

    pub fn target(&self) -> f32 {
        self.target.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug)]
pub struct SlideMotion {
    progress: MotionValue,
}

impl SlideMotion {
    pub fn hidden(reduced: bool) -> Self {
        Self {
            progress: MotionValue::new(0.0, SLIDE_DURATION, reduced),
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.progress.set_target(if visible { 1.0 } else { 0.0 });
    }

    pub fn snap_hidden(&mut self) {
        self.progress.snap_to(0.0);
    }

    pub fn tick(&mut self, now: Instant) {
        self.progress.tick(now);
    }

    pub fn is_animating(&self) -> bool {
        self.progress.is_animating()
    }

    pub fn target_visible(&self) -> bool {
        self.progress.target() > f32::EPSILON
    }

    pub fn is_rendered(&self) -> bool {
        self.progress.value() > f32::EPSILON || self.progress.target() > f32::EPSILON
    }

    pub fn offset(&self, distance: f32) -> f32 {
        distance.max(0.0) * (1.0 - self.progress.value())
    }
}

#[derive(Clone, Debug)]
pub struct ToggleMotion {
    progress: MotionValue,
}

impl ToggleMotion {
    pub fn new(on: bool, reduced: bool) -> Self {
        Self {
            progress: MotionValue::new(if on { 1.0 } else { 0.0 }, SHELL_MOTION_DURATION, reduced),
        }
    }

    pub fn set_on(&mut self, on: bool) {
        self.progress.set_target(if on { 1.0 } else { 0.0 });
    }

    pub fn snap_to(&mut self, on: bool) {
        self.progress.snap_to(if on { 1.0 } else { 0.0 });
    }

    pub fn tick(&mut self, now: Instant) {
        self.progress.tick(now);
    }

    pub fn value(&self) -> f32 {
        self.progress.value()
    }

    pub fn is_animating(&self) -> bool {
        self.progress.is_animating()
    }
}

pub fn system_reduced_motion() -> bool {
    if let Ok(value) = std::env::var("ULTRA_REDUCED_MOTION") {
        return matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
    }
    mundy::Preferences::once_blocking(mundy::Interest::ReducedMotion, Duration::from_millis(100))
        .is_some_and(|preferences| preferences.reduced_motion.is_reduce())
}

fn ease_in_out_cubic(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_motion_uses_balanced_cubic_easing_and_settles() {
        let start = Instant::now();
        let mut motion = SlideMotion::hidden(false);
        motion.set_visible(true);
        motion.tick(start);
        motion.tick(start + SLIDE_DURATION / 2);
        assert_eq!(motion.offset(320.0), 160.0);
        assert!(motion.is_animating());
        motion.tick(start + SLIDE_DURATION);
        assert_eq!(motion.offset(320.0), 0.0);
        assert!(!motion.is_animating());
    }

    #[test]
    fn first_sixty_hertz_step_does_not_jump_the_drawer() {
        let start = Instant::now();
        let mut motion = SlideMotion::hidden(false);
        motion.set_visible(true);
        motion.tick(start);
        motion.tick(start + Duration::from_millis(17));

        let distance_moved = 320.0 - motion.offset(320.0);
        assert!(
            distance_moved < 16.0,
            "first compositor step moved {distance_moved}px"
        );
    }

    #[test]
    fn reduced_motion_transitions_have_zero_duration() {
        let mut motion = SlideMotion::hidden(true);
        motion.set_visible(true);
        assert_eq!(motion.offset(320.0), 0.0);
        assert!(!motion.is_animating());
        motion.set_visible(false);
        assert!(!motion.is_rendered());
    }

    #[test]
    fn animated_dismissal_remains_rendered_until_the_exit_finishes() {
        let start = Instant::now();
        let mut motion = SlideMotion::hidden(false);
        motion.set_visible(true);
        motion.tick(start);
        motion.tick(start + SLIDE_DURATION);
        motion.set_visible(false);
        motion.tick(start + SLIDE_DURATION);

        assert!(motion.is_rendered());
        assert!(motion.is_animating());
        assert!(!motion.target_visible());

        motion.tick(start + SLIDE_DURATION * 2);
        assert!(!motion.is_rendered());
        assert!(!motion.is_animating());
    }

    #[test]
    fn toggle_motion_has_exact_endpoints() {
        let start = Instant::now();
        let mut motion = ToggleMotion::new(false, false);
        assert_eq!(motion.value(), 0.0);

        motion.set_on(true);
        motion.tick(start);
        motion.tick(start + SHELL_MOTION_DURATION);
        assert_eq!(motion.value(), 1.0);

        motion.set_on(false);
        motion.tick(start + SHELL_MOTION_DURATION);
        motion.tick(start + SHELL_MOTION_DURATION * 2);
        assert_eq!(motion.value(), 0.0);
    }

    #[test]
    fn reversing_toggle_motion_preserves_the_current_value() {
        let start = Instant::now();
        let mut motion = ToggleMotion::new(false, false);
        motion.set_on(true);
        motion.tick(start);
        motion.tick(start + SHELL_MOTION_DURATION / 2);
        let before_reversal = motion.value();

        motion.set_on(false);
        assert_eq!(motion.value(), before_reversal);
        assert!(motion.is_animating());
        motion.tick(start + SHELL_MOTION_DURATION / 2);
        motion.tick(start + SHELL_MOTION_DURATION + SHELL_MOTION_DURATION / 2);
        assert_eq!(motion.value(), 0.0);
    }

    #[test]
    fn reduced_toggle_motion_snaps_to_the_target() {
        let mut motion = ToggleMotion::new(false, true);
        motion.set_on(true);
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.is_animating());
    }

    #[test]
    fn motion_time_begins_on_the_first_compositor_frame() {
        let action_time = Instant::now();
        let first_frame = action_time + Duration::from_millis(500);
        let mut motion = SlideMotion::hidden(false);

        motion.set_visible(true);
        motion.tick(first_frame);

        assert_eq!(motion.offset(320.0), 320.0);
        assert!(motion.is_animating());

        motion.tick(first_frame + SLIDE_DURATION);
        assert_eq!(motion.offset(320.0), 0.0);
        assert!(!motion.is_animating());
    }
}
