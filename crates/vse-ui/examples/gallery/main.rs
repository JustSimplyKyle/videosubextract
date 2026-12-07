//! A tour of vse-ui, laid out the way an application built on it should be.
//!
//! Run with `cargo run -p vse-ui --example gallery`.
//!
//! The structure mirrors VideoSubExtract's:
//!
//! - [`Gallery`] (this file) is the root. It owns state that several pages
//!   read ([`Preferences`]), owns the chrome (navigation, dialog, toasts), and
//!   turns what pages report into tasks, toasts, and error reports.
//! - [`pages::Pages`] owns every page, remembers which one is active, routes
//!   messages to them, and translates their events into its own.
//! - Each module in [`pages`] owns one page's state and implements
//!   [`Composition`]: `view` and `update` borrow whatever context the parent
//!   lends them, and `update` answers with an [`Outcome`].
//!
//! Messages travel down by wrapping: a slider on the inputs page sends
//! `Message::Pages(pages::Message::Inputs(inputs::Message::Volume(..)))`, and
//! each level unwraps one layer. Results travel up as an [`Outcome`]:
//!
//! - `Outcome::None`: handled, nothing else to do.
//! - `Outcome::Run(task)`: run async work whose result comes back to the page.
//! - `Outcome::Error(report)`: something went wrong; the root shows it.
//! - `Outcome::Event(event)`: ask the parent to act, such as showing a toast.
//!
//! Inside `update`, `?` on a child's outcome passes `None`, `Run`, and
//! `Error` straight up and continues with the child's event; `?` on a
//! `Result` reports its error. See `pages.rs` and `pages/inputs.rs`.

mod pages;

use iced::{Subscription, Task};
use vse_ui::Widget;
use vse_ui::motion::{SpringConfig, presets};
use vse_ui::widget::{self, AnimatedDropdown};
use vse_ui::{Apply, Composition, Outcome, components, shell, theme};

fn main() -> iced::Result {
    iced::application(Gallery::new, Gallery::update, Gallery::view)
        .title("vse-ui gallery")
        .theme(|_: &Gallery| vse_ui::Theme::dark())
        .subscription(Gallery::subscription)
        .fonts(vse_ui::font::FILES)
        .font(vse_ui::font::DEFAULT)
        .window_size((960, 720))
        .run()
}

/// State that several pages read. The root owns it and lends it to pages as
/// their view and update context, as VideoSubExtract does with its `Config`.
pub struct Preferences {
    pub spring: Preset,
}

/// The spring presets, so pages can offer them in a dropdown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Gentle,
    Quick,
    Bouncy,
    Slow,
    Snappy,
}

impl Preset {
    pub const ALL: [Self; 5] = [
        Self::Gentle,
        Self::Quick,
        Self::Bouncy,
        Self::Slow,
        Self::Snappy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gentle => "Gentle",
            Self::Quick => "Quick",
            Self::Bouncy => "Bouncy",
            Self::Slow => "Slow",
            Self::Snappy => "Snappy",
        }
    }

    pub fn config(self) -> SpringConfig {
        match self {
            Self::Gentle => presets::gentle(),
            Self::Quick => presets::quick(),
            Self::Bouncy => presets::bouncy(),
            Self::Slow => presets::slow(),
            Self::Snappy => presets::snappy(),
        }
    }

    /// A dropdown that selects a preset. It animates with the selected spring.
    pub fn picker<'a, Message: Clone + 'a>(
        selected: Self,
        on_select: impl Fn(Self) -> Message + 'a,
    ) -> impl Widget<Message> + 'a {
        let index = Self::ALL.iter().position(|preset| *preset == selected);
        widget::dropdown(Self::ALL.map(Self::label).to_vec(), index, move |index| {
            on_select(Self::ALL[index])
        })
        .width(160)
        .apply(AnimatedDropdown::from)
        .with_config(selected.config())
    }
}

struct Gallery {
    preferences: Preferences,
    pages: pages::Pages,
    navigation_open: bool,
    dialog: Dialog,
    dialog_open: bool,
    /// The demo dialog belongs to the root, so its text does too.
    dialog_input: String,
    toasts: Vec<(u64, String)>,
    next_toast: u64,
    errors: Vec<String>,
}

#[derive(Debug, Clone)]
enum Message {
    Pages(pages::Message),
    ToggleNavigation,
    ShowDialog(Dialog),
    CloseDialog,
    CloseToast(u64),
    SetSpring(Preset),
    DialogInput(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Settings,
    Demo,
    Errors,
}

impl Gallery {
    fn new() -> Self {
        Self {
            preferences: Preferences {
                spring: Preset::default(),
            },
            pages: pages::Pages::default(),
            navigation_open: true,
            dialog: Dialog::Settings,
            dialog_open: false,
            dialog_input: String::new(),
            toasts: Vec::new(),
            next_toast: 0,
            errors: Vec::new(),
        }
    }

