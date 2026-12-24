//! The setup shown the first time RustySearch opens, and again from Settings.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Mesh, Rect, Response,
    RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};

use crate::engine::EngineKind;
use crate::import::Source;
use crate::store::{Accent, SearchEngine, Settings, Theme};
use crate::theme::Palette;
use crate::ui::{Action, TAB_STRIP_HEIGHT, View, choice, setting};

/// The state of the setup while it is open.
pub struct Welcome {
    pub sources: Vec<Source>,
    /// What the last import did.
    pub result: Option<String>,
    step: Step,
    picked: Vec<bool>,
    bookmarks: bool,
    preferences: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Import,
    Look,
    Browsing,
}

const STEPS: [Step; 3] = [Step::Import, Step::Look, Step::Browsing];

impl Welcome {
    pub fn new(sources: Vec<Source>) -> Self {
        Self {
            picked: vec![false; sources.len()],
            sources,
            result: None,
            step: Step::Import,
            bookmarks: true,
            preferences: true,
        }
    }
}

pub fn show(
    ui: &mut Ui,
    view: &View,
    welcome: &mut Welcome,
    palette: Palette,
    actions: &mut Vec<Action>,
) {
    let area = ui.max_rect();
    glow(ui, area, palette);

    let width = (area.width() - 48.0).clamp(200.0, 620.0);
    let height = (area.height() - 2.0 * TAB_STRIP_HEIGHT).min(620.0);
    let inside = Rect::from_center_size(area.center(), vec2(width, height));
    let mut changed = view.settings.clone();
    ui.scope_builder(egui::UiBuilder::new().max_rect(inside), |ui| {
        ui.vertical_centered(|ui| {
            logo(ui, palette);
            let (title, note) = match welcome.step {
                Step::Import => (
                    "Welcome to RustySearch",
                    "Bring your things from the browser you use now.",
                ),
                Step::Look => ("Make it yours", "Pick a theme and a colour."),
                Step::Browsing => ("How you browse", "You can change all of this in Settings."),
            };
            ui.add_space(10.0);
            ui.label(RichText::new(title).size(30.0).strong());
            ui.label(RichText::new(note).size(15.0).color(palette.muted));
        });
        ui.add_space(20.0);

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            buttons(ui, welcome, palette, actions);
            ui.add_space(12.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt(welcome.step as u8)
                    .auto_shrink(false)
                    .show(ui, |ui| match welcome.step {
                        Step::Import => import(ui, welcome, palette, actions),
                        Step::Look => look(ui, &mut changed, palette),
                        Step::Browsing => browsing(ui, view, &mut changed, palette),
                    });
            });
        });
    });
    if changed != *view.settings {
        actions.push(Action::Change(changed));
    }
}

