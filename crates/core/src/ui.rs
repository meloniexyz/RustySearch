//! The interface: sidebar, toolbar, new tab page and settings. It reads the browser's state and
//! returns what the user asked for as [`Action`]s.

use std::collections::HashSet;

use egui::{
    Align, Align2, CentralPanel, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, Panel, Rect,
    Response, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, pos2,
    vec2,
};

use crate::engine::{EngineKind, TabId};
use crate::icons::Icon;
use crate::omnibox;
use crate::store::{Bookmark, SearchEngine, Settings, Theme};
use crate::tabs::{Tab, Tabs};
use crate::theme::Palette;
use crate::welcome::{self, Welcome};

const SIDEBAR_WIDTH: f32 = 236.0;
const TOOLBAR_HEIGHT: f32 = 48.0;
const ROW_HEIGHT: f32 = 34.0;

#[derive(Debug, PartialEq)]
pub enum Action {
    NewTab,
    SelectTab(TabId),
    CloseTab(TabId),
    /// Go to an address or search, from the text as typed.
    Go(String),
    Open(String),
    OpenInNewTab(String),
    Back,
    Forward,
    Reload,
    Stop,
    ToggleBookmark,
    RemoveBookmark(String),
    ShowSettings(bool),
    Change(Settings),
    SwitchEngine,
    DismissNotice,
    ShowWelcome,
    /// Bring things from the browsers with these positions in the setup's list.
    Import {
        sources: Vec<usize>,
        bookmarks: bool,
        preferences: bool,
    },
    FinishWelcome,
}

/// What the interface needs to know to draw itself.
pub struct View<'a> {
    pub engine: EngineKind,
    pub other_installed: bool,
    pub settings: &'a Settings,
    pub tabs: &'a Tabs,
    pub bookmarks: &'a [Bookmark],
    pub settings_open: bool,
    pub fullscreen: bool,
    pub leaving: Option<&'a str>,
    pub notice: Option<&'a str>,
    pub memory: Option<u64>,
}

impl View<'_> {
    /// Whether the area below the toolbar belongs to a web page.
    pub fn shows_page(&self) -> bool {
        !self.settings_open && self.leaving.is_none() && !self.tabs.active().is_blank()
    }
}

/// Text being edited, which has to survive between frames.
#[derive(Default)]
pub struct Editing {
    address: String,
    address_focused: bool,
    focus_address: bool,
    search: String,
    last_tab: Option<TabId>,
    open_folders: HashSet<String>,
    /// Set while the setup covers the whole window.
    pub welcome: Option<Welcome>,
}

impl Editing {
    pub fn focus_address(&mut self) {
        self.focus_address = true;
    }
}

/// Draws one frame. `page` is called with the area that belongs to the web page.
pub fn show(
    ui: &mut Ui,
    view: &View,
    editing: &mut Editing,
    page: &mut dyn FnMut(&mut Ui, Rect),
) -> Vec<Action> {
    let palette = Palette::of(view.settings.theme, view.settings.accent);
    let mut actions = Vec::new();
    let plain = Frame::NONE.fill(palette.background);

    if view.leaving.is_none()
        && let Some(welcome) = &mut editing.welcome
    {
        CentralPanel::default().frame(plain).show_inside(ui, |ui| {
            welcome::show(ui, view, welcome, palette, &mut actions);
        });
        return actions;
    }

    if !view.fullscreen {
        if view.settings.sidebar {
            Panel::left("sidebar")
                .exact_size(SIDEBAR_WIDTH)
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::NONE
                        .fill(palette.sidebar)
                        .inner_margin(Margin::same(8)),
                )
                .show_inside(ui, |ui| sidebar(ui, view, palette, editing, &mut actions));
        }
        Panel::top("toolbar")
            .exact_size(TOOLBAR_HEIGHT)
            .show_separator_line(false)
            .frame(plain.inner_margin(Margin::symmetric(10, 8)))
            .show_inside(ui, |ui| toolbar(ui, view, palette, editing, &mut actions));
        if let Some(notice) = view.notice {
            Panel::top("notice")
                .show_separator_line(false)
                .frame(
                    Frame::NONE
                        .fill(palette.surface)
                        .inner_margin(Margin::symmetric(14, 8)),
                )
                .show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(notice);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Dismiss").clicked() {
                                actions.push(Action::DismissNotice);
                            }
                        });
                    });
                });
        }
    }

    CentralPanel::default().frame(plain).show_inside(ui, |ui| {
        if let Some(message) = view.leaving {
            ui.centered_and_justified(|ui| ui.label(RichText::new(message).size(18.0)));
        } else if view.settings_open {
            settings(ui, view, palette, &mut actions);
        } else if view.tabs.active().is_blank() {
            new_tab(ui, view, palette, editing, &mut actions);
        } else {
            page(ui, ui.max_rect());
        }
    });
    actions
}

