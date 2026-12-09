//! Upstream Iced widget re-exports and the home for COSMIC-look components.

pub use iced::widget::*;
// Iced's versions default to Iced's theme; these default to ours.
pub use crate::{Element, Widget};

// Iced's widget types default their `Theme` parameter to Iced's theme. These
// aliases shadow them so that naming a type, such as `Container<'_, W>`,
// means a widget drawn with vse-ui's theme.
pub type Text<'a, Theme = crate::Theme> = iced::widget::Text<'a, Theme>;
pub type Container<'a, W, Theme = crate::Theme> = iced::widget::Container<'a, W, Theme>;
pub type Scrollable<'a, Message, W = Element<'a, Message>, Theme = crate::Theme> =
    iced::widget::Scrollable<'a, Message, W, Theme>;
pub type TextInput<'a, Message, Theme = crate::Theme> = iced::widget::TextInput<'a, Message, Theme>;
pub type TextEditor<'a, Parser, Message, Theme = crate::Theme, Renderer = crate::Renderer> =
    iced::widget::TextEditor<'a, Parser, Message, Theme, Renderer>;
pub type PickList<'a, T, L, V, Message, Theme = crate::Theme> =
    iced::widget::PickList<'a, T, L, V, Message, Theme>;
pub type Slider<'a, T, Message, Theme = crate::Theme> = iced::widget::Slider<'a, T, Message, Theme>;
pub type VerticalSlider<'a, T, Message, Theme = crate::Theme> =
    iced::widget::VerticalSlider<'a, T, Message, Theme>;
pub type ProgressBar<'a, Theme = crate::Theme> = iced::widget::ProgressBar<'a, Theme>;
pub type Rule<'a, Theme = crate::Theme> = iced::widget::Rule<'a, Theme>;
pub type Toggler<'a, Message, Theme = crate::Theme> = iced::widget::Toggler<'a, Message, Theme>;
pub type Checkbox<'a, Message, Theme = crate::Theme, Renderer = crate::Renderer> =
    iced::widget::Checkbox<'a, Message, Theme, Renderer>;
pub type Radio<'a, Message, Theme = crate::Theme> = iced::widget::Radio<'a, Message, Theme>;
pub type Svg<'a, Theme = crate::Theme> = iced::widget::Svg<'a, Theme>;
pub type Float<'a, W, Theme = crate::Theme> = iced::widget::Float<'a, W, Theme>;
pub use iced::widget::{canvas, image, text_editor};

pub mod switch;
pub use switch::{Switch, switch};

pub mod dialog;
pub use dialog::{Dialog, dialog};

pub mod button;
pub use button::{Button, button};

pub mod animate;
pub use animate::{Animatable, Animate, Animated, animate};

pub mod dropdown;
pub use dropdown::AnimatedDropdown;

pub mod text_input;
pub use text_input::{AnimatedTextEditor, AnimatedTextInput};

pub mod slider;
pub use slider::AnimatedSlider;

pub mod scrollable;
pub use scrollable::AnimatedScrollable;

pub mod progress_bar;
pub use progress_bar::{SmoothProgressBar, smooth_progress_bar};

pub mod tooltip;

pub mod layer_container;
pub use layer_container::{LayerContainer, layer_container};

pub mod adaptive;
pub use adaptive::{Breakpoint, Viewport, adaptive};

pub mod bottom_sheet;

pub mod pager;

pub mod keep_alive;
pub use bottom_sheet::{BottomSheet, bottom_sheet};
pub use keep_alive::{KeepAlive, keep_alive};

pub mod swipe_helper;
pub use swipe_helper::{SwipeHelper, swipe_helper};

pub mod kinetic_scrollable;
pub use kinetic_scrollable::{KineticScrollable, kinetic_scrollable};

pub use freedesktop_icon_assets::icon;
pub use tooltip::{Tooltip, tooltip};

pub fn icon_button<'a, Message, W>(content: W) -> Button<'a, Message, W>
where
    Message: Clone + 'a,
    W: iced::advanced::Widget<Message, crate::Theme, iced::Renderer>,
{
    button(content).style(crate::theme::button::icon)
}

#[macro_export]
macro_rules! icon_button {
    ($x: expr) => {
        $crate::widget::button($crate::widget::icon!($x)).style($crate::theme::button::icon)
    };
}

pub fn scrollable<'a, Message, W, Theme>(
    content: W,
) -> iced::widget::Scrollable<'a, Message, W, Theme>
where
    Theme: scrollable::Catalog + 'a,
{
    iced::widget::scrollable(content).spacing(crate::theme::spacing().space_xs)
}