/// The accent colour, fading out from the top of the window.
fn glow(ui: &Ui, area: Rect, palette: Palette) {
    let mut mesh = Mesh::default();
    let center = area.center_top();
    let reach = vec2(area.width() * 0.6, area.height() * 0.55);
    mesh.colored_vertex(center, palette.accent.gamma_multiply(0.30));
    const SLICES: u32 = 48;
    for slice in 0..=SLICES {
        let angle = std::f32::consts::PI * slice as f32 / SLICES as f32;
        mesh.colored_vertex(center + Vec2::angled(angle) * reach, Color32::TRANSPARENT);
        if slice > 0 {
            mesh.add_triangle(0, slice, slice + 1);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// The same drawing as `assets/rustysearch.ico`, with the accent colour.
fn logo(ui: &mut Ui, palette: Palette) {
    const SIZE: f32 = 72.0;
    let (rect, _) = ui.allocate_exact_size(vec2(SIZE, SIZE), Sense::hover());
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * SIZE;
    let painter = ui.painter();
    painter.rect(
        rect,
        SIZE * 0.2,
        Color32::from_rgb(20, 20, 20),
        Stroke::new(1.0_f32, palette.border),
        StrokeKind::Outside,
    );
    let ring = Stroke::new(SIZE * 0.09, Color32::from_rgb(225, 225, 225));
    painter.circle_stroke(at(0.45, 0.44), SIZE * 0.18, ring);
    let (start, end) = (at(0.61, 0.60), at(0.77, 0.76));
    painter.line_segment([start, end], Stroke::new(SIZE * 0.11, palette.accent));
    for tip in [start, end] {
        painter.circle_filled(tip, SIZE * 0.055, palette.accent);
    }
}

fn buttons(ui: &mut Ui, welcome: &mut Welcome, palette: Palette, actions: &mut Vec<Action>) {
    let position = STEPS
        .iter()
        .position(|step| *step == welcome.step)
        .unwrap_or_default();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    for index in 0..STEPS.len() {
        let x = row.center().x + (index as f32 - 1.0) * 18.0;
        let (size, color) = if index == position {
            (vec2(18.0, 6.0), palette.accent)
        } else {
            (vec2(6.0, 6.0), palette.control)
        };
        ui.painter().rect_filled(
            Rect::from_center_size(pos2(x, row.center().y), size),
            3.0,
            color,
        );
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
        ui.horizontal_centered(|ui| {
            if position > 0 {
                if ui.button("Back").clicked() {
                    welcome.step = STEPS[position - 1];
                }
            } else if ui.button("Skip setup").clicked() {
                actions.push(Action::FinishWelcome);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let next = STEPS.get(position + 1);
                let label = match next {
                    Some(_) => "Continue",
                    None => "Start browsing",
                };
                if primary(ui, label, true, palette).clicked() {
                    match next {
                        Some(next) => welcome.step = *next,
                        None => actions.push(Action::FinishWelcome),
                    }
                }
            });
        });
    });
}

fn primary(ui: &mut Ui, label: &str, enabled: bool, palette: Palette) -> Response {
    let text = RichText::new(label).size(14.0).color(Color32::WHITE);
    let button = egui::Button::new(text)
        .fill(palette.accent)
        .stroke(Stroke::NONE)
        .min_size(vec2(110.0, 34.0));
    ui.add_enabled(enabled, button)
}

fn import(ui: &mut Ui, welcome: &mut Welcome, palette: Palette, actions: &mut Vec<Action>) {
    if welcome.sources.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(30.0);
            ui.label(RichText::new("No other browser with bookmarks was found.").size(15.0));
        });
        return;
    }
    tiles(ui, 3, welcome.sources.len(), 64.0, |ui, index, rect| {
        let name = &welcome.sources[index].name;
        let picked = &mut welcome.picked[index];
        if tile(ui, rect, name, *picked, true, palette).clicked() {
            *picked = !*picked;
        }
        let badge =
            Rect::from_center_size(pos2(rect.left() + 32.0, rect.center().y), vec2(34.0, 34.0));
        let painter = ui.painter_at(rect);
        painter.rect_filled(badge, 17.0, brand(name));
        painter.text(
            badge.center(),
            Align2::CENTER_CENTER,
            name.chars().next().unwrap_or('•'),
            FontId::proportional(17.0),
            Color32::WHITE,
        );
        let left = badge.right() + 12.0;
        text_line(
            ui,
            pos2(left, rect.center().y),
            rect.right() - 10.0,
            name,
            14.0,
            palette.text,
        );
    });

    ui.add_space(12.0);
    group(ui, palette, |ui| {
        ui.checkbox(&mut welcome.bookmarks, "Bookmarks, with their folders");
        ui.checkbox(
            &mut welcome.preferences,
            "Preferences: search engine, theme and reopening tabs",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let ready =
                welcome.picked.contains(&true) && (welcome.bookmarks || welcome.preferences);
            if primary(ui, "Import", ready, palette).clicked() {
                actions.push(Action::Import {
                    sources: (0..welcome.sources.len())
                        .filter(|index| welcome.picked[*index])
                        .collect(),
                    bookmarks: welcome.bookmarks,
                    preferences: welcome.preferences,
                });
            }
            ui.add_space(6.0);
            let note = welcome
                .result
                .as_deref()
                .unwrap_or("Passwords and sign-ins stay in your other browser.");
            ui.add(egui::Label::new(RichText::new(note).color(palette.muted)).wrap());
        });
    });
}

