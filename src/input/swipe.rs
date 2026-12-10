use winit::event::TouchPhase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwipeAction {
    None,
    Next,
    Prev,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SwipePhase {
    Idle,
    Tracking {
        accum_x: f64,
        accum_y: f64,
        locked_horizontal: bool,
    },
    /// Already triggered one step during this 2-finger gesture; wait until fingers lift.
    CooldownUntilLift,
}

/// Chromium-style 2-finger horizontal trackpad swipe recognizer.
/// Prevents one swipe from firing multiple rapid navigation steps.
pub struct SwipeRecognizer {
    phase: SwipePhase,
    threshold_px: f64,
}

impl SwipeRecognizer {
    pub fn new(threshold_px: f64) -> Self {
        Self {
            phase: SwipePhase::Idle,
            threshold_px: threshold_px.max(20.0),
        }
    }

    /// Feeds a trackpad pixel scroll delta and touch phase.
    /// Returns `SwipeAction::Next` or `SwipeAction::Prev` at most once per gesture.
    pub fn feed(&mut self, dx: f64, dy: f64, touch_phase: TouchPhase) -> SwipeAction {
        match touch_phase {
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.phase = SwipePhase::Idle;
                return SwipeAction::None;
            }
            TouchPhase::Started => {
                self.phase = SwipePhase::Tracking {
                    accum_x: 0.0,
                    accum_y: 0.0,
                    locked_horizontal: false,
                };
            }
            TouchPhase::Moved => {}
        }

        match self.phase {
            SwipePhase::CooldownUntilLift => SwipeAction::None,
            SwipePhase::Idle => {
                self.phase = SwipePhase::Tracking {
                    accum_x: dx,
                    accum_y: dy,
                    locked_horizontal: dx.abs() > 1.5 * dy.abs() && dx.abs() > 4.0,
                };
                self.check_threshold()
            }
            SwipePhase::Tracking {
                mut accum_x,
                mut accum_y,
                mut locked_horizontal,
            } => {
                accum_x += dx;
                accum_y += dy;
                if !locked_horizontal && accum_x.abs() > 1.5 * accum_y.abs() && accum_x.abs() > 6.0
                {
                    locked_horizontal = true;
                }
                self.phase = SwipePhase::Tracking {
                    accum_x,
                    accum_y,
                    locked_horizontal,
                };
                self.check_threshold()
            }
        }
    }

    fn check_threshold(&mut self) -> SwipeAction {
        if let SwipePhase::Tracking {
            accum_x,
            locked_horizontal,
            ..
        } = self.phase
        {
            if locked_horizontal && accum_x.abs() >= self.threshold_px {
                self.phase = SwipePhase::CooldownUntilLift;
                // Natural scrolling / Chromium convention:
                // Swipe fingers left (negative dx) -> forward/Next; swipe right (positive dx) -> Prev
                return if accum_x < 0.0 {
                    SwipeAction::Next
                } else {
                    SwipeAction::Prev
                };
            }
        }
        SwipeAction::None
    }

    /// Normalized progress in `-1.0 .. 1.0` for rendering the subtle Chromium edge indicator.
    pub fn progress(&self) -> f32 {
        match self.phase {
            SwipePhase::Tracking {
                accum_x,
                locked_horizontal: true,
                ..
            } => (accum_x / self.threshold_px).clamp(-1.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.phase = SwipePhase::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_once_per_gesture_until_lift() {
        let mut s = SwipeRecognizer::new(60.0);
        assert_eq!(s.feed(-20.0, 1.0, TouchPhase::Started), SwipeAction::None);
        assert_eq!(s.feed(-25.0, 0.0, TouchPhase::Moved), SwipeAction::None);
        assert_eq!(s.feed(-20.0, 0.0, TouchPhase::Moved), SwipeAction::Next);
        // Further momentum before lift must not re-trigger
        assert_eq!(s.feed(-80.0, 0.0, TouchPhase::Moved), SwipeAction::None);
        // Finger lift resets
        assert_eq!(s.feed(0.0, 0.0, TouchPhase::Ended), SwipeAction::None);
        assert_eq!(s.feed(65.0, 0.0, TouchPhase::Started), SwipeAction::Prev);
    }

    #[test]
    fn ignores_vertical_scroll() {
        let mut s = SwipeRecognizer::new(60.0);
        assert_eq!(s.feed(10.0, 80.0, TouchPhase::Started), SwipeAction::None);
        assert_eq!(s.feed(20.0, 90.0, TouchPhase::Moved), SwipeAction::None);
    }
}