/// Creates a slider at libcosmic's height, which fits its 26 px handle.
/// Iced's default height of 16 px would let the handle spill outside.
pub fn slider<'a, T, Message>(
    range: std::ops::RangeInclusive<T>,
    value: T,
    on_change: impl Fn(T) -> Message + 'a,
) -> Slider<'a, T, Message>
where
    T: Copy + PartialOrd,
    Message: Clone,
{
    iced::widget::slider(range, value, on_change).height(26)
}

/// Creates a text input using the COSMIC settings-control appearance.
pub fn text_input<'a, Message: Clone>(
    placeholder: impl iced::widget::text::IntoFragment<'a>,
    value: impl iced::widget::text::IntoFragment<'a>,
) -> iced::widget::TextInput<'a, Message, crate::Theme> {
    iced::widget::text_input(placeholder, value).style(crate::theme::text_input::standard)
}

pub fn dropdown<'a, Message: Clone + 'a>(
    options: Vec<impl Into<String>>,
    selected: Option<usize>,
    on_select: impl Fn(usize) -> Message + 'a,
) -> iced::widget::PickList<'a, String, Vec<String>, String, Message, crate::Theme> {
    let options = options.into_iter().map(Into::into).collect::<Vec<_>>();
    let selected = selected.and_then(|index| options.get(index).cloned());
    let indexes = options.clone();
    iced::widget::pick_list(selected, options, String::clone)
        .on_select(move |value| {
            on_select(
                indexes
                    .iter()
                    .position(|candidate| candidate == &value)
                    .unwrap_or_default(),
            )
        })
        .width(iced::Length::Fill)
        .style(crate::theme::pick_list::standard)
}

/// A compact value control with decrement and increment buttons.
pub fn spin_button<'a, T, Message>(
    label: impl Into<std::borrow::Cow<'a, str>>,
    _name: impl Into<std::borrow::Cow<'a, str>>,
    value: T,
    step: T,
    min: T,
    max: T,
    on_press: impl Fn(T) -> Message + 'a,
) -> impl crate::Widget<Message> + 'a
where
    T: Copy + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + PartialOrd + 'a,
    Message: Clone + 'a,
{
    let value = if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    };
    let decrement = if value < min + step {
        min
    } else {
        value - step
    };
    let increment = if value > max - step {
        max
    } else {
        value + step
    };

    let decrement_button = button(icon!("list-remove-symbolic"))
        .padding(6)
        .style(crate::theme::button::icon);
    let decrement_button = if value > min {
        decrement_button.on_press(on_press(decrement))
    } else {
        decrement_button
    };

    let increment_button = button(icon!("list-add-symbolic"))
        .padding(6)
        .style(crate::theme::button::icon);
    let increment_button = if value < max {
        increment_button.on_press(on_press(increment))
    } else {
        increment_button
    };

    iced::widget::row![
        decrement_button,
        iced::widget::container(iced::widget::text(label.into()))
            .center_x(48)
            .center_y(28),
        increment_button,
    ]
    .align_y(iced::Alignment::Center)
}

pub mod segmented_button {
    use indexmap::IndexMap;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Entity(pub(crate) u64);

    pub struct SingleSelectModel<T> {
        entries: IndexMap<Entity, Entry<T>>,
        active: Entity,
    }

    /// The builder has no entries and no active selection yet.
    pub struct MissingActiveWithoutEntry;

    /// The builder has entries, but none has been selected as active yet.
    pub struct MissingActiveWithEntries {
        first: Entity,
    }

    /// The builder has an active entry and can produce a model.
    pub struct HasActive {
        active: Entity,
    }

    /// Builds a [`SingleSelectModel`] with at least one active entry.
    ///
    /// The `State` parameter tracks construction: [`build`](Self::build) is
    /// available only after an entry is selected with [`active`](Self::active)
    /// or [`with_first_as_active`](Self::with_first_as_active).
    ///
    /// For a fixed set of entries, [`from_array`](Self::from_array) checks at
    /// compile time that the array is nonempty:
    ///
    /// ```
    /// use vse_ui::widget::segmented_button::SingleSelectModelBuilder;
    ///
    /// let model = SingleSelectModelBuilder::from_array([
    ///     ("Original", 0),
    ///     ("Converted", 1),
    /// ])
    /// .with_first_as_active()
    /// .build();
    /// assert_eq!(*model.active_data(), 0);
    /// ```
    ///
    /// Entries can also be added one at a time:
    ///
    /// ```
    /// use vse_ui::widget::segmented_button::SingleSelectModelBuilder;
    ///
    /// let model = SingleSelectModelBuilder::new()
    ///     .insert("Original", 0)
    ///     .insert("Converted", 1)
    ///     .with_first_as_active()
    ///     .build();
    /// assert_eq!(*model.active_data(), 0);
    /// ```
    pub struct SingleSelectModelBuilder<T, State = MissingActiveWithoutEntry> {
        next: u64,
        entries: IndexMap<Entity, Entry<T>>,
        state: State,
    }

