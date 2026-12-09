//! A resizable bottom sheet layered over a background, for compact layouts.
//!
//! Built on Iced's [`Component`], so the widget tree owns the sheet's height,
//! drag state, and flick animation without requiring the caller to store state
//! or wire resize messages.

use std::marker::PhantomData;
use std::rc::Rc;

use iced::advanced::Widget;
use iced::time::{Duration, Instant};
use iced::widget::{
    Action, Component, column, component, container, mouse_area, opaque, responsive, scrollable,
    sensor, space, stack, transition,
};
use iced::{
    Background, Border, Color, Fill, Padding, Pixels, Rectangle, Renderer, Shadow, Shrink, mouse,
    padding, touch, window,
};

use crate::motion::{Motion, SpringConfig};
use crate::theme::{Layer, Theme, WithRadius};
use crate::{Apply, Element, Widget as _};

/// Default height of the grab strip at the top of the sheet; the whole strip is draggable.
const HANDLE_HEIGHT: f32 = 20.0;
/// Default smallest sheet height in pixels: the handle plus room for a title row.
const MINIMUM_HEIGHT: f32 = 120.0;
/// Pixel slack above `minimum_height` before the backdrop activates, so a drag
/// that lands on it doesn't flicker the backdrop.
const HEIGHT_EPSILON: f32 = 1.0;
/// Default maximum opacity of the dimmed backdrop when the sheet is fully expanded.
const BACKDROP_ALPHA: f32 = 0.55;
/// Release speed (px/s) needed to auto-drag the sheet to its expanded or
/// collapsed height.
const FLICK_VELOCITY: f32 = 500.0;
/// Ignore drag velocity if the pointer paused longer than this before release.
const VELOCITY_STALE: Duration = Duration::from_millis(100);
/// Weight of the latest velocity sample in the exponential moving average.
const VELOCITY_SMOOTHING: f32 = 0.6;

/// The appearance of a [`BottomSheet`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Color of the decorative grab pill centered in the handle strip.
    pub handle_color: Color,
    /// Background of the sheet surface.
    pub background: Option<Background>,
    /// Text color inherited by sheet content.
    pub text_color: Option<Color>,
    /// Border (including top corner radii) of the sheet surface.
    pub border: Border,
    /// Drop shadow of the sheet surface.
    pub shadow: Shadow,
    /// Color of the dimmed backdrop behind the expanded sheet; its alpha is
    /// scaled by the expansion progress (`0.0..=1.0`).
    pub backdrop: Color,
}

/// The default COSMIC style of a [`BottomSheet`].
pub fn default(theme: &Theme) -> Style {
    let radius = theme.cosmic().corner_radii.radius_m[0];
    // libcosmic's context drawer surface: the primary container,
    // one layer above the background-layer cards beneath.
    let surface = crate::theme::container::navigation(theme).with_radius(iced::border::top(radius));
    Style {
        handle_color: crate::theme::color(theme.cosmic().primary(false).on).scale_alpha(0.35),
        background: surface.background,
        text_color: surface.text_color,
        border: surface.border,
        shadow: surface.shadow,
        backdrop: Color::BLACK.scale_alpha(BACKDROP_ALPHA),
    }
}

/// Lays `foreground` out as a draggable bottom sheet over `background`.
///
/// `background` receives the bottom inset [`Padding`] occupied by the collapsed
/// sheet (`minimum_height`), so scrollable content can pad its end without
/// clipping behind the sheet.
pub fn bottom_sheet<'a, Message, F, B>(
    foreground: impl Fn() -> F + 'a,
    background: impl Fn(Padding) -> B + 'a,
) -> BottomSheet<'a, Message, impl Fn() -> F + 'a, impl Fn(Padding) -> B + 'a>
where
    Message: 'static,
    F: Widget<Message, Theme, Renderer> + 'a,
    B: Widget<Message, Theme, Renderer> + 'a,
{
    BottomSheet {
        foreground: Rc::new(foreground),
        background,
        minimum_height: MINIMUM_HEIGHT,
        handle_height: HANDLE_HEIGHT,
        style: Rc::new(default),
        _message: PhantomData,
    }
}

