//! vse-ui's theme, and the COSMIC styles for each widget.
//!
//! [`Theme`] carries a COSMIC palette and the [`Layer`] being drawn on, like
//! libcosmic's theme. Every style function receives it, so styles follow the
//! palette (dark, light, or custom) and the surface beneath them. The Iced
//! catalogs in [`catalog`] make these styles the widgets' defaults.
use ::iced::{Background, Border, Color};
use cosmic_theme::{Component, Theme as CosmicTheme, palette::Srgba};
use std::sync::{Arc, LazyLock};

mod catalog;

pub use cosmic_theme::Layer;

static DARK: LazyLock<Arc<CosmicTheme>> = LazyLock::new(|| Arc::new(CosmicTheme::dark_default()));
static LIGHT: LazyLock<Arc<CosmicTheme>> = LazyLock::new(|| Arc::new(CosmicTheme::light_default()));

/// The default dark palette, for the few helpers that have no theme to read,
/// such as [`spacing`]. Style functions read their `theme` argument instead.
pub static COSMIC: LazyLock<Arc<CosmicTheme>> = LazyLock::new(|| DARK.clone());

/// A COSMIC palette, and the surface layer that widgets are drawn on.
///
/// The layer starts at [`Layer::Background`]. A widget drawn on a card or
/// another raised surface sees that surface's layer, and
/// [`current_container`](Self::current_container) gives the matching colors.
#[derive(Debug, Clone)]
pub struct Theme {
    cosmic: Arc<CosmicTheme>,
    layer: Layer,
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            cosmic: DARK.clone(),
            layer: Layer::Background,
        }
    }

    pub fn light() -> Self {
        Self {
            cosmic: LIGHT.clone(),
            layer: Layer::Background,
        }
    }

    /// A theme from any COSMIC palette, such as one read from the desktop's
    /// configuration.
    pub fn custom(cosmic: CosmicTheme) -> Self {
        Self {
            cosmic: Arc::new(cosmic),
            layer: Layer::Background,
        }
    }

    /// The COSMIC palette.
    pub fn cosmic(&self) -> &CosmicTheme {
        &self.cosmic
    }

    /// The surface layer widgets are being drawn on.
    pub const fn layer(&self) -> Layer {
        self.layer
    }

    /// The same palette, drawing on `layer`.
    #[must_use]
    pub fn with_layer(&self, layer: Layer) -> Self {
        Self {
            cosmic: self.cosmic.clone(),
            layer,
        }
    }

    /// The colors of the surface widgets are being drawn on.
    pub fn current_container(&self) -> &cosmic_theme::Container {
        match self.layer {
            Layer::Background => self.cosmic.background(false),
            Layer::Primary => self.cosmic.primary(false),
            Layer::Secondary => self.cosmic.secondary(false),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

/// Themes are equal when they draw the same palette on the same layer. The
/// palette is compared by identity, which is cheap and enough for redraws.
impl PartialEq for Theme {
    fn eq(&self, other: &Self) -> bool {
        self.layer == other.layer && Arc::ptr_eq(&self.cosmic, &other.cosmic)
    }
}

/// A widget style with a border that can be customized.
pub trait WithRadius: Sized {
    /// Access the border to customize.
    fn border_mut(&mut self) -> &mut Border;

    /// Override the corner radius while preserving the rest of the style.
    fn with_radius(mut self, radius: impl Into<::iced::border::Radius>) -> Self {
        self.border_mut().radius = radius.into();
        self
    }
}

macro_rules! impl_with_radius {
    ($($widget:ident),+ $(,)?) => {
        $(impl WithRadius for ::iced::widget::$widget::Style {
            fn border_mut(&mut self) -> &mut Border {
                &mut self.border
            }
        })+
    };
}

impl_with_radius!(
    button,
    checkbox,
    container,
    pick_list,
    progress_bar,
    text_editor,
    text_input
);

/// Wrap a status-based style function with a corner-radius override.
///
/// The base style is evaluated for every status, preserving its colors and
/// other properties. Accepts a uniform radius or an [`::iced::border::Radius`]
/// with different values for each corner.
///
/// ```
/// use vse_ui::{theme, widget};
///
/// let button = widget::button(widget::text("Find subtitles"))
///     .on_press(())
///     .style(theme::with_radius(theme::button::suggested, 4.0));
/// ```
///
/// For styles without a status, such as containers, use [`WithRadius`] directly:
///
/// ```
/// use vse_ui::{theme::{self, WithRadius}, widget};
///
/// let container: widget::Container<'_, widget::Text<'_>> = widget::container(widget::text("Content"))
///     .style(|theme| theme::container::card(theme).with_radius(4.0));
/// ```
pub fn with_radius<T, Status, Style: WithRadius>(
    style: impl Fn(&T, Status) -> Style,
    radius: impl Into<::iced::border::Radius>,
) -> impl Fn(&T, Status) -> Style {
    let radius = radius.into();
    move |theme, status| style(theme, status).with_radius(radius)
}

pub fn color(value: Srgba) -> Color {
    Color::from_rgba(value.red, value.green, value.blue, value.alpha)
}
/// The semantic foreground color for symbolic icons.
pub fn icon_color() -> Color {
    color(COSMIC.icon_button.on)
}
/// `value` with its alpha replaced, like palette's `with_alpha`.
fn with_alpha(mut value: Srgba, alpha: f32) -> Srgba {
    value.alpha = alpha;
    value
}

/// `top` composited over `bottom`, as libcosmic tints hovered controls.
fn over(top: Srgba, bottom: Srgba) -> Color {
    color(cosmic_theme::composite::over(top, bottom))
}

fn radius(value: [f32; 4]) -> ::iced::border::Radius {
    ::iced::border::Radius {
        top_left: value[0],
        top_right: value[1],
        bottom_right: value[2],
        bottom_left: value[3],
    }
}
fn button_style(
    component: &Component,
    radii: [f32; 4],
    status: ::iced::widget::button::Status,
) -> ::iced::widget::button::Style {
    use ::iced::widget::button::{Status, Style};
    let (background, foreground) = match status {
        Status::Active => (component.base, component.on),
        Status::Hovered => (component.hover, component.on),
        Status::Pressed => (component.pressed, component.on),
        Status::Disabled => (
            with_alpha(component.base, component.base.alpha * 0.5),
            component.on_disabled,
        ),
    };
    Style {
        background: Some(Background::Color(color(background))),
        text_color: color(foreground),
        border: Border {
            radius: radius(radii),
            color: color(component.border),
            width: 0.0,
        },
        ..Style::default()
    }
}

fn navigation_item_style(
    theme: &Theme,
    selected: bool,
    status: ::iced::widget::button::Status,
) -> ::iced::widget::button::Style {
    use ::iced::widget::button::{Status, Style};

    let alpha = match status {
        Status::Active if selected => Some(0.2),
        Status::Hovered => Some(0.3),
        Status::Pressed => Some(0.25),
        Status::Active | Status::Disabled => None,
    };
    let background = alpha.map(|alpha| {
        let mut selection = theme.cosmic().palette.neutral_5;
        selection.alpha = alpha;
        Background::Color(color(selection))
    });

    Style {
        background,
        text_color: if selected || !matches!(status, Status::Active | Status::Disabled) {
            color(theme.cosmic().accent_text_color())
        } else {
            color(theme.cosmic().primary(false).component.on)
        },
        border: Border {
            radius: radius(theme.cosmic().corner_radii.radius_m),
            ..Border::default()
        },
        ..Style::default()
    }
}

pub mod button {
    use super::*;
    macro_rules! style {
        ($name:ident, $field:ident, $radius:ident) => {
            pub fn $name(
                theme: &Theme,
                status: ::iced::widget::button::Status,
            ) -> ::iced::widget::button::Style {
                button_style(
                    &theme.cosmic().$field,
                    theme.cosmic().corner_radii.$radius,
                    status,
                )
            }
        };
    }
    style!(standard, button, radius_xl);
    style!(suggested, accent_button, radius_xl);
    style!(destructive, destructive_button, radius_xl);
    style!(icon, icon_button, radius_xl);
    style!(nav_toggle, icon_button, radius_s);

    pub fn navigation_active(
        theme: &Theme,
        status: ::iced::widget::button::Status,
    ) -> ::iced::widget::button::Style {
        navigation_item_style(theme, true, status)
    }

    pub fn navigation_inactive(
        theme: &Theme,
        status: ::iced::widget::button::Status,
    ) -> ::iced::widget::button::Style {
        navigation_item_style(theme, false, status)
    }
}

/// A segment of libcosmic's segmented control. The control's track, in the
/// surface's component color, is drawn by
/// [`segmented_control`](crate::widget::segmented_control); segments only tint
/// the selected, hovered, or pressed one, and round the outer corners.
/// A segment of a segmented control: a suggested button when selected, a
/// standard one otherwise, rounded only on the control's outer corners.
pub fn segmented_button(
    theme: &Theme,
    status: ::iced::widget::button::Status,
    active: bool,
    first: bool,
    last: bool,
) -> ::iced::widget::button::Style {
    let mut style = if active {
        button::suggested(theme, status)
    } else {
        button::standard(theme, status)
    };
    let radius = theme.cosmic().corner_radii.radius_s[0];
    style.border.radius = ::iced::border::Radius {
        top_left: if first { radius } else { 0.0 },
        bottom_left: if first { radius } else { 0.0 },
        top_right: if last { radius } else { 0.0 },
        bottom_right: if last { radius } else { 0.0 },
    };
    style
}

pub fn container_style(
    container: &cosmic_theme::Container,
    radii: [f32; 4],
) -> ::iced::widget::container::Style {
    ::iced::widget::container::Style {
        text_color: Some(color(container.on)),
        background: Some(Background::Color(color(container.base))),
        border: Border {
            radius: radius(radii),
            ..Border::default()
        },
        ..Default::default()
    }
}
pub mod container {
    use super::*;
    /// libcosmic's tooltip surface and corner radius.
    pub fn tooltip(theme: &Theme) -> ::iced::widget::container::Style {
        ::iced::widget::container::Style {
            background: Some(Background::Color(color(theme.cosmic().palette.neutral_2))),
            border: Border {
                radius: radius(theme.cosmic().corner_radii.radius_l),
                ..Border::default()
            },
            ..Default::default()
        }
    }

    pub fn navigation(theme: &Theme) -> ::iced::widget::container::Style {
        let surface = theme.cosmic().primary(false);
        container_style(surface, theme.cosmic().corner_radii.radius_s)
    }

    /// The current layer's surface. [`crate::widget::layer_container`]
    /// uses it as its default background.
    pub fn surface(theme: &Theme) -> ::iced::widget::container::Style {
        container_style(
            theme.current_container(),
            theme.cosmic().corner_radii.radius_s,
        )
    }

    /// A card on the current layer, in that layer's component color.
    pub fn card(theme: &Theme) -> ::iced::widget::container::Style {
        let layer = theme.current_container();
        container_style(
            &cosmic_theme::Container {
                base: layer.component.base,
                component: layer.component.clone(),
                divider: layer.component.divider,
                on: layer.component.on,
                small_widget: layer.small_widget,
            },
            theme.cosmic().corner_radii.radius_s,
        )
    }

    pub fn secondary(theme: &Theme) -> ::iced::widget::container::Style {
        container_style(
            theme.cosmic().secondary(false),
            theme.cosmic().corner_radii.radius_s,
        )
    }

    pub fn settings_sidebar(theme: &Theme) -> ::iced::widget::container::Style {
        container_style(
            theme.cosmic().primary(false),
            theme.cosmic().corner_radii.radius_l,
        )
    }

    pub fn list(theme: &Theme) -> ::iced::widget::container::Style {
        let layer = theme.current_container();
        container_style(
            &cosmic_theme::Container {
                base: layer.component.base,
                component: layer.component.clone(),
                divider: layer.component.divider,
                on: layer.component.on,
                small_widget: layer.small_widget,
            },
            theme.cosmic().corner_radii.radius_s,
        )
    }

    pub fn dialog(theme: &Theme) -> ::iced::widget::container::Style {
        let surface = theme.cosmic().primary(false);
        ::iced::widget::container::Style {
            text_color: Some(color(surface.on)),
            background: Some(Background::Color(color(surface.base))),
            border: Border {
                color: color(surface.divider),
                width: 1.0,
                radius: radius(theme.cosmic().corner_radii.radius_m),
            },
            shadow: ::iced::Shadow {
                color: color(theme.cosmic().shade),
                offset: ::iced::Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
            ..Default::default()
        }
    }
}

pub mod text {
    use super::*;
    pub fn accent(theme: &Theme) -> ::iced::widget::text::Style {
        ::iced::widget::text::Style {
            color: Some(color(theme.cosmic().accent_text_color())),
            selection: None,
        }
    }

    /// A settings row's description. libcosmic draws it as a caption in
    /// the default text color; only its size sets it apart.
    pub fn settings_label(_: &Theme) -> ::iced::widget::text::Style {
        ::iced::widget::text::Style {
            color: None,
            selection: None,
        }
    }
}

pub mod rule {
    use super::*;

    /// A divider line in the surface's divider color.
    pub fn standard(theme: &Theme) -> ::iced::widget::rule::Style {
        ::iced::widget::rule::Style {
            color: color(theme.current_container().divider),
            radius: 0.0.into(),
            fill_mode: ::iced::widget::rule::FillMode::Full,
            snap: true,
        }
    }

    pub fn settings(theme: &Theme) -> ::iced::widget::rule::Style {
        ::iced::widget::rule::Style {
            color: color(theme.cosmic().primary_container_divider()),
            radius: 0.0.into(),
            fill_mode: ::iced::widget::rule::FillMode::Full,
            snap: true,
        }
    }
}

pub mod text_input {
    use super::*;

    /// A text field: a translucent tint of the surface beneath, so it reads
    /// as recessed on any surface, and a 2 px divider border that takes the
    /// accent on hover and focus. Disabled fields look active, as in
    /// libcosmic.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::text_input::Status,
    ) -> ::iced::widget::text_input::Style {
        use ::iced::widget::text_input::{Status, Style};

        let cosmic = theme.cosmic();
        let surface = theme.current_container();
        let background = Color {
            a: 0.25,
            ..color(surface.small_widget)
        };
        let on = color(surface.on);
        // The text color 70% of the way from the fill, kept opaque.
        let placeholder = Color {
            r: (on.r - background.r).mul_add(0.7, background.r),
            g: (on.g - background.g).mul_add(0.7, background.g),
            b: (on.b - background.b).mul_add(0.7, background.b),
            a: 1.0,
        };
        Style {
            background: Background::Color(background),
            border: Border {
                radius: radius(cosmic.corner_radii.radius_s),
                width: 2.0,
                color: match status {
                    Status::Active | Status::Disabled => color(surface.component.divider),
                    Status::Hovered | Status::Focused { .. } => color(cosmic.accent.base),
                },
            },
            placeholder,
            value: on,
            selection: color(cosmic.accent_color()),
        }
    }
}

pub mod text_editor {
    use super::*;

    /// The text input's look, for multi-line fields.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::text_editor::Status,
    ) -> ::iced::widget::text_editor::Style {
        use ::iced::widget::{text_editor, text_input};

        let status = match status {
            text_editor::Status::Active => text_input::Status::Active,
            text_editor::Status::Hovered => text_input::Status::Hovered,
            text_editor::Status::Focused { is_hovered } => {
                text_input::Status::Focused { is_hovered }
            }
            text_editor::Status::Disabled => text_input::Status::Disabled,
        };
        let style = super::text_input::standard(theme, status);
        text_editor::Style {
            background: style.background,
            border: style.border,
            placeholder: style.placeholder,
            value: style.value,
            selection: style.selection,
        }
    }
}

pub mod slider {
    use super::*;

    /// libcosmic's slider: an accent rail on a neutral one, and a round
    /// accent handle that gains a translucent ring on hover and drag.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::slider::Status,
    ) -> ::iced::widget::slider::Style {
        use ::iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};

        let cosmic = theme.cosmic();
        let ring = match status {
            Status::Active => Color::TRANSPARENT,
            Status::Hovered => color(with_alpha(cosmic.palette.neutral_10, 0.1)),
            Status::Dragged => color(with_alpha(cosmic.palette.neutral_10, 0.2)),
        };
        Style {
            rail: Rail {
                backgrounds: (
                    Background::Color(color(cosmic.accent.base)),
                    Background::Color(color(cosmic.palette.neutral_6)),
                ),
                width: 4.0,
                border: Border {
                    radius: radius(cosmic.corner_radii.radius_xs),
                    ..Border::default()
                },
            },
            // libcosmic's 26 px square with `radius_m` (16 px) corners is a
            // circle.
            handle: Handle {
                shape: HandleShape::Circle { radius: 13.0 },
                background: Background::Color(color(cosmic.accent.base)),
                border_width: 3.0,
                border_color: ring,
            },
        }
    }
}

