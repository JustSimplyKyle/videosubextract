//! Horizontally paged content with a dot indicator, driven by a
//! [`SingleSelectModel`]. The active entry is the visible page.
//!
//! The dots switch pages, and scrolling or swiping over the indicator steps
//! to the neighbouring page (see [`swipe_helper`](super::swipe_helper)).
//!
//! ```ignore
//! widget::pager::horizontal(&self.pages).on_activate(Message::SelectPage)
//! ```

use iced::widget::{row, space};

use crate::Widget;
use iced::{Alignment, Color};

use super::segmented_button::{Entity, SingleSelectModel};
use crate::Apply;
use crate::motion::{Motion, presets};
use crate::theme::color;
use crate::widget::{self, button};

#[must_use]
pub const fn horizontal<T>(model: &SingleSelectModel<T>) -> PagerBuilder<'_, T> {
    PagerBuilder { model }
}

pub struct PagerBuilder<'a, T> {
    model: &'a SingleSelectModel<T>,
}

impl<'a, T> PagerBuilder<'a, T> {
    pub fn on_activate<Message: 'static>(
        self,
        f: impl Fn(Entity) -> Message + 'a,
    ) -> impl Widget<Message> + 'a {
        let model = self.model;
        widget::swipe_helper(indicator(model))
            .on_next_maybe(model.next_entity())
            .on_previous_maybe(model.previous_entity())
            .map(f)
    }
}

fn indicator<T>(model: &SingleSelectModel<T>) -> impl Widget<Entity> + '_ {
    let entries = model.entries();
    let active = model.active();

    let dots = entries
        .keys()
        .map(|id| dot(*id == active, *id))
        .apply(row)
        .spacing(4)
        .align_y(Alignment::Center);
    let label = crate::widget::text::caption(entries[&active].text());
    row![dots, label].spacing(8).align_y(Alignment::Center)
}

/// The active page is a wider accent pill; the rest are small neutral dots.
fn dot<'a>(active: bool, on_press: Entity) -> impl Widget<Entity> + 'a {
    let width = if active { 14. } else { 6. };

    iced::widget::transition(
        (width, presets::gentle()),
        move || Motion::new(width),
        move |motion: &Motion, _| space().width(motion.value()).height(6),
    )
    .apply(button)
    .padding(0)
    .on_press(on_press)
    .style(move |theme: &crate::Theme, _| button::Style {
        background: Some(
            if active {
                color(theme.cosmic().accent.base)
            } else {
                color(theme.current_container().on).scale_alpha(0.35)
            }
            .into(),
        ),
        border: iced::border::rounded(3),
        text_color: Color::TRANSPARENT,
        ..button::Style::default()
    })
}