pub struct BottomSheet<'a, Message, F, B> {
    foreground: Rc<F>,
    background: B,
    /// Pixels.
    minimum_height: f32,
    /// Pixels.
    handle_height: f32,
    style: Rc<dyn Fn(&Theme) -> Style + 'a>,
    _message: PhantomData<&'a Message>,
}

impl<'a, Message, F, B> BottomSheet<'a, Message, F, B> {
    /// Height in pixels the sheet starts at and can't be dragged below. At this
    /// height the backdrop is off and the background stays interactive; dragging
    /// above it fades in the dimmed backdrop and shields the background.
    ///
    /// Enforced while dragging; after a window resize the sheet keeps its
    /// pixel height until the next drag.
    #[must_use]
    pub fn minimum_height(mut self, height: impl Into<Pixels>) -> Self {
        self.minimum_height = height.into().0;
        self
    }

    /// Height in pixels of the draggable grab strip at the top of the sheet.
    #[must_use]
    pub fn handle_height(mut self, height: impl Into<Pixels>) -> Self {
        self.handle_height = height.into().0.max(0.0);
        self
    }

    /// Sets the style of the [`BottomSheet`].
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> Style + 'a) -> Self {
        self.style = Rc::new(style);
        self
    }

    /// Maximum height the sheet expands to: its measured foreground height plus
    /// the handle, clamped to `minimum_height..=area_height`.
    fn expanded_height(&self, state: &State, area_height: f32) -> f32 {
        let max_height = area_height.max(0.0);
        let min_height = self.minimum_height.clamp(0.0, max_height);
        state.content_height.map_or(max_height, |h| {
            (h + self.handle_height).clamp(min_height, max_height)
        })
    }
}

#[derive(Debug, Default)]
pub struct State {
    /// Target sheet height in pixels once dragged or flicked.
    sheet_height: Option<f32>,
    /// Natural height of `foreground` reported by its [`sensor`].
    content_height: Option<f32>,
    /// Latest available container height seen during a drag.
    area_height: Option<f32>,
    /// Active drag tracking while the grab strip is held.
    drag: Option<DragState>,
    /// `(generation, release_height)` for the latest flick animation.
    flick: Option<(u64, f32)>,
}

#[derive(Debug, Clone, Copy)]
struct DragSample(f32, Instant);

#[derive(Debug, Default, Clone, Copy)]
struct DragState {
    last_sample: Option<DragSample>,
    /// Smoothed velocity in pixels/second (positive = dragging upward).
    velocity: f32,
}

impl DragState {
    fn calculate_velocity(&mut self, DragSample(height, now): DragSample) {
        if let Some(DragSample(prev_height, prev_at)) = self.last_sample {
            let dt = now.saturating_duration_since(prev_at).as_secs_f32();
            if dt > 0.0 {
                let instant_v = (height - prev_height) / dt;
                self.velocity = if self.velocity == 0.0 {
                    instant_v
                } else {
                    VELOCITY_SMOOTHING * instant_v + (1.0 - VELOCITY_SMOOTHING) * self.velocity
                };
            }
        }
        self.last_sample = Some(DragSample(height, now));
    }
}

#[derive(Debug, Clone, Copy)]
pub enum DragEvent {
    Start,
    Move {
        height: f32,
        max_height: f32,
        at: Instant,
    },
    End,
}

pub enum Event<Message> {
    Child(Message),
    Drag(DragEvent),
    Measured(f32),
}

struct SheetMotion {
    height: Motion,
    backdrop: Motion,
    flick_id: u64,
}

impl SheetMotion {
    fn new(initial: f32) -> Self {
        Self {
            height: Motion::new_with_config(initial, SpringConfig::new().duration(0.3).bounce(0.0))
                .with_epsilon(0.5),
            backdrop: Motion::new_with_config(0.0, SpringConfig::new().duration(0.2).bounce(0.0))
                .with_epsilon(0.01),
            flick_id: 0,
        }
    }
}

impl transition::Program for SheetMotion {
    /// `(target_height, live_drag, flick_id, flick_from, backdrop_open)`
    type Value = (f32, bool, u64, f32, bool);