fn sidebar(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 2.0;
    if row(ui, palette, "New tab", Lead::Icon(Icon::Plus), false, None).clicked {
        actions.push(Action::NewTab);
    }
    ui.add_space(6.0);

    Panel::bottom("sidebar-footer")
        .show_separator_line(false)
        .frame(Frame::NONE.inner_margin(Margin {
            top: 6,
            ..Margin::ZERO
        }))
        .show_inside(ui, |ui| {
            let clicked = row(
                ui,
                palette,
                "Settings",
                Lead::Icon(Icon::Gear),
                view.settings_open,
                None,
            );
            if clicked.clicked {
                actions.push(Action::ShowSettings(!view.settings_open));
            }
        });

    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let active = view.tabs.active().id;
        for tab in view.tabs.iter() {
            let selected = tab.id == active && !view.settings_open;
            let lead = match tab {
                Tab { audio: true, .. } => Lead::Icon(Icon::Sound),
                Tab { awake: false, .. } if !tab.is_blank() => Lead::Icon(Icon::Moon),
                _ => Lead::Letter,
            };
            let result = ui
                .push_id(tab.id, |ui| {
                    row(ui, palette, &tab.label(), lead, selected, Some("Close tab"))
                })
                .inner;
            if result.removed {
                actions.push(Action::CloseTab(tab.id));
            } else if result.clicked {
                actions.push(Action::SelectTab(tab.id));
            }
        }

        if view.bookmarks.is_empty() {
            return;
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("Bookmarks").size(12.0).color(palette.muted));
        });
        ui.add_space(4.0);
        let (loose, filed): (Vec<_>, Vec<_>) =
            view.bookmarks.iter().partition(|b| b.folder.is_empty());
        for bookmark in loose {
            bookmark_row(ui, palette, bookmark, actions);
        }
        // Folders keep the order of their first bookmark.
        let mut folders: Vec<(&str, Vec<&Bookmark>)> = Vec::new();
        for bookmark in filed {
            match folders
                .iter_mut()
                .find(|(name, _)| *name == bookmark.folder)
            {
                Some((_, inside)) => inside.push(bookmark),
                None => folders.push((&bookmark.folder, vec![bookmark])),
            }
        }
        for (name, inside) in folders {
            let open = editing.open_folders.contains(name);
            let label = format!("{name} ({})", inside.len());
            let result = ui
                .push_id(("folder", name), |ui| {
                    row(ui, palette, &label, Lead::Icon(Icon::Folder), false, None)
                })
                .inner;
            if result.clicked && !editing.open_folders.remove(name) {
                editing.open_folders.insert(name.to_owned());
            }
            if open {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        for bookmark in inside {
                            bookmark_row(ui, palette, bookmark, actions);
                        }
                    });
                });
            }
        }
    });
}

fn bookmark_row(ui: &mut Ui, palette: Palette, bookmark: &Bookmark, actions: &mut Vec<Action>) {
    let result = ui
        .push_id(&bookmark.url, |ui| {
            row(
                ui,
                palette,
                &bookmark.title,
                Lead::Letter,
                false,
                Some("Remove bookmark"),
            )
        })
        .inner;
    if result.removed {
        actions.push(Action::RemoveBookmark(bookmark.url.clone()));
    } else if result.middle_clicked {
        actions.push(Action::OpenInNewTab(bookmark.url.clone()));
    } else if result.clicked {
        actions.push(Action::Open(bookmark.url.clone()));
    }
}

