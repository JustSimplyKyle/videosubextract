//! COSMIC tooltips that fade and slide in after a short delay, and fade out
//! when the pointer leaves.
//!
//! Iced's tooltip removes its overlay as soon as the pointer leaves, which
//! leaves nothing to fade out. This one keeps the overlay mounted until an
//! [`EarlyExitMotion`] finishes its exit. Its placement follows Iced's.

use crate::Apply;
use crate::Theme;
use crate::motion::{EarlyExitMotion, Motion, SpringConfig, presets};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::widget::container::{self, Container};
use iced::widget::transition::Program;
use iced::{Event, Length, Point, Rectangle, Size, Vector, window};
use std::cell::Cell;
use std::rc::Rc;

pub use iced::widget::tooltip::Position;

/// How far the tooltip travels toward its resting place while it fades in.
const SLIDE: f32 = 4.0;
/// The exit is over once opacity falls below this.
const EXIT_THRESHOLD: f32 = 0.01;

/// Fit tooltip contents automatically and keep the popup inside the viewport.
pub fn tooltip<'a, W, V>(content: W, tooltip: V, position: Position) -> Tooltip<'a, W, V> {
    let opacity = Rc::new(Cell::new(0.0));
    let shared = opacity.clone();
    let tooltip = Container::new(tooltip)
        .padding(crate::theme::spacing().space_xxs)
        .style(move |theme| fade(crate::theme::container::tooltip(theme), shared.get()));
    Tooltip {
        content,
        tooltip,
        position,
        gap: crate::theme::spacing().space_xxs,
        delay: Duration::from_millis(400),
        config: presets::snappy(),
        opacity,
    }
}

/// A widget that shows `tooltip` beside `content` while it is hovered.
pub struct Tooltip<'a, W, V> {
    content: W,
    tooltip: Container<'a, V, Theme>,
    position: Position,
    gap: f32,
    delay: Duration,
    config: SpringConfig,
    /// The opacity the tooltip's style reads while its overlay draws.
    opacity: Rc<Cell<f32>>,
}

impl<W, V> Tooltip<'_, W, V> {
    /// Sets the gap between the content and its tooltip.
    #[must_use]
    pub fn gap(mut self, gap: impl Into<iced::Pixels>) -> Self {
        self.gap = gap.into().0;
        self
    }
    /// Sets how long the pointer must rest before the tooltip appears.
    #[must_use]
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
    /// Sets the spring of the fade.
    #[must_use]
    pub fn with_config(mut self, config: SpringConfig) -> Self {
        self.config = config;
        self
    }
}

/// Scales every color of a container style by `opacity`.
fn fade(style: container::Style, opacity: f32) -> container::Style {
    let opacity = opacity.clamp(0.0, 1.0);
    container::Style {
        text_color: style.text_color.map(|color| color.scale_alpha(opacity)),
        background: style
            .background
            .map(|background| background.scale_alpha(opacity)),
        border: iced::Border {
            color: style.border.color.scale_alpha(opacity),
            ..style.border
        },
        shadow: iced::Shadow {
            color: style.shadow.color.scale_alpha(opacity),
            ..style.shadow
        },
        ..style
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Waiting { since: Instant },
    Shown,
}

struct State {
    phase: Phase,
    cursor: Point,
    opacity: EarlyExitMotion,
    needs_relayout: bool,
}

impl State {
    /// Whether the overlay is mounted: shown, or still fading out.
    fn is_present(&self) -> bool {
        self.phase == Phase::Shown || self.opacity.is_present()
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            cursor: Point::ORIGIN,
            opacity: EarlyExitMotion::new(Motion::new(0.0), EXIT_THRESHOLD),
            needs_relayout: true,
        }
    }
}

impl<W, V> Meta for Tooltip<'_, W, V> {}

