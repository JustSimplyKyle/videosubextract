//! A container that raises its content onto another COSMIC surface layer.
//!
//! COSMIC stacks surfaces: the window background, then primary surfaces such
//! as dialogs and navigation, then secondary ones inside those. A field's
//! colors depend on the surface it sits on, which style functions read from
//! [`Theme::current_container`]. This container draws its background as its
//! layer's surface, then draws its content, and any overlays the content
//! opens, with that layer as the current one.
//!
//! ```
//! use vse_ui::Widget;
//! use vse_ui::theme::Layer;
//! use vse_ui::widget::{self, layer_container};
//!
//! let panel: widget::Element<'_, ()> = layer_container(Layer::Primary, widget::text("Raised"))
//!     .padding(12)
//!     .boxed();
//! ```

use crate::delegate_widget;
use crate::theme::{Layer, Theme};
use iced::advanced::widget::{Meta, Operation, Tree};
use iced::advanced::{Layout, Shell, Widget, mouse, overlay, renderer};
use iced::widget::container::{self, Container};
use iced::{Event, Length, Padding, Rectangle, Size, Vector, alignment};

/// Draws `content` on `layer`, with that layer's surface behind it.
pub fn layer_container<'a, W>(layer: Layer, content: W) -> LayerContainer<'a, W> {
    LayerContainer {
        layer,
        container: Container::new(content).style(crate::theme::container::surface),
    }
}

/// A container whose content is drawn on a COSMIC surface layer.
pub struct LayerContainer<'a, W> {
    layer: Layer,
    container: Container<'a, W, Theme>,
}

impl<'a, W> LayerContainer<'a, W> {
    fn map(mut self, f: impl FnOnce(Container<'a, W, Theme>) -> Container<'a, W, Theme>) -> Self {
        self.container = f(self.container);
        self
    }

    #[must_use]
    pub fn padding(self, padding: impl Into<Padding>) -> Self {
        self.map(|container| container.padding(padding))
    }
    #[must_use]
    pub fn width(self, width: impl Into<Length>) -> Self {
        self.map(|container| container.width(width))
    }
    #[must_use]
    pub fn height(self, height: impl Into<Length>) -> Self {
        self.map(|container| container.height(height))
    }
    #[must_use]
    pub fn align_x(self, alignment: impl Into<alignment::Horizontal>) -> Self {
        self.map(|container| container.align_x(alignment))
    }
    #[must_use]
    pub fn align_y(self, alignment: impl Into<alignment::Vertical>) -> Self {
        self.map(|container| container.align_y(alignment))
    }
    #[must_use]
    pub fn clip(self, clip: bool) -> Self {
        self.map(|container| container.clip(clip))
    }
    /// Replaces the surface background. The style function already sees
    /// this container's layer as the current one.
    #[must_use]
    pub fn style(self, style: impl Fn(&Theme) -> container::Style + 'a) -> Self {
        self.map(|container| container.style(style))
    }
}

impl<W> Meta for LayerContainer<'_, W> {}

impl<'a, Message, Renderer, W> Widget<Message, Theme, Renderer> for LayerContainer<'a, W>
where
    // Overlays are re-wrapped in boxes that live as long as the container.
    Message: 'a,
    Renderer: renderer::Renderer + 'a,
    W: Widget<Message, Theme, Renderer>,
{
    delegate_widget!(
        container; Message, Theme, Renderer;
        size, tag, state, diff, layout, operate, update, mouse_interaction
    );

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
        self.container.draw(
            tree,
            renderer,
            &theme.with_layer(self.layer),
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
        let layer = self.layer;
        self.container
            .overlay(tree, layout, renderer, viewport, translation, window)
            .into_iter()
            .map(|inner| on_layer(layer, inner))
            .collect()
    }
}

/// Keeps an overlay, such as a dropdown's menu, on the layer that opened it.
fn on_layer<'a, Message, Renderer>(
    layer: Layer,
    inner: overlay::Element<'a, Message, Theme, Renderer>,
) -> overlay::Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Renderer: renderer::Renderer + 'a,
{
    overlay::Element::new(Box::new(Layered { layer, inner }))
}

struct Layered<'a, Message, Renderer> {
    layer: Layer,
    inner: overlay::Element<'a, Message, Theme, Renderer>,
}

impl<'a, Message, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for Layered<'a, Message, Renderer>
where
    Message: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        self.inner
            .as_overlay()
            .draw(renderer, &theme.with_layer(self.layer), style, cursor);
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.inner.as_overlay_mut().operate(renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        self.inner
            .as_overlay_mut()
            .update(event, cursor, renderer, shell);
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        self.inner.as_overlay().mouse_interaction(cursor, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let layer = self.layer;
        self.inner
            .as_overlay_mut()
            .overlay(renderer)
            .into_iter()
            .map(|inner| on_layer(layer, inner))
            .collect()
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Color;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn content_draws_on_the_container_layer() {
        let seen = Rc::new(Cell::new(None));
        let probe = seen.clone();
        let content = Container::new(iced::widget::Space::new().width(10).height(10)).style(
            move |theme: &Theme| {
                probe.set(Some(theme.layer()));
                container::Style::default()
            },
        );
        let mut control = layer_container(Layer::Primary, content);
        fn new_tree<W: Widget<(), Theme, ()>>(widget: &W) -> Tree {
            Tree::new(widget)
        }
        let mut tree = new_tree(&control);
        Widget::<(), Theme, ()>::diff(&mut control, &mut tree);
        Widget::<(), Theme, ()>::layout(
            &mut control,
            &mut tree,
            &(),
            &iced::advanced::layout::Limits::new(Size::ZERO, Size::new(100.0, 100.0)),
        );
        Widget::<(), Theme, ()>::draw(
            &control,
            &tree,
            &mut (),
            &Theme::dark(),
            &renderer::Style {
                text_color: Color::WHITE,
            },
            Layout::new(tree.size),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(Size::new(100.0, 100.0)),
        );
        assert_eq!(seen.get(), Some(Layer::Primary));
    }
}
