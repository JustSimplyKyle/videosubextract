//! A progress bar that glides between the values it is given.
//!
//! Work such as a search reports progress in bursts, which makes a plain bar
//! jump. This bar keeps a spring in the widget tree and moves the drawn value
//! toward the latest one, so the parent still owns only the real progress.
//!
//! ```
//! use vse_ui::widget::smooth_progress_bar;
//!
//! fn status<Message: 'static>(done: f32) -> impl vse_ui::Widget<Message> {
//!     smooth_progress_bar(0.0..=1.0, done).length(iced::Fill).build()
//! }
//! ```

pub use iced::widget::progress_bar::*;

use crate::Theme;
use crate::motion::{Motion, SpringConfig};
use iced::advanced::widget::{Meta, Tree};
use iced::advanced::{Layout, Widget, layout, mouse, renderer};
use iced::widget::transition;
use iced::{Border, Color, Length, Rectangle, Size};
use std::ops::RangeInclusive;

/// Iced's default thickness for a progress bar.
const DEFAULT_GIRTH: f32 = 30.0;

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
            move |motion: &Motion, _| Bar {
                fraction: motion.value().clamp(0.0, 1.0),
                length: length.unwrap_or(Length::Fill),
                girth: girth.unwrap_or(Length::Fixed(DEFAULT_GIRTH)),
                vertical,
            },
        )
    }
}

/// The drawn bar. Unlike Iced's, it never draws the filled part thinner
/// than the bar is thick: with fully rounded ends, a thinner fill would be
/// pinched into a sliver that does not match the track's rounded end.
struct Bar {
    fraction: f32,
    length: Length,
    girth: Length,
    vertical: bool,
}

/// Where the filled part goes inside `track`, or `None` for no progress.
/// Any progress fills at least a square, a dot that grows into the bar.
fn fill_bounds(track: Rectangle, fraction: f32, vertical: bool) -> Option<Rectangle> {
    if fraction <= 0.0 {
        return None;
    }
    let (length, girth) = if vertical {
        (track.height, track.width)
    } else {
        (track.width, track.height)
    };
    let filled = (length * fraction).max(girth).min(length);
    Some(if vertical {
        Rectangle {
            y: track.y + track.height - filled,
            height: filled,
            ..track
        }
    } else {
        Rectangle {
            width: filled,
            ..track
        }
    })
}

impl Meta for Bar {}

impl<Message, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Bar {
    fn size(&self) -> Size<Length> {
        if self.vertical {
            Size::new(self.girth, self.length)
        } else {
            Size::new(self.length, self.girth)
        }
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &layout::Limits) {
        let size = <Self as Widget<Message, Theme, Renderer>>::size(self);
        tree.size = layout::atomic(limits, size.width, size.height);
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let style = crate::theme::progress_bar::standard(theme);
        let track = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds: track,
                border: style.border,
                ..renderer::Quad::default()
            },
            style.background,
        );
        if let Some(bounds) = fill_bounds(track, self.fraction, self.vertical) {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border {
                        color: Color::TRANSPARENT,
                        ..style.border
                    },
                    ..renderer::Quad::default()
                },
                style.bar,
            );
        }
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

    #[test]
    fn a_little_progress_fills_a_square_not_a_sliver() {
        let track = Rectangle::new(iced::Point::new(10.0, 0.0), Size::new(200.0, 8.0));
        assert_eq!(fill_bounds(track, 0.0, false), None);
        let start = fill_bounds(track, 0.01, false).unwrap();
        assert_eq!((start.x, start.width), (10.0, 8.0));
        assert_eq!(fill_bounds(track, 0.5, false).unwrap().width, 100.0);
        assert_eq!(fill_bounds(track, 1.0, false).unwrap(), track);

        let column = Rectangle::new(iced::Point::ORIGIN, Size::new(8.0, 100.0));
        let rising = fill_bounds(column, 0.01, true).unwrap();
        assert_eq!((rising.y, rising.height), (92.0, 8.0));
    }
}
