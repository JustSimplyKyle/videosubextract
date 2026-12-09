//! Kinetic (momentum) scrolling after a touch gesture: a touchscreen drag, or
//! a touchpad swipe where the OS leaves momentum to the client.
//!
//! The wrapped [`Scrollable`](iced::widget::Scrollable) still follows the
//! fingers 1:1 and smooth-scrolls wheel notches itself; mouse wheels never
//! coast. This widget samples the scroll position every frame of a gesture.
//! On release it estimates the velocity and coasts with [`Motion::fling`],
//! slowing down like friction until it rests or hits an edge. Any click, key
//! press, touch, or new scroll stops the coasting.
//!
//! - **Touchscreen** drags release on `FingerLifted`. Enabled everywhere,
//!   including mobile browsers: no platform adds momentum to raw touch events.
//! - **Touchpad** swipes arrive as pixel wheel deltas and release once they
//!   stop for [`GESTURE_END_GAP`]. Enabled only where the client is expected
//!   to provide momentum; see [`touchpad_kinetic_by_default`].
//!
//! ```ignore
//! widget::kinetic_scrollable(widget::scrollable(content))
//! ```
//!
//! # Limitations
//!
//! - Iced does not report the touchpad gesture phase, so lifting the fingers
//!   from a touchpad cannot be told apart from holding them still: pausing
//!   mid-gesture for longer than [`GESTURE_END_GAP`] starts a fling, which the
//!   next movement cancels.
//! - Only the first finger on the scrollable is tracked.
//! - Only the outermost scrollable in `content` coasts, and only when anchored
//!   at the start (the default): it is driven by relative scroll operations,
//!   which run opposite to the scroll position of an end-anchored scrollable.
//! - The scrollable's `on_scroll` is not called for coasting frames.

use std::collections::VecDeque;
use std::sync::OnceLock;

use iced::advanced::widget::operation::Scrollable as ScrollableState;
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::advanced::widget::operation::{Animation, Operation};
use iced::advanced::widget::{Id, Meta, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Event, Length, Rectangle, Size, Vector, keyboard, touch, window};

use crate::motion::{Motion, presets};

/// How long without touchpad input before a touchpad gesture counts as released.
pub const GESTURE_END_GAP: Duration = Duration::from_millis(60);

/// Default deceleration rate, per second. Higher stops sooner.
pub const DEFAULT_DECELERATION: f64 = 4.0;

/// Only the motion this recently before the release sets the velocity.
const VELOCITY_WINDOW: Duration = Duration::from_millis(100);

/// Slower releases just stop (pixels per second).
const MIN_VELOCITY: f32 = 60.0;

/// Caps a velocity estimated from a burst of jittery events (pixels per second).
const MAX_VELOCITY: f32 = 8000.0;

/// A coasting axis that lands this far from its spring has hit an edge, or
/// been moved by something else (pixels).
const STALL_TOLERANCE: f32 = 0.5;

/// Wrap a scrollable so touch flings keep coasting after release.
///
/// Touchscreen flings are always on; touchpad flings default to
/// [`touchpad_kinetic_by_default`].
pub fn kinetic_scrollable<W: Meta>(content: W) -> KineticScrollable<W> {
    KineticScrollable {
        content,
        touch: true,
        touchpad: touchpad_kinetic_by_default(),
        deceleration: DEFAULT_DECELERATION,
    }
}

/// Whether the platform leaves touchpad momentum to the client.
///
/// True only on Wayland, where libinput reports touchpad scrolling as raw
/// finger movement and mouse wheels as lines. False elsewhere:
///
/// - Browsers report mouse wheels as pixel deltas too, indistinguishable from
///   a touchpad once in Iced, and mostly add touchpad momentum themselves.
///   Touchscreens still coast there, through the touch path.
/// - macOS sends its own momentum events.
/// - X11 and Windows report touchpads mostly as wheel lines.
pub fn touchpad_kinetic_by_default() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        cfg!(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_arch = "wasm32"
            ))
        )) && std::env::var_os("WAYLAND_DISPLAY").is_some()
    })
}

