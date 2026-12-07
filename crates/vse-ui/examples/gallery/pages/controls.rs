//! Buttons and switches.
//!
//! This page both reads and writes the shared [`Preferences`]: its view
//! borrows them, and its update gets them mutably as its context.

use crate::{Preferences, Preset};
use iced::{Alignment, Fill, Subscription};
use vse_ui::Widget;
use vse_ui::widget::{self, Animated, settings, switch};
use vse_ui::{Apply, Composition, Outcome, theme};

#[derive(Default)]
pub struct Model {
    enabled: bool,
    notifications: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Press(&'static str),
    Toggle(bool),
    Notifications(bool),
    SetSpring(Preset),
}

/// The parent decides what a press means; this page only reports it.
pub enum Event {
    Pressed(&'static str),
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = &'a Preferences;
    type UpdateContext<'a> = &'a mut Preferences;
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, preferences: &'a Preferences) -> impl Widget<Message> + 'a {
        let spring = preferences.spring.config();
        let buttons = widget::row![
            widget::button("Standard").on_press(Message::Press("Standard")),
            widget::button("Suggested")
                .style(theme::button::suggested)
                .on_press(Message::Press("Suggested")),
            widget::button("Destructive")
                .style(theme::button::destructive)
                .on_press(Message::Press("Destructive")),
            widget::button("Disabled"),
            // Any Iced button animates once converted.
            iced::widget::button("Plain Iced")
                .on_press(Message::Press("Plain Iced"))
                .apply(Animated::from),
        ]
        .spacing(theme::spacing().space_s)
        .wrap();

        let switches = widget::row![
            switch(self.enabled)
                .with_size(switch::Size::small())
                .with_config(spring)
                .on_toggle(Message::Toggle)
                .build(),
            switch(self.enabled)
                .with_config(spring)
                .on_toggle(Message::Toggle)
                .build(),
            switch(self.enabled)
                .with_size(switch::Size::large())
                .with_config(spring)
                .on_toggle(Message::Toggle)
                .build(),
            // Without `on_toggle` a switch is disabled.
            switch(self.enabled).with_config(spring).build(),
        ]
        .spacing(theme::spacing().space_m)
        .align_y(Alignment::Center);

        settings::view_column(vec![
            settings::section()
                .title("Buttons")
                .add(buttons)
                .build()
                .boxed(),
            settings::section()
                .title("Switches")
                .add(settings::item(
                    "Spring",
                    Preset::picker(preferences.spring, Message::SetSpring),
                ))
                .add(settings::item("Small, default, large, disabled", switches))
                .add(
                    widget::text("Toggle quickly: a spring reverses without losing speed.")
                        .size(13)
                        .font(vse_ui::font::SMALL)
                        .width(Fill),
                )
                .add(
                    settings::togglable("Notifications")
                        .description("A settings row that owns its switch.")
                        .toggler(self.notifications, Message::Notifications),
                )
                .build()
                .boxed(),
        ])
    }

    fn update(&mut self, message: Message, preferences: &mut Preferences) -> Self::Event {
        match message {
            Message::Press(label) => return Outcome::Event(Event::Pressed(label)),
            Message::Toggle(enabled) => self.enabled = enabled,
            Message::Notifications(enabled) => self.notifications = enabled,
            // Shared state changes here, and every page sees it.
            Message::SetSpring(preset) => preferences.spring = preset,
        }
        Outcome::None
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        Subscription::none()
    }
}
