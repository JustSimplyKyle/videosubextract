use crate::app::{Outcome, WARNING_CHANNEL, format_duration};
use cosmic::Apply;
use eyre::Context;
use futures::StreamExt;
use iced::advanced::graphics::core::length::Constraint;
use iced::alignment::Horizontal;
use iced::{Alignment, Length, Subscription, Task};
use image::RgbaImage;
use rfd::AsyncFileDialog;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use videosubextract::fl;
use videosubextract::video_player::{self, DecoderInfo, VideoDecoder};
use vse_ui::Widget;
use vse_ui::{self as cosmic, Composition, icon_button, widget};

/// A missing player means no video has been loaded.
#[derive(Default)]
pub struct Model(pub Option<Player>);

impl std::ops::Deref for Model {
    type Target = Option<Player>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Model {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Constructed only after opening the video and starting its decoder thread succeed.
pub struct Player {
    video_path: PathBuf,
    info: DecoderInfo,

    decoder_handle: DecoderHandle,
    paused: bool,

    video_allocation: Option<(widget::image::Allocation, iced::Size)>,
    current_time: Duration,
    // Keep the requested position visible while pre-seek frames drain.
    pending_seek: Option<Duration>,
    seek_task: Option<iced::task::Handle>,
    is_allocating_frame: bool,
}

#[derive(derive_more::Debug, Clone)]
pub enum Message {
    Loading(LoadingMessage),
    Playback(PlayerMessage),
}

#[derive(Debug, Clone)]
pub enum LoadingMessage {
    PickVideo,
    VideoFilePicked(Option<PathBuf>),
    LoadVideo(PathBuf),
}

#[derive(derive_more::Debug, Clone)]
pub enum PlayerMessage {
    #[debug("{}x{}@{}", image.width(), image.height(), format_duration(*timestamp))]
    VideoFrame {
        image: RgbaImage,
        timestamp: Duration,
    },
    VideoFrameAllocated(Result<(widget::image::Allocation, iced::Size), String>),
    SeekForward(Duration),
    SeekBackward(Duration),
    SeekAbsolute(Duration),
    SeekError(String),
    VideoError(String),
    PauseToggle,
}

impl Player {
    pub fn load(path: PathBuf) -> eyre::Result<Self> {
        let input =
            ffmpeg_the_third::format::input(&path).wrap_err("opening the video with ffmpeg")?;
        let decoder = VideoDecoder::new(
            input,
            None,
            videosubextract::config::ProcessingResolution::None,
            None,
        )?;
        let info = decoder.info();
        let decoder = DecoderHandle::spawn(decoder)?;
        Ok(Self {
            video_path: path,
            info,
            paused: false,
            decoder_handle: decoder,
            video_allocation: None,
            current_time: Duration::ZERO,
            pending_seek: None,
            seek_task: None,
            is_allocating_frame: false,
        })
    }
}

impl Player {
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    fn update(&mut self, message: PlayerMessage) -> Outcome<PlayerMessage> {
        match message {
            PlayerMessage::VideoFrame {
                image: frame,
                timestamp,
            } => {
                if self.is_allocating_frame {
                    println!("can't keep up!");
                    WARNING_CHANNEL.0.try_send("can't keep up".to_string()).ok();
                }

                if self
                    .pending_seek
                    .is_none_or(|target| seek_has_settled(target, timestamp))
                {
                    self.current_time = timestamp;
                    self.pending_seek = None;
                }
                self.is_allocating_frame = true;
                let size = iced::Size::new(frame.width() as f32, frame.height() as f32);
                let handle = widget::image::Handle::from_rgba(
                    frame.width(),
                    frame.height(),
                    frame.into_raw(),
                );
                widget::image::allocate(handle)
                    .map(move |result| {
                        PlayerMessage::VideoFrameAllocated(
                            result.map_err(|error| error.to_string()).map(|x| (x, size)),
                        )
                    })
                    .apply(Outcome::Run)
            }
            PlayerMessage::VideoFrameAllocated(allocation) => {
                self.is_allocating_frame = false;
                match allocation {
                    Ok(allocation) => {
                        self.video_allocation = Some(allocation);
                        Outcome::None
                    }
                    Err(error) => Outcome::Error(eyre::eyre!(
                        "failed to allocate video frame on GPU: {error}"
                    )),
                }
            }
            PlayerMessage::SeekForward(duration) => {
                let target = self
                    .current_time()
                    .saturating_add(duration)
                    .min(self.video_duration());
                self.seek(target)
            }
            PlayerMessage::SeekBackward(duration) => {
                self.seek(self.current_time().saturating_sub(duration))
            }
            PlayerMessage::SeekAbsolute(duration) => self.seek(duration.min(self.video_duration())),
            PlayerMessage::SeekError(error) => {
                self.pending_seek = None;
                Outcome::Error(eyre::eyre!("{error}"))
            }
            PlayerMessage::VideoError(error) => {
                Outcome::Error(eyre::eyre!("video playback failed: {error}"))
            }
            PlayerMessage::PauseToggle => {
                self.paused = !self.paused;
                Outcome::None
            }
        }
    }

    pub fn seek(&mut self, target: Duration) -> Outcome<PlayerMessage> {
        self.pending_seek = Some(target);
        let handle = self.decoder_handle.clone();
        let decode_preview = self.paused;
        let (task, abort_handle) =
            Task::future(async move { handle.seek(target, decode_preview).await })
                .then(|message| message.map_or_else(Task::none, Task::done))
                .abortable();
        if let Some(previous) = self.seek_task.replace(abort_handle) {
            // if the previous seeked task hasn't finished, drop it so that it proiorizies the current one
            previous.abort();
        }
        Outcome::Run(task)
    }

    pub const fn video_duration(&self) -> Duration {
        self.info.video_time
    }

    fn subscription(&self) -> Subscription<PlayerMessage> {
        if self.paused {
            return Subscription::none();
        }
        iced::Subscription::run_with(self.decoder_handle.clone(), DecoderHandle::frame_stream)
    }

    fn view(&self) -> impl Widget<PlayerMessage> + '_ {
        let image = self.image(0.);
        let backward = icon_button!("media-seek-backward-symbolic")
            .on_press(PlayerMessage::SeekBackward(Duration::from_secs(5)))
            .style(cosmic::theme::button::nav_toggle);
        let forward = icon_button!("media-seek-forward-symbolic")
            .on_press(PlayerMessage::SeekForward(Duration::from_secs(5)))
            .style(cosmic::theme::button::nav_toggle);
        let slider = self.slider();
        let current_time = widget::text(format_duration(self.current_time()))
            .width(Length::Fill)
            .align_x(Horizontal::Right);

        widget::column![
            image,
            slider,
            widget::row![backward, forward, current_time]
                .spacing(cosmic::theme::spacing().space_s)
                .align_y(Alignment::Center),
        ]
        .spacing(cosmic::theme::spacing().space_s)
    }

    pub fn slider(&self) -> impl Widget<PlayerMessage> + '_ {
        widget::slider(
            0.0..=self.video_duration().as_secs_f64(),
            self.current_time().as_secs_f64(),
            |seconds| PlayerMessage::SeekAbsolute(Duration::from_secs_f64(seconds)),
        )
        .apply(widget::AnimatedSlider::from)
    }