pub mod scrollable {
    use super::*;

    /// libcosmic's permanent scrollbars: a translucent rail in the surface's
    /// small-widget color with a neutral scroller, the same in every state.
    pub fn standard(
        theme: &Theme,
        _: ::iced::widget::scrollable::Status,
    ) -> ::iced::widget::scrollable::Style {
        use ::iced::widget::scrollable::{AutoScroll, Rail, Scroller, Style};

        let cosmic = theme.cosmic();
        let corners = Border {
            radius: radius(cosmic.corner_radii.radius_s),
            ..Border::default()
        };
        let rail = Rail {
            background: Some(Background::Color(color(with_alpha(
                theme.current_container().small_widget,
                0.7,
            )))),
            border: corners,
            scroller: Scroller {
                background: Background::Color(color(with_alpha(
                    if cosmic.is_dark {
                        cosmic.palette.neutral_6
                    } else {
                        cosmic.palette.neutral_5
                    },
                    0.7,
                ))),
                border: corners,
            },
        };
        Style {
            container: ::iced::widget::container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
            auto_scroll: AutoScroll {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                shadow: ::iced::Shadow::default(),
                icon: Color::TRANSPARENT,
            },
        }
    }
}

pub mod pick_list {
    use super::*;

    /// A dropdown outlined like a text field, so it keeps a defined place on
    /// any surface: a translucent tint of the surface and a 2 px divider
    /// border that takes the accent while hovered or open.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::pick_list::Status,
    ) -> ::iced::widget::pick_list::Style {
        use ::iced::widget::pick_list::{Status, Style};

        let cosmic = theme.cosmic();
        let surface = theme.current_container();
        let text = color(surface.on);
        let text = if status == Status::Disabled {
            text.scale_alpha(0.5)
        } else {
            text
        };
        Style {
            text_color: text,
            placeholder_color: text.scale_alpha(0.7),
            handle_color: text,
            background: Background::Color(Color {
                a: 0.25,
                ..color(surface.small_widget)
            }),
            border: Border {
                radius: radius(cosmic.corner_radii.radius_s),
                width: 2.0,
                color: match status {
                    Status::Hovered | Status::Opened { .. } => color(cosmic.accent.base),
                    Status::Active | Status::Disabled => color(surface.component.divider),
                },
            },
        }
    }
}