fn look(ui: &mut Ui, settings: &mut Settings, palette: Palette) {
    let accent = settings.accent;
    tiles(ui, 2, 2, 170.0, |ui, index, rect| {
        let theme = [Theme::Dark, Theme::Light][index];
        let name = ["Dark", "Light"][index];
        if tile(ui, rect, name, settings.theme == theme, true, palette).clicked() {
            settings.theme = theme;
        }
        let preview = Rect::from_min_max(
            rect.min + vec2(12.0, 12.0),
            pos2(rect.right() - 12.0, rect.bottom() - 36.0),
        );
        window_preview(ui, preview, Palette::of(theme, accent));
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 18.0),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(14.0),
            palette.text,
        );
    });
    ui.add_space(12.0);
    group(ui, palette, |ui| {
        setting(
            ui,
            palette,
            "Colour",
            "Used for highlights and buttons.",
            |ui| {
                accents(ui, &mut settings.accent, settings.theme, palette);
            },
        );
        setting(
            ui,
            palette,
            "Bookmarks sidebar",
            "Shows your bookmarks next to the page. Ctrl+B does the same.",
            |ui| {
                ui.checkbox(&mut settings.bookmarks_sidebar, "");
            },
        );
    });
}

fn browsing(ui: &mut Ui, view: &View, settings: &mut Settings, palette: Palette) {
    tiles(ui, 2, 2, 92.0, |ui, index, rect| {
        let engine = [EngineKind::WebView2, EngineKind::Servo][index];
        let (first, second) = match engine {
            EngineKind::WebView2 => (
                "Comes with Windows.",
                "Best for YouTube and everyday sites.",
            ),
            EngineKind::Servo => (
                "Written in Rust, and still young.",
                "Some sites do not work yet.",
            ),
        };
        let installed = engine == view.engine || view.other_installed;
        let selected = settings.default_engine == engine;
        if tile(ui, rect, engine.name(), selected, installed, palette).clicked() {
            settings.default_engine = engine;
        }
        let right = rect.right() - 10.0;
        for (y, text, size, color) in [
            (22.0, engine.name(), 16.0, palette.text),
            (48.0, first, 12.5, palette.muted),
            (67.0, second, 12.5, palette.muted),
        ] {
            text_line(ui, rect.min + vec2(16.0, y), right, text, size, color);
        }
    });
    ui.add_space(12.0);
    group(ui, palette, |ui| {
        setting(
            ui,
            palette,
            "Search with",
            "Used when you type words in the address bar.",
            |ui| {
                let engines = SearchEngine::ALL.map(|engine| (engine, engine.name()));
                choice(ui, "welcome-search", &mut settings.search, &engines);
            },
        );
        setting(
            ui,
            palette,
            "Block ads and trackers",
            settings.default_engine.blocking_note(),
            |ui| {
                ui.checkbox(&mut settings.block_ads, "");
            },
        );
        setting(
            ui,
            palette,
            "Reopen tabs",
            "Bring back your tabs when RustySearch starts.",
            |ui| {
                ui.checkbox(&mut settings.restore_tabs, "");
            },
        );
    });
}

/// Round buttons, one for each accent colour.
pub fn accents(ui: &mut Ui, accent: &mut Accent, theme: Theme, palette: Palette) {
    // The caller lays its controls out from the right.
    for option in Accent::ALL.into_iter().rev() {
        let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
        let selected = *accent == option;
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, true, selected, option.name())
        });
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 9.0, Palette::of(theme, option).accent);
        if selected || response.hovered() || response.has_focus() {
            let color = if selected {
                palette.text
            } else {
                palette.muted
            };
            painter.circle_stroke(rect.center(), 12.0, Stroke::new(1.5_f32, color));
        }
        if response.on_hover_text(option.name()).clicked() {
            *accent = option;
        }
    }
}