pub struct KineticScrollable<W: Meta> {
    content: W,
    touch: bool,
    touchpad: bool,
    deceleration: f64,
}

impl<W: Meta> KineticScrollable<W> {
    /// Whether touchscreen drags coast after the finger lifts. On by default.
    #[must_use]
    pub fn touch(mut self, enabled: bool) -> Self {
        self.touch = enabled;
        self
    }

    /// Whether touchpad swipes coast, overriding
    /// [`touchpad_kinetic_by_default`].
    #[must_use]
    pub fn touchpad(mut self, enabled: bool) -> Self {
        self.touchpad = enabled;
        self
    }

    /// Deceleration rate per second; see [`presets::fling`].
    #[must_use]
    pub fn deceleration(mut self, rate: f64) -> Self {
        self.deceleration = rate;
        self
    }
}

impl<W: Meta> Meta for KineticScrollable<W> {}

#[derive(Clone, Copy)]
enum Gesture {
    /// Touchpad pixel deltas are arriving. `last_input` is the frame that
    /// first showed the latest one; `None` until a frame has.
    Touchpad { last_input: Option<Instant> },
    /// A finger is dragging. Once lifted, `lifted` holds the last frame shown
    /// before the lift, and the next frame releases it.
    Touch {
        finger: touch::Finger,
        lifted: Option<Instant>,
    },
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Tracking(Gesture),
    /// Coasting after release, one spring per axis.
    Flinging {
        x: Motion,
        y: Motion,
    },
}

#[derive(Default)]
struct State {
    phase: Phase,
    /// The scrollable's translation as of the latest frame.
    position: Option<Vector>,
    last_frame: Option<Instant>,
    /// Positions seen during the current gesture.
    samples: VecDeque<(Instant, Vector)>,
}

impl State {
    /// Start a gesture at the position shown by the latest frame. Frame time,
    /// not the wall clock, times every sample.
    fn track(&mut self, gesture: Gesture) {
        self.samples.clear();
        if let (Some(at), Some(position)) = (self.last_frame, self.position) {
            self.samples.push_back((at, position));
        }
        self.phase = Phase::Tracking(gesture);
    }

    fn record(&mut self, at: Instant, position: Vector) {
        if self
            .samples
            .back()
            .is_some_and(|&(_, last)| last == position)
        {
            return;
        }
        self.samples.push_back((at, position));
        self.prune(at);
    }

    fn prune(&mut self, until: Instant) {
        while self
            .samples
            .front()
            .is_some_and(|&(t, _)| until.saturating_duration_since(t) > VELOCITY_WINDOW)
        {
            self.samples.pop_front();
        }
    }

    /// Release a touchpad swipe, at the velocity it had when input stopped.
    fn release_touchpad(&mut self, now: Instant, position: Vector, deceleration: f64) {
        let velocity = estimate_velocity(&self.samples);
        self.release(now, position, velocity, deceleration);
    }

    /// Release a finger at the velocity it had as of `lifted`, the last frame
    /// shown before the lift: a finger held still has none left. Stamping the
    /// release with the frame after the lift would add stillness that never
    /// happened.
    fn release_touch(
        &mut self,
        now: Instant,
        lifted: Instant,
        position: Vector,
        deceleration: f64,
    ) {
        if self.samples.back().is_none_or(|&(at, _)| at < lifted) {
            self.samples.push_back((lifted, position));
        }
        self.prune(lifted);
        let velocity = estimate_velocity(&self.samples);
        self.release(now, position, velocity, deceleration);
    }

