//! Upstream-iced presentation layer for VideoSubExtract.
#![feature(
    iter_intersperse,
    default_field_values,
    try_trait_v2,
    try_trait_v2_residual
)]

extern crate self as vse_ui;

pub use iced;
use iced::Subscription;

/// The renderer vse-ui draws with.
pub type Renderer = iced::Renderer;

/// A boxed widget, drawn with vse-ui's [`Theme`] unless told otherwise.
pub type Element<'a, Message, Theme = theme::Theme, Renderer = crate::Renderer> =
    iced::Element<'a, Message, Theme, Renderer>;

/// Iced's `Widget` extension trait, defaulting to vse-ui's [`Theme`].
///
/// Import this one instead of `iced::Widget`: `impl Widget<Message>` then
/// means a widget drawn with vse-ui's theme, and `map`, `boxed`, and
/// `explain` work as they do in Iced. Importing both makes those methods
/// ambiguous.
pub trait Widget<Message, Theme = theme::Theme, Renderer = crate::Renderer>:
    iced::advanced::Widget<Message, Theme, Renderer>
{
    /// Transforms the messages this widget produces.
    fn map<F, B>(self, f: F) -> iced::advanced::widget::Map<Self, F, Message>
    where
        Self: Sized,
        F: Fn(Message) -> B,
    {
        iced::advanced::Widget::_map(self, f)
    }

    /// Boxes this widget into an [`Element`].
    fn boxed<'a>(self) -> Element<'a, Message, Theme, Renderer>
    where
        Self: Sized + 'a,
    {
        iced::advanced::Widget::_boxed(self)
    }

    /// Draws this widget's layout, for debugging.
    fn explain(
        self,
        color: impl Into<iced::Color>,
    ) -> impl iced::advanced::Widget<Message, Theme, Renderer>
    where
        Self: Sized,
        Renderer: iced::advanced::Renderer,
    {
        iced::widget::Widget::explain(self, color)
    }
}

impl<T, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for T where
    T: iced::advanced::Widget<Message, Theme, Renderer>
{
}
pub use outcome::Outcome;
pub use theme::Theme;

pub mod components;
pub mod motion;
pub mod outcome;
pub mod shell;
pub mod theme;
pub mod widget;

/// Apply a closure to a value while preserving widget method-chain syntax.
pub trait Apply: Sized {
    fn apply<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}

impl<T> Apply for T {}

pub trait ApplyConditional: Sized {
    #[must_use]
    fn apply_if<T>(self, flag: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if flag { f(self) } else { self }
    }

    #[must_use]
    fn apply_if_some<T>(self, value: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match value {
            Some(value) => f(self, value),
            None => self,
        }
    }

    #[must_use]
    fn apply_if_ok<T, E>(self, result: Result<T, E>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match result {
            Ok(value) => f(self, value),
            Err(_) => self,
        }
    }

    #[must_use]
    fn apply_if_ok_ref<'a, T, E>(
        self,
        result: &'a Result<T, E>,
        f: impl FnOnce(Self, &'a T) -> Self,
    ) -> Self {
        match result {
            Ok(value) => f(self, value),
            Err(_) => self,
        }
    }

    #[must_use]
    fn apply_if_some_ref<'a, T>(
        self,
        option: &'a Option<T>,
        f: impl FnOnce(Self, &'a T) -> Self,
    ) -> Self {
        match option {
            Some(value) => f(self, value),
            None => self,
        }
    }
}

impl<T> ApplyConditional for T {}

/// The interface typeface, Inter, embedded so the app looks the same
/// whatever fonts the system has. It is designed and hinted for small UI
/// sizes, and has square punctuation and quotes (stylistic sets `ss07` and
/// `ss08`). Characters it lacks, such as CJK, fall back to system fonts. See
/// `fonts/README.md` for where the files come from.
///
/// Load [`FILES`](font::FILES) and make [`DEFAULT`](font::DEFAULT) the
/// application's default font:
///
/// ```ignore
/// iced::application(boot, update, view)
///     .fonts(vse_ui::font::FILES)
///     .font(vse_ui::font::DEFAULT)
/// ```
pub mod font {
    use iced::Font;
    use iced::font::Weight;

    /// Every embedded font file, under the SIL Open Font License.
    pub const FILES: [&[u8]; 3] = [
        include_bytes!("../fonts/Inter-Regular.ttf"),
        include_bytes!("../fonts/Inter-Medium.ttf"),
        include_bytes!("../fonts/Inter-SemiBold.ttf"),
    ];

    /// Body text: Inter at its regular weight.
    pub const DEFAULT: Font = Font::new("Inter");

    /// Text at 13 px and below: Inter medium. Thin regular stems wash out
    /// at small sizes; the heavier weight keeps captions crisp.
    pub const SMALL: Font = DEFAULT.weight(Weight::Medium);

