//! Content that appears above the page: dialogs, tooltips, and scrollbars.
//!
//! The dialog lives in the root's shell, not on this page, so the page asks
//! for it with an event, as VideoSubExtract's pages ask for their settings.

use iced::{Length, Subscription};
use vse_ui::Widget;
use vse_ui::widget::{self, AnimatedScrollable, settings, tooltip};
use vse_ui::{Apply, Composition, Outcome, theme};

#[derive(Default)]
pub struct Model;

#[derive(Debug, Clone)]
pub enum Message {
    OpenDialog,
}

pub enum Event {
    OpenDialog,
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = ();
    type UpdateContext<'a> = ();
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, (): ()) -> impl Widget<Message> + 'a {
        let tip = |label, text, position| {
            tooltip::tooltip(widget::button(label), widget::text(text), position)
        };
        let tooltips = widget::row![
            tip("Top", "Above the button", tooltip::Position::Top),
            tip("Bottom", "Below the button", tooltip::Position::Bottom),
            tip("Left", "To the left", tooltip::Position::Left),
            tip("Right", "To the right", tooltip::Position::Right),
            tip(
                "Cursor",
                "Follows the pointer",
                tooltip::Position::FollowCursor
            ),
        ]
        .spacing(theme::spacing().space_s)
        .wrap();

        let rows = widget::column((1..=30).map(|row| widget::text(format!("Row {row}")).boxed()))
            .spacing(theme::spacing().space_xs)
            .width(Length::Fill);
        let list = widget::scrollable(rows)
            .height(160)
            .apply(AnimatedScrollable::from);

        settings::view_column(vec![
            settings::section()
                .title("Dialog")
                .add(settings::item(
                    "Opened by the root, asked for by this page",
                    widget::button("Open dialog")
                        .style(theme::button::suggested)
                        .on_press(Message::OpenDialog),
                ))
                .build()
                .boxed(),
            settings::section()
                .title("Tooltips")
                .add(
                    widget::text("Rest the pointer on a button, then move away.")
                        .size(13)
                        .font(vse_ui::font::SMALL),
                )
                .add(tooltips)
                .build()
                .boxed(),
            settings::section()
                .title("Scrollbars")
                .add(
                    widget::text(
                        "Faint at rest, clearer while the pointer is over the list, \
                         accented while dragged.",
                    )
                    .size(13)
                    .font(vse_ui::font::SMALL),
                )
                .add(list)
                .build()
                .boxed(),
        ])
    }

    fn update(&mut self, message: Message, (): ()) -> Self::Event {
        match message {
            Message::OpenDialog => Outcome::Event(Event::OpenDialog),
        }
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        Subscription::none()
    }
}
