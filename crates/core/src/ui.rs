//! The interface: tabs, toolbar, bookmarks, new tab page and settings. It reads the browser's state and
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
use crate::update::{Status, Version};
use crate::welcome::{self, Welcome};

const SIDEBAR_WIDTH: f32 = 236.0;
/// The tabs stand in for the title bar, so the window buttons are in here too.
pub const TAB_STRIP_HEIGHT: f32 = 40.0;
const TOOLBAR_HEIGHT: f32 = 44.0;
const ROW_HEIGHT: f32 = 34.0;
const TAB_WIDTH: std::ops::RangeInclusive<f32> = 64.0..=220.0;
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
/// Always left free next to the tabs, to drag the window by.
const DRAG_WIDTH: f32 = 48.0;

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
    Minimize,
    ToggleMaximize,
    CloseWindow,
    CheckForUpdates,
    InstallUpdate,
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
    pub maximized: bool,
    pub leaving: Option<&'a str>,
    pub notice: Option<&'a str>,
    /// Not set in a copy that cannot update itself.
    pub update: Option<&'a Status>,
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
    /// The first tab in view, when there are too many for the strip.
    first_tab: usize,
    /// The tab and tab count the strip was last scrolled for.
    strip_seen: (TabId, usize),
    /// Where the strip has something to click. The rest of it drags the window.
    pub strip_controls: Vec<Rect>,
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
    editing.strip_controls.clear();

    if view.leaving.is_none()
        && let Some(welcome) = &mut editing.welcome
    {
        CentralPanel::default().frame(plain).show_inside(ui, |ui| {
            welcome::show(ui, view, welcome, palette, &mut actions);
            let mut strip = ui.max_rect();
            strip.max.y = strip.min.y + TAB_STRIP_HEIGHT;
            editing.strip_controls = window_buttons(ui, view, palette, strip, &mut actions);
        });
        return actions;
    }

    if !view.fullscreen {
        Panel::top("tabs")
            .exact_size(TAB_STRIP_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(palette.strip))
            .show_inside(ui, |ui| tab_strip(ui, view, palette, editing, &mut actions));
        Panel::top("toolbar")
            .exact_size(TOOLBAR_HEIGHT)
            .show_separator_line(false)
            .frame(plain.inner_margin(Margin::symmetric(10, 6)))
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
        if view.settings.bookmarks_sidebar {
            Panel::left("bookmarks")
                .exact_size(SIDEBAR_WIDTH)
                .resizable(false)
                .show_separator_line(false)
                .frame(plain.inner_margin(Margin::same(8)))
                .show_inside(ui, |ui| {
                    bookmark_list(ui, view, palette, editing, &mut actions)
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

fn tab_strip(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let strip = ui.max_rect();
    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let mut controls = window_buttons(ui, view, palette, strip, actions);

    let left = strip.left() + 8.0;
    let new_tab = vec2(32.0, 28.0);
    let taken = WINDOW_BUTTON_WIDTH * 3.0 + DRAG_WIDTH + new_tab.x + 8.0;
    let room = (strip.right() - taken - left).max(*TAB_WIDTH.start());
    let count = view.tabs.iter().count();
    let width = (room / count as f32).clamp(*TAB_WIDTH.start(), *TAB_WIDTH.end());
    let visible = ((room / width) as usize).clamp(1, count);

    // The wheel moves through tabs that do not fit. Otherwise the active one stays in view.
    let active = view.tabs.active().id;
    if editing.strip_seen != (active, count) {
        editing.strip_seen = (active, count);
        let index = view.tabs.iter().position(|tab| tab.id == active);
        let index = index.unwrap_or_default();
        editing.first_tab = editing
            .first_tab
            .clamp((index + 1).saturating_sub(visible), index);
    }
    if ui.rect_contains_pointer(strip) {
        ui.input(|input| {
            for event in &input.events {
                if let egui::Event::MouseWheel { delta, .. } = event {
                    if delta.x + delta.y > 0.0 {
                        editing.first_tab = editing.first_tab.saturating_sub(1);
                    } else {
                        editing.first_tab += 1;
                    }
                }
            }
        });
    }
    editing.first_tab = editing.first_tab.min(count - visible);

    let mut x = left;
    for tab in view.tabs.iter().skip(editing.first_tab).take(visible) {
        let rect = Rect::from_min_max(pos2(x, strip.top() + 6.0), pos2(x + width, strip.bottom()));
        x += width;
        controls.push(rect);
        let lead = match tab {
            Tab { audio: true, .. } => Lead::Icon(Icon::Sound),
            Tab { awake: false, .. } if !tab.is_blank() => Lead::Icon(Icon::Moon),
            _ => Lead::Letter,
        };
        let selected = tab.id == active && !view.settings_open;
        let result = ui
            .push_id(tab.id, |ui| {
                item(
                    ui,
                    palette,
                    rect,
                    &tab.label(),
                    lead,
                    Shape::Tab { selected },
                    Some("Close tab"),
                )
            })
            .inner;
        if result.removed || result.middle_clicked {
            actions.push(Action::CloseTab(tab.id));
        } else if result.clicked {
            actions.push(Action::SelectTab(tab.id));
        }
    }

    let button = Rect::from_min_size(pos2(x + 6.0, strip.top() + 8.0), new_tab);
    controls.push(button);
    if icon_button_at(ui, palette, button, Icon::Plus, "New tab", true).clicked() {
        actions.push(Action::NewTab);
    }
    editing.strip_controls = controls;
}

/// Minimise, maximise and close, at the right end of the strip. Returns where they are.
fn window_buttons(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    strip: Rect,
    actions: &mut Vec<Action>,
) -> Vec<Rect> {
    let maximize = if view.maximized {
        (Icon::Restore, "Restore")
    } else {
        (Icon::Maximize, "Maximize")
    };
    let buttons = [
        (Icon::Close, "Close", Action::CloseWindow),
        (maximize.0, maximize.1, Action::ToggleMaximize),
        (Icon::Minimize, "Minimize", Action::Minimize),
    ];
    let mut right = strip.right();
    buttons
        .into_iter()
        .map(|(icon, label, action)| {
            let rect = Rect::from_min_max(
                pos2(right - WINDOW_BUTTON_WIDTH, strip.top()),
                pos2(right, strip.bottom()),
            );
            right = rect.left();
            let response = ui.interact(rect, ui.id().with(label), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            let mut color = palette.text;
            if response.hovered() || response.has_focus() {
                let fill = if icon == Icon::Close {
                    color = egui::Color32::WHITE;
                    egui::Color32::from_rgb(196, 43, 28)
                } else {
                    palette.hover
                };
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            icon.paint(ui.painter(), rect, color);
            if response.clicked() {
                actions.push(action);
            }
            rect
        })
        .collect()
}

fn bookmark_list(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new("Bookmarks").size(12.0).color(palette.muted));
    });
    ui.add_space(4.0);
    if view.bookmarks.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label("Press Ctrl+D on a page to add one.");
        });
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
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
                    row(ui, palette, &label, Lead::Icon(Icon::Folder), None)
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

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Row,
    Tab { selected: bool },
}

/// One line in the bookmarks sidebar.
fn row(ui: &mut Ui, palette: Palette, label: &str, lead: Lead, remove: Option<&str>) -> RowResult {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_HEIGHT));
    item(ui, palette, rect, label, lead, Shape::Row, remove)
}

