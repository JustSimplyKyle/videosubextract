// SPDX-License-Identifier: MPL-2.0

//! The application settings shown in the settings dialog: appearance and
//! language.
//!
//! Settings are stored in the configuration, which the root owns and lends
//! to `update`, together with the handler that writes it. A failed write is
//! reported to the root as an error.

use crate::app::{Length, Outcome, Subscription, Widget};
use eyre::WrapErr;
use iced::theme::Mode;
use videosubextract::config::{Appearance, Config, Language};
use videosubextract::{fl, i18n};
use vse_ui::widget::{self, AnimatedDropdown};
use vse_ui::{Apply, Composition};

pub struct Model {
    /// The system's light or dark preference, followed when the appearance
    /// setting is [`Appearance::System`].
    system_mode: Mode,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            system_mode: Mode::Dark,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    SetLanguage(Language),
    SetAppearance(Appearance),
    SystemThemeChanged(Mode),
}

/// What `update` needs: the configuration, and the handler that stores it.
pub struct UpdateContext<'a> {
    pub config: &'a mut Config,
    pub handler: &'a cosmic_config::Config,
}

impl Model {
    /// Asks the system for its light or dark preference once, at startup.
    /// Later changes arrive through the subscription.
    pub fn load_system_mode() -> iced::Task<Message> {
        iced::system::theme().map(Message::SystemThemeChanged)
    }

    /// The theme the configured appearance asks for.
    pub fn theme(&self, config: &Config) -> vse_ui::Theme {
        let mode = match config.appearance {
            Appearance::System => self.system_mode,
            Appearance::Dark => Mode::Dark,
            Appearance::Light => Mode::Light,
        };
        match mode {
            Mode::Light => vse_ui::Theme::light(),
            // A system without a preference gets the dark theme.
            Mode::Dark | Mode::None => vse_ui::Theme::dark(),
        }
    }
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message>;
    type ViewContext<'a> = &'a Config;
    type UpdateContext<'a> = UpdateContext<'a>;
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, config: &'a Config) -> impl Widget<Message> + 'a {
        let selected_appearance = Appearance::ALL
            .iter()
            .position(|value| value == &config.appearance);
        let selected_language = Language::ALL
            .iter()
            .position(|value| value == &config.language);

        widget::scrollable(widget::settings::view_column(vec![
            widget::settings::section()
                .title(fl!("appearance"))
                .add(widget::settings::item(
                    fl!("theme"),
                    widget::dropdown(Appearance::labels(), selected_appearance, |index| {
                        Message::SetAppearance(Appearance::ALL[index])
                    })
                    .apply(AnimatedDropdown::from),
                ))
                .build()
                .boxed(),
            widget::settings::section()
                .title(fl!("internationalization"))
                .add(widget::settings::item(
                    fl!("language"),
                    widget::dropdown(Language::labels(), selected_language, |index| {
                        Message::SetLanguage(Language::ALL[index])
                    })
                    .apply(AnimatedDropdown::from),
                ))
                .build()
                .boxed(),
        ]))
        .height(Length::Fill)
        .apply(widget::AnimatedScrollable::from)
    }

    fn update(&mut self, message: Message, context: UpdateContext<'_>) -> Self::Event {
        let UpdateContext { config, handler } = context;
        match message {
            Message::SetLanguage(language) => {
                // Switch first, so a failed save still changes the language
                // for this session.
                i18n::select(language.code())
                    .map_err(eyre::Report::msg)
                    .wrap_err("failed to switch language")?;
                config
                    .set_language(handler, language)
                    .wrap_err("failed to save the language")?;
            }
            Message::SetAppearance(appearance) => {
                config
                    .set_appearance(handler, appearance)
                    .wrap_err("failed to save the theme")?;
            }
            Message::SystemThemeChanged(mode) => self.system_mode = mode,
        }
        Outcome::None
    }

    fn subscription(&self, (): ()) -> Subscription<Message> {
        iced::system::theme_changes().map(Message::SystemThemeChanged)
    }
}