pub mod toggler {
    use super::*;

    /// The track of an off switch, as libcosmic's toggler draws it: a fixed
    /// neutral that stands out on any surface.
    pub fn off_track(theme: &Theme) -> Color {
        color(off_track_srgba(theme))
    }

    fn off_track_srgba(theme: &Theme) -> Srgba {
        let palette = &theme.cosmic().palette;
        if theme.cosmic().is_dark {
            palette.neutral_6
        } else {
            palette.neutral_5
        }
    }

    /// The knob of a switch: white, which reads on both the neutral and
    /// the accent track.
    pub fn knob(_: &Theme) -> Color {
        Color::WHITE
    }

    /// A hovered track: the track with a faint wash of the strongest
    /// neutral over it.
    pub fn hovered_track(theme: &Theme, toggled: bool) -> Color {
        let cosmic = theme.cosmic();
        over(
            with_alpha(cosmic.palette.neutral_10, 0.1),
            if toggled {
                cosmic.accent_color()
            } else {
                off_track_srgba(theme)
            },
        )
    }

    /// libcosmic's toggler.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::toggler::Status,
    ) -> ::iced::widget::toggler::Style {
        use ::iced::widget::toggler::{Status, Style};

        let cosmic = theme.cosmic();
        let (toggled, hovered, disabled) = match status {
            Status::Active { is_toggled } => (is_toggled, false, false),
            Status::Hovered { is_toggled } => (is_toggled, true, false),
            Status::Disabled { is_toggled } => (is_toggled, false, true),
        };
        let background = if hovered {
            hovered_track(theme, toggled)
        } else if toggled {
            color(cosmic.accent.base)
        } else {
            off_track(theme)
        };
        let alpha = if disabled { 0.5 } else { 1.0 };
        Style {
            background: Background::Color(background.scale_alpha(alpha)),
            background_border_width: 0.0,
            background_border_color: Color::TRANSPARENT,
            foreground: Background::Color(knob(theme).scale_alpha(alpha)),
            foreground_border_width: 0.0,
            foreground_border_color: Color::TRANSPARENT,
            text_color: None,
            border_radius: Some(radius(cosmic.corner_radii.radius_xl)),
            // libcosmic keeps a 2 px margin around the knob.
            padding_ratio: 0.1,
        }
    }
}

