// SPDX-License-Identifier: MPL-2.0

pub mod detection;
pub mod post_production;
pub mod prepare;
pub mod text_converter;

use std::sync::Arc;

use iced::alignment::Vertical;
use iced::{Length, Subscription, Task};
use vse_core::config::{Config, ExtractionTarget};
use vse_core::fl;
use vse_ui::Widget;
use vse_ui::{Composition, theme, widget};

use crate::app::Outcome;
use text_converter::ConversionHandle;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Page {
    Prepare,
    Subtitle,
    Chapters,
    PostProduction,
}

impl Page {
    pub const ALL: [Self; 4] = [
        Self::Prepare,
        Self::Subtitle,
        Self::Chapters,
        Self::PostProduction,
    ];

    pub fn label(self) -> String {
        match self {
            Self::Prepare => fl!("page-prepare"),
            Self::Subtitle => fl!("page-subtitle"),
            Self::Chapters => fl!("page-chapters"),
            Self::PostProduction => fl!("page-post"),
        }
    }

    /// `prepare_target` is the configured target, which Prepare's hint describes.
    pub fn details(self, prepare_target: ExtractionTarget) -> String {
        match (self, prepare_target) {
            (Self::Prepare, ExtractionTarget::Subtitles) => fl!("page-prepare-details"),
            (Self::Prepare, ExtractionTarget::Chapters) => fl!("page-prepare-details-chapters"),
            (Self::Subtitle, _) => fl!("page-subtitle-details"),
            (Self::Chapters, _) => fl!("page-chapters-details"),
            (Self::PostProduction, _) => fl!("page-post-details"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Select(Page),
    Prepare(prepare::Message),
    Subtitle(detection::Message),
    Chapters(detection::Message),
    PostProduction(post_production::Message),
}

pub enum Event {
    CopySelectionDimensions(String),
    Toast(String),
    OpenPrepareSettings,
}

/// Owns all application pages, the active selection, and cross-page coordination.
pub struct Pages {
    active: Page,
    prepare: prepare::Model,
    subtitle: detection::Subtitles,
    chapters: detection::Chapters,
    post_production: post_production::Model,
}

impl Pages {
    pub fn new(config: &Config) -> Self {
        let converter = ConversionHandle::spawn();
        Self {
            active: Page::Prepare,
            prepare: prepare::Model::new(config),
            subtitle: detection::Subtitles::new(converter.clone()),
            chapters: detection::Chapters::new(converter),
            post_production: post_production::Model::default(),
        }
    }

    pub const fn active(&self) -> Page {
        self.active
    }

    pub fn prepare_settings_view<'a>(&'a self, config: &'a Config) -> impl Widget<Message> + 'a {
        self.prepare.settings_view(config).map(Message::Prepare)
    }

    fn handle_detection_event(&mut self, event: detection::Event, config: &mut Config) {
        match event {
            detection::Event::GoToPostProduction => {
                self.active = Page::PostProduction;
            }
            detection::Event::GoToPrepare(target) => {
                self.active = Page::Prepare;
                self.prepare.extraction_targets.activate_value(&target);
                config.extraction_target = target;
            }
        }
    }
}

impl Composition for Pages {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = &'a Config;
    type UpdateContext<'a> = &'a mut Config;
    type SubscriptionContext<'a> = &'a Arc<cosmic_config::Config>;

    fn view<'a>(&'a self, config: Self::ViewContext<'a>) -> impl Widget<Self::Message> + 'a {
        let active = self.active;
        let content = match active {
            Page::Prepare => self.prepare.view(config).map(Message::Prepare).boxed(),
            Page::Subtitle => self
                .subtitle
                .view(self.prepare.video_duration())
                .map(Message::Subtitle)
                .boxed(),
            Page::Chapters => self
                .chapters
                .view(self.prepare.video_duration())
                .map(Message::Chapters)
                .boxed(),
            Page::PostProduction => self
                .post_production
                .view(post_production::Sources {
                    subtitles: &self.subtitle,
                    chapters: &self.chapters,
                    video_path: self.prepare.video_path(),
                    video_duration: self.prepare.video_duration(),
                })
                .map(Message::PostProduction)
                .boxed(),
        };

        let header = widget::column![
            widget::text(active.label())
                .size(36)
                .font(vse_ui::font::HEADING),
            widget::text(active.details(config.extraction_target)).size(14),
        ]
        .spacing(theme::spacing().space_s);

        let header = widget::row![
            header,
            widget::space().width(Length::Fill),
            (active == Page::Prepare)
                .then(|| self.prepare.title_actions(config).map(Message::Prepare)),
        ]
        .align_y(Vertical::Center);

        widget::column![header, widget::keep_alive(active, content)]
            .spacing(theme::spacing().space_m)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        match message {
            Message::Select(page) => {
                self.active = page;
                Outcome::None
            }
            Message::Prepare(message) => {
                match self
                    .prepare
                    .update(message, config)
                    .map_message(Message::Prepare)?
                {
                    prepare::Event::StartSubtitleSearch(path, selection) => {
                        match config.extraction_target {
                            ExtractionTarget::Subtitles => {
                                self.subtitle.start_search(path, selection, config);
                                self.active = Page::Subtitle;
                            }
                            ExtractionTarget::Chapters => {
                                self.chapters.start_search(path, selection, config);
                                self.active = Page::Chapters;
                            }
                        }
                        Outcome::None
                    }
                    prepare::Event::CopySelectionDimensions(value) => {
                        Outcome::Event(Event::CopySelectionDimensions(value))
                    }
                    prepare::Event::OpenSettings => Outcome::Event(Event::OpenPrepareSettings),
                }
            }
            Message::Subtitle(message) => {
                let event = self
                    .subtitle
                    .update(message, config)
                    .map_message(Message::Subtitle)?;
                self.handle_detection_event(event, config);
                Outcome::None
            }
            Message::Chapters(message) => {
                let event = self
                    .chapters
                    .update(message, config)
                    .map_message(Message::Chapters)?;
                self.handle_detection_event(event, config);
                Outcome::None
            }
            Message::PostProduction(message) => {
                let sources = post_production::Sources {
                    subtitles: &self.subtitle,
                    chapters: &self.chapters,
                    video_path: self.prepare.video_path(),
                    video_duration: self.prepare.video_duration(),
                };
                match self
                    .post_production
                    .update(message, sources)
                    .map_message(Message::PostProduction)?
                {
                    post_production::Event::Toast(message) => Outcome::Event(Event::Toast(message)),
                    post_production::Event::ConversionConfigChanged(conversion) => {
                        let subtitles = self
                            .subtitle
                            .set_conversion_config(conversion)
                            .map(Message::Subtitle);
                        let chapters = self
                            .chapters
                            .set_conversion_config(conversion)
                            .map(Message::Chapters);
                        Outcome::Run(Task::batch([subtitles, chapters]))
                    }
                }
            }
        }
    }

    fn subscription(
        &self,
        config_handler: Self::SubscriptionContext<'_>,
    ) -> Subscription<Self::Message> {
        let mut subscriptions = vec![
            self.prepare
                .settings_subscription(config_handler)
                .map(Message::Prepare),
            // Searches keep running in the background whichever page is showing.
            self.subtitle
                .subscription(self.active == Page::Subtitle)
                .map(Message::Subtitle),
            self.chapters
                .subscription(self.active == Page::Chapters)
                .map(Message::Chapters),
        ];
        match self.active {
            Page::Prepare => {
                subscriptions.push(self.prepare.subscription(()).map(Message::Prepare));
            }
            Page::PostProduction => subscriptions.push(
                self.post_production
                    .subscription(())
                    .map(Message::PostProduction),
            ),
            Page::Subtitle | Page::Chapters => {}
        }
        Subscription::batch(subscriptions)
    }
}