    pub const fn path(&self) -> &PathBuf {
        &self.video_path
    }

    pub const fn allocation(&self) -> Option<&(widget::image::Allocation, iced::Size)> {
        self.video_allocation.as_ref()
    }

    pub fn current_time(&self) -> Duration {
        self.pending_seek.unwrap_or(self.current_time)
    }

    pub fn frame_handle(&self) -> Option<widget::image::Handle> {
        self.video_allocation
            .as_ref()
            .map(|x| x.0.handle())
            .cloned()
    }

    pub fn image(&self, radius: f32) -> impl Widget<PlayerMessage> + '_ {
        // Void until the first frame is allocated.
        let image = self.frame_handle().map(widget::image).map(|x| {
            x.content_fit(iced::ContentFit::Contain)
                .expand(true)
                .width(Length::Shrink)
                .height(Length::Shrink)
                .border_radius(radius)
        });

        // Reserve the controls' intrinsic height first, then fit the frame into
        // the remaining space. Expand + Shrink keeps both image bounds tight
        // to its aspect ratio. Fluid(Max) releases unused height so the controls
        // sit directly below the image instead of at the bottom of the page.
        widget::container(image)
            .center_x(Length::Fill)
            .height(Length::Fluid(Constraint::Max))
    }
}

const SEEK_SETTLE_TOLERANCE: Duration = Duration::from_millis(250);

fn seek_has_settled(target: Duration, timestamp: Duration) -> bool {
    target.abs_diff(timestamp) <= SEEK_SETTLE_TOLERANCE
}

static NEXT_PLAYER_ID: AtomicU64 = AtomicU64::new(1);

enum DecoderRequest {
    NextFrame(async_channel::Sender<Option<PlayerMessage>>),
    Seek {
        target: Duration,
        decode_preview: bool,
        reply: async_channel::Sender<Option<PlayerMessage>>,
    },
}

/// Owns a `VideoDecoder` on a dedicated blocking thread and serializes
/// async frame-decoding and seek requests against it.
#[derive(Clone)]
struct DecoderHandle {
    id: u64,
    requests: async_channel::Sender<DecoderRequest>,
    frame_duration: Duration,
}

impl std::hash::Hash for DecoderHandle {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl DecoderHandle {
    pub fn spawn(mut decoder: VideoDecoder) -> eyre::Result<Self> {
        let frame_duration = Duration::from_secs_f64(1.0 / decoder.info().frame_rate.max(1.0));
        let (requests_tx, requests_rx) = async_channel::bounded::<DecoderRequest>(4);
        let id = NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed);

