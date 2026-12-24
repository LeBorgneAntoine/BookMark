use gpui::{Anchor, App, Global, Hsla, SharedString, hsla, px, rgb};
use gpui_component::{Theme, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Graphite,
    Midnight,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Neutral,
    Blue,
    Green,
    Amber,
    Rose,
    Violet,
}

/// Everything that decides how the interface looks.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub scheme: Scheme,
    pub accent: Accent,
    /// 1.0 is the normal size.
    pub scale: f32,
    pub font: SharedString,
}

/// Colours by role. Views use these rather than literal colours.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub dark: bool,
    /// Background of the window.
    pub base: Hsla,
    /// Side panels and fields: one step back.
    pub sunken: Hsla,
    /// Cards, menus and dialogs: one step forward.
    pub raised: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub text: Hsla,
    pub soft: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
}

impl Global for Tokens {}

pub trait ActiveTokens {
    fn tokens(&self) -> Tokens;
}

impl ActiveTokens for App {
    fn tokens(&self) -> Tokens {
        *self.global::<Tokens>()
    }
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn white(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 1.0, alpha)
}

fn black(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 0.0, alpha)
}

impl Accent {
    pub fn color(self, dark: bool) -> Hsla {
        hex(match (self, dark) {
            (Self::Neutral, true) => 0xe9e9eb,
            (Self::Neutral, false) => 0x2b2b2e,
            (Self::Blue, _) => 0x3b8cff,
            (Self::Green, _) => 0x3fae73,
            (Self::Amber, _) => 0xe0a23a,
            (Self::Rose, _) => 0xe2657f,
            (Self::Violet, _) => 0x9179f2,
        })
    }
}

impl Tokens {
    pub fn new(scheme: Scheme, accent: Accent) -> Self {
        let dark = scheme != Scheme::Light;
        let on_accent = match (accent, dark) {
            (Accent::Neutral, true) | (Accent::Amber, _) => hex(0x1b1b1c),
            _ => hex(0xffffff),
        };
        let accent = accent.color(dark);
        let neutral = Self {
            dark,
            base: hex(0x1e1e1f),
            sunken: hex(0x191919),
            raised: hex(0x29292b),
            hover: white(0.06),
            active: white(0.10),
            line: white(0.08),
            line_strong: white(0.15),
            text: hex(0xededee),
            soft: hex(0xa9a9ae),
            faint: hex(0x85858b),
            accent,
            on_accent,
            danger: hex(0xff6b61),
        };
        match scheme {
            Scheme::Graphite => neutral,
            Scheme::Midnight => Self {
                base: hex(0x0e0e0f),
                sunken: hex(0x090909),
                raised: hex(0x1b1b1d),
                faint: hex(0x7c7c82),
                ..neutral
            },
            Scheme::Light => Self {
                base: hex(0xf4f4f5),
                sunken: hex(0xebebed),
                raised: hex(0xffffff),
                hover: black(0.05),
                active: black(0.09),
                line: black(0.09),
                line_strong: black(0.17),
                text: hex(0x1d1d1f),
                soft: hex(0x5c5c61),
                faint: hex(0x75757b),
                danger: hex(0xd23b30),
                ..neutral
            },
        }
    }
}

/// Applies a look to the kit and to the component library underneath.
pub fn apply(look: &Look, cx: &mut App) {
    let t = Tokens::new(look.scheme, look.accent);
    cx.set_global(t);
    let mode = if t.dark { ThemeMode::Dark } else { ThemeMode::Light };
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    let look = look.clone();
    Theme::update(cx, |theme| {
        theme.font_family = look.font;
        theme.font_size = px(14.0 * look.scale);
        theme.radius = px(8.0);
        theme.radius_lg = px(14.0);
        theme.shadow = true;
        // The main buttons of every view are at the top.
        theme.notification.placement = Anchor::BottomRight;
        let c = &mut theme.colors;
        c.background = t.base;
        c.foreground = t.text;
        c.border = t.line;
        c.input = t.line_strong;
        c.caret = t.text;
        c.ring = t.accent.opacity(0.6);
        c.selection = t.accent.opacity(0.32);
        c.muted = t.hover;
        c.muted_foreground = t.soft;
        c.accent = t.hover;
        c.accent_foreground = t.text;
        c.primary = t.accent;
        c.primary_hover = t.accent.opacity(0.9);
        c.primary_active = t.accent.opacity(0.8);
        c.primary_foreground = t.on_accent;
        c.button_primary = t.accent;
        c.button_primary_hover = t.accent.opacity(0.9);
        c.button_primary_active = t.accent.opacity(0.8);
        c.button_primary_foreground = t.on_accent;
        c.secondary = t.hover;
        c.secondary_hover = t.active;
        c.secondary_active = t.active;
        c.secondary_foreground = t.text;
        c.button = t.hover;
        c.button_hover = t.active;
        c.button_active = t.active;
        c.button_foreground = t.text;
        c.button_secondary = t.hover;
        c.button_secondary_hover = t.active;
        c.button_secondary_active = t.active;
        c.button_secondary_foreground = t.text;
        c.danger = t.danger;
        c.danger_hover = t.danger.opacity(0.9);
        c.danger_active = t.danger.opacity(0.8);
        c.danger_foreground = hex(0xffffff);
        c.popover = t.raised;
        c.popover_foreground = t.text;
        c.list = t.raised;
        c.list_hover = t.hover;
        c.list_active = t.active;
        c.list_active_border = t.line_strong;
        c.link = t.accent;
        c.link_hover = t.accent.opacity(0.85);
        c.link_active = t.accent.opacity(0.7);
        c.title_bar = t.base;
        c.title_bar_border = gpui::transparent_black();
        c.scrollbar = gpui::transparent_black();
        c.scrollbar_thumb = t.line_strong;
        c.scrollbar_thumb_hover = t.faint;
        c.slider_bar = t.accent;
        c.slider_thumb = if t.dark { hex(0xf4f4f5) } else { hex(0xffffff) };
        c.switch = t.line_strong;
        c.switch_thumb = t.on_accent;
        c.progress_bar = t.accent;
        c.overlay = black(0.45);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Hsla) -> f32 {
        let c = color.to_rgb();
        let linear = |v: f32| {
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_every_scheme() {
        for scheme in [Scheme::Graphite, Scheme::Midnight, Scheme::Light] {
            let t = Tokens::new(scheme, Accent::Neutral);
            for background in [t.base, t.sunken, t.raised] {
                assert!(contrast(t.text, background) >= 7.0, "{scheme:?} text");
                assert!(contrast(t.soft, background) >= 4.5, "{scheme:?} soft");
                assert!(contrast(t.faint, background) >= 3.0, "{scheme:?} faint");
            }
        }
    }

    #[test]
    fn accents_keep_their_labels_visible() {
        for dark in [Scheme::Graphite, Scheme::Light] {
            for accent in [
                Accent::Neutral,
                Accent::Blue,
                Accent::Green,
                Accent::Amber,
                Accent::Rose,
                Accent::Violet,
            ] {
                let t = Tokens::new(dark, accent);
                assert!(contrast(t.accent, t.on_accent) >= 2.6, "{accent:?} on {dark:?}");
            }
        }
    }
}
