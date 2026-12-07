//! A minimal animated switch driven by Iced's `transition` widget.
//!
//! The parent owns only the boolean; the widget tree owns the spring and its
//! frames.
//! See it on the Controls page of `cargo run -p vse-ui --example gallery`.
//! This example handles pointer and touch input; keyboard focus is not implemented.

use crate::Widget as _;
use crate::motion::{Motions, mix_oklab, presets};
use crate::widget::Animated;
use crate::{Element, Theme};
use iced::advanced::{Widget, renderer};
use iced::widget::{Space, button, container, row, stack, transition};
use iced::{Border, Color, Fill};
use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;

#[derive(Default, Clone, Copy)]
pub struct Size {
    width: f32 = 46.0,
    height: f32 = 28.0,
    inset: f32 = 3.0,
}

impl Size {
    pub fn small() -> Self {
        let default = Self::default();
        Self {
            width: default.width * 0.75,
            height: default.height * 0.75,
            inset: default.inset * 0.75,
        }
    }
    pub fn large() -> Self {
        let default = Self::default();
        Self {
            width: default.width * 1.25,
            height: default.height * 1.25,
            inset: default.inset * 1.25,
        }
    }
    const fn thumb_size(&self) -> f32 {
        2.0_f32.mul_add(-self.inset, self.height)
    }
    const fn track_width(&self) -> f32 {
        2.0_f32.mul_add(-self.inset, self.width) - self.thumb_size()
    }
}

/// Creates a switch. Without an `on_toggle` callback it is disabled.
pub fn switch<'a, Message: 'static, Renderer: renderer::Renderer + 'static>(
    is_enabled: bool,
) -> Switch<'a, Message, Renderer> {
    Switch {
        is_enabled,
        on_toggle: None,
        spring_config: crate::motion::presets::gentle(),
        size: Default::default(),
        renderer: PhantomData,
    }
}

/// An interruptible switch whose track color interpolates in Oklab.
pub struct Switch<'a, Message, Renderer = iced::Renderer> {
    is_enabled: bool,
    on_toggle: Option<crate::components::MessageEmitter<'a, bool, Message>>,
    spring_config: springs::SpringConfig,
    size: Size,
    renderer: PhantomData<fn() -> Renderer>,
}

impl<'a, Message: 'static, Renderer: renderer::Renderer + 'static> Switch<'a, Message, Renderer> {
    /// Emits the new logical value immediately when clicked or touched.
    #[must_use]
    pub fn on_toggle(mut self, callback: impl Fn(bool) -> Message + 'a) -> Self {
        self.on_toggle = Some(Rc::new(callback));
        self
    }
    /// Choose the thumb's spring preset; bouncy presets overshoot into the
    /// track's padding. The track color always uses a critically damped
    /// spring. Changes apply on the next frame, keeping the thumb's motion.
    #[must_use]
    pub fn with_config(mut self, config: springs::SpringConfig) -> Self {
        self.spring_config = config;
        self
    }
    #[must_use]
    pub fn with_size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn build(self) -> impl Widget<Message, Theme, Renderer> + 'a {
        let Self {
            is_enabled,
            on_toggle,
            spring_config,
            size,
            ..
        } = self;
        let target = if is_enabled { 1.0 } else { 0.0 };

        transition(
            [(target, spring_config), (target, presets::snappy())],
            // Mount at the incoming value rather than animating from zero.
            move || Motions::new([target, target]),
            move |Motions([thumb, color]): &Motions<2>, _| {
                let thumb = thumb.value();
                let color = color.value();
                let Some(on_toggle) = on_toggle.clone() else {
                    return track(size, thumb, color, false, None).boxed();
                };

                // The button reports its status only to its style function, which
                // runs before its content draws, so the hint can read it from here.
                let hovered = Rc::new(Cell::new(false));
                button(track(
                    size,
                    thumb,
                    color,
                    true,
                    Some(hint(size, thumb, hovered.clone())),
                ))
                .padding(0)
                .on_press(())
                .style(move |_, current| {
                    hovered.set(matches!(
                        current,
                        button::Status::Hovered | button::Status::Pressed
                    ));
                    button::Style::default()
                })
                .map(move |()| on_toggle(!is_enabled))
                .boxed()
            },
        )
    }
}