enum Lead {
    Icon(Icon),
    /// The first letter of the label, in place of a site icon.
    Letter,
}

struct RowResult {
    clicked: bool,
    middle_clicked: bool,
    removed: bool,
}

/// One line in the sidebar. With `remove`, a cross appears on hover and the middle button removes
/// a selected or hovered row.
fn row(
    ui: &mut Ui,
    palette: Palette,
    label: &str,
    lead: Lead,
    selected: bool,
    remove: Option<&str>,
) -> RowResult {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));

    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    let painter = ui.painter_at(rect);
    if selected || hovered {
        let fill = if selected {
            palette.surface
        } else {
            palette.hover.gamma_multiply(0.6)
        };
        painter.rect_filled(rect, 6.0, fill);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0_f32, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    if selected {
        let bar = Rect::from_center_size(
            pos2(rect.left() + 2.0, rect.center().y),
            vec2(2.0, ROW_HEIGHT * 0.55),
        );
        painter.rect_filled(bar, 1.0, palette.accent);
    }

    let color = if selected || hovered {
        palette.text
    } else {
        palette.muted
    };
    let lead_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
    match lead {
        Lead::Icon(icon) => icon.paint(&painter, lead_rect, color),
        Lead::Letter => {
            painter.rect_filled(lead_rect, 5.0, palette.hover);
            let letter = label.chars().find(|c| c.is_alphanumeric()).unwrap_or('•');
            painter.text(
                lead_rect.center(),
                Align2::CENTER_CENTER,
                letter.to_uppercase(),
                FontId::proportional(11.0),
                palette.text,
            );
        }
    }

    let mut result = RowResult {
        clicked: response.clicked(),
        middle_clicked: response.middle_clicked(),
        removed: false,
    };
    let mut text_right = rect.right() - 8.0;
    if let Some(remove) = remove
        && (hovered || selected)
    {
        text_right -= 24.0;
        let button =
            Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(22.0, 22.0));
        let response = icon_button_at(ui, palette, button, Icon::Close, remove, true);
        result.removed = response.clicked();
        result.clicked &= !result.removed;
    }

    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional(13.5),
        color,
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((text_right - rect.left() - 38.0).max(0.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let position = pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(position, galley, color);
    result
}

fn icon_button(ui: &mut Ui, palette: Palette, icon: Icon, label: &str, enabled: bool) -> Response {
    let (_, rect) = ui.allocate_space(vec2(32.0, 32.0));
    icon_button_at(ui, palette, rect, icon, label, enabled)
}

fn icon_button_at(
    ui: &mut Ui,
    palette: Palette,
    rect: Rect,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.id().with(label), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect, 6.0, palette.hover);
    }
    let color = match (enabled, icon) {
        (_, Icon::StarFilled) => palette.accent,
        (true, _) => palette.text,
        (false, _) => palette.muted.gamma_multiply(0.45),
    };
    icon.paint(ui.painter(), rect, color);
    response
}

fn toolbar(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let tab = view.tabs.active();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if icon_button(ui, palette, Icon::Sidebar, "Show or hide the sidebar", true).clicked() {
            actions.push(Action::Change(Settings {
                sidebar: !view.settings.sidebar,
                ..view.settings.clone()
            }));
        }
        if icon_button(ui, palette, Icon::Back, "Back", tab.back).clicked() {
            actions.push(Action::Back);
        }
        if icon_button(ui, palette, Icon::Forward, "Forward", tab.forward).clicked() {
            actions.push(Action::Forward);
        }
        if tab.loading {
            if icon_button(ui, palette, Icon::Close, "Stop", true).clicked() {
                actions.push(Action::Stop);
            }
        } else if icon_button(ui, palette, Icon::Reload, "Reload", !tab.is_blank()).clicked() {
            actions.push(Action::Reload);
        }
        ui.add_space(4.0);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !view.settings.sidebar
                && icon_button(ui, palette, Icon::Gear, "Settings", true).clicked()
            {
                actions.push(Action::ShowSettings(!view.settings_open));
            }
            let saved = view
                .bookmarks
                .iter()
                .any(|bookmark| bookmark.url == tab.url);
            let (icon, label) = if saved {
                (Icon::StarFilled, "Remove bookmark")
            } else {
                (Icon::Star, "Bookmark this page")
            };
            if icon_button(ui, palette, icon, label, !tab.is_blank()).clicked() {
                actions.push(Action::ToggleBookmark);
            }
            ui.add_space(4.0);
            address_bar(ui, tab, editing, actions);
        });
    });
}