pub mod menu {
    use super::*;

    /// libcosmic's dropdown menu: its `Dropdown` container, the window's
    /// component color with a 1 px divider border that sets it apart from a
    /// card of the same color, and the hovered row on the primary surface's
    /// hover color. Iced's menu styles only the hovered row, which libcosmic
    /// draws in the normal text color.
    pub fn standard(theme: &Theme) -> ::iced::widget::overlay::menu::Style {
        let cosmic = theme.cosmic();
        ::iced::widget::overlay::menu::Style {
            background: Background::Color(color(cosmic.bg_component_color())),
            border: Border {
                radius: radius(cosmic.corner_radii.radius_s),
                width: 1.0,
                color: color(cosmic.bg_component_divider()),
            },
            text_color: color(cosmic.on_bg_color()),
            selected_text_color: color(cosmic.on_bg_color()),
            selected_background: Background::Color(color(cosmic.primary(false).component.hover)),
            shadow: ::iced::Shadow::default(),
        }
    }
}

pub mod progress_bar {
    use super::*;

    /// libcosmic's progress bar: an accent bar on the window's divider color,
    /// fully rounded.
    pub fn standard(theme: &Theme) -> ::iced::widget::progress_bar::Style {
        let cosmic = theme.cosmic();
        ::iced::widget::progress_bar::Style {
            background: Background::Color(color(cosmic.background(false).divider)),
            bar: Background::Color(color(cosmic.accent.base)),
            border: Border {
                radius: radius(cosmic.corner_radii.radius_xl),
                ..Border::default()
            },
        }
    }
}

