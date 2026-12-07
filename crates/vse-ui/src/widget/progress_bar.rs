//! A progress bar that glides between the values it is given.
//!
//! Work such as a search reports progress in bursts, which makes a plain bar
//! jump. This bar keeps a spring in the widget tree and moves the drawn value
//! toward the latest one, so the parent still owns only the real progress.
//!
//! ```
//! use vse_ui::widget::smooth_progress_bar;
//!
//! fn status<Message: 'static>(done: f32) -> impl iced::Widget<Message, vse_ui::Theme> {
//!     smooth_progress_bar(0.0..=1.0, done).length(iced::Fill).build()
//! }
//! ```

pub use iced::widget::progress_bar::*;

use crate::motion::{Motion, SpringConfig};
use iced::advanced::{Widget, renderer};
use iced::widget::{progress_bar, transition};
use iced::{Length, Theme};
use std::ops::RangeInclusive;

/// Creates a progress bar whose drawn value springs toward `value`.
pub fn smooth_progress_bar(range: RangeInclusive<f32>, value: f32) -> SmoothProgressBar {
    SmoothProgressBar {
        range,
        value,
        length: None,
        girth: None,
        vertical: false,
        // Critically damped: an overshoot past the real progress would lie.
        config: SpringConfig::new().duration(0.4).bounce(0.0),
    }
}

pub struct SmoothProgressBar {
    range: RangeInclusive<f32>,
    value: f32,
    length: Option<Length>,
    girth: Option<Length>,
    vertical: bool,
    config: SpringConfig,
}

impl SmoothProgressBar {
    #[must_use]
    pub fn length(mut self, length: impl Into<Length>) -> Self {
        self.length = Some(length.into());
        self
    }
    #[must_use]
    pub fn girth(mut self, girth: impl Into<Length>) -> Self {
        self.girth = Some(girth.into());
        self
    }
    #[must_use]
    pub fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }
    /// Choose how the bar catches up. Prefer a configuration without bounce.
    #[must_use]
    pub fn with_config(mut self, config: SpringConfig) -> Self {
        self.config = config;
        self
    }

    /// The fraction of the range that `value` covers, clamped to `[0, 1]`.
    fn fraction(&self) -> f32 {
        let (start, end) = (*self.range.start(), *self.range.end());
        if end <= start {
            return 1.0;
        }
        let fraction = (self.value - start) / (end - start);
        // A NaN target would freeze the spring; show no progress instead.
        if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        }
    }

    pub fn build<'a, Message: 'a, Renderer: renderer::Renderer + 'a>(
        self,
    ) -> impl Widget<Message, Theme, Renderer> + 'a {
        let target = self.fraction();
        let Self {
            range,
            length,
            girth,
            vertical,
            config,
            ..
        } = self;
        transition(
            (target, config),
            // Mount at the real value: a bar shown mid-search starts there.
            move || Motion::new(target),
            move |motion: &Motion, _| {
                let (start, end) = (*range.start(), *range.end());
                let shown = (end - start).mul_add(motion.value().clamp(0.0, 1.0), start);
                let bar = progress_bar(range.clone(), shown).vertical(vertical);
                let bar = match length {
                    Some(length) => bar.length(length),
                    None => bar,
                };
                match girth {
                    Some(girth) => bar.girth(girth),
                    None => bar,
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraction_is_normalized_and_clamped() {
        assert_eq!(smooth_progress_bar(10.0..=20.0, 15.0).fraction(), 0.5);
        assert_eq!(smooth_progress_bar(0.0..=1.0, 2.0).fraction(), 1.0);
        assert_eq!(smooth_progress_bar(0.0..=1.0, -1.0).fraction(), 0.0);
        assert_eq!(smooth_progress_bar(0.0..=1.0, f32::NAN).fraction(), 0.0);
        // An empty range is complete rather than dividing by zero.
        assert_eq!(smooth_progress_bar(5.0..=5.0, 5.0).fraction(), 1.0);
    }
}
