//! Colours follow the default dark and light themes of the Feishin music player.

use std::fs::File;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use memmap2::Mmap;

use crate::store::{Accent, Theme};

#[derive(Clone, Copy)]
pub struct Palette {
    /// Behind the page and the toolbar.
    pub background: Color32,
    /// Behind the tabs.
    pub strip: Color32,
    /// Cards, fields and the selected tab.
    pub surface: Color32,
    pub hover: Color32,
    /// Buttons and check boxes, which have to stand out from a card.
    pub control: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub border: Color32,
}

impl Palette {
    pub fn of(theme: Theme, accent: Accent) -> Self {
        let rgb = Color32::from_rgb;
        let accent = match (accent, theme) {
            (Accent::Blue, Theme::Dark) => rgb(53, 116, 252),
            (Accent::Blue, Theme::Light) => rgb(0, 122, 255),
            (Accent::Purple, _) => rgb(139, 92, 246),
            (Accent::Pink, _) => rgb(219, 58, 134),
            (Accent::Orange, _) => rgb(222, 95, 26),
            (Accent::Green, _) => rgb(22, 145, 82),
        };
        match theme {
            Theme::Dark => Self {
                background: DARK_BACKGROUND,
                strip: rgb(24, 24, 24),
                surface: rgb(24, 24, 24),
                hover: rgb(34, 34, 34),
                control: rgb(40, 40, 40),
                text: rgb(225, 225, 225),
                muted: rgb(150, 150, 150),
                accent,
                border: rgb(32, 32, 32),
            },
            Theme::Light => Self {
                background: rgb(235, 235, 235),
                strip: rgb(212, 212, 212),
                surface: rgb(225, 225, 225),
                hover: rgb(214, 214, 214),
                control: rgb(206, 206, 206),
                text: rgb(25, 25, 25),
                muted: rgb(80, 80, 80),
                accent,
                border: rgb(208, 208, 208),
            },
        }
    }
}

/// Behind everything in the dark theme. Engines show it where a page is yet to come.
pub const DARK_BACKGROUND: Color32 = Color32::from_rgb(12, 12, 12);

pub fn apply(ctx: &egui::Context, theme: Theme, accent: Accent) {
    // Ctrl with plus and minus is for the page, not for our own buttons.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    let palette = Palette::of(theme, accent);
    let mut visuals = match theme {
        Theme::Dark => Visuals::dark(),
        Theme::Light => Visuals::light(),
    };
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.extreme_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.text_edit_bg_color = Some(palette.surface);
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.accent.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);
    let widgets = &mut visuals.widgets;
    for (state, fill) in [
        (&mut widgets.noninteractive, palette.surface),
        (&mut widgets.inactive, palette.control),
        (&mut widgets.hovered, palette.hover),
        (&mut widgets.active, palette.hover),
        (&mut widgets.open, palette.hover),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, palette.border);
        // The ticks in checkboxes.
        state.fg_stroke = Stroke::new(1.8_f32, palette.text);
        state.corner_radius = CornerRadius::same(6);
        state.expansion = 0.0;
    }

    ctx.set_theme(match theme {
        Theme::Dark => egui::Theme::Dark,
        Theme::Light => egui::Theme::Light,
    });
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        // Animations keep redrawing the window, and this browser is meant to sit still.
        style.animation_time = 0.0;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.interaction.selectable_labels = false;
    });
}

/// Loads fonts from Windows. The fonts for East Asian text are large, so they wait until a title
/// needs them.
pub fn load_fonts(ctx: &egui::Context, east_asian: bool) {
    let mut fonts = FontDefinitions::default();
    let mut add = |file: &str, first: bool| {
        let path = format!("C:\\Windows\\Fonts\\{file}");
        // SAFETY: Windows keeps its fonts as they are while a program has them open.
        let Ok(font) = File::open(path).and_then(|file| unsafe { Mmap::map(&file) }) else {
            return;
        };
        // Mapped, only the parts of a font that are used take memory. It stays until the program ends.
        let font: &'static [u8] = Box::leak(Box::new(font));
        fonts
            .font_data
            .insert(file.to_owned(), Arc::new(FontData::from_static(font)));
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        let position = if first { 0 } else { family.len() };
        family.insert(position, file.to_owned());
    };
    add("segoeui.ttf", true);
    if east_asian {
        add("msyh.ttc", false);
        add("malgun.ttf", false);
    }
    ctx.set_fonts(fonts);
}

pub fn needs_east_asian_font(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}'))
}