pub mod checkbox {
    use super::*;

    /// libcosmic's primary checkbox.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::checkbox::Status,
    ) -> ::iced::widget::checkbox::Style {
        use ::iced::widget::checkbox::{Status, Style};

        let cosmic = theme.cosmic();
        let small_widget = theme.current_container().small_widget;
        let (checked, hovered, disabled) = match status {
            Status::Active { is_checked } => (is_checked, false, false),
            Status::Hovered { is_checked } => (is_checked, true, false),
            Status::Disabled { is_checked } => (is_checked, false, true),
        };
        let background = match (checked, hovered) {
            (true, false) => color(cosmic.accent.base),
            (true, true) => color(cosmic.accent.hover_state_color()),
            (false, false) => color(small_widget),
            (false, true) => over(with_alpha(cosmic.palette.neutral_0, 0.1), small_widget),
        };
        let border_color = color(if checked {
            cosmic.accent.base
        } else {
            cosmic.palette.neutral_8
        });
        let alpha = if disabled { 0.5 } else { 1.0 };
        Style {
            background: Background::Color(background.scale_alpha(alpha)),
            icon_color: color(cosmic.accent.on),
            border: Border {
                radius: radius(cosmic.corner_radii.radius_xs),
                width: if checked { 0.0 } else { 1.0 },
                color: border_color.scale_alpha(alpha),
            },
            text_color: None,
        }
    }
}

