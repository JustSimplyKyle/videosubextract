//! Selection models and the controls that show them.
//!
//! This page never needs its parent, so its outcome has no event type
//! (`Outcome<Message>` means `Event = !`) and the parent forwards it with
//! `passthrough`.

use iced::Subscription;
use vse_ui::Widget;
use vse_ui::widget::segmented_button::{Entity, SingleSelectModel, SingleSelectModelBuilder};
use vse_ui::widget::{self, pager, segmented_control, settings};
use vse_ui::{Composition, Outcome, theme};

pub struct Model {
    views: SingleSelectModel<&'static str>,
    steps: SingleSelectModel<&'static str>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            views: SingleSelectModelBuilder::from_array([
                ("List", "Items in a single column."),
                ("Grid", "Items in rows and columns."),
                ("Gallery", "One large item at a time."),
            ])
            .with_first_as_active()
            .build(),
            steps: SingleSelectModelBuilder::from_array([
                ("Open", "Choose a video to work on."),
                ("Select", "Mark the region that holds the subtitles."),
                ("Search", "Find every subtitle in that region."),
                ("Export", "Save the subtitles as a file."),
            ])
            .with_first_as_active()
            .build(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    SelectView(Entity),
    SelectStep(Entity),
    Previous,
    Next,
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message>;
    type ViewContext<'a> = ();
    type UpdateContext<'a> = ();
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, (): ()) -> impl Widget<Message> + 'a {
        let step = widget::column![
            widget::text(self.steps.entries()[&self.steps.active()].text())
                .size(24)
                .font(vse_ui::font::HEADING),
            widget::text(*self.steps.active_data()),
            pager::horizontal(&self.steps).on_activate(Message::SelectStep),
            widget::row![
                widget::button("Previous")
                    .on_press_maybe((!self.steps.is_first()).then_some(Message::Previous)),
                widget::button("Next")
                    .on_press_maybe((!self.steps.is_last()).then_some(Message::Next)),
            ]
            .spacing(theme::spacing().space_s),
        ]
        .spacing(theme::spacing().space_s);

        settings::view_column(vec![
            settings::section()
                .title("Segmented control")
                .add(segmented_control::horizontal(&self.views).on_activate(Message::SelectView))
                .add(widget::text(*self.views.active_data()))
                .build()
                .boxed(),
            settings::section()
                .title("Pager")
                // Swipe left or right on touch screens, too.
                .add(
                    widget::swipe_helper(step)
                        .on_next_maybe((!self.steps.is_last()).then_some(Message::Next))
                        .on_previous_maybe((!self.steps.is_first()).then_some(Message::Previous)),
                )
                .build()
                .boxed(),
        ])
    }

    fn update(&mut self, message: Message, (): ()) -> Self::Event {
        match message {
            Message::SelectView(id) => self.views.activate(id),
            Message::SelectStep(id) => self.steps.activate(id),
            Message::Previous => {
                self.steps.activate_previous();
            }
            Message::Next => {
                self.steps.activate_next();
            }
        }
        Outcome::None
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        Subscription::none()
    }
}
