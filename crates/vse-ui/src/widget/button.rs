//! COSMIC button builders. Buttons always animate their style transitions.

use std::marker::PhantomData;

use super::animate::{Animatable, Animated, Binding};
use crate::motion::{Mix, mix_oklab};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
pub use iced::widget::button::*;
use iced::{Background, Element, Event, Length, Padding, Rectangle, Size, Theme, Vector};
use springs::SpringConfig;

pub fn button<'a, Message, W>(content: W) -> Button<'a, Message, W>
where
    Message: Clone + 'a,
    W: Widget<Message, Theme, iced::Renderer>,
{
    Button::new(content)
}

/// Iced's button with COSMIC styling and an animated style.
pub struct Button<'a, Message, W = Element<'a, Message>, Renderer = iced::Renderer> {
    animated: Animated<iced::widget::Button<'a, Message, W, Theme>, Style>,
    renderer: PhantomData<fn() -> Renderer>,
}

impl<'a, Message, W, Renderer> Button<'a, Message, W, Renderer>
where
    Message: Clone + 'a,
    W: Widget<Message, Theme, Renderer>,
    Renderer: renderer::Renderer,
{
    pub fn new(content: W) -> Self {
        Self {
            animated: Animated::new(iced::widget::Button::new(content), Binding::default()),
            renderer: PhantomData,
        }
        .style(crate::theme::button::standard)
    }

    fn map_inner(
        mut self,
        f: impl FnOnce(
            iced::widget::Button<'a, Message, W, Theme>,
        ) -> iced::widget::Button<'a, Message, W, Theme>,
    ) -> Self {
        self.animated = self.animated.map_inner(f);
        self
    }

    #[must_use]
    pub fn width(self, width: impl Into<Length>) -> Self {
        self.map_inner(|inner| inner.width(width))
    }
    #[must_use]
    pub fn height(self, height: impl Into<Length>) -> Self {
        self.map_inner(|inner| inner.height(height))
    }
    #[must_use]
    pub fn padding(self, padding: impl Into<Padding>) -> Self {
        self.map_inner(|inner| inner.padding(padding))
    }
    #[must_use]
    pub fn clip(self, clip: bool) -> Self {
        self.map_inner(|inner| inner.clip(clip))
    }
    #[must_use]
    pub fn on_press(self, message: Message) -> Self {
        self.map_inner(|inner| inner.on_press(message))
    }
    #[must_use]
    pub fn on_press_maybe(self, message: Option<Message>) -> Self {
        self.map_inner(|inner| inner.on_press_maybe(message))
    }
    #[must_use]
    pub fn on_press_with(self, callback: impl Fn() -> Message + 'a) -> Self {
        self.map_inner(|inner| inner.on_press_with(callback))
    }
    #[must_use]
    pub fn on_press_maybe_with(self, callback: Option<impl Fn() -> Message + 'a>) -> Self {
        self.map_inner(|inner| inner.on_press_maybe_with(callback))
    }
    #[must_use]
    pub fn with_config(mut self, spring: SpringConfig) -> Self {
        self.animated = self.animated.with_config(spring);
        self
    }
    /// Sets the target appearance; the displayed style springs toward it.
    #[must_use]
    pub fn style(self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self {
        let binding = self.animated.binding().clone();
        self.map_inner(|inner| inner.style(move |theme, status| binding.resolve(style(theme, status))))
    }
    #[must_use]
    pub fn class(self, class: impl Into<StyleFn<'a, Theme>>) -> Self {
        self.style(class.into())
    }
}

impl<Message, W, Renderer> Meta for Button<'_, Message, W, Renderer>
where
    W: Meta,
{
    fn is_void(&self) -> bool {
        self.animated.is_void()
    }
}

impl<'a, Message, W, Renderer> Widget<Message, Theme, Renderer>
    for Button<'a, Message, W, Renderer>
where
    Message: Clone + 'a,
    W: Widget<Message, Theme, Renderer>,
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        self.animated.size()
    }

    fn tag(&self) -> tree::Tag {
        self.animated.tag()
    }

    fn state(&self) -> tree::State {
        self.animated.state()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.animated.diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.animated.layout(tree, renderer, limits);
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
        self.animated
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.animated
            .operate(tree, layout, viewport, renderer, operation);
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
        self.animated
            .update(tree, event, layout, cursor, renderer, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.animated
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.animated
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

impl Mix for Style {
    fn mix(&self, to: &Self, progress: f32) -> Self {
        let background = match (self.background, to.background) {
            (Some(Background::Color(from)), Some(Background::Color(to))) => {
                Some(mix_oklab(from, to, progress).into())
            }
            (None, Some(Background::Color(to))) => {
                Some(mix_oklab(to.scale_alpha(0.0), to, progress).into())
            }
            (Some(Background::Color(from)), None) => {
                Some(mix_oklab(from, from.scale_alpha(0.0), progress).into())
            }
            _ => to.background,
        };
        Self {
            background,
            text_color: mix_oklab(self.text_color, to.text_color, progress),
            border: iced::Border {
                color: mix_oklab(self.border.color, to.border.color, progress),
                ..to.border
            },
            shadow: iced::Shadow {
                color: mix_oklab(self.shadow.color, to.shadow.color, progress),
                ..to.shadow
            },
            ..*to
        }
    }
}

impl<'a, Message, W, Renderer> Animatable for Button<'a, Message, W, Renderer>
where
    Message: Clone + 'a,
    W: Widget<Message, Theme, Renderer>,
    Renderer: renderer::Renderer,
{
    type Value = Style;
    type Widget = iced::widget::Button<'a, Message, W, Theme>;

    fn into_animated(self) -> Animated<Self::Widget, Self::Value> {
        self.animated
    }
}

impl<'a, Message: Clone + 'a, W> From<iced::widget::Button<'a, Message, W>>
    for Animated<iced::widget::Button<'a, Message, W>, iced::widget::button::Style>
{
    fn from(button: iced::widget::Button<'a, Message, W>) -> Self {
        Animated::bind(|animate| button.style(animate.wrap(crate::theme::button::standard)))
    }
}