/// A tab or a bookmark. With `remove`, a cross appears on hover and on the selected tab.
fn item(
    ui: &mut Ui,
    palette: Palette,
    rect: Rect,
    label: &str,
    lead: Lead,
    shape: Shape,
    remove: Option<&str>,
) -> RowResult {
    let selected = shape == Shape::Tab { selected: true };
    let response = ui.interact(rect, ui.id().with("item"), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));

    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    let painter = ui.painter_at(rect);
    let corners = match shape {
        Shape::Row => CornerRadius::same(6),
        // A tab stands on the toolbar.
        Shape::Tab { .. } => CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
    };
    if selected {
        painter.rect_filled(rect, corners, palette.background);
        let bar = Rect::from_min_size(
            pos2(rect.left() + 10.0, rect.top()),
            vec2(rect.width() - 20.0, 2.0),
        );
        painter.rect_filled(bar, 1.0, palette.accent);
    } else if hovered {
        painter.rect_filled(rect, corners, palette.hover.gamma_multiply(0.6));
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            corners,
            Stroke::new(1.0_f32, palette.accent),
            egui::StrokeKind::Inside,
        );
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
    // On a narrow tab the cross would leave no room to click the tab itself.
    if let Some(remove) = remove
        && (selected || hovered && rect.width() > 90.0)
    {
        text_right -= 24.0;
        let button =
            Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(22.0, 22.0));
        let response = icon_button_at(ui, palette, button, Icon::Close, remove, true);
        result.removed = response.clicked();
        result.clicked &= !result.removed;
    }

    let text_width = text_right - rect.left() - 38.0;
    if text_width < 20.0 {
        return result;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional(13.5),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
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
        if icon_button(ui, palette, Icon::Sidebar, "Show or hide bookmarks", true).clicked() {
            actions.push(Action::Change(Settings {
                bookmarks_sidebar: !view.settings.bookmarks_sidebar,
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
            if icon_button(ui, palette, Icon::Gear, "Settings", true).clicked() {
                actions.push(Action::ShowSettings(!view.settings_open));
            }
            if let Some(Status::Ready(installer)) = view.update {
                let button = egui::Button::new(RichText::new("Update").color(palette.on_accent))
                    .fill(palette.accent);
                let note = format!(
                    "Version {} is ready. Restarts RustySearch with your tabs.",
                    installer.version
                );
                if ui.add(button).on_hover_text(note).clicked() {
                    actions.push(Action::InstallUpdate);
                }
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
                        view.engine.blocking_note(),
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
                card(ui, palette, "Updates", |ui| updates(ui, view, palette, &mut changed, actions));
                ui.add_space(24.0);
            });
        });
    });
    if changed != *view.settings {
        actions.push(Action::Change(changed));
    }
}

fn updates(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    changed: &mut Settings,
    actions: &mut Vec<Action>,
) {
    let title = format!("Version {}", Version::current());
    let Some(status) = view.update else {
        let note = "Only an installed copy of RustySearch updates itself.";
        return setting(ui, palette, &title, note, |_| {});
    };
    let note = match status {
        Status::NotChecked => String::new(),
        Status::Checking => "Looking for a newer version…".into(),
        Status::Downloading(version) => format!("Downloading version {version}…"),
        Status::UpToDate => "This is the newest version.".into(),
        Status::Failed => "Could not get updates. RustySearch tries again later.".into(),
        Status::Ready(installer) => {
            format!("Version {} is ready to install.", installer.version)
        }
    };
    setting(ui, palette, &title, &note, |ui| {
        if let Status::Ready(_) = status {
            if ui.button("Restart and update").clicked() {
                actions.push(Action::InstallUpdate);
            }
        } else {
            let busy = matches!(status, Status::Checking | Status::Downloading(_));
            let button = egui::Button::new("Check now");
            if ui.add_enabled(!busy, button).clicked() {
                actions.push(Action::CheckForUpdates);
            }
        }
    });
    let note = "Downloads new versions in the background, and installs them when you close RustySearch.";
    setting(ui, palette, "Update automatically", note, |ui| {
        ui.checkbox(&mut changed.auto_update, "");
    });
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
