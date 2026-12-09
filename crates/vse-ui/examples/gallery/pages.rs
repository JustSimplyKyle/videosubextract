//! Owns every page, and is the only code that knows about more than one.
//!
//! Pages never talk to each other or to the root directly. A page reports an
//! event; this module decides what it means: translating it into one of its
//! own [`Event`]s for the root, or acting on another page itself.

pub mod controls;
pub mod inputs;
pub mod motion;
pub mod navigation;
pub mod overlays;

use crate::Preferences;
use iced::{Length, Subscription};
use vse_ui::Widget;
use vse_ui::{Apply, Composition, Outcome, theme, widget};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Controls,
    Inputs,
    Motion,
    Overlays,
    Navigation,
}

impl Page {
    pub const ALL: [Self; 5] = [
        Self::Controls,
        Self::Inputs,
        Self::Motion,
        Self::Overlays,
        Self::Navigation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Controls => "Controls",
            Self::Inputs => "Inputs",
            Self::Motion => "Motion",
            Self::Overlays => "Overlays",
            Self::Navigation => "Navigation",
        }
    }

    fn details(self) -> &'static str {
        match self {
            Self::Controls => "Buttons and switches whose styles spring between states.",
            Self::Inputs => "Fields that animate focus, and a form that reports errors with `?`.",
            Self::Motion => "Springs driving values: smoothed progress and shared presets.",
            Self::Overlays => "Dialogs, tooltips, and scrollbars that fade in and out.",
            Self::Navigation => "Segmented controls and a pager, each keeping its own selection.",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Select(Page),
    Controls(controls::Message),
    Inputs(inputs::Message),
    Motion(motion::Message),
    Overlays(overlays::Message),
    Navigation(navigation::Message),
}

/// What the pages ask of the root.
pub enum Event {
    Toast(String),
    OpenDemoDialog,
}

/// Every page's state lives here for the whole session, so switching pages
/// keeps what was typed and lets the motion page keep working in the background.
#[derive(Default)]
pub struct Pages {
    active: Page,
    controls: controls::Model,
    inputs: inputs::Model,
    motion: motion::Model,
    overlays: overlays::Model,
    navigation: navigation::Model,
}

impl Pages {
    pub const fn active(&self) -> Page {
        self.active
    }
}

impl Composition for Pages {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = &'a Preferences;
    type UpdateContext<'a> = &'a mut Preferences;
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, preferences: &'a Preferences) -> impl Widget<Message> + 'a {
        // Each page borrows only the context it needs.
        let content = match self.active {
            Page::Controls => self
                .controls
                .view(preferences)
                .map(Message::Controls)
                .boxed(),
            Page::Inputs => self.inputs.view(()).map(Message::Inputs).boxed(),
            Page::Motion => self.motion.view(preferences).map(Message::Motion).boxed(),
            Page::Overlays => self.overlays.view(()).map(Message::Overlays).boxed(),
            Page::Navigation => self.navigation.view(()).map(Message::Navigation).boxed(),
        };

        let header = widget::column![
            widget::text(self.active.label())
                .size(36)
                .font(vse_ui::font::HEADING),
            widget::text(self.active.details()).size(14),
        ]
        .spacing(theme::spacing().space_s);

        widget::column![
            header,
            // `keep_alive` keeps each page's widget state (scroll position,
            // focus, animations) while another page is showing.
            widget::keep_alive(
                self.active,
                widget::scrollable(content)
                    .height(Length::Fill)
                    .apply(widget::AnimatedScrollable::from),
            ),
        ]
        .spacing(theme::spacing().space_m)
    }

    fn update(&mut self, message: Message, preferences: &mut Preferences) -> Self::Event {
        match message {
            Message::Select(page) => {
                self.active = page;
                Outcome::None
            }
            // `?` passes the child's `None`, `Run` (after `map` rewraps its
            // messages), and `Error` up unchanged, and yields its event.
            Message::Controls(message) => {
                let controls::Event::Pressed(label) = self
                    .controls
                    .update(message, preferences)
                    .map_message(Message::Controls)?;
                Outcome::Event(Event::Toast(format!("Pressed “{label}”")))
            }
            Message::Inputs(message) => {
                let inputs::Event::Saved(summary) = self
                    .inputs
                    .update(message, ())
                    .map_message(Message::Inputs)?;
                Outcome::Event(Event::Toast(summary))
            }
            Message::Motion(message) => {
                let motion::Event::Finished = self
                    .motion
                    .update(message, ())
                    .map_message(Message::Motion)?;
                Outcome::Event(Event::Toast("Background work finished".to_owned()))
            }
            Message::Overlays(message) => {
                let overlays::Event::OpenDialog = self
                    .overlays
                    .update(message, ())
                    .map_message(Message::Overlays)?;
                Outcome::Event(Event::OpenDemoDialog)
            }
            // A page without events (`Event = !`) can hand its outcome
            // straight up with `passthrough`.
            Message::Navigation(message) => self
                .navigation
                .update(message, ())
                .map_message(Message::Navigation)
                .passthrough(),
        }
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        // Subscribed whichever page is showing, so the work continues in
        // the background, as VideoSubExtract's searches do.
        self.motion.subscription(()).map(Message::Motion)
    }
}