    impl<T> SingleSelectModelBuilder<T, MissingActiveWithoutEntry> {
        /// Creates an empty builder. Add an active entry before calling `build`.
        pub fn new() -> Self {
            Self {
                next: 0,
                entries: IndexMap::new(),
                state: MissingActiveWithoutEntry,
            }
        }

        /// Adds the first entry and marks it active.
        #[must_use]
        pub fn active(
            mut self,
            text: impl Into<String>,
            data: T,
        ) -> SingleSelectModelBuilder<T, HasActive> {
            let id = Entity(self.next);
            self.next += 1;
            self.entries.shift_insert(
                0,
                id,
                Entry {
                    text: text.into(),
                    data,
                },
            );
            SingleSelectModelBuilder {
                next: self.next,
                entries: self.entries,
                state: HasActive { active: id },
            }
        }

        /// Adds a fixed, nonempty array of `(label, data)` pairs in order.
        /// Call [`with_first_as_active`](Self::with_first_as_active) to select
        /// its first entry before building the model.
        ///
        /// An empty array fails to compile:
        ///
        /// ```compile_fail
        /// use vse_ui::widget::segmented_button::SingleSelectModelBuilder;
        ///
        /// let _ = SingleSelectModelBuilder::<u8>::from_array([] as [(String, u8); 0]);
        /// ```
        pub fn from_array<S: Into<String>, const N: usize>(
            items: [(S, T); N],
        ) -> SingleSelectModelBuilder<T, MissingActiveWithEntries> {
            const { assert!(N > 0, "single select models need at least one entry") };

            let mut builder = Self::new();
            for (text, data) in items {
                let id = Entity(builder.next);
                builder.next += 1;
                builder.entries.insert(
                    id,
                    Entry {
                        text: text.into(),
                        data,
                    },
                );
            }
            SingleSelectModelBuilder {
                next: builder.next,
                entries: builder.entries,
                state: MissingActiveWithEntries { first: Entity(0) },
            }
        }
    }

    impl<T> SingleSelectModelBuilder<T, MissingActiveWithEntries> {
        /// Selects the first inserted entry as active.
        #[must_use]
        pub fn with_first_as_active(self) -> SingleSelectModelBuilder<T, HasActive> {
            SingleSelectModelBuilder {
                next: self.next,
                entries: self.entries,
                state: HasActive {
                    active: self.state.first,
                },
            }
        }
    }

    impl<T> Default for SingleSelectModelBuilder<T, MissingActiveWithoutEntry> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<T> SingleSelectModelBuilder<T, MissingActiveWithoutEntry> {
        /// Adds the first entry without selecting it yet.
        #[must_use]
        pub fn insert(
            mut self,
            text: impl Into<String>,
            data: T,
        ) -> SingleSelectModelBuilder<T, MissingActiveWithEntries> {
            let id = Entity(self.next);
            self.next += 1;
            self.entries.insert(
                id,
                Entry {
                    text: text.into(),
                    data,
                },
            );
            SingleSelectModelBuilder {
                next: self.next,
                entries: self.entries,
                state: MissingActiveWithEntries { first: id },
            }
        }
    }
    impl<T> SingleSelectModelBuilder<T, MissingActiveWithEntries> {
        /// Appends another entry while leaving the first entry available for selection.
        #[must_use]
        pub fn insert(mut self, text: impl Into<String>, data: T) -> Self {
            let id = Entity(self.next);
            self.next += 1;
            self.entries.insert(
                id,
                Entry {
                    text: text.into(),
                    data,
                },
            );
            self
        }
    }

    impl<T> SingleSelectModelBuilder<T, HasActive> {
        /// Appends an entry without changing the active selection.
        #[must_use]
        pub fn insert(mut self, text: impl Into<String>, data: T) -> Self {
            let id = Entity(self.next);
            self.next += 1;
            self.entries.insert(
                id,
                Entry {
                    text: text.into(),
                    data,
                },
            );
            self
        }

        /// Finishes the builder with its selected active entry.
        pub fn build(self) -> SingleSelectModel<T> {
            SingleSelectModel {
                entries: self.entries,
                active: self.state.active,
            }
        }
    }

    pub struct Entry<T> {
        text: String,
        data: T,
    }

    impl<T> Entry<T> {
        pub fn text(&self) -> &str {
            &self.text
        }
        pub const fn data(&self) -> &T {
            &self.data
        }
    }

    impl<T: PartialEq> SingleSelectModel<T> {
        pub fn activate_value(&mut self, value: &T) {
            let active = self
                .entries()
                .iter()
                .find_map(|(id, entry)| (entry.data() == value).then_some(*id));
            if let Some(active) = active {
                self.activate(active);
            }
        }
    }