pub mod radio {
    use super::*;

    /// libcosmic's radio button: an accent disc with a dot when selected.
    pub fn standard(
        theme: &Theme,
        status: ::iced::widget::radio::Status,
    ) -> ::iced::widget::radio::Style {
        use ::iced::widget::radio::{Status, Style};

        let cosmic = theme.cosmic();
        let (selected, hovered) = match status {
            Status::Active { is_selected } => (is_selected, false),
            Status::Hovered { is_selected } => (is_selected, true),
        };
        let fill = if selected {
            cosmic.accent.base
        } else {
            theme.current_container().small_widget
        };
        Style {
            background: Background::Color(if hovered {
                over(with_alpha(cosmic.palette.neutral_0, 0.1), fill)
            } else {
                color(fill)
            }),
            dot_color: color(cosmic.accent.on),
            border_width: 1.0,
            border_color: color(if selected {
                cosmic.accent.base
            } else {
                cosmic.palette.neutral_8
            }),
            text_color: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Spacing {
    pub space_xxs: f32,
    pub space_xs: f32,
    pub space_s: f32,
    pub space_m: f32,
    pub space_l: f32,
    pub space_xl: f32,
}
pub fn spacing() -> Spacing {
    Spacing {
        space_xxs: COSMIC.space_xxs().into(),
        space_xs: COSMIC.space_xs().into(),
        space_s: COSMIC.space_s().into(),
        space_m: COSMIC.space_m().into(),
        space_l: COSMIC.space_l().into(),
        space_xl: COSMIC.space_xl().into(),
    }
}
pub mod iced {
    #[derive(Debug, Clone, Copy, Default)]
    pub struct TextEditor;
}
