//! Animated slider appearance: colors blend and the handle grows on hover
//! and drag.
//!
//! Only the style animates. The value is drawn exactly where the parent puts
//! it, so dragging and playback stay in step with the cursor and the clock.

pub use iced::widget::slider::*;

use super::animate::Animated;
use crate::Theme;
use crate::motion::Mix;
use crate::motion::mix_oklab;
use crate::motion::style::{lerp, mix_background, mix_border};

impl Mix for Style {
    fn mix(&self, to: &Self, progress: f32) -> Self {
        let (from_rail, to_rail) = (self.rail, to.rail);
        let shape = match (self.handle.shape, to.handle.shape) {
            (HandleShape::Circle { radius: from }, HandleShape::Circle { radius: to }) => {
                HandleShape::Circle {
                    radius: lerp(from, to, progress),
                }
            }
            (
                HandleShape::Rectangle { width: from, .. },
                HandleShape::Rectangle {
                    width: to,
                    border_radius,
                },
            ) => HandleShape::Rectangle {
                width: lerp(f32::from(from), f32::from(to), progress).round() as u16,
                border_radius,
            },
            (_, to) => to,
        };
        Self {
            rail: Rail {
                backgrounds: (
                    mix_background(from_rail.backgrounds.0, to_rail.backgrounds.0, progress),
                    mix_background(from_rail.backgrounds.1, to_rail.backgrounds.1, progress),
                ),
                width: lerp(from_rail.width, to_rail.width, progress),
                border: mix_border(from_rail.border, to_rail.border, progress),
            },
            handle: Handle {
                shape,
                background: mix_background(self.handle.background, to.handle.background, progress),
                border_width: lerp(self.handle.border_width, to.handle.border_width, progress),
                border_color: mix_oklab(self.handle.border_color, to.handle.border_color, progress),
            },
        }
    }
}

pub type AnimatedSlider<'a, T, Message> = Animated<Slider<'a, T, Message, Theme>, Style>;

impl<'a, T, Message> From<Slider<'a, T, Message, Theme>> for AnimatedSlider<'a, T, Message>
where
    T: Copy + PartialOrd,
    Message: Clone,
{
    fn from(slider: Slider<'a, T, Message, Theme>) -> Self {
        Animated::bind(|animate| slider.style(animate.output_of(crate::theme::slider::standard)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hover_ring_fades_in_around_a_fixed_handle() {
        let theme = Theme::dark();
        let active = crate::theme::slider::standard(&theme, Status::Active);
        let hovered = crate::theme::slider::standard(&theme, Status::Hovered);
        let halfway = active.mix(&hovered, 0.5).handle;
        assert_eq!(halfway.shape, HandleShape::Circle { radius: 13.0 });
        assert!(halfway.border_color.a > 0.0);
        assert!(halfway.border_color.a < hovered.handle.border_color.a);
    }
}