impl<W, V, Message, Renderer> Widget<Message, Theme, Renderer> for Tooltip<'_, W, V>
where
    Renderer: renderer::Renderer,
    W: Widget<Message, Theme, Renderer>,
    V: Widget<Message, Theme, Renderer>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn diff(&mut self, tree: &mut Tree) {
        // The tooltip's contents may have changed size.
        tree.state.downcast_mut::<State>().needs_relayout = true;
        if tree.children.len() != 2 {
            tree.children = vec![Tree::new(&self.content), Tree::new(&self.tooltip)];
        }
        tree.children[0].diff(&mut self.content);
        tree.children[1].diff(&mut self.tooltip);
    }
    fn size(&self) -> Size<Length> {
        self.content.size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
        tree.size = tree.children[0].size;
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
        if let Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_)) = event {
            let state = tree.state.downcast_mut::<State>();
            let was_present = state.is_present();
            let hovered = cursor.position_over(layout.bounds());
            let now = match event {
                Event::Window(window::Event::RedrawRequested(now)) => *now,
                _ => Instant::now(),
            };

            let before = state.phase;
            state.phase = match (state.phase, hovered) {
                (Phase::Idle, Some(_)) if self.delay.is_zero() => Phase::Shown,
                (Phase::Idle, Some(_)) => {
                    shell.request_redraw_at(now + self.delay);
                    Phase::Waiting { since: now }
                }
                (Phase::Waiting { since }, Some(_)) if now < since + self.delay => {
                    shell.request_redraw_at(since + self.delay);
                    Phase::Waiting { since }
                }
                (Phase::Waiting { .. }, Some(_)) => Phase::Shown,
                (Phase::Shown, Some(_)) => Phase::Shown,
                (_, None) => Phase::Idle,
            };
            if let Some(position) = hovered {
                if state.phase == Phase::Shown && before != Phase::Shown {
                    state.needs_relayout = true;
                }
                if before != Phase::Shown || self.position == Position::FollowCursor {
                    state.cursor = position;
                }
            }

            let target = if state.phase == Phase::Shown {
                1.0
            } else {
                0.0
            };
            if let Event::Window(window::Event::RedrawRequested(now)) = event {
                state.opacity.go((target, self.config), *now);
            }
            // Frames drive the fade; a changed target needs a first one.
            if state.opacity.is_animating(now) || state.opacity.motion().target() != target {
                shell.request_redraw();
            }
            if was_present != state.is_present() {
                shell.invalidate_overlay();
            }
        }

        self.content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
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
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            self.content
                .operate(&mut tree.children[0], layout, viewport, renderer, operation);
        });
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
        let state = tree.state.downcast_mut::<State>();
        let [content_tree, tooltip_tree] = tree.children.as_mut_slice() else {
            return Vec::new();
        };
        let mut content = self.content.overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        );
        if !state.is_present() {
            return content;
        }

        if state.needs_relayout {
            self.tooltip.layout(
                tooltip_tree,
                renderer,
                &layout::Limits::new(Size::ZERO, window),
            );
            state.needs_relayout = false;
        }

        let opacity = state.opacity.motion().value().clamp(0.0, 1.0);
        let bounds = place(
            self.position,
            self.gap,
            layout.bounds(),
            layout.position() + translation,
            state.cursor,
            tooltip_tree.size,
            window,
            SLIDE * (1.0 - opacity),
        );
        self.opacity.set(opacity);

        content.push(
            Overlay {
                layout: Layout::new(tooltip_tree.size).move_to(bounds.position()),
                tooltip: &mut self.tooltip,
                tree: tooltip_tree,
                window,
                opacity,
            }
            .apply(Box::new)
            .apply(|x| overlay::Element::new(x)),
        );

        content
    }
}

/// Where the tooltip goes, as in Iced, then kept inside the window. `slide`
/// moves it back toward the content while it fades in.
#[allow(clippy::too_many_arguments)]
fn place(
    position: Position,
    gap: f32,
    content: Rectangle,
    origin: Point,
    cursor: Point,
    size: Size,
    window: Size,
    slide: f32,
) -> Rectangle {
    let x_center = origin.x + (content.width - size.width) / 2.0;
    let y_center = origin.y + (content.height - size.height) / 2.0;
    let point = match position {
        Position::Top => Point::new(x_center, origin.y - size.height - gap + slide),
        Position::Bottom => Point::new(x_center, origin.y + content.height + gap - slide),
        Position::Left => Point::new(origin.x - size.width - gap + slide, y_center),
        Position::Right => Point::new(origin.x + content.width + gap - slide, y_center),
        Position::FollowCursor => {
            let translation = origin - content.position();
            Point::new(cursor.x, cursor.y - size.height + slide) + translation
        }
    };
    let mut bounds = Rectangle::new(point, size);
    bounds.x = bounds.x.min(window.width - bounds.width).max(0.0);
    bounds.y = bounds.y.min(window.height - bounds.height).max(0.0);
    bounds
}

struct Overlay<'a, 'b, V> {
    layout: Layout,
    tooltip: &'b mut Container<'a, V, Theme>,
    tree: &'b mut Tree,
    window: Size,
    opacity: f32,
}

