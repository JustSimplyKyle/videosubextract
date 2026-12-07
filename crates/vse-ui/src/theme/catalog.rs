//! Iced's catalogs for [`Theme`]: each widget's default class is its COSMIC
//! style, and `.style(closure)` still overrides it.

use super::{Theme, color};
use iced::Color;
use iced::theme::{Base, Mode, Style, palette};
use iced::widget::{
    button, checkbox, container, float, overlay::menu, pick_list, progress_bar, radio, rule,
    scrollable, slider, svg, text, text_editor, text_input, toggler,
};

impl Base for Theme {
    fn default(preference: Mode) -> Self {
        match preference {
            Mode::Light => Self::light(),
            Mode::Dark | Mode::None => Self::dark(),
        }
    }

    fn mode(&self) -> Mode {
        if self.cosmic().is_dark {
            Mode::Dark
        } else {
            Mode::Light
        }
    }

    fn base(&self) -> Style {
        let surface = self.cosmic().background(false);
        Style {
            background_color: color(surface.base),
            text_color: color(surface.on),
        }
    }

    fn seed(&self) -> Option<palette::Seed> {
        let cosmic = self.cosmic();
        Some(palette::Seed {
            background: color(cosmic.background(false).base),
            text: color(cosmic.background(false).on),
            primary: color(cosmic.accent.base),
            success: color(cosmic.success.base),
            warning: color(cosmic.warning.base),
            danger: color(cosmic.destructive.base),
        })
    }

    fn name(&self) -> &str {
        &self.cosmic().name
    }
}

impl Theme {
    /// Selected text, filled with the accent as in libcosmic.
    fn selection_color(&self) -> Color {
        color(self.cosmic().accent.base)
    }
}

/// Implements a catalog whose class is a boxed style function, defaulting
/// to `$default`. `status` marks catalogs whose style takes a status.
macro_rules! catalog {
    ($module:ident, $default:expr) => {
        impl $module::Catalog for Theme {
            type Class<'a> = $module::StyleFn<'a, Self>;

            fn default<'a>() -> Self::Class<'a> {
                Box::new($default)
            }

            fn style(&self, class: &Self::Class<'_>) -> $module::Style {
                class(self)
            }
        }
    };
    ($module:ident, $default:expr, status) => {
        impl $module::Catalog for Theme {
            type Class<'a> = $module::StyleFn<'a, Self>;

            fn default<'a>() -> Self::Class<'a> {
                Box::new($default)
            }

            fn style(&self, class: &Self::Class<'_>, status: $module::Status) -> $module::Style {
                class(self, status)
            }
        }
    };
    ($module:ident, $default:expr, status, selection) => {
        impl $module::Catalog for Theme {
            type Class<'a> = $module::StyleFn<'a, Self>;

            fn default<'a>() -> Self::Class<'a> {
                Box::new($default)
            }

            fn style(&self, class: &Self::Class<'_>, status: $module::Status) -> $module::Style {
                class(self, status)
            }

            fn selection(&self) -> Color {
                self.selection_color()
            }
        }
    };
}

catalog!(button, super::button::standard, status);
// libcosmic's transparent container: no background, the surface's text color.
catalog!(container, |theme: &Theme| container::Style {
    text_color: Some(color(theme.current_container().component.on)),
    ..container::Style::default()
});
catalog!(text_input, super::text_input::standard, status);
catalog!(text_editor, super::text_editor::standard, status);
catalog!(scrollable, super::scrollable::standard, status);
catalog!(slider, super::slider::standard, status);
catalog!(progress_bar, super::progress_bar::standard);
catalog!(rule, super::rule::standard);
catalog!(float, |_: &Theme| float::Style::default());
catalog!(svg, |_: &Theme, _| svg::Style::default(), status);
catalog!(toggler, super::toggler::standard, status, selection);
catalog!(checkbox, super::checkbox::standard, status, selection);
catalog!(radio, super::radio::standard, status, selection);

impl text::Catalog for Theme {
    type Class<'a> = text::StyleFn<'a, Self>;

    fn default<'a>() -> Self::Class<'a> {
        Box::new(|_| text::Style::default())
    }

    fn style(&self, class: &Self::Class<'_>) -> text::Style {
        class(self)
    }

    fn selection(&self) -> Color {
        self.selection_color()
    }
}

impl menu::Catalog for Theme {
    type Class<'a> = menu::StyleFn<'a, Self>;

    fn default<'a>() -> <Self as menu::Catalog>::Class<'a> {
        Box::new(super::menu::standard)
    }

    fn style(&self, class: &<Self as menu::Catalog>::Class<'_>) -> menu::Style {
        class(self)
    }
}

impl pick_list::Catalog for Theme {
    type Class<'a> = pick_list::StyleFn<'a, Self>;

    fn default<'a>() -> <Self as pick_list::Catalog>::Class<'a> {
        Box::new(super::pick_list::standard)
    }

    fn style(
        &self,
        class: &<Self as pick_list::Catalog>::Class<'_>,
        status: pick_list::Status,
    ) -> pick_list::Style {
        class(self, status)
    }
}