fn address_bar(ui: &mut Ui, tab: &Tab, editing: &mut Editing, actions: &mut Vec<Action>) {
    let id = Id::new("address");
    // Follow the page, unless the user is in the middle of typing in the same tab.
    if !editing.address_focused || editing.last_tab != Some(tab.id) {
        editing.address.clone_from(&tab.url);
        editing.last_tab = Some(tab.id);
    }
    let response = field(ui, id, &mut editing.address, ui.available_width(), 14.0);

    if std::mem::take(&mut editing.focus_address) {
        response.request_focus();
        select_all(ui, id, &editing.address);
    } else if response.gained_focus() {
        select_all(ui, id, &editing.address);
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
        actions.push(Action::Go(editing.address.clone()));
    }
    editing.address_focused = response.has_focus();
}

fn field(ui: &mut Ui, id: Id, text: &mut String, width: f32, size: f32) -> Response {
    let height = size + 18.0;
    ui.add_sized(
        vec2(width, height),
        TextEdit::singleline(text)
            .id(id)
            .hint_text("Search or enter an address")
            .font(FontId::proportional(size))
            .vertical_align(Align::Center)
            .margin(Margin::symmetric(12, 6)),
    )
}

fn select_all(ui: &Ui, id: Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(text.chars().count()),
    )));
    state.store(ui.ctx(), id);
}

fn new_tab(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let width = (ui.available_width() - 48.0).clamp(120.0, 560.0);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.26).max(16.0));
        ui.label(RichText::new("RustySearch").size(34.0).strong());
        ui.add_space(18.0);
        let response = field(ui, Id::new("search"), &mut editing.search, width, 16.0);
        if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            actions.push(Action::Go(std::mem::take(&mut editing.search)));
        }
        ui.add_space(26.0);

        const COLUMNS: usize = 4;
        let gap = 10.0;
        let tile = vec2((width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32, 76.0);
        for bookmarks in view.bookmarks.chunks(COLUMNS).take(2) {
            ui.allocate_ui_with_layout(
                vec2(width, tile.y),
                Layout::left_to_right(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for bookmark in bookmarks {
                        if bookmark_tile(ui, palette, bookmark, tile).clicked() {
                            actions.push(Action::Open(bookmark.url.clone()));
                        }
                    }
                },
            );
            ui.add_space(gap);
        }
    });
}

fn bookmark_tile(ui: &mut Ui, palette: Palette, bookmark: &Bookmark, size: egui::Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let title = &bookmark.title;
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, title));
    let fill = if response.hovered() || response.has_focus() {
        palette.hover
    } else {
        palette.surface
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, fill);
    let letter = title.chars().find(|c| c.is_alphanumeric()).unwrap_or('•');
    painter.text(
        rect.center() - vec2(0.0, 11.0),
        Align2::CENTER_CENTER,
        letter.to_uppercase(),
        FontId::proportional(22.0),
        palette.text,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.clone(),
        FontId::proportional(12.0),
        palette.muted,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 16.0);
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(
        pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.bottom() - 26.0,
        ),
        galley,
        palette.muted,
    );
    response.on_hover_text(omnibox::site(&bookmark.url).unwrap_or_default())
}