    fn go(
        &mut self,
        (target, live_drag, flick_id, flick_from, backdrop_open): Self::Value,
        now: Instant,
    ) {
        self.backdrop
            .retarget(if backdrop_open { 1.0 } else { 0.0 }, now);
        self.backdrop.advance(now);

        if live_drag {
            self.flick_id = flick_id;
            self.height.snap_to(target);
            return;
        }
        if flick_id != self.flick_id {
            self.flick_id = flick_id;
            self.height.snap_to(flick_from);
            self.height.retarget(target, now);
            self.height.advance(now);
            return;
        }
        if self.height.is_animating() {
            self.height.retarget(target, now);
            self.height.advance(now);
        } else {
            self.height.snap_to(target);
        }
    }

    fn is_animating(&self, _: Instant) -> bool {
        self.height.is_animating() || self.backdrop.is_animating()
    }
}

impl<'a, Message, F, B, WF, WB> Component<'a, Message, Theme> for BottomSheet<'a, Message, F, B>
where
    Message: 'static,
    F: Fn() -> WF + 'a,
    B: Fn(Padding) -> WB + 'a,
    WF: Widget<Message, Theme, Renderer> + 'a,
    WB: Widget<Message, Theme, Renderer> + 'a,
{
    type State = State;
    type Event = Event<Message>;

    fn listen(
        &self,
        state: &Self::State,
        event: &iced::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Action<Self::Event> {
        // End an active drag even if the pointer/finger releases outside the
        // sheet's bounds or the OS cancels the touch (`FingerLost`).
        if state.drag.is_some()
            && matches!(
                event,
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                    | iced::Event::Touch(
                        touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }
                    )
                    | iced::Event::Window(window::Event::Unfocused)
            )
        {
            Action::publish(Event::Drag(DragEvent::End)).and_capture()
        } else {
            Action::none()
        }
    }

    fn update(&self, state: &mut Self::State, event: Self::Event, _: &Renderer) -> Option<Message> {
        match event {
            Event::Child(message) => Some(message),
            Event::Measured(height) => {
                let old_expanded = state.content_height.map(|h| {
                    let raw = (h + self.handle_height).max(self.minimum_height);
                    state.area_height.map_or(raw, |area| raw.min(area.max(0.0)))
                });
                state.content_height = Some(height);

                if state.drag.is_none()
                    && let Some(current) = state.sheet_height
                    && let Some(old_expanded) = old_expanded
                {
                    let new_expanded = {
                        let raw = (height + self.handle_height).max(self.minimum_height);
                        state.area_height.map_or(raw, |area| raw.min(area.max(0.0)))
                    };
                    let was_at_top = (current - old_expanded).abs() <= HEIGHT_EPSILON;
                    if (was_at_top || current > new_expanded + HEIGHT_EPSILON)
                        && (new_expanded - current).abs() > HEIGHT_EPSILON
                    {
                        let next_id = state.flick.map_or(1, |(id, _)| id + 1);
                        state.flick = Some((next_id, current));
                        state.sheet_height = Some(new_expanded);
                    }
                }
                None
            }
            Event::Drag(DragEvent::Start) => {
                state.drag = Some(DragState::default());
                None
            }
            Event::Drag(DragEvent::Move {
                height,
                max_height,
                at,
            }) => {
                state.area_height = Some(max_height);
                let expanded = self.expanded_height(state, max_height);
                let min_height = self.minimum_height.clamp(0.0, expanded);
                let height = height.clamp(min_height, expanded);

                if let Some(drag) = &mut state.drag {
                    drag.calculate_velocity(DragSample(height, at));
                    state.sheet_height = Some(height);
                }
                None
            }
            Event::Drag(DragEvent::End) => {
                if let Some(drag) = state.drag.take() {
                    let current = state.sheet_height.unwrap_or(self.minimum_height);
                    let fresh = drag
                        .last_sample
                        .is_some_and(|DragSample(_, at)| at.elapsed() <= VELOCITY_STALE);

                    if fresh && drag.velocity.abs() >= FLICK_VELOCITY {
                        let expanded = state
                            .area_height
                            .map(|area| self.expanded_height(state, area))
                            .or_else(|| {
                                state
                                    .content_height
                                    .map(|h| (h + self.handle_height).max(self.minimum_height))
                            })
                            .unwrap_or(self.minimum_height);
                        let target = if drag.velocity > 0.0 {
                            expanded
                        } else {
                            self.minimum_height.min(expanded)
                        };

                        if (target - current).abs() > HEIGHT_EPSILON {
                            let next_id = state.flick.map_or(1, |(id, _)| id + 1);
                            state.flick = Some((next_id, current));
                            state.sheet_height = Some(target);
                        }
                    }
                }
                None
            }
        }
    }

    fn view(&self, state: &Self::State) -> impl Widget<Self::Event, Theme, Renderer> + 'a {
        let minimum_height = self.minimum_height;
        let handle_height = self.handle_height;
        let target_height = state.sheet_height.unwrap_or(minimum_height);
        let live_drag = state.drag.is_some_and(|drag| drag.last_sample.is_some());
        let backdrop_open = live_drag || target_height > minimum_height + HEIGHT_EPSILON;
        let (flick_id, flick_from) = state.flick.unwrap_or((0, target_height));
        let foreground = Rc::clone(&self.foreground);
        let style = Rc::clone(&self.style);

        let overlay = transition(
            (
                target_height,
                live_drag,
                flick_id,
                flick_from,
                backdrop_open,
            ),
            move || SheetMotion::new(minimum_height),
            move |anim, _| {
                let sheet_height = if live_drag {
                    target_height
                } else if anim.flick_id != flick_id {
                    flick_from
                } else if anim.height.is_animating() {
                    anim.height.value()
                } else {
                    target_height
                };
                let backdrop_alpha = anim.backdrop.value().clamp(0.0, 1.0);

                let grab = mouse_area(handle(handle_height, Rc::clone(&style)))
                    .on_press(DragEvent::Start)
                    .interaction(mouse::Interaction::Grab)
                    .map(Event::Drag);

                // Lay out `foreground` compressed vertically inside a scrollable so
                // `sensor` measures its true intrinsic height even while collapsed.
                let content = scrollable(
                    sensor(container((foreground)().map(Event::Child)).height(Shrink))
                        .on_resize(|size| Event::Measured(size.height)),
                )
                .height(Fill);

                let sheet_style = Rc::clone(&style);
                let sheet = column![grab, content]
                    .apply(|sheet| crate::widget::layer_container(Layer::Primary, sheet))
                    .width(Fill)
                    .height(sheet_height)
                    .clip(true)
                    .style(move |theme| {
                        let s = (sheet_style)(theme);
                        container::Style {
                            text_color: s.text_color,
                            background: s.background,
                            border: s.border,
                            shadow: s.shadow,
                            ..container::Style::default()
                        }
                    })
                    // Keep self clicks from reaching the background beneath.
                    .apply(opaque)
                    .boxed();

                // Keep the backdrop slot always present so toggling it doesn't shift
                // the sheet's child index and reset foreground widget state.
                let backdrop = if backdrop_open {
                    let backdrop_style = Rc::clone(&style);
                    space()
                        .width(Fill)
                        .height(Fill)
                        .apply(container)
                        .style(move |theme| {
                            container::background(
                                (backdrop_style)(theme).backdrop.scale_alpha(backdrop_alpha),
                            )
                        })
                        .apply(opaque)
                        .boxed()
                } else if backdrop_alpha > 0.01 {
                    let backdrop_style = Rc::clone(&style);
                    space()
                        .width(Fill)
                        .height(Fill)
                        .apply(container)
                        .style(move |theme| {
                            container::background(
                                (backdrop_style)(theme).backdrop.scale_alpha(backdrop_alpha),
                            )
                        })
                        .boxed()
                } else {
                    space().width(Fill).height(Fill).boxed()
                };

                stack![backdrop, column![space().height(Fill), sheet]]
            },
        );

        let drag_overlay = state
            .drag
            .is_some()
            .then(|| drag_surface(handle_height).map(Event::Drag));

        let inset = padding::bottom(minimum_height.max(0.0));
        stack![
            (self.background)(inset).map(Event::Child),
            overlay,
            drag_overlay
        ]
    }
}

