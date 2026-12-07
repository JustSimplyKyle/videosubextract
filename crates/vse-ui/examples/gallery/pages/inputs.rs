//! Text fields, a slider, a dropdown, and a form that validates and saves.
//!
//! [`Message::Save`] shows the three ways an update can answer: an error
//! reported with `?`, async work run with [`Outcome::Run`], and an event for
//! the parent when that work comes back.

use iced::{Alignment, Length, Subscription, Task};
use vse_ui::Widget;
use vse_ui::widget::{
    self, AnimatedDropdown, AnimatedSlider, AnimatedTextEditor, AnimatedTextInput, settings,
    text_editor,
};
use vse_ui::{Apply, Composition, Outcome, theme};

const QUALITIES: [&str; 3] = ["Draft", "Standard", "Best"];

pub struct Model {
    name: String,
    notes: text_editor::Content,
    volume: f32,
    quality: usize,
    copies: u32,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            name: String::new(),
            notes: text_editor::Content::with_text("Multi-line fields animate too."),
            volume: 60.0,
            quality: 1,
            copies: 1,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Name(String),
    Notes(text_editor::Action),
    Volume(f32),
    Quality(usize),
    Copies(u32),
    Save,
    Saved(String),
}

pub enum Event {
    Saved(String),
}

fn validate(name: &str) -> eyre::Result<String> {
    let name = name.trim();
    eyre::ensure!(
        !name.is_empty(),
        "the profile needs a name before it can be saved"
    );
    Ok(name.to_owned())
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = ();
    type UpdateContext<'a> = ();
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, (): ()) -> impl Widget<Message> + 'a {
        // Configure the Iced widget fully, then convert it to its animated form.
        let name = widget::text_input("Required", &self.name)
            .on_input(Message::Name)
            .on_submit(Message::Save)
            .width(Length::Fixed(240.0))
            .apply(AnimatedTextInput::from);
        let notes = widget::text_editor(&self.notes)
            .on_action(Message::Notes)
            .height(120)
            .apply(AnimatedTextEditor::from);
        let volume = widget::row![
            widget::slider(0.0..=100.0, self.volume, Message::Volume)
                .width(200)
                .apply(AnimatedSlider::from),
            widget::text(format!("{:.0}%", self.volume)).width(48),
        ]
        .spacing(theme::spacing().space_s)
        .align_y(Alignment::Center);
        let quality = widget::dropdown(QUALITIES.to_vec(), Some(self.quality), Message::Quality)
            .width(160)
            .apply(AnimatedDropdown::from);
        let copies = widget::spin_button(
            self.copies.to_string(),
            "copies",
            self.copies,
            1,
            1,
            9,
            Message::Copies,
        );

        settings::view_column(vec![
            settings::section()
                .title("Profile")
                .add(settings::item("Name", name))
                .add(settings::vertical_item("Notes", notes))
                .build()
                .boxed(),
            settings::section()
                .title("Output")
                .add(settings::item("Volume", volume))
                .add(settings::item("Quality", quality))
                .add(settings::item("Copies", copies))
                .build()
                .boxed(),
            widget::row![
                widget::text("Save with an empty name to see an error report.")
                    .size(13)
                    .font(vse_ui::font::SMALL)
                    .width(Length::Fill),
                widget::button("Save")
                    .style(theme::button::suggested)
                    .on_press(Message::Save),
            ]
            .align_y(Alignment::Center)
            .boxed(),
        ])
    }

    fn update(&mut self, message: Message, (): ()) -> Self::Event {
        match message {
            Message::Name(name) => self.name = name,
            Message::Notes(action) => self.notes.perform(action),
            Message::Volume(volume) => self.volume = volume,
            Message::Quality(quality) => self.quality = quality,
            Message::Copies(copies) => self.copies = copies,
            Message::Save => {
                // `?` on a `Result` returns `Outcome::Error` for the root.
                let name = validate(&self.name)?;
                let summary = format!(
                    "Saved “{name}”: {} quality, {} {}",
                    QUALITIES[self.quality],
                    self.copies,
                    if self.copies == 1 { "copy" } else { "copies" },
                );
                // Async work: the result arrives later as `Message::Saved`.
                return Outcome::Run(Task::perform(async move { summary }, Message::Saved));
            }
            Message::Saved(summary) => return Outcome::Event(Event::Saved(summary)),
        }
        Outcome::None
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        Subscription::none()
    }
}