    /// The one place outcomes end up. `Run` and `Error` are handled the same
    /// way for every child; only events need code of their own.
    fn handle_outcome<M: Send + 'static, E>(
        &mut self,
        outcome: Outcome<M, E>,
        map_message: impl FnMut(M) -> Message + Send + 'static,
        on_event: impl FnOnce(&mut Self, E) -> Task<Message>,
    ) -> Task<Message> {
        match outcome {
            Outcome::None => Task::none(),
            Outcome::Run(task) => task.map(map_message),
            Outcome::Event(event) => on_event(self, event),
            Outcome::Error(error) => {
                self.errors.push(format!("{error:#}"));
                self.show(Dialog::Errors);
                Task::none()
            }
        }
    }

    fn show(&mut self, dialog: Dialog) {
        self.dialog = dialog;
        self.dialog_open = true;
    }

    fn toast(&mut self, message: String) {
        // Keep the stack short; the oldest toast goes first.
        if self.toasts.len() == 3 {
            self.toasts.remove(0);
        }
        self.toasts.push((self.next_toast, message));
        self.next_toast += 1;
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pages(message) => {
                let outcome = self.pages.update(message, &mut self.preferences);
                self.handle_outcome(outcome, Message::Pages, |gallery, event| {
                    match event {
                        pages::Event::Toast(message) => gallery.toast(message),
                        pages::Event::OpenDemoDialog => gallery.show(Dialog::Demo),
                    }
                    Task::none()
                })
            }
            Message::ToggleNavigation => {
                self.navigation_open = !self.navigation_open;
                Task::none()
            }
            Message::ShowDialog(dialog) => {
                self.show(dialog);
                Task::none()
            }
            Message::CloseDialog => {
                self.dialog_open = false;
                if self.dialog == Dialog::Errors {
                    self.errors.clear();
                }
                Task::none()
            }
            Message::CloseToast(id) => {
                self.toasts.retain(|(toast, _)| *toast != id);
                Task::none()
            }
            // The root changes shared state too: pages see it on their next view.
            Message::SetSpring(preset) => {
                self.preferences.spring = preset;
                Task::none()
            }
            Message::DialogInput(value) => {
                self.dialog_input = value;
                Task::none()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        self.pages.subscription(()).map(Message::Pages)
    }

    fn view(&self) -> impl Widget<Message> + '_ {
        let active = self.pages.active();
        let navigation = if self.navigation_open {
            pages::Page::ALL
                .map(|page| shell::NavigationItem {
                    label: page.label().to_owned(),
                    selected: active == page,
                    on_press: Message::Pages(pages::Message::Select(page)),
                })
                .into()
        } else {
            Vec::new()
        };

        // The dialog keeps its content mounted until the exit animation ends,
        // so it is built from a closure rather than an `Option`.
        let dialog = widget::dialog(self.dialog_open, || {
            let (title, body) = match self.dialog {
                Dialog::Settings => (
                    "Settings",
                    widget::settings::item(
                        "Spring",
                        Preset::picker(self.preferences.spring, Message::SetSpring),
                    )
                    .boxed(),
                ),
                Dialog::Demo => (
                    "Animated dialog",
                    widget::column![
                        widget::text(
                            "The dialog stays mounted until its exit finishes. \
                             Its text field animates its focus like any other."
                        ),
                        widget::text_input("Type here", &self.dialog_input)
                            .on_input(Message::DialogInput)
                            .apply(widget::AnimatedTextInput::from),
                    ]
                    .spacing(theme::spacing().space_s)
                    .boxed(),
                ),
                Dialog::Errors => (
                    "Errors",
                    widget::column(self.errors.iter().map(|error| widget::text(error).boxed()))
                        .spacing(theme::spacing().space_xs)
                        .boxed(),
                ),
            };
            components::dialog(
                title,
                body,
                widget::button("Close").on_press(Message::CloseDialog),
            )
        });

        let page = self.pages.view(&self.preferences).map(Message::Pages);

        shell::Shell::new(page)
            .navigation(navigation)
            .header_controls(
                Message::ToggleNavigation,
                Message::ShowDialog(Dialog::Settings),
            )
            .toasts(
                self.toasts
                    .iter()
                    .map(|(id, message)| (message.clone(), Message::CloseToast(*id)))
                    .collect(),
            )
            .dialog(dialog)
            .build()
    }
}