    impl<T> SingleSelectModel<T> {
        pub fn activate(&mut self, id: Entity) {
            if self.entries.contains_key(&id) {
                self.active = id;
            }
        }
        pub const fn active(&self) -> Entity {
            self.active
        }
        pub fn active_data(&self) -> &T {
            &self.entries[&self.active].data
        }
        pub fn text_set(&mut self, id: Entity, text: impl Into<String>) {
            self.entries[&id].text = text.into();
        }
        pub const fn entries(&self) -> &IndexMap<Entity, Entry<T>> {
            &self.entries
        }

        /// The entry after the active one, or `None` when the last is active.
        pub fn next_entity(&self) -> Option<Entity> {
            let index = self.entries.get_index_of(&self.active)?;
            self.entries.get_index(index + 1).map(|(id, _)| *id)
        }

        /// The entry before the active one, or `None` when the first is active.
        pub fn previous_entity(&self) -> Option<Entity> {
            let index = self.entries.get_index_of(&self.active)?;
            self.entries
                .get_index(index.checked_sub(1)?)
                .map(|(id, _)| *id)
        }

        /// Activates the next entry, stopping at the last one. Returns whether
        /// the selection changed.
        ///
        /// ```
        /// use vse_ui::widget::segmented_button::SingleSelectModelBuilder;
        ///
        /// let mut model = SingleSelectModelBuilder::from_array([("A", 0), ("B", 1)])
        ///     .with_first_as_active()
        ///     .build();
        /// assert!(model.activate_next());
        /// assert!(!model.activate_next());
        /// assert_eq!(*model.active_data(), 1);
        /// assert!(model.activate_previous());
        /// assert!(model.is_first());
        /// ```
        pub fn activate_next(&mut self) -> bool {
            self.next_entity().map(|id| self.active = id).is_some()
        }

        /// Activates the previous entry, stopping at the first one. Returns
        /// whether the selection changed.
        pub fn activate_previous(&mut self) -> bool {
            self.previous_entity().map(|id| self.active = id).is_some()
        }

        pub fn is_first(&self) -> bool {
            self.previous_entity().is_none()
        }

        pub fn is_last(&self) -> bool {
            self.next_entity().is_none()
        }
    }
}

pub mod segmented_control {
    use crate::Apply;

    use super::button;
    use super::segmented_button::{Entity, SingleSelectModel};
    use crate::Widget;
    use iced::widget::{row, text};

    pub const fn horizontal<T>(model: &SingleSelectModel<T>) -> SegmentedControlBuilder<'_, T> {
        SegmentedControlBuilder { model, fill: false }
    }

    pub struct SegmentedControlBuilder<'a, T> {
        model: &'a SingleSelectModel<T>,
        fill: bool,
    }

    impl<'a, T> SegmentedControlBuilder<'a, T> {
        /// Makes every segment share the available horizontal space equally.
        #[must_use]
        pub const fn fill(mut self) -> Self {
            self.fill = true;
            self
        }

        pub fn on_activate<Message: 'static>(
            self,
            f: impl Fn(Entity) -> Message + 'a,
        ) -> impl Widget<Message> + 'a {
            let labels = self.model.entries();
            let active = self.model.active();
            let last = labels.len().saturating_sub(1);
            let fill = self.fill;
            labels
                .into_iter()
                .enumerate()
                .map(move |(index, (id, entry))| {
                    let button = button(text(entry.text()))
                        .on_press(*id)
                        .padding([6, 14])
                        .style(move |theme, status| {
                            crate::theme::segmented_button(
                                theme,
                                status,
                                active == *id,
                                index == 0,
                                index == last,
                            )
                        });
                    if fill {
                        button.width(iced::Fill)
                    } else {
                        button
                    }
                })
                .apply(row)
                .spacing(1)
                .width(if fill {
                    iced::Length::Fill
                } else {
                    iced::Length::Shrink
                })
                .map(f)
        }
    }
}

/// COSMIC's semantic text vocabulary, implemented with upstream Iced text.
pub mod text {
    pub use super::Text;
    pub use iced::widget::text;
    pub use iced::widget::text::*;

    /// Headings use [`font::HEADING`](crate::font::HEADING).
    pub fn title1<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).size(28).font(crate::font::HEADING)
    }

    pub fn title2<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).size(20).font(crate::font::HEADING)
    }

    pub fn title3<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).size(18).font(crate::font::HEADING)
    }

    pub fn body<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).size(16)
    }

    /// Small text uses the heavier [`font::SMALL`](crate::font::SMALL).
    pub fn caption<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).size(12).font(crate::font::SMALL)
    }

    pub fn monotext<'a>(content: impl text::IntoFragment<'a>) -> Text<'a, crate::Theme> {
        text(content).font(iced::Font::MONOSPACE)
    }
}

/// Settings layouts and controls. `ToggleItem` is intentionally a Component:
/// it owns its interaction event and only emits the parent message at its edge.
pub mod settings;
