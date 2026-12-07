//! Interpolation helpers for the parts that widget styles share, so each
//! widget's [`Mix`](super::Mix) implementation only lists its own fields.

use super::{Mix, mix_oklab};
use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Vector};

/// Linear interpolation for geometry such as widths and radii.
pub fn lerp(from: f32, to: f32, progress: f32) -> f32 {
    (to - from).mul_add(progress, from)
}

/// Solid colors blend in Oklab. Gradients cannot be blended and switch to the
/// destination.
pub fn mix_background(from: Background, to: Background, progress: f32) -> Background {
    match (from, to) {
        (Background::Color(from), Background::Color(to)) => mix_oklab(from, to, progress).into(),
        _ => to,
    }
}

/// A missing background fades in from, or out to, a transparent copy of the
/// other color, so its hue does not pass through black.
pub fn mix_optional_background(
    from: Option<Background>,
    to: Option<Background>,
    progress: f32,
) -> Option<Background> {
    match (from, to) {
        (Some(from), Some(to)) => Some(mix_background(from, to, progress)),
        (None, Some(Background::Color(to))) => {
            Some(mix_oklab(to.scale_alpha(0.0), to, progress).into())
        }
        (Some(Background::Color(from)), None) => {
            Some(mix_oklab(from, from.scale_alpha(0.0), progress).into())
        }
        _ => to,
    }
}

/// Blends a color that may be absent, fading it like a background.
pub fn mix_optional_color(from: Option<Color>, to: Option<Color>, progress: f32) -> Option<Color> {
    match (from, to) {
        (Some(from), Some(to)) => Some(mix_oklab(from, to, progress)),
        (None, Some(to)) => Some(mix_oklab(to.scale_alpha(0.0), to, progress)),
        (Some(from), None) => Some(mix_oklab(from, from.scale_alpha(0.0), progress)),
        (None, None) => None,
    }
}

/// Blends color and width; the corner radius switches to the destination.
pub fn mix_border(from: Border, to: Border, progress: f32) -> Border {
    Border {
        color: mix_oklab(from.color, to.color, progress),
        width: lerp(from.width, to.width, progress),
        radius: to.radius,
    }
}

pub fn mix_shadow(from: Shadow, to: Shadow, progress: f32) -> Shadow {
    Shadow {
        color: mix_oklab(from.color, to.color, progress),
        offset: Vector::new(
            lerp(from.offset.x, to.offset.x, progress),
            lerp(from.offset.y, to.offset.y, progress),
        ),
        blur_radius: lerp(from.blur_radius, to.blur_radius, progress),
    }
}

impl Mix for container::Style {
    fn mix(&self, to: &Self, progress: f32) -> Self {
        Self {
            text_color: mix_optional_color(self.text_color, to.text_color, progress),
            background: mix_optional_background(self.background, to.background, progress),
            border: mix_border(self.border, to.border, progress),
            shadow: mix_shadow(self.shadow, to.shadow, progress),
            ..*to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_backgrounds_fade_through_transparent_not_black() {
        let accent = Color::from_rgb(0.2, 0.6, 0.9);
        let Some(Background::Color(halfway)) =
            mix_optional_background(None, Some(accent.into()), 0.5)
        else {
            panic!("a solid color fades in as a solid color");
        };
        assert!((halfway.a - 0.5).abs() < 0.001);
        // The hue is kept while the alpha changes.
        assert!(halfway.b > halfway.r);
    }

    #[test]
    fn border_width_interpolates_and_radius_switches() {
        let from = Border {
            width: 1.0,
            radius: 2.0.into(),
            ..Border::default()
        };
        let to = Border {
            width: 3.0,
            radius: 8.0.into(),
            ..Border::default()
        };
        let mixed = mix_border(from, to, 0.5);
        assert_eq!(mixed.width, 2.0);
        assert_eq!(mixed.radius, to.radius);
    }
}