impl<'a, Message, F, B, WF, WB> From<BottomSheet<'a, Message, F, B>> for Element<'a, Message>
where
    Message: 'static,
    F: Fn() -> WF + 'a,
    B: Fn(Padding) -> WB + 'a,
    WF: Widget<Message, Theme, Renderer> + 'a,
    WB: Widget<Message, Theme, Renderer> + 'a,
{
    fn from(sheet: BottomSheet<'a, Message, F, B>) -> Self {
        component(sheet).boxed()
    }
}

/// Full-area drag surface active while resizing the sheet.
fn drag_surface(handle_height: f32) -> impl Widget<DragEvent, Theme, Renderer> {
    responsive(move |size| {
        mouse_area(space().width(Fill).height(Fill))
            .on_move(move |point| DragEvent::Move {
                height: size.height - point.y + handle_height / 2.0,
                max_height: size.height,
                at: Instant::now(),
            })
            .interaction(mouse::Interaction::Grabbing)
    })
}

/// Grab pill drawn at the top of the sheet.
fn handle<'a, Message: 'a>(
    handle_height: f32,
    style: Rc<dyn Fn(&Theme) -> Style + 'a>,
) -> impl Widget<Message, Theme, Renderer> + 'a {
    space()
        .width(36)
        .height(4)
        .apply(container)
        .style(move |theme: &Theme| container::Style {
            background: Some((style)(theme).handle_color.into()),
            border: iced::border::rounded(2),
            ..container::Style::default()
        })
        .apply(container)
        .center_x(Fill)
        .center_y(handle_height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{button, container};
    use iced::{Event as IcedEvent, Fill, Point, Settings, Size, touch, window};
    use iced_test::{Simulator, selector};

    #[derive(Debug, Clone, PartialEq)]
    enum Message {
        Background,
        Foreground,
    }

    fn view(content_height: f32) -> Element<'static, Message> {
        bottom_sheet(
            move || {
                container(button("Foreground").on_press(Message::Foreground))
                    .id("sheet-content")
                    .width(Fill)
                    .height(content_height)
            },
            |_| {
                container(button("Background").on_press(Message::Background))
                    .width(Fill)
                    .height(Fill)
            },
        )
        .minimum_height(120.0)
        .into()
    }

    fn frame(sim: &mut Simulator<'_, Message, Theme>, now: Instant) {
        sim.simulate([IcedEvent::Window(window::Event::RedrawRequested(now))]);
    }

    fn drain(sim: &mut Simulator<'_, Message, Theme>) -> Vec<Message> {
        sim.drain().collect()
    }

    fn sheet_top(sim: &mut Simulator<'_, Message, Theme>, handle_height: f32) -> f32 {
        sim.find(selector::id("sheet-content"))
            .expect("sheet content should be laid out")
            .bounds()
            .y
            - handle_height
    }

    fn sheet_height(
        sim: &mut Simulator<'_, Message, Theme>,
        viewport_height: f32,
        handle_height: f32,
    ) -> f32 {
        viewport_height - sheet_top(sim, handle_height)
    }

    fn mouse_drag(sim: &mut Simulator<'_, Message, Theme>, from: Point, to: Point) {
        sim.point_at(from);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        sim.point_at(to);
        sim.simulate([IcedEvent::Mouse(mouse::Event::CursorMoved { position: to })]);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
    }

    #[test]
    fn mouse_drag_resizes_sheet_persists_across_rebuilds_and_toggles_backdrop() {
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(460.0));

        // Starts at minimum_height (120px).
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 120.0);

        // Background is interactive while collapsed at minimum_height.
        sim.click("Background").unwrap();
        assert_eq!(drain(&mut sim), [Message::Background]);

        // Drag handle center up by 240px => sheet height becomes 360px.
        mouse_drag(&mut sim, Point::new(200.0, 490.0), Point::new(200.0, 250.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 360.0);

        // State survives view rebuilds without external caller state.
        let mut sim = sim.rebuild(view(460.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 360.0);

        // Backdrop now blocks background clicks, while foreground remains interactive.
        sim.click("Background").unwrap();
        assert_eq!(drain(&mut sim), []);
        sim.click("Foreground").unwrap();
        assert_eq!(drain(&mut sim), [Message::Foreground]);

        // Dragging below minimum_height clamps to minimum_height and dismisses backdrop.
        mouse_drag(&mut sim, Point::new(200.0, 250.0), Point::new(200.0, 580.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 120.0);
        sim.click("Background").unwrap();
        assert_eq!(drain(&mut sim), [Message::Background]);
    }

    #[test]
    fn touch_drag_resizes_sheet() {
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(460.0));
        let finger = touch::Finger(1);

        let start = Point::new(200.0, 490.0);
        let end = Point::new(200.0, 340.0);

        sim.point_at(start);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerPressed {
            id: finger,
            position: start,
        })]);
        sim.point_at(end);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: end,
        })]);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerLifted {
            id: finger,
            position: end,
        })]);

        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 270.0);

        // Further moves after lifting have no effect.
        let after = Point::new(200.0, 100.0);
        sim.point_at(after);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: after,
        })]);
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 270.0);
    }

    #[test]
    fn flick_springs_to_measured_foreground_height_and_back_to_minimum() {
        // Foreground is 320px tall => expanded sheet height should be 340px (320 + 20 handle).
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(320.0));
        let start = Instant::now();
        frame(&mut sim, start + Duration::from_millis(16));

        // Fast upward flick: 60px in ~10ms (~6000 px/s >> FLICK_VELOCITY).
        let p0 = Point::new(200.0, 490.0);
        let p1 = Point::new(200.0, 460.0);
        let p2 = Point::new(200.0, 400.0);
        sim.point_at(p0);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        sim.point_at(p1);
        sim.simulate([IcedEvent::Mouse(mouse::Event::CursorMoved { position: p1 })]);
        std::thread::sleep(Duration::from_millis(10));
        sim.point_at(p2);
        sim.simulate([IcedEvent::Mouse(mouse::Event::CursorMoved { position: p2 })]);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);

        // Immediately after release, sheet starts near the release height (~210px).
        let at_release = sheet_height(&mut sim, 600.0, HANDLE_HEIGHT);
        assert!((at_release - 210.0).abs() < 1.0, "got {at_release}");

        // Mid-animation: sheet is progressing smoothly toward 340px.
        let anim_start = Instant::now();
        frame(&mut sim, anim_start + Duration::from_millis(16));
        frame(&mut sim, anim_start + Duration::from_millis(80));
        let mid = sheet_height(&mut sim, 600.0, HANDLE_HEIGHT);
        assert!(mid > at_release + 10.0 && mid < 340.0, "got {mid}");

        // After settling, sheet rests at measured foreground height + handle (340px).
        for ms in (96..=1000).step_by(16) {
            frame(&mut sim, anim_start + Duration::from_millis(ms));
        }
        assert!(
            (sheet_height(&mut sim, 600.0, HANDLE_HEIGHT) - 340.0).abs() < 1.0,
            "got {}",
            sheet_height(&mut sim, 600.0, HANDLE_HEIGHT)
        );

        // Fast downward flick springs back to minimum_height (120px).
        let d0 = Point::new(200.0, 270.0);
        let d1 = Point::new(200.0, 300.0);
        let d2 = Point::new(200.0, 360.0);
        sim.point_at(d0);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        sim.point_at(d1);
        sim.simulate([IcedEvent::Mouse(mouse::Event::CursorMoved { position: d1 })]);
        std::thread::sleep(Duration::from_millis(10));
        sim.point_at(d2);
        sim.simulate([IcedEvent::Mouse(mouse::Event::CursorMoved { position: d2 })]);
        sim.simulate([IcedEvent::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);

        let down_start = anim_start + Duration::from_millis(1100);
        for ms in (16..=1000).step_by(16) {
            frame(&mut sim, down_start + Duration::from_millis(ms));
        }
        assert!(
            (sheet_height(&mut sim, 600.0, HANDLE_HEIGHT) - 120.0).abs() < 1.0,
            "got {}",
            sheet_height(&mut sim, 600.0, HANDLE_HEIGHT)
        );
    }

    #[test]
    fn custom_handle_height_and_style_apply_to_layout_and_expanded_limit() {
        let custom_handle = 40.0;
        let styled_view: Element<'static, Message> = bottom_sheet(
            || {
                container(button("Foreground").on_press(Message::Foreground))
                    .id("sheet-content")
                    .width(Fill)
                    .height(260.0)
            },
            |inset| {
                assert_eq!(inset, padding::bottom(120.0));
                container(button("Background").on_press(Message::Background))
                    .width(Fill)
                    .height(Fill)
            },
        )
        .minimum_height(120.0)
        .handle_height(custom_handle)
        .style(|theme| Style {
            background: Some(Color::from_rgb(0.2, 0.2, 0.2).into()),
            ..default(theme)
        })
        .into();

        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), styled_view);
        frame(&mut sim, Instant::now() + Duration::from_millis(16));

        // Content starts 40px below the sheet top (600 - 120 + 40 = 520).
        let content_y = sim.find(selector::id("sheet-content")).unwrap().bounds().y;
        assert_eq!(content_y, 600.0 - 120.0 + custom_handle);

        // Dragging past content + custom handle clamps at 260 + 40 = 300px.
        mouse_drag(&mut sim, Point::new(200.0, 500.0), Point::new(200.0, 50.0));
        assert_eq!(sheet_height(&mut sim, 600.0, custom_handle), 300.0);
    }

    #[test]
    fn window_shrink_caps_displayed_height_and_preserves_pixel_height() {
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(500.0));

        // Drag to 450px tall.
        mouse_drag(&mut sim, Point::new(200.0, 490.0), Point::new(200.0, 160.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 450.0);

        // Shrink window to 350px: sheet caps at 350px so the handle stays at y = 0.
        let mut sim = sim.resize(Size::new(400.0, 350.0));
        assert_eq!(sheet_top(&mut sim, HANDLE_HEIGHT), 0.0);
        assert_eq!(sheet_height(&mut sim, 350.0, HANDLE_HEIGHT), 350.0);

        // Grow back to 600px without dragging: remembered 450px height returns.
        let mut sim = sim.resize(Size::new(400.0, 600.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 450.0);
    }

    #[test]
    fn release_outside_bounds_and_finger_lost_end_drag() {
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(460.0));
        let finger = touch::Finger(1);

        // Start touch drag on handle, move up, then lift outside bounds (negative y).
        let start = Point::new(200.0, 490.0);
        let mid = Point::new(200.0, 350.0);
        let outside = Point::new(200.0, -20.0);
        sim.point_at(start);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerPressed {
            id: finger,
            position: start,
        })]);
        sim.point_at(mid);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: mid,
        })]);
        sim.point_at(outside);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerLifted {
            id: finger,
            position: outside,
        })]);
        let settled = sheet_height(&mut sim, 600.0, HANDLE_HEIGHT);
        assert_eq!(settled, 260.0);

        // Moving afterwards must not keep dragging the sheet.
        let later = Point::new(200.0, 150.0);
        sim.point_at(later);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: later,
        })]);
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), settled);

        // Same for FingerLost (OS touch cancellation).
        let grab = Point::new(200.0, 600.0 - settled + HANDLE_HEIGHT / 2.0);
        sim.point_at(grab);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerPressed {
            id: finger,
            position: grab,
        })]);
        let next = Point::new(200.0, 300.0);
        sim.point_at(next);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: next,
        })]);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerLost {
            id: finger,
            position: next,
        })]);
        let after_lost = sheet_height(&mut sim, 600.0, HANDLE_HEIGHT);
        sim.point_at(later);
        sim.simulate([IcedEvent::Touch(touch::Event::FingerMoved {
            id: finger,
            position: later,
        })]);
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), after_lost);
    }

    #[test]
    fn expanded_sheet_follows_content_height_changes() {
        let mut sim =
            Simulator::with_size(Settings::default(), Size::new(400.0, 600.0), view(260.0));
        let start = Instant::now();
        frame(&mut sim, start + Duration::from_millis(16));

        // Manually drag all the way to the top (260 + 20 = 280px).
        mouse_drag(&mut sim, Point::new(200.0, 490.0), Point::new(200.0, 100.0));
        assert_eq!(sheet_height(&mut sim, 600.0, HANDLE_HEIGHT), 280.0);

        // Content grows to 360px => expanded sheet springs to 380px.
        let mut sim = sim.rebuild(view(360.0));
        let grow_start = start + Duration::from_millis(100);
        for ms in (16..=1000).step_by(16) {
            frame(&mut sim, grow_start + Duration::from_millis(ms));
        }
        assert!(
            (sheet_height(&mut sim, 600.0, HANDLE_HEIGHT) - 380.0).abs() < 1.0,
            "got {}",
            sheet_height(&mut sim, 600.0, HANDLE_HEIGHT)
        );
    }
}
