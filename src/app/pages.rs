// SPDX-License-Identifier: MPL-2.0

pub mod detection;
pub mod post_production;
pub mod prepare;

use std::sync::Arc;

use iced::alignment::Vertical;
use iced::{Length, Subscription, Widget};
use videosubextract::config::{Config, ExtractionTarget};
use videosubextract::fl;
use vse_ui::{theme, widget};

use crate::app::{Composition, Outcome};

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
    video_frame_rate: f64,
    prepare: prepare::Model,
    subtitle: detection::Subtitles,
    chapters: detection::Chapters,
    post_production: post_production::Model,
}

impl Pages {
    pub fn new(config: &Config) -> Self {
        Self {
            active: Page::Prepare,
            video_frame_rate: 24.0,
            prepare: prepare::Model::new(config),
            subtitle: detection::Subtitles::default(),
            chapters: detection::Chapters::default(),
            post_production: post_production::Model::default(),
        }
    }

    pub const fn active(&self) -> Page {
        self.active
    }

    pub fn prepare_settings_view<'a>(&'a self, config: &'a Config) -> impl Widget<Message> + 'a {
        self.prepare.settings_view(config).map(Message::Prepare)
    }

    fn sync_post_production(
        &mut self,
        target: ExtractionTarget,
        changed: detection::ResultsChanged,
        config: &Config,
    ) {
        let results: &detection::Model = match target {
            ExtractionTarget::Subtitles => &self.subtitle,
            ExtractionTarget::Chapters => &self.chapters,
        };
        self.post_production.sync(
            post_production::SyncSource {
                video_path: self.prepare.video_path(),
                video_duration: self.prepare.video_duration(),
                target,
                chapter_params: results.chapter_params(),
                results: results.results(),
            },
            changed,
            config,
        );
    }

    fn sync_post_production_fully(&mut self, config: &Config) {
        for target in ExtractionTarget::ALL {
            self.sync_post_production(target, detection::ResultsChanged::Full, config);
        }
    }

    fn handle_detection_event(
        &mut self,
        target: ExtractionTarget,
        event: detection::Event,
        config: &mut Config,
    ) {
        match event {
            detection::Event::GoToPostProduction => {
                self.sync_post_production_fully(config);
                self.active = Page::PostProduction;
            }
            detection::Event::GoToPrepare(target) => {
                self.active = Page::Prepare;
                self.prepare.extraction_targets.activate_value(&target);
                config.extraction_target = target;
            }
            detection::Event::SyncWithPostProduction(changed) => {
                self.sync_post_production(target, changed, config);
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
                .view(post_production::ViewArgs {
                    subtitles: &self.subtitle,
                    chapters: &self.chapters,
                    video_path: self.prepare.video_path(),
                })
                .map(Message::PostProduction)
                .boxed(),
        };

        let header = widget::column![
            widget::text(active.label()).size(36),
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
                if page == Page::PostProduction {
                    self.sync_post_production_fully(config);
                }
                self.active = page;
                Outcome::None
            }
            Message::Prepare(message) => {
                match self.prepare.update(message, config).map(Message::Prepare)? {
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
                    .map(Message::Subtitle)?;
                self.handle_detection_event(ExtractionTarget::Subtitles, event, config);
                Outcome::None
            }
            Message::Chapters(message) => {
                let event = self
                    .chapters
                    .update(message, config)
                    .map(Message::Chapters)?;
                self.handle_detection_event(ExtractionTarget::Chapters, event, config);
                Outcome::None
            }
            Message::PostProduction(message) => {
                let post_production::Event::Toast(message) = self
                    .post_production
                    .update(message, config)
                    .map(Message::PostProduction)?;
                Outcome::Event(Event::Toast(message))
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
                .subscription((self.video_frame_rate, self.active == Page::Subtitle))
                .map(Message::Subtitle),
            self.chapters
                .subscription((self.video_frame_rate, self.active == Page::Chapters))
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