    /// Headings: Inter semibold.
    pub const HEADING: Font = DEFAULT.weight(Weight::Semibold);

    /// Emphasized body text: Inter semibold.
    pub const fn semibold() -> Font {
        DEFAULT.weight(Weight::Semibold)
    }
}

pub trait Composition {
    type Message: 'static;
    type Event;
    type ViewContext<'a>
    where
        Self: 'a;
    type UpdateContext<'a>
    where
        Self: 'a;
    type SubscriptionContext<'a>
    where
        Self: 'a;

    fn view<'a>(&'a self, context: Self::ViewContext<'a>) -> impl Widget<Self::Message> + 'a;

    fn update(&mut self, message: Self::Message, context: Self::UpdateContext<'_>) -> Self::Event;

    fn subscription(&self, context: Self::SubscriptionContext<'_>) -> Subscription<Self::Message>;
}

/// ## Examples
/// # Full delegation:
/// `delegate_widget!(animated; Message, Theme, Renderer);`
///
/// # Partial delegation (e.g., custom update, delegate everything else):
///
/// ```ignore
///     delegate_widget!(
///        animated; Message, Theme, Renderer;
///        size, tag, state, diff, layout, draw, operate, mouse_interaction, overlay
///    );
/// ```
#[macro_export]
macro_rules! delegate_widget {
    ($field:ident; $Message:ty, $Theme:ty, $Renderer:ty $(,)?) => {
        delegate_widget!(
            $field; $Message, $Theme, $Renderer;
            size, tag, state, diff, layout, draw, operate, update, mouse_interaction, overlay
        );
    };

    ($field:ident; $Message:ty, $Theme:ty, $Renderer:ty; $($method:ident),+ $(,)?) => {
        $(delegate_widget!(@m $field, $Message, $Theme, $Renderer, $method);)+
    };

    (@m $f:ident, $M:ty, $T:ty, $R:ty, size) => {
        fn size(&self) -> iced::Size<iced::Length> {
            self.$f.size()
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, tag) => {
        fn tag(&self) -> iced::advanced::widget::tree::Tag {
            self.$f.tag()
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, state) => {
        fn state(&self) -> iced::advanced::widget::tree::State {
            self.$f.state()
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, diff) => {
        fn diff(&mut self, tree: &mut iced::advanced::widget::Tree) {
            self.$f.diff(tree);
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, layout) => {
        fn layout(
            &mut self,
            tree: &mut iced::advanced::widget::Tree,
            renderer: &$R,
            limits: &iced::advanced::layout::Limits,
        ) {
            self.$f.layout(tree, renderer, limits);
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, draw) => {
        fn draw(
            &self,
            tree: &iced::advanced::widget::Tree,
            renderer: &mut $R,
            theme: &$T,
            style: &iced::advanced::renderer::Style,
            layout: iced::advanced::Layout,
            cursor: iced::mouse::Cursor,
            viewport: &iced::Rectangle,
        ) {
            self.$f.draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, operate) => {
        fn operate(
            &mut self,
            tree: &mut iced::advanced::widget::Tree,
            layout: iced::advanced::Layout,
            viewport: &iced::Rectangle,
            renderer: &$R,
            operation: &mut dyn iced::advanced::widget::Operation,
        ) {
            self.$f.operate(tree, layout, viewport, renderer, operation);
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, update) => {
        fn update(
            &mut self,
            tree: &mut iced::advanced::widget::Tree,
            event: &iced::Event,
            layout: iced::advanced::Layout,
            cursor: iced::mouse::Cursor,
            renderer: &$R,
            shell: &mut iced::advanced::Shell<'_, $M>,
            viewport: &iced::Rectangle,
        ) {
            self.$f.update(tree, event, layout, cursor, renderer, shell, viewport);
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, mouse_interaction) => {
        fn mouse_interaction(
            &self,
            tree: &iced::advanced::widget::Tree,
            layout: iced::advanced::Layout,
            cursor: iced::mouse::Cursor,
            viewport: &iced::Rectangle,
            renderer: &$R,
        ) -> iced::mouse::Interaction {
            self.$f.mouse_interaction(tree, layout, cursor, viewport, renderer)
        }
    };
    (@m $f:ident, $M:ty, $T:ty, $R:ty, overlay) => {
        fn overlay<'b>(
            &'b mut self,
            tree: &'b mut iced::advanced::widget::Tree,
            layout: iced::advanced::Layout,
            renderer: &$R,
            viewport: &iced::Rectangle,
            translation: iced::Vector,
            window: iced::Size,
        ) -> Vec<iced::overlay::Element<'b, $M, $T, $R>> {
            self.$f.overlay(tree, layout, renderer, viewport, translation, window)
        }
    };
}

#[macro_export]
macro_rules! delegate_meta {
    ($field:ident $(,)?) => {
        fn is_void(&self) -> bool {
            self.$field.is_void()
        }
    };
}