    fn release(&mut self, now: Instant, position: Vector, velocity: Vector, deceleration: f64) {
        self.samples.clear();
        let axis = |value: f32, velocity: f32| {
            let mut motion =
                Motion::new_with_config(value, presets::fling(deceleration)).with_epsilon(0.5);
            if velocity.abs() >= MIN_VELOCITY {
                motion.fling(velocity.clamp(-MAX_VELOCITY, MAX_VELOCITY), now);
            }
            motion
        };
        let (x, y) = (axis(position.x, velocity.x), axis(position.y, velocity.y));
        self.phase = if x.is_animating() || y.is_animating() {
            Phase::Flinging { x, y }
        } else {
            Phase::Idle
        };
    }
}

/// Least-squares slope of position over time: steadier than the last delta
/// when event timing jitters.
fn estimate_velocity(samples: &VecDeque<(Instant, Vector)>) -> Vector {
    let (Some(&(start, _)), true) = (samples.front(), samples.len() >= 2) else {
        return Vector::ZERO;
    };
    let n = samples.len() as f32;
    let t = |at: Instant| at.saturating_duration_since(start).as_secs_f32();
    let mean_t = samples.iter().map(|&(at, _)| t(at)).sum::<f32>() / n;
    let mean_p = samples.iter().fold(Vector::ZERO, |sum, &(_, p)| sum + p) * (1.0 / n);
    let (mut covariance, mut variance) = (Vector::ZERO, 0.0);
    for &(at, p) in samples {
        let dt = t(at) - mean_t;
        covariance += (p - mean_p) * dt;
        variance += dt * dt;
    }
    if variance <= f32::EPSILON {
        return Vector::ZERO;
    }
    covariance * (1.0 / variance)
}

/// Reads the translation of the first scrollable in the tree and optionally
/// scrolls it by `scroll_by`. Nested scrollables are left alone.
struct Probe {
    scroll_by: Option<Vector>,
    translation: Option<Vector>,
}

impl Operation for Probe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        if self.translation.is_none() {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Size,
        translation: Vector,
        state: &mut dyn ScrollableState,
    ) {
        if self.translation.is_some() {
            return;
        }
        self.translation = Some(translation);
        if let Some(delta) = self.scroll_by {
            state.scroll_by(
                AbsoluteOffset {
                    x: delta.x,
                    y: delta.y,
                },
                Animation::Instant,
                bounds,
                content,
            );
        }
    }
}