        std::thread::Builder::new()
            .name(format!("video-player-{id}"))
            .spawn(move || {
                while let Ok(request) = requests_rx.recv_blocking() {
                    match request {
                        DecoderRequest::NextFrame(reply) => {
                            if reply.is_closed() {
                                continue;
                            }
                            let _ = reply.send_blocking(decode_next_frame(&mut decoder));
                        }
                        DecoderRequest::Seek {
                            target,
                            decode_preview,
                            reply,
                        } => {
                            if reply.is_closed() {
                                continue;
                            }
                            let message = match decoder.seek_absolute(target) {
                                Ok(()) if decode_preview => decode_next_frame(&mut decoder),
                                Ok(()) => None,
                                Err(error) => Some(PlayerMessage::SeekError(format!(
                                    "seeking to {:.2}s: {error}",
                                    target.as_secs_f64()
                                ))),
                            };
                            let _ = reply.send_blocking(message);
                        }
                    }
                }
            })
            .wrap_err("spawning video player thread")?;

        Ok(Self {
            id,
            requests: requests_tx,
            frame_duration,
        })
    }

    // dropping this future simply closes the channel, doesn't cancel the seeking itself
    pub async fn seek(&self, target: Duration, decode_preview: bool) -> Option<PlayerMessage> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        let worker_stopped = || {
            Some(PlayerMessage::SeekError(format!(
                "seeking to {:.2}s: video decoder thread stopped",
                target.as_secs_f64()
            )))
        };
        if self
            .requests
            .send(DecoderRequest::Seek {
                target,
                decode_preview,
                reply: reply_tx,
            })
            .await
            .is_err()
        {
            return worker_stopped();
        }
        reply_rx.recv().await.unwrap_or_else(|_| worker_stopped())
    }

    pub fn frame_stream(&self) -> impl futures::Stream<Item = PlayerMessage> + Send + use<> {
        let worker = self.clone();
        frame_ticks(self.frame_duration).filter_map(move |()| {
            let worker = worker.clone();
            async move { worker.next_frame().await }
        })
    }

    async fn next_frame(&self) -> Option<PlayerMessage> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        self.requests
            .send(DecoderRequest::NextFrame(reply_tx))
            .await
            .ok()?;
        reply_rx.recv().await.ok()?
    }
}

fn frame_ticks(frame_duration: Duration) -> impl futures::Stream<Item = ()> {
    futures::stream::unfold(None, move |next_tick: Option<Instant>| async move {
        if let Some(deadline) = next_tick {
            smol::Timer::at(deadline).await;
        }
        Some(((), Some(Instant::now() + frame_duration)))
    })
}

fn decode_next_frame(decoder: &mut VideoDecoder) -> Option<PlayerMessage> {
    let frame = decoder.next()?.and_then(|frame| {
        let image = video_player::mat_to_rgba(&frame.mat)?;
        Ok(PlayerMessage::VideoFrame {
            image,
            timestamp: frame.timestamp,
        })
    });
    frame
        .unwrap_or_else(|error| PlayerMessage::VideoError(error.to_string()))
        .apply(Some)
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message>;
    type ViewContext<'a> = ();
    type UpdateContext<'a> = ();
    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, (): Self::ViewContext<'a>) -> impl Widget<Self::Message> + 'a {
        let load = widget::button(widget::text(if self.is_some() {
            fl!("change-video")
        } else {
            fl!("load-video")
        }))
        .on_press(Message::Loading(LoadingMessage::PickVideo));
        match &self.0 {
            Some(player) => widget::column![player.view().map(Message::Playback), load]
                .spacing(cosmic::theme::spacing().space_s)
                .boxed(),
            None => load.style(cosmic::theme::button::suggested).boxed(),
        }
    }

    fn update(&mut self, message: Self::Message, (): Self::UpdateContext<'_>) -> Self::Event {
        match message {
            Message::Loading(LoadingMessage::PickVideo) => Task::perform(
                async move {
                    let dialog = AsyncFileDialog::new().add_filter(
                        fl!("video"),
                        &["mkv", "mp4", "avi", "mov", "webm", "flv", "wmv"],
                    );
                    dialog
                        .pick_file()
                        .await
                        .map(|file| file.path().to_path_buf())
                },
                |path| Message::Loading(LoadingMessage::VideoFilePicked(path)),
            )
            .apply(Outcome::Run),
            Message::Loading(
                LoadingMessage::VideoFilePicked(Some(path)) | LoadingMessage::LoadVideo(path),
            ) => {
                // Build the replacement first so a failed load preserves the current video.
                self.0 = Some(Player::load(path)?);
                Outcome::None
            }
            Message::Loading(LoadingMessage::VideoFilePicked(None)) => Outcome::None,
            Message::Playback(message) => {
                let Some(player) = self.as_mut() else {
                    return Outcome::None;
                };
                if let PlayerMessage::VideoError(error) = message {
                    self.0 = None;
                    return Outcome::Error(eyre::eyre!("video playback failed: {error}"));
                }
                player.update(message).map(Message::Playback)
            }
        }
    }

    fn subscription(&self, (): Self::SubscriptionContext<'_>) -> Subscription<Self::Message> {
        self.as_ref().map_or_else(Subscription::none, |player| {
            player.subscription().map(Message::Playback)
        })
    }
}