impl<V, Message, Renderer> overlay::Overlay<Message, Theme, Renderer> for Overlay<'_, '_, V>
where
    Renderer: renderer::Renderer,
    V: Widget<Message, Theme, Renderer>,
{
    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.container(None, self.layout.bounds(), &self.layout.bounds());
        operation.traverse(&mut |operation| {
            self.tooltip.operate(
                self.tree,
                self.layout,
                &Rectangle::with_size(self.window),
                renderer,
                operation,
            );
        });
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        let viewport = Rectangle::with_size(self.window);
        // The container's style fades itself; inherited text fades here.
        let style = renderer::Style {
            text_color: style.text_color.scale_alpha(self.opacity),
        };
        renderer.with_layer(viewport, |renderer| {
            self.tooltip.draw(
                self.tree,
                renderer,
                theme,
                &style,
                self.layout,
                cursor,
                &viewport,
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_slides_toward_the_content_and_stays_in_the_window() {
        let content = Rectangle::new(Point::new(100.0, 100.0), Size::new(40.0, 20.0));
        let size = Size::new(60.0, 24.0);
        let window = Size::new(400.0, 300.0);
        let at = |slide| {
            place(
                Position::Top,
                1.0,
                content,
                content.position(),
                Point::ORIGIN,
                size,
                window,
                slide,
            )
        };
        let rest = at(0.0);
        assert_eq!(rest.y, 100.0 - 24.0 - 1.0);
        assert_eq!(rest.x, 90.0);
        assert_eq!(at(SLIDE).y, rest.y + SLIDE);

        let corner = Rectangle::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0));
        let clamped = place(
            Position::Top,
            1.0,
            corner,
            corner.position(),
            Point::ORIGIN,
            size,
            window,
            0.0,
        );
        assert_eq!((clamped.x, clamped.y), (0.0, 0.0));
    }

    #[test]
    fn appears_after_the_delay_and_stays_mounted_while_fading_out() {
        use iced::advanced::shell::{Bus, Waker};
        use iced::widget::Space;

        let mut control: Tooltip<'_, Space, Space> = tooltip(
            Space::new().width(20).height(20),
            Space::new().width(30).height(10),
            Position::Bottom,
        );
        fn new_tree<W: Widget<(), Theme, ()>>(widget: &W) -> Tree {
            Tree::new(widget)
        }
        let mut tree = new_tree(&control);
        Widget::<(), Theme, ()>::diff(&mut control, &mut tree);
        Widget::<(), Theme, ()>::layout(
            &mut control,
            &mut tree,
            &(),
            &layout::Limits::new(Size::ZERO, Size::new(200.0, 200.0)),
        );
        let layout = Layout::new(tree.size);
        let window = Size::new(200.0, 200.0);
        let send = |control: &mut Tooltip<'_, Space, Space>, tree: &mut Tree, event, cursor| {
            let mut messages = Bus::<()>::new();
            let mut shell = Shell::new(&window::Headless, Waker::noop(), &mut messages);
            Widget::<(), Theme, ()>::update(
                control,
                tree,
                &event,
                layout,
                cursor,
                &(),
                &mut shell,
                &Rectangle::with_size(window),
            );
        };
        let overlays = |control: &mut Tooltip<'_, Space, Space>, tree: &mut Tree| {
            Widget::<(), Theme, ()>::overlay(
                control,
                tree,
                layout,
                &(),
                &Rectangle::with_size(window),
                Vector::ZERO,
                window,
            )
            .len()
        };
        let frame = |at| Event::Window(window::Event::RedrawRequested(at));
        let inside = mouse::Cursor::Available(Point::new(5.0, 5.0));
        let outside = mouse::Cursor::Available(Point::new(150.0, 150.0));
        let moved = |position| Event::Mouse(mouse::Event::CursorMoved { position });

        send(&mut control, &mut tree, moved(Point::new(5.0, 5.0)), inside);
        let start = Instant::now();
        send(&mut control, &mut tree, frame(start), inside);
        assert_eq!(overlays(&mut control, &mut tree), 0, "waits for the delay");

        let shown = start + Duration::from_secs(1);
        send(&mut control, &mut tree, frame(shown), inside);
        assert_eq!(overlays(&mut control, &mut tree), 1);
        for ms in (16..=1000).step_by(16) {
            send(
                &mut control,
                &mut tree,
                frame(shown + Duration::from_millis(ms)),
                inside,
            );
        }
        let state = tree.state.downcast_ref::<State>();
        assert_eq!(state.opacity.motion().value(), 1.0);

        let left = shown + Duration::from_secs(2);
        send(
            &mut control,
            &mut tree,
            moved(Point::new(150.0, 150.0)),
            outside,
        );
        send(&mut control, &mut tree, frame(left), outside);
        send(
            &mut control,
            &mut tree,
            frame(left + Duration::from_millis(16)),
            outside,
        );
        assert_eq!(overlays(&mut control, &mut tree), 1, "fading out");
        let fading = tree.state.downcast_ref::<State>().opacity.motion().value();
        assert!(fading > 0.0 && fading < 1.0);

        for ms in (32..=1000).step_by(16) {
            send(
                &mut control,
                &mut tree,
                frame(left + Duration::from_millis(ms)),
                outside,
            );
        }
        assert_eq!(overlays(&mut control, &mut tree), 0, "unmounted once faded");
    }

    #[test]
    fn fading_scales_every_color() {
        let style = fade(crate::theme::container::tooltip(&Theme::dark()), 0.5);
        let Some(iced::Background::Color(background)) = style.background else {
            panic!("the tooltip surface is a solid color");
        };
        let Some(iced::Background::Color(opaque)) =
            crate::theme::container::tooltip(&Theme::dark()).background
        else {
            unreachable!()
        };
        assert!((background.a - opaque.a * 0.5).abs() < 0.001);
    }
}
