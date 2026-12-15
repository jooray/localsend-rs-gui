//! One accent colour, a dark and a light palette, and the few widget styles
//! the app needs. Everything else comes from iced's defaults, which read the
//! palette of the [`Theme`].

use iced::widget::{button, container};
use iced::{border, Background, Border, Color, Theme};

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub success: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

pub fn colors(dark: bool) -> Colors {
    if dark {
        Colors {
            dark,
            bg: rgb(0x13, 0x15, 0x19),
            surface: rgb(0x1c, 0x1f, 0x25),
            surface_hover: rgb(0x25, 0x29, 0x31),
            border: rgb(0x2e, 0x33, 0x3c),
            text: rgb(0xe8, 0xea, 0xed),
            muted: rgb(0x8f, 0x97, 0xa3),
            accent: rgb(0x6f, 0xd3, 0xb4),
            on_accent: rgb(0x0b, 0x1f, 0x19),
            danger: rgb(0xf0, 0x7a, 0x7a),
            success: rgb(0x6f, 0xd3, 0xb4),
        }
    } else {
        Colors {
            dark,
            bg: rgb(0xf6, 0xf7, 0xf8),
            surface: rgb(0xff, 0xff, 0xff),
            surface_hover: rgb(0xee, 0xf1, 0xf3),
            border: rgb(0xdd, 0xe1, 0xe6),
            text: rgb(0x1b, 0x1f, 0x24),
            muted: rgb(0x68, 0x71, 0x7d),
            accent: rgb(0x0b, 0x86, 0x69),
            on_accent: rgb(0xff, 0xff, 0xff),
            danger: rgb(0xc0, 0x39, 0x39),
            success: rgb(0x0b, 0x86, 0x69),
        }
    }
}

pub fn theme(c: Colors) -> Theme {
    Theme::custom(
        if c.dark { "LocalSend Dark" } else { "LocalSend Light" }.to_string(),
        iced::theme::Palette { background: c.bg, text: c.text, primary: c.accent, success: c.success, warning: c.accent, danger: c.danger },
    )
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// The page background.
pub fn page(c: Colors) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(c.bg)), text_color: Some(c.text), ..Default::default() }
}

/// A raised panel.
pub fn card(c: Colors) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(c.surface)),
        border: Border { color: c.border, width: 1.0, radius: border::radius(14) },
        text_color: Some(c.text),
        ..Default::default()
    }
}

/// The dimmed layer behind a modal.
pub fn scrim(c: Colors) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(with_alpha(if c.dark { Color::BLACK } else { rgb(0x20, 0x24, 0x2a) }, 0.55))),
        ..Default::default()
    }
}

/// A small rounded tag.
pub fn chip(c: Colors) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(with_alpha(c.accent, 0.14))),
        border: Border { color: with_alpha(c.accent, 0.35), width: 1.0, radius: border::radius(999) },
        text_color: Some(c.text),
        ..Default::default()
    }
}

/// The dashed-looking drop hint (drawn as an accent outline).
pub fn drop_hint(c: Colors) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(with_alpha(c.accent, 0.10))),
        border: Border { color: c.accent, width: 2.0, radius: border::radius(14) },
        text_color: Some(c.text),
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one filled button of a view.
    Primary,
    /// Quiet outline.
    Secondary,
    /// Text only.
    Ghost,
    Danger,
}

pub fn button_style(c: Colors, kind: Kind) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let disabled = matches!(status, button::Status::Disabled);
        let (bg, fg, border_color) = match kind {
            Kind::Primary => (Some(if hovered { with_alpha(c.accent, 0.88) } else { c.accent }), c.on_accent, Color::TRANSPARENT),
            Kind::Secondary => (Some(if hovered { c.surface_hover } else { c.surface }), c.text, c.border),
            Kind::Ghost => (hovered.then_some(c.surface_hover), c.muted, Color::TRANSPARENT),
            Kind::Danger => (hovered.then_some(with_alpha(c.danger, 0.14)), c.danger, Color::TRANSPARENT),
        };
        let fade = if disabled { 0.45 } else { 1.0 };
        button::Style {
            background: bg.map(|b| Background::Color(with_alpha(b, b.a * fade))),
            text_color: with_alpha(fg, fade),
            border: Border { color: with_alpha(border_color, border_color.a * fade), width: 1.0, radius: border::radius(10) },
            ..Default::default()
        }
    }
}

/// A device card: a button that looks like a card.
pub fn card_button(c: Colors) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if hovered { c.surface_hover } else { c.surface })),
            text_color: c.text,
            border: Border { color: if hovered { c.accent } else { c.border }, width: 1.0, radius: border::radius(14) },
            ..Default::default()
        }
    }
}

/// A row of a list that is a button (file browser).
pub fn row_button(c: Colors, selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if selected {
            Some(with_alpha(c.accent, 0.16))
        } else if hovered {
            Some(c.surface_hover)
        } else {
            None
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color: c.text,
            border: Border { radius: border::radius(8), ..Default::default() },
            ..Default::default()
        }
    }
}