impl<Message, W, Theme, Renderer> Widget<Message, Theme, Renderer> for KineticScrollable<W>
where
    W: Widget<Message, Theme, Renderer> + Meta,
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
        tree.size = tree.children[0].size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if !self.touch && !self.touchpad {
            self.content.update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                shell,
                viewport,
            );
            return;
        }

        let (state_tree, children) = (&mut tree.state, &mut tree.children);
        let state: &mut State = state_tree.downcast_mut();
        let content_tree = &mut children[0];

        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if cursor.is_over(layout.bounds()) =>
            {
                match (delta, &mut state.phase) {
                    // A finger on the screen owns the gesture.
                    (_, Phase::Tracking(Gesture::Touch { .. })) => {}
                    (
                        mouse::ScrollDelta::Pixels { .. },
                        Phase::Tracking(Gesture::Touchpad { last_input }),
                    ) => *last_input = None,
                    (mouse::ScrollDelta::Pixels { .. }, _) if self.touchpad => {
                        state.track(Gesture::Touchpad { last_input: None });
                    }
                    _ => state.phase = Phase::Idle,
                }
            }
            &Event::Touch(touch::Event::FingerPressed { id, position }) => match state.phase {
                Phase::Tracking(Gesture::Touch { lifted: None, .. }) => {}
                _ if self.touch && layout.bounds().contains(position) => {
                    state.track(Gesture::Touch {
                        finger: id,
                        lifted: None,
                    });
                }
                _ => state.phase = Phase::Idle,
            },
            &Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => {
                if let Phase::Tracking(Gesture::Touch { finger, lifted }) = &mut state.phase
                    && *finger == id
                    && lifted.is_none()
                {
                    *lifted = Some(state.last_frame.unwrap_or_else(Instant::now));
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                state.phase = Phase::Idle;
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                // Move before the scrollable handles the frame, so this frame
                // already shows it.
                if let (Phase::Flinging { x, y }, Some(position)) =
                    (&mut state.phase, state.position)
                {
                    x.advance(*now);
                    y.advance(*now);
                    let mut probe = Probe {
                        scroll_by: Some(Vector::new(x.value(), y.value()) - position),
                        translation: None,
                    };
                    self.content
                        .operate(content_tree, layout, viewport, renderer, &mut probe);
                }
            }
            _ => {}
        }

        self.content.update(
            content_tree,
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );

        let &Event::Window(window::Event::RedrawRequested(now)) = event else {
            // A gesture needs frames to sample, and to release once it ends.
            if !matches!(state.phase, Phase::Idle) {
                shell.request_redraw();
            }
            return;
        };

        // The scrollable updates its translation on redraw; read it after.
        let mut probe = Probe {
            scroll_by: None,
            translation: None,
        };
        self.content
            .operate(content_tree, layout, viewport, renderer, &mut probe);
        let Some(position) = probe.translation else {
            state.phase = Phase::Idle;
            return;
        };
        state.position = Some(position);
        state.last_frame = Some(now);

        match &mut state.phase {
            Phase::Idle => {}
            Phase::Tracking(Gesture::Touchpad { last_input }) => {
                let last_input = *last_input.get_or_insert(now);
                state.record(now, position);
                if now.saturating_duration_since(last_input) >= GESTURE_END_GAP {
                    state.release_touchpad(now, position, self.deceleration);
                }
            }
            Phase::Tracking(Gesture::Touch { lifted, .. }) => {
                let lifted = *lifted;
                state.record(now, position);
                if let Some(lifted) = lifted {
                    state.release_touch(now, lifted, position, self.deceleration);
                }
            }
            Phase::Flinging { x, y } => {
                for (motion, landed) in [(x, position.x), (y, position.y)] {
                    if motion.is_animating() && (motion.value() - landed).abs() > STALL_TOLERANCE {
                        motion.snap_to(landed);
                    }
                }
                if let Phase::Flinging { x, y } = &state.phase
                    && !x.is_animating()
                    && !y.is_animating()
                {
                    state.phase = Phase::Idle;
                }
            }
        }

        if !matches!(state.phase, Phase::Idle) {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(points: &[(u64, f32)]) -> VecDeque<(Instant, Vector)> {
        let start = Instant::now();
        points
            .iter()
            .map(|&(ms, y)| (start + Duration::from_millis(ms), Vector::new(0.0, y)))
            .collect()
    }

    #[test]
    fn velocity_is_the_slope_of_recent_positions() {
        let v = estimate_velocity(&samples(&[(0, 0.0), (16, 16.0), (32, 32.0), (48, 48.0)]));
        assert!((v.y - 1000.0).abs() < 1.0, "{v:?}");
        assert_eq!(v.x, 0.0);
    }

    #[test]
    fn a_single_sample_has_no_velocity() {
        assert_eq!(estimate_velocity(&samples(&[(0, 10.0)])), Vector::ZERO);
    }

    fn new_tree<W: Widget<(), crate::Theme, ()>>(widget: &W) -> Tree {
        Tree::new(widget)
    }

    /// A 100×200 viewport over 100×`content_height` of content.
    struct Harness<'a> {
        widget:
            KineticScrollable<iced::widget::Scrollable<'a, (), iced::widget::Space, crate::Theme>>,
        tree: Tree,
        start: Instant,
        cursor: iced::Point,
    }

    impl Harness<'_> {
        fn new(content_height: f32) -> Self {
            let content = iced::widget::Space::new().width(100).height(content_height);
            let mut widget =
                kinetic_scrollable(iced::widget::scrollable(content).width(100).height(200))
                    .touchpad(true);
            let mut tree = new_tree(&widget);
            Widget::<(), crate::Theme, ()>::diff(&mut widget, &mut tree);
            Widget::<(), crate::Theme, ()>::layout(
                &mut widget,
                &mut tree,
                &(),
                &layout::Limits::new(Size::ZERO, Size::new(100.0, 200.0)),
            );
            Self {
                widget,
                tree,
                start: Instant::now(),
                cursor: iced::Point::new(50.0, 150.0),
            }
        }

        fn configure(
            mut self,
            f: impl FnOnce(
                KineticScrollable<
                    iced::widget::Scrollable<'_, (), iced::widget::Space, crate::Theme>,
                >,
            ) -> KineticScrollable<
                iced::widget::Scrollable<'_, (), iced::widget::Space, crate::Theme>,
            >,
        ) -> Self {
            let placeholder =
                kinetic_scrollable(iced::widget::scrollable(iced::widget::Space::new()));
            self.widget = f(std::mem::replace(&mut self.widget, placeholder));
            self
        }

        /// Returns whether the widget asked for another frame.
        fn send(&mut self, event: Event) -> bool {
            use iced::advanced::shell::{Bus, Waker};
            let mut messages = Bus::new();
            let mut shell = Shell::new(&window::Headless, Waker::noop(), &mut messages);
            let size = self.tree.size;
            Widget::<(), crate::Theme, ()>::update(
                &mut self.widget,
                &mut self.tree,
                &event,
                Layout::new(size),
                mouse::Cursor::Available(self.cursor),
                &(),
                &mut shell,
                &Rectangle::with_size(Size::new(100.0, 200.0)),
            );
            shell.redraw_request() != window::RedrawRequest::Wait
        }

        fn swipe(&mut self, dy: f32) {
            self.send(Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
            }));
        }

        fn finger(&mut self, event: fn(touch::Finger, iced::Point) -> touch::Event, y: f32) {
            self.cursor.y = y;
            self.send(Event::Touch(event(touch::Finger(0), self.cursor)));
        }

        fn frame(&mut self, ms: u64) -> bool {
            self.send(Event::Window(window::Event::RedrawRequested(
                self.start + Duration::from_millis(ms),
            )))
        }

        fn offset(&self) -> f32 {
            self.tree.state.downcast_ref::<State>().position.unwrap().y
        }
    }

    /// Swipes 20 px down per 16 ms frame (1250 px/s) for 80 ms, then lets go.
    fn flick(harness: &mut Harness) -> u64 {
        harness.frame(0);
        for i in 1..=5 {
            harness.swipe(-20.0);
            harness.frame(i * 16);
        }
        assert_eq!(harness.offset(), 100.0, "follows the fingers 1:1");
        80
    }

    fn pressed(id: touch::Finger, position: iced::Point) -> touch::Event {
        touch::Event::FingerPressed { id, position }
    }
    fn moved(id: touch::Finger, position: iced::Point) -> touch::Event {
        touch::Event::FingerMoved { id, position }
    }
    fn lifted(id: touch::Finger, position: iced::Point) -> touch::Event {
        touch::Event::FingerLifted { id, position }
    }

    /// Drags a finger up 20 px per 16 ms frame (1250 px/s) for 80 ms.
    fn drag(harness: &mut Harness) -> u64 {
        harness.frame(0);
        harness.finger(pressed, 150.0);
        for i in 1..=5 {
            harness.finger(moved, 150.0 - 20.0 * i as f32);
            harness.frame(i * 16);
        }
        assert_eq!(harness.offset(), 100.0, "follows the finger 1:1");
        80
    }

    /// Runs frames until no more are requested; returns the time reached.
    fn coast(harness: &mut Harness, mut ms: u64) -> u64 {
        let mut previous = harness.offset();
        while harness.frame(ms + 16) {
            ms += 16;
            assert!(harness.offset() >= previous, "keeps moving forward");
            previous = harness.offset();
            assert!(ms < 5000, "comes to rest");
        }
        ms
    }

    /// 1250 px/s at rate 4 coasts about 1250 / 4 ≈ 312 px past 100 px.
    fn assert_coasted(harness: &Harness) {
        assert!(
            (harness.offset() - (100.0 + 1250.0 / 4.0)).abs() < 25.0,
            "rests at {}",
            harness.offset()
        );
    }

    #[test]
    fn a_lifted_finger_keeps_coasting_then_rests() {
        let mut harness = Harness::new(5000.0);
        let ms = drag(&mut harness);
        harness.finger(lifted, 50.0);
        coast(&mut harness, ms);
        assert_coasted(&harness);
    }

    #[test]
    fn a_finger_held_still_before_lifting_does_not_coast() {
        let mut harness = Harness::new(5000.0);
        let ms = drag(&mut harness);
        for frame in 1..=12 {
            assert!(harness.frame(ms + frame * 16), "tracks until lifted");
        }
        harness.finger(lifted, 50.0);
        assert!(!harness.frame(ms + 13 * 16));
        assert_eq!(harness.offset(), 100.0);
    }

    #[test]
    fn touch_coasts_even_with_touchpad_coasting_off() {
        let without_touchpad = || Harness::new(5000.0).configure(|widget| widget.touchpad(false));

        let mut harness = without_touchpad();
        let ms = flick(&mut harness);
        assert!(!harness.frame(ms + 16), "a touchpad swipe stops dead");
        assert_eq!(harness.offset(), 100.0);

        let mut harness = without_touchpad();
        let ms = drag(&mut harness);
        harness.finger(lifted, 50.0);
        coast(&mut harness, ms);
        assert_coasted(&harness);
    }

    #[test]
    fn a_released_swipe_keeps_coasting_then_rests() {
        let mut harness = Harness::new(5000.0);
        let ms = flick(&mut harness);
        coast(&mut harness, ms);
        assert_coasted(&harness);
    }

    #[test]
    fn coasting_stops_at_the_edge() {
        let mut harness = Harness::new(350.0); // 150 px of scroll range
        let mut ms = flick(&mut harness);
        while harness.frame(ms + 16) {
            ms += 16;
            assert!(ms < 1000, "stops once stalled at the edge");
        }
        assert_eq!(harness.offset(), 150.0);
    }

    #[test]
    fn a_click_stops_coasting() {
        let mut harness = Harness::new(5000.0);
        let ms = flick(&mut harness);
        harness.frame(ms + 16);
        harness.frame(ms + 32);
        harness.send(Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        )));
        let stopped = harness.offset();
        assert!(!harness.frame(ms + 48), "no more frames requested");
        assert_eq!(harness.offset(), stopped);
    }

    #[test]
    fn disabled_does_not_coast() {
        let mut harness =
            Harness::new(5000.0).configure(|widget| widget.touch(false).touchpad(false));
        harness.frame(0);
        for i in 1..=5 {
            harness.swipe(-20.0);
            harness.frame(i * 16);
        }
        assert!(!harness.frame(200));
        assert!(
            harness
                .tree
                .state
                .downcast_ref::<State>()
                .position
                .is_none()
        );
    }

    #[test]
    fn recording_keeps_only_the_velocity_window() {
        let mut state = State::default();
        let start = Instant::now();
        for ms in [0, 50, 100, 150, 200] {
            state.record(
                start + Duration::from_millis(ms),
                Vector::new(0.0, ms as f32),
            );
        }
        assert_eq!(state.samples.len(), 3, "0 and 50 ms are older than 100 ms");
        state.record(start + Duration::from_millis(216), Vector::new(0.0, 200.0));
        assert_eq!(
            state.samples.len(),
            3,
            "an unchanged position is not a sample"
        );
    }
}
