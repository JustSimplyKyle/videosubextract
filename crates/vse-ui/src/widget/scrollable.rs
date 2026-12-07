//! Animated scrollbars that fade in while the pointer is over the scrollable,
//! and strengthen while a scrollbar is hovered or dragged.

pub use iced::widget::scrollable::*;

use super::animate::Animated;
use crate::Theme;
use crate::motion::Mix;
use crate::motion::mix_oklab;
use crate::motion::style::{mix_background, mix_border, mix_optional_background, mix_shadow};

fn mix_rail(from: Rail, to: Rail, progress: f32) -> Rail {
    Rail {
        background: mix_optional_background(from.background, to.background, progress),
        border: mix_border(from.border, to.border, progress),
        scroller: Scroller {
            background: mix_background(from.scroller.background, to.scroller.background, progress),
            border: mix_border(from.scroller.border, to.scroller.border, progress),
        },
    }
}

impl Mix for Style {
    fn mix(&self, to: &Self, progress: f32) -> Self {
        Self {
            container: self.container.mix(&to.container, progress),
            vertical_rail: mix_rail(self.vertical_rail, to.vertical_rail, progress),
            horizontal_rail: mix_rail(self.horizontal_rail, to.horizontal_rail, progress),
            gap: mix_optional_background(self.gap, to.gap, progress),
            auto_scroll: AutoScroll {
                background: mix_background(
                    self.auto_scroll.background,
                    to.auto_scroll.background,
                    progress,
                ),
                border: mix_border(self.auto_scroll.border, to.auto_scroll.border, progress),
                shadow: mix_shadow(self.auto_scroll.shadow, to.auto_scroll.shadow, progress),
                icon: mix_oklab(self.auto_scroll.icon, to.auto_scroll.icon, progress),
            },
        }
    }
}

pub type AnimatedScrollable<'a, Message, W> = Animated<Scrollable<'a, Message, W, Theme>, Style>;

impl<'a, Message, W> From<Scrollable<'a, Message, W, Theme>>
    for AnimatedScrollable<'a, Message, W>
{
    fn from(scrollable: Scrollable<'a, Message, W, Theme>) -> Self {
        Animated::bind(|animate| {
            scrollable.style(animate.output_of(crate::theme::scrollable::standard))
        })
    }
}
