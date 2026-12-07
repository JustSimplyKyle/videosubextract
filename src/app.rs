// SPDX-License-Identifier: MPL-2.0

pub mod pages;
pub mod selection_canvas;
pub mod settings;
pub mod toast;
pub mod video_player_widget;

use pages::{Page, Pages};

use async_channel::{Receiver, Sender};
use cosmic_config::{self, CosmicConfigEntry};
use futures::SinkExt;
pub(crate) use iced::{Alignment, Length, Subscription, Task};
use std::sync::LazyLock;
use std::{sync::Arc, time::Duration};
use videosubextract::config::Config;
use videosubextract::{fl, i18n};
pub(crate) use vse_ui::Widget;
pub(crate) use vse_ui::widget;
pub(crate) use vse_ui::widget::icon;
use vse_ui::{Apply, Composition, icon_button, shell, theme};

pub use vse_ui::Outcome;

const APP_ID: &str = "dev.justsimplykyle.videosubextract";

pub fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

pub static WARNING_CHANNEL: LazyLock<(Sender<String>, Receiver<String>)> =
    LazyLock::new(|| async_channel::bounded(2));

pub struct AppModel {
    pages: Pages,
    navigation_open: bool,
    dialog_page: DialogPage,
    dialog_open: bool,
    toasts: toast::Toasts,
    config_handler: Arc<cosmic_config::Config>,
    config: Config,
    settings: settings::Model,
    errors: Vec<Arc<eyre::Report>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Pages(pages::Message),
    ShowDialog(DialogPage),
    CloseDialog,
    ToggleNavigation,
    PushToast(String),
    CloseToast(toast::ToastId),
    Settings(settings::Message),
    ErrorReported(Arc<eyre::Report>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogPage {
    Settings,
    PrepareSettings,
    Error,
}

impl AppModel {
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
            Outcome::Error(error) => Task::done(Message::ErrorReported(Arc::new(error))),
        }
    }

    fn error_view(&self) -> impl Widget<Message> + '_ {
        use std::fmt::Write;

        let errors = self
            .errors
            .iter()
            .flat_map(|report| report.chain())
            .enumerate()
            .fold(String::new(), |mut output, (index, error)| {
                let _ = writeln!(output, "{}: {}", index + 1, error);
                output
            });

        widget::scrollable(
            widget::container(widget::text(errors))
                .width(Length::Fill)
                .padding(vse_ui::theme::spacing().space_l)
                .style(vse_ui::theme::container::card),
        )
        .height(Length::Fill)
        .apply(widget::AnimatedScrollable::from)
    }

    pub fn boot() -> (Self, Task<Message>) {
        let config_handler = cosmic_config::Config::new(APP_ID, Config::VERSION)
            .expect("failed to load configuration");
        let config = Config::get_entry(&config_handler).unwrap_or_else(|(_, config)| config);
        i18n::select(config.language.code()).ok();
        let pages = Pages::new(&config);
        (
            Self {
                pages,
                navigation_open: true,
                dialog_page: DialogPage::Settings,
                dialog_open: false,
                toasts: toast::Toasts::default(),
                config_handler: Arc::new(config_handler),
                config,
                settings: settings::Model::default(),
                errors: Vec::new(),
            },
            settings::Model::load_system_mode().map(Message::Settings),
        )
    }

    pub fn title(&self) -> String {
        format!("{} — {}", fl!("app-title"), self.pages.active().label())
    }

    pub fn theme(&self) -> vse_ui::Theme {
        self.settings.theme(&self.config)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            self.pages
                .subscription(&self.config_handler)
                .map(Message::Pages),
            Self::monitor_warning_channel(),
            self.settings.subscription(()).map(Message::Settings),
        ])
    }

    fn monitor_warning_channel() -> Subscription<Message> {
        let stream = || {
            iced::stream::channel(
                2,
                async move |mut output: futures::channel::mpsc::Sender<Message>| {
                    while let Ok(x) = WARNING_CHANNEL.1.recv().await {
                        output.send(Message::PushToast(x)).await.ok();
                    }
                },
            )
        };
        Subscription::run(stream)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pages(message) => {
                let outcome = self.pages.update(message, &mut self.config);
                self.handle_outcome(outcome, Message::Pages, |app, event| match event {
                    pages::Event::CopySelectionDimensions(value) => {
                        let copy = iced::clipboard::write(value.clone());
                        let update =
                            app.update(Message::PushToast(format!("{value} copied to clipboard")));
                        Task::batch([copy.discard(), update])
                    }
                    pages::Event::Toast(message) => app.toasts.push(message, Message::CloseToast),
                    pages::Event::OpenPrepareSettings => {
                        app.dialog_page = DialogPage::PrepareSettings;
                        app.dialog_open = true;
                        Task::none()
                    }
                })
            }
            Message::ToggleNavigation => {
                self.navigation_open = !self.navigation_open;
                Task::none()
            }
            Message::ShowDialog(page) => {
                self.dialog_page = page;
                self.dialog_open = true;
                Task::none()
            }
            Message::CloseDialog => {
                self.dialog_open = false;
                Task::none()
            }
            Message::CloseToast(id) => {
                self.toasts.close(id);
                Task::none()
            }
            Message::Settings(message) => {
                let outcome = self.settings.update(
                    message,
                    settings::UpdateContext {
                        config: &mut self.config,
                        handler: &self.config_handler,
                    },
                );
                // Settings never ask anything of the root beyond `Run` and `Error`.
                self.handle_outcome(outcome, Message::Settings, |_, never| match never {})
            }
            Message::ErrorReported(error) => {
                self.errors.push(error);
                self.dialog_page = DialogPage::Error;
                self.dialog_open = true;
                Task::none()
            }
            Message::PushToast(msg) => self.toasts.push(msg, Message::CloseToast),
        }
    }

    pub fn view(&self) -> impl Widget<Message> + '_ {
        let active = self.pages.active();
        let navigation = if self.navigation_open {
            Page::ALL
                .map(|page| shell::NavigationItem {
                    label: page.label(),
                    selected: active == page,
                    on_press: Message::Pages(pages::Message::Select(page)),
                })
                .into()
        } else {
            Vec::new()
        };
        let dialog = widget::dialog(self.dialog_open, || {
            let (title, content) = match self.dialog_page {
                DialogPage::Settings => (
                    fl!("settings"),
                    self.settings
                        .view(&self.config)
                        .map(Message::Settings)
                        .boxed(),
                ),
                DialogPage::PrepareSettings => (
                    fl!("settings"),
                    self.pages
                        .prepare_settings_view(&self.config)
                        .map(Message::Pages)
                        .boxed(),
                ),
                DialogPage::Error => (fl!("errors"), self.error_view().boxed()),
            };

            vse_ui::components::dialog(
                title,
                content,
                icon_button!("window-close-symbolic")
                    .padding(theme::spacing().space_xxs)
                    .style(vse_ui::theme::button::icon)
                    .on_press(Message::CloseDialog),
            )
        });

        let page = self.pages.view(&self.config).map(Message::Pages);

        shell::Shell::new(page)
            .navigation(navigation)
            .header_controls(
                Message::ToggleNavigation,
                Message::ShowDialog(DialogPage::Settings),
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
