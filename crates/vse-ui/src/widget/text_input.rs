//! Animated focus, hover, and disabled transitions for text fields.
//!
//! Finish configuring the native widget, then convert it:
//!
//! ```
//! use vse_ui::{Apply, widget::{self, AnimatedTextInput}};
//!
//! #[derive(Clone)]
//! enum Message { Edit(String) }
//!
//! let field: AnimatedTextInput<'_, Message> = widget::text_input("Name", "")
//!     .on_input(Message::Edit)
//!     .apply(AnimatedTextInput::from);
//! ```
//!
//! The conversion installs the COSMIC style. For another style, bind it
//! yourself: `Animated::bind(|animate| editor.style(animate.output_of(my_style)))`.

pub use iced::widget::text_input::*;

use super::animate::Animated;
use crate::Theme;
use crate::motion::Mix;
use crate::motion::mix_oklab;
use crate::motion::style::{mix_background, mix_border};
use iced::advanced::text;
use iced::widget::TextEditor;

/// Both fields share their style's shape, so they share its blend.
macro_rules! mix_field_style {
    ($($style:ty),+) => {$(
        impl Mix for $style {
            fn mix(&self, to: &Self, progress: f32) -> Self {
                Self {
                    background: mix_background(self.background, to.background, progress),
                    border: mix_border(self.border, to.border, progress),
                    placeholder: mix_oklab(self.placeholder, to.placeholder, progress),
                    value: mix_oklab(self.value, to.value, progress),
                    selection: mix_oklab(self.selection, to.selection, progress),
                }
            }
        }
    )+};
}

mix_field_style!(
    iced::widget::text_input::Style,
    iced::widget::text_editor::Style
);

pub type AnimatedTextInput<'a, Message> =
    Animated<TextInput<'a, Message, Theme>, iced::widget::text_input::Style>;

pub type AnimatedTextEditor<'a, Parser, Message> =
    Animated<TextEditor<'a, Parser, Message, Theme>, iced::widget::text_editor::Style>;

impl<'a, Message: Clone + 'a> From<TextInput<'a, Message, Theme>>
    for AnimatedTextInput<'a, Message>
{
    fn from(input: TextInput<'a, Message, Theme>) -> Self {
        Animated::bind(|animate| input.style(animate.output_of(crate::theme::text_input::standard)))
    }
}

impl<'a, Parser, Message> From<TextEditor<'a, Parser, Message, Theme>>
    for AnimatedTextEditor<'a, Parser, Message>
where
    Parser: text::Parser,
{
    fn from(editor: TextEditor<'a, Parser, Message, Theme>) -> Self {
        Animated::bind(|animate| {
            editor.style(animate.output_of(crate::theme::text_editor::standard))
        })
    }
}
