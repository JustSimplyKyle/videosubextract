//! Springs driving values rather than styles.
//!
//! The simulated job reports progress in uneven bursts through a
//! subscription, like a real search would. The smoothed bar glides between
//! reports while the plain bar jumps.

use crate::Preferences;
use iced::time::{self, Duration};
use iced::{Alignment, Fill, Subscription};
use vse_ui::Widget;
use vse_ui::widget::{self, settings, smooth_progress_bar, switch};
use vse_ui::{Composition, Outcome, theme};

/// Progress reported per tick, deliberately uneven.
const BURSTS: [f32; 6] = [0.03, 0.18, 0.02, 0.11, 0.25, 0.07];

#[derive(Default)]
pub struct Model {
    progress: f32,
    ticks: usize,
    running: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Start,
    Reset,
    Tick,
}

pub enum Event {
    Finished,
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = &'a Preferences;
    type UpdateContext<'a> = ();
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, preferences: &'a Preferences) -> impl Widget<Message> + 'a {
        let bar = |label, bar: vse_ui::Element<'a, Message>| {
            widget::row![widget::text(label).width(80), bar]
                .spacing(theme::spacing().space_s)
                .align_y(Alignment::Center)
        };
        let controls = widget::row![
            widget::button(if self.running { "Running…" } else { "Start" })
                .style(theme::button::suggested)
                .on_press_maybe((!self.running).then_some(Message::Start)),
            widget::button("Reset").on_press(Message::Reset),
        ]
        .spacing(theme::spacing().space_s);

        settings::view_column(vec![
            settings::section()
                .title("Progress")
                .add(bar(
                    "Plain",
                    widget::progress_bar(0.0..=1.0, self.progress)
                        .length(Fill)
                        .boxed(),
                ))
                .add(bar(
                    "Smoothed",
                    smooth_progress_bar(0.0..=1.0, self.progress)
                        .length(Fill)
                        .build()
                        .boxed(),
                ))
                .add(controls)
                .add(
                    widget::text(
                        "The job keeps running if you switch pages: the page list \
                         subscribes to it whichever page is showing.",
                    )
                    .size(13)
                    .font(vse_ui::font::SMALL),
                )
                .build()
                .boxed(),
            settings::section()
                .title("Shared spring preset")
                .add(settings::item(
                    format!("Flips on every tick ({})", preferences.spring.label()),
                    // Change the preset on the Controls page or in Settings.
                    switch(self.ticks % 2 == 1)
                        .with_config(preferences.spring.config())
                        .build(),
                ))
                .build()
                .boxed(),
        ])
    }

    fn update(&mut self, message: Message, (): ()) -> Self::Event {
        match message {
            Message::Start => {
                if self.progress >= 1.0 {
                    self.progress = 0.0;
                }
                self.running = true;
            }
            Message::Reset => *self = Self::default(),
            Message::Tick => {
                self.progress = (self.progress + BURSTS[self.ticks % BURSTS.len()]).min(1.0);
                self.ticks += 1;
                if self.progress >= 1.0 {
                    self.running = false;
                    return Outcome::Event(Event::Finished);
                }
            }
        }
        Outcome::None
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        if self.running {
            time::every(Duration::from_millis(600)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }
}