/// Lays out `count` tiles in rows, and calls `draw` with each one's index and area.
fn tiles(
    ui: &mut Ui,
    columns: usize,
    count: usize,
    height: f32,
    mut draw: impl FnMut(&mut Ui, usize, Rect),
) {
    const GAP: f32 = 10.0;
    let width = (ui.available_width() - GAP * (columns - 1) as f32) / columns as f32;
    let rows = count.div_ceil(columns);
    let total = rows as f32 * (height + GAP) - GAP;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
    for index in 0..count {
        let column = (index % columns) as f32;
        let row = (index / columns) as f32;
        let corner = area.min + vec2(column * (width + GAP), row * (height + GAP));
        draw(ui, index, Rect::from_min_size(corner, vec2(width, height)));
    }
}

fn tile(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    selected: bool,
    enabled: bool,
    palette: Palette,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.id().with(label), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, selected, label));
    let active = enabled && (response.hovered() || response.has_focus());
    let fill = if active {
        palette.hover
    } else {
        palette.surface
    };
    let stroke = if selected {
        Stroke::new(2.0_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border)
    };
    ui.painter()
        .rect(rect, 10.0, fill, stroke, StrokeKind::Inside);
    response
}

fn group(ui: &mut Ui, palette: Palette, content: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

/// One line of text, cut off at `right`. `left` is the middle of its left edge.
fn text_line(ui: &Ui, left: egui::Pos2, right: f32, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left.x).max(0.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let position = left - vec2(0.0, galley.size().y / 2.0);
    ui.painter().galley(position, galley, color);
}

/// A tiny RustySearch window.
fn window_preview(ui: &Ui, rect: Rect, palette: Palette) {
    let painter = ui.painter_at(rect);
    let at = |x: f32, y: f32, width: f32, height: f32| {
        Rect::from_min_size(rect.min + vec2(x, y), vec2(width, height))
    };
    painter.rect_filled(rect, 6.0, palette.background);
    painter.rect_filled(at(0.0, 0.0, rect.width(), 18.0), 6.0, palette.strip);
    painter.rect_filled(at(0.0, 10.0, rect.width(), 8.0), 0.0, palette.strip);
    let tab = rect.width() * 0.22;
    painter.rect_filled(at(8.0, 5.0, tab, 13.0), 3.0, palette.background);
    painter.rect_filled(at(12.0, 5.0, tab - 8.0, 2.0), 1.0, palette.accent);
    for other in 1..3 {
        let x = 16.0 + other as f32 * tab;
        painter.rect_filled(at(x, 9.0, tab - 24.0, 4.0), 2.0, palette.muted);
    }
    let wide = rect.width();
    painter.rect_filled(at(10.0, 24.0, wide - 20.0, 12.0), 4.0, palette.surface);
    let middle = |share: f32| wide * (1.0 - share) / 2.0;
    painter.rect_filled(at(middle(0.3), 56.0, wide * 0.3, 8.0), 3.0, palette.text);
    painter.rect_filled(
        at(middle(0.5), 74.0, wide * 0.5, 14.0),
        4.0,
        palette.surface,
    );
    painter.rect_filled(
        at(middle(0.16), 98.0, wide * 0.16, 10.0),
        4.0,
        palette.accent,
    );
}

fn brand(name: &str) -> Color32 {
    let (r, g, b) = match name.split(' ').next().unwrap_or_default() {
        "Brave" => (251, 84, 43),
        "Chrome" => (66, 133, 244),
        "Edge" => (15, 140, 140),
        "Firefox" => (230, 96, 0),
        "Opera" => (225, 20, 40),
        _ => (180, 50, 55),
    };
    Color32::from_rgb(r, g, b)
}