fn settings(ui: &mut Ui, view: &View, palette: Palette, actions: &mut Vec<Action>) {
    let mut changed = view.settings.clone();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let width = (ui.available_width() - 48.0).clamp(200.0, 640.0);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal_top(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings").size(26.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            actions.push(Action::ShowSettings(false));
                        }
                    });
                });
                ui.add_space(12.0);

                let other = view.engine.other();
                card(ui, palette, "Engine", |ui| {
                    setting(ui, palette, "Default engine", "Used every time RustySearch starts.", |ui| {
                        for engine in [EngineKind::Servo, EngineKind::WebView2] {
                            let installed = engine == view.engine || view.other_installed;
                            ui.add_enabled_ui(installed, |ui| {
                                ui.selectable_value(&mut changed.default_engine, engine, engine.name());
                            });
                        }
                    });
                    let note = if view.other_installed {
                        "RustySearch restarts with your tabs and sign-ins. Only one engine runs at a time."
                            .to_owned()
                    } else {
                        format!("{} is not included in this copy of RustySearch.", other.name())
                    };
                    let title = format!("Running on {}", view.engine.name());
                    setting(ui, palette, &title, &note, |ui| {
                        let button = egui::Button::new(format!("Switch to {}", other.name()));
                        if ui.add_enabled(view.other_installed, button).clicked() {
                            actions.push(Action::SwitchEngine);
                        }
                    });
                });

                card(ui, palette, "Appearance", |ui| {
                    setting(ui, palette, "Theme", "Also asks websites to match.", |ui| {
                        ui.selectable_value(&mut changed.theme, Theme::Light, "Light");
                        ui.selectable_value(&mut changed.theme, Theme::Dark, "Dark");
                    });
                    setting(ui, palette, "Colour", "Used for highlights and buttons.", |ui| {
                        welcome::accents(ui, &mut changed.accent, changed.theme, palette);
                    });
                });

                card(ui, palette, "Browsing", |ui| {
                    setting(ui, palette, "Search with", "Used when you type words in the address bar.", |ui| {
                        choice(ui, "search", &mut changed.search, &SearchEngine::ALL.map(|e| (e, e.name())));
                    });
                    setting(
                        ui,
                        palette,
                        "Block ads and trackers",
                        "Off on YouTube, which can refuse to play videos otherwise.",
                        |ui| {
                            ui.checkbox(&mut changed.block_ads, "");
                        },
                    );
                    setting(ui, palette, "Reopen tabs", "Bring back your tabs when RustySearch starts.", |ui| {
                        ui.checkbox(&mut changed.restore_tabs, "");
                    });
                });

                card(ui, palette, "Setup", |ui| {
                    setting(
                        ui,
                        palette,
                        "Import from another browser",
                        "Opens the setup again, to bring bookmarks and preferences.",
                        |ui| {
                            if ui.button("Open setup").clicked() {
                                actions.push(Action::ShowWelcome);
                            }
                        },
                    );
                });

                card(ui, palette, "Memory", |ui| {
                    setting(
                        ui,
                        palette,
                        "Put background tabs to sleep",
                        "A sleeping tab uses no memory and reloads when you open it. Tabs playing sound stay awake.",
                        |ui| {
                            choice(
                                ui,
                                "sleep",
                                &mut changed.sleep_after,
                                &[
                                    (1, "After 1 minute"),
                                    (5, "After 5 minutes"),
                                    (15, "After 15 minutes"),
                                    (60, "After 1 hour"),
                                    (0, "Never"),
                                ],
                            );
                        },
                    );
                    if let Some(memory) = view.memory {
                        setting(
                            ui,
                            palette,
                            "In use now",
                            "RustySearch and every page process together.",
                            |ui| {
                                ui.label(format!("{} MB", memory / (1024 * 1024)));
                            },
                        );
                    }
                });
                ui.add_space(24.0);
            });
        });
    });
    if changed != *view.settings {
        actions.push(Action::Change(changed));
    }
}

fn card(ui: &mut Ui, palette: Palette, title: &str, content: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(13.0).color(palette.muted));
    Frame::NONE
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
    ui.add_space(6.0);
}

/// A title and note on the left, and its control on the right.
pub fn setting(
    ui: &mut Ui,
    palette: Palette,
    title: &str,
    note: &str,
    control: impl FnOnce(&mut Ui),
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            control(ui);
            ui.add_space(8.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(14.0));
                ui.add(
                    egui::Label::new(RichText::new(note).size(12.0).color(palette.muted)).wrap(),
                );
            });
        });
    });
    ui.add_space(4.0);
}

pub fn choice<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, options: &[(T, &str)]) {
    let current = options
        .iter()
        .find(|(option, _)| option == value)
        .map_or("Custom", |(_, name)| *name);
    egui::ComboBox::from_id_salt(id)
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (option, name) in options {
                ui.selectable_value(value, *option, *name);
            }
        });
}