/// The track with its thumb at `thumb` progress and its color blended in Oklab
/// at `color` progress. The thumb may overshoot into the padding, but never
/// past the track's edge. An optional `hint` is layered between the track and
/// the thumb.
fn track<'a, Message: 'a, Renderer: renderer::Renderer + 'a>(
    size: Size,
    thumb: f32,
    color: f32,
    interactive: bool,
    hint: Option<Element<'a, Message, Theme, Renderer>>,
) -> impl Widget<Message, Theme, Renderer> + 'a {
    // libcosmic dims a disabled toggler to half opacity.
    let alpha = if interactive { 1.0 } else { 0.5 };

    let knob = container(Space::new())
        .width(size.thumb_size())
        .height(size.thumb_size())
        .style(move |theme: &Theme| container::Style {
            background: Some(crate::theme::toggler::knob(theme).scale_alpha(alpha).into()),
            border: Border {
                radius: (size.thumb_size() / 2.0).into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    let offset = size
        .track_width()
        .mul_add(thumb, size.inset)
        .clamp(0.0, 2.0f32.mul_add(size.inset, size.track_width()));
    let content = row![Space::new().width(offset), knob]
        .width(Fill)
        .height(Fill)
        .align_y(iced::Alignment::Center);
    container(stack(hint.into_iter().chain([content.boxed()])))
        .width(size.width)
        .height(size.height)
        .style(move |theme: &Theme| container::Style {
            background: Some(
                // libcosmic's toggler colors: a fixed neutral when off, the
                // accent when on.
                mix_oklab(
                    crate::theme::toggler::off_track(theme),
                    crate::theme::color(theme.cosmic().accent.base),
                    color.clamp(0.0, 1.0),
                )
                .scale_alpha(alpha)
                .into(),
            ),
            border: Border {
                radius: (size.height / 2.0).into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
}

/// A translucent circle behind the thumb that fades in while `hovered`.
fn hint<'a, Message: 'a, Renderer: renderer::Renderer + 'a>(
    size: Size,
    thumb: f32,
    hovered: Rc<Cell<bool>>,
) -> Element<'a, Message, Theme, Renderer> {
    let circle = Animated::bind(|animate| {
        let color = animate.output_of_unary(move |_: &Theme| {
            Color::WHITE.scale_alpha(if hovered.get() { 0.35 } else { 0.0 })
        });
        container(Space::new())
            .width(size.height)
            .height(size.height)
            .style(move |theme| container::Style {
                background: Some(color(theme).into()),
                border: Border {
                    radius: (size.height / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
    });

    let offset = (size.track_width() * thumb).clamp(0.0, size.track_width());
    row![Space::new().width(offset), circle]
        .width(Fill)
        .height(Fill)
        .align_y(iced::Alignment::Center)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::shell::{Bus, Waker};
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Shell, layout, mouse};
    use iced::{
        Event, Point, Rectangle,
        time::{Duration, Instant},
        window,
    };

    type Control = crate::Element<'static, bool, Theme, ()>;

    fn send(
        control: &mut Control,
        tree: &mut Tree,
        event: Event,
    ) -> (window::RedrawRequest, Vec<bool>) {
        let mut messages = Bus::new();
        let mut shell = Shell::new(&window::Headless, Waker::noop(), &mut messages);
        control.update(
            tree,
            &event,
            Layout::new(tree.size),
            mouse::Cursor::Available(Point::new(5.0, 5.0)),
            &(),
            &mut shell,
            &Rectangle::with_size(iced::Size::new(100.0, 100.0)),
        );
        let redraw = shell.redraw_request();
        drop(shell);
        (
            redraw,
            messages.drain().map(|(message, _)| message).collect(),
        )
    }

    fn reconcile(control: &mut Control, tree: &mut Tree) {
        tree.diff(control);
        control.layout(
            tree,
            &(),
            &layout::Limits::new(iced::Size::ZERO, iced::Size::new(100.0, 100.0)),
        );
    }

    fn frame(now: Instant) -> Event {
        Event::Window(window::Event::RedrawRequested(now))
    }

    /// Animated styles resolve while drawing, as after each frame of a real
    /// event loop.
    fn draw(control: &Control, tree: &Tree) {
        control.draw(
            tree,
            &mut (),
            &Theme::light(),
            &renderer::Style::default(),
            Layout::new(tree.size),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(iced::Size::new(100.0, 100.0)),
        );
    }

    #[test]
    fn mounts_settled_animates_changes_and_redraws_stop() {
        let now = Instant::now();
        let mut control: Control = switch(true).on_toggle(|value| value).build().boxed();
        let mut tree = Tree::new(&control);
        reconcile(&mut control, &mut tree);
        draw(&control, &tree);
        // Initially mounted switches start at their supplied value.
        let (redraw, _) = send(&mut control, &mut tree, frame(now));
        assert!(matches!(redraw, window::RedrawRequest::Wait));

        control = switch(false).on_toggle(|value| value).build().boxed();
        reconcile(&mut control, &mut tree);
        let (redraw, _) = send(
            &mut control,
            &mut tree,
            frame(now + Duration::from_millis(16)),
        );
        assert!(!matches!(redraw, window::RedrawRequest::Wait));
        draw(&control, &tree);
        send(&mut control, &mut tree, frame(now + Duration::from_secs(5)));
        draw(&control, &tree);
        let (redraw, _) = send(&mut control, &mut tree, frame(now + Duration::from_secs(6)));
        assert!(matches!(redraw, window::RedrawRequest::Wait));
    }

    #[test]
    fn presses_emit_the_toggled_value_only_when_interactive() {
        for (control, expected) in [
            (
                switch(false).on_toggle(|value| value).build().boxed(),
                vec![true],
            ),
            (switch(false).build().boxed(), vec![]),
        ] {
            let mut sim: iced_test::Simulator<'_, bool, Theme> = iced_test::Simulator::new(control);
            sim.point_at(Point::new(10.0, 10.0));
            sim.simulate(iced_test::simulator::click());
            assert_eq!(sim.drain().collect::<Vec<_>>(), expected);
        }
    }
}
