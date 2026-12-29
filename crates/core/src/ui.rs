//! The interface: tabs, toolbar, bookmarks, new tab page and settings. It reads the browser's state and
//! returns what the user asked for as [`Action`]s.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{
    Align, Align2, CentralPanel, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Panel, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextureId, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::app_icon::AppIcon;
use crate::engine::{EngineKind, TabId};
use crate::favicons::Favicons;
use crate::filters;
use crate::history::{self, Completion, History, Suggestion};
use crate::icons::Icon;
use crate::omnibox;
use crate::store::{Bookmark, SearchEngine, Settings, Theme};
use crate::tabs::{Tab, Tabs};
use crate::theme::Palette;
use crate::update::{Status, Version};
use crate::welcome::{self, Welcome};
use crate::zoom;

const SIDEBAR_WIDTH: f32 = 236.0;
/// The tabs stand in for the title bar, so the window buttons are in here too.
pub const TAB_STRIP_HEIGHT: f32 = 40.0;
const TOOLBAR_HEIGHT: f32 = 44.0;
const TOOLBAR_MARGIN: Margin = Margin::symmetric(10, 6);
/// The list of vertical tabs.
const SIDE_TABS_WIDTH: f32 = 220.0;
/// From one vertical tab to the next.
const SIDE_TAB_PITCH: f32 = 36.0;
const SIDE_TAB_GAP: f32 = 2.0;
const SIDE_MARGIN: f32 = 8.0;
/// Where the tabs across the top begin.
const TABS_LEFT: f32 = 8.0;
/// How far past the tabs one of them has to be pulled to leave the window.
const PULL_OUT: f32 = 40.0;
/// The bar that says that another browser is the default.
const WARNING_HEIGHT: f32 = 38.0;
const ROW_HEIGHT: f32 = 34.0;
/// Room for the icon and nothing else.
const PINNED_TAB_WIDTH: f32 = 40.0;
const TAB_WIDTH: std::ops::RangeInclusive<f32> = 64.0..=220.0;
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
/// Always left free next to the tabs, to drag the window by.
const DRAG_WIDTH: f32 = 48.0;
/// The space above the tabs. It belongs to the tab below it, so that a click at the very top of the
/// screen still reaches the tab.
const ABOVE_TABS: f32 = 6.0;
/// How long the other tabs take to make room for a dragged one, in seconds.
const MAKE_ROOM: f32 = 0.1;
/// Time between two steps when a tab is dragged past the end of a full strip, in seconds.
const SCROLL_STEP: f64 = 0.2;

#[derive(Debug, PartialEq)]
pub enum Action {
    NewTab,
    SelectTab(TabId),
    CloseTab(TabId),
    ToggleMute(TabId),
    /// Show the menu of a tab at the mouse pointer.
    TabMenu(TabId),
    /// Put a tab at this position.
    MoveTab(TabId, usize),
    /// Give a tab a window of its own, held by the mouse at this part of its width and height.
    PullOut(TabId, Vec2),
    /// Go to an address or search, from the text as typed.
    Go(String),
    Open(String),
    OpenInNewTab(String),
    Back,
    Forward,
    Reload,
    Stop,
    ResetZoom,
    ToggleReading,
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
    GoBackFilters,
    InstallUpdate,
    ClearHistory,
    ChooseDefaultBrowser,
}

/// What the interface needs to know to draw itself.
pub struct View<'a> {
    pub engine: EngineKind,
    pub other_installed: bool,
    /// Whether tabs can have windows of their own.
    pub can_pull_out: bool,
    pub settings: &'a Settings,
    pub tabs: &'a Tabs,
    pub bookmarks: &'a [Bookmark],
    pub history: &'a History,
    /// Of the page in front, in percent.
    pub zoom: u16,
    pub favicons: &'a Favicons,
    pub settings_open: bool,
    pub fullscreen: bool,
    pub maximized: bool,
    pub leaving: Option<&'a str>,
    pub notice: Option<&'a str>,
    /// Whether to say that another browser is the default.
    pub default_warning: bool,
    /// Not set in a copy that cannot update itself.
    pub update: Option<&'a Status>,
    /// Not set while they are not in use.
    pub filters: Option<Filters>,
    pub memory: Option<u64>,
}

/// The ad filters in use.
#[derive(Clone, Copy)]
pub struct Filters {
    pub version: Version,
    pub can_go_back: bool,
    pub going_back: bool,
}

impl View<'_> {
    /// Whether the area below the toolbar belongs to a web page.
    pub fn shows_page(&self) -> bool {
        !self.settings_open && self.leaving.is_none() && !self.tabs.active().is_blank()
    }
}

/// A tab on its way to another place in the strip.
struct Drag {
    tab: TabId,
    /// Where the pointer holds the tab, as a part of its width and height.
    grip: Vec2,
    /// When the strip may scroll again, in egui's time.
    scroll_at: f64,
}

/// How the tabs were laid out in the last frame.
#[derive(Clone, Copy)]
struct TabLayout {
    vertical: bool,
    /// Everything that belongs to the tabs.
    area: Rect,
    /// Where the tabs that are not pinned start.
    start: f32,
    /// From one of them to the next.
    pitch: f32,
    /// The place of the first one in view.
    first: usize,
    visible: usize,
}

/// Text being edited, which has to survive between frames.
#[derive(Default)]
pub struct Editing {
    address: String,
    address_focused: bool,
    focus_address: bool,
    /// What the user typed, without what was added to finish it.
    typed: String,
    completion: Option<Completion>,
    suggestions: Vec<Suggestion>,
    /// The suggestion picked with the arrow keys.
    chosen: Option<usize>,
    search: String,
    last_tab: Option<TabId>,
    open_folders: HashSet<String>,
    /// The first tab in view, when there are too many for the strip.
    first_tab: usize,
    /// The tab and tab count the strip was last scrolled for.
    strip_seen: (TabId, usize),
    drag: Option<Drag>,
    tab_layout: Option<TabLayout>,
    /// The height of the part of the window that stands in for a title bar.
    pub title_height: f32,
    /// Where the strip has something to click. The rest of it drags the window.
    pub strip_controls: Vec<Rect>,
    /// Set while the setup covers the whole window.
    pub welcome: Option<Welcome>,
}

impl Editing {
    pub fn focus_address(&mut self) {
        self.focus_address = true;
    }

    /// Whether the address bar is about to get the keyboard.
    pub fn wants_focus(&self) -> bool {
        self.focus_address
    }

    /// Whether a tab is held with the mouse.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The place for a tab that is dropped here, if this is where the tabs are.
    pub fn drop_place(&self, at: Pos2) -> Option<usize> {
        let tabs = self.tab_layout.filter(|tabs| tabs.area.contains(at))?;
        let along = if tabs.vertical { at.y } else { at.x };
        let past = ((along - tabs.start) / tabs.pitch).max(0.0) as usize;
        Some(tabs.first + past.min(tabs.visible))
    }

    /// Whether the list of suggestions is open.
    pub fn suggesting(&self) -> bool {
        !self.suggestions.is_empty()
    }

    fn stop_suggesting(&mut self) {
        self.typed.clear();
        self.completion = None;
        self.suggestions.clear();
        self.chosen = None;
    }

    /// Moves through the suggestions. What was typed comes before the first and after the last.
    fn choose_next(&mut self, down: bool) {
        let count = self.suggestions.len();
        self.chosen = match (self.chosen, down) {
            (None, true) => Some(0),
            (None, false) => Some(count - 1),
            (Some(index), true) => Some(index + 1).filter(|index| *index < count),
            (Some(index), false) => index.checked_sub(1),
        };
        let text = match self.chosen {
            Some(index) => &self.suggestions[index].url,
            None => &self.typed,
        };
        self.address.clone_from(text);
    }
}

/// Where the only tab of a new window is held, for a grip as in [`Action::PullOut`].
pub fn held_at(vertical: bool, grip: Vec2) -> Pos2 {
    let tab = if vertical {
        side_tab(TOOLBAR_HEIGHT + SIDE_MARGIN, 0.0, SIDE_TABS_WIDTH)
    } else {
        Rect::from_min_max(
            pos2(TABS_LEFT, ABOVE_TABS),
            pos2(TABS_LEFT + TAB_WIDTH.end(), TAB_STRIP_HEIGHT),
        )
    };
    tab.min + grip * tab.size()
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
    editing.tab_layout = None;
    editing.title_height = TAB_STRIP_HEIGHT;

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
        if view.settings.vertical_tabs {
            editing.title_height = TOOLBAR_HEIGHT;
            Panel::top("toolbar")
                .exact_size(TOOLBAR_HEIGHT)
                .show_separator_line(false)
                .frame(plain)
                .show_inside(ui, |ui| {
                    title_toolbar(ui, view, palette, editing, &mut actions);
                });
            Panel::left("tabs")
                .exact_size(SIDE_TABS_WIDTH)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(palette.strip))
                .show_inside(ui, |ui| side_tabs(ui, view, palette, editing, &mut actions));
        } else {
            Panel::top("tabs")
                .exact_size(TAB_STRIP_HEIGHT)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(palette.strip))
                .show_inside(ui, |ui| tab_strip(ui, view, palette, editing, &mut actions));
            Panel::top("toolbar")
                .exact_size(TOOLBAR_HEIGHT)
                .show_separator_line(false)
                .frame(plain.inner_margin(TOOLBAR_MARGIN))
                .show_inside(ui, |ui| toolbar(ui, view, palette, editing, &mut actions));
        }
        if editing.suggesting() {
            let height = editing.suggestions.len() as f32 * ROW_HEIGHT + 8.0;
            Panel::top("suggestions")
                .exact_size(height)
                .show_separator_line(false)
                .frame(plain.inner_margin(Margin {
                    left: 10,
                    right: 10,
                    top: 0,
                    bottom: 8,
                }))
                .show_inside(ui, |ui| {
                    suggestion_list(ui, view, palette, editing, &mut actions);
                });
            // The address bar closes the list in the next frame.
            if !editing.address_focused {
                ui.ctx().request_repaint();
            }
        }
        if view.default_warning {
            Panel::top("default warning")
                .exact_size(WARNING_HEIGHT)
                .show_separator_line(false)
                .frame(
                    Frame::NONE
                        .fill(palette.accent)
                        .inner_margin(Margin::symmetric(10, 0)),
                )
                .show_inside(ui, |ui| default_warning(ui, view, palette, &mut actions));
        }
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

/// The tabs across the top, in place of a title bar.
fn tab_strip(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let strip = ui.max_rect();
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    editing.strip_controls = window_buttons(ui, view, palette, strip, actions);

    let left = strip.left() + TABS_LEFT;
    let new_tab = vec2(32.0, 28.0);
    let taken = WINDOW_BUTTON_WIDTH * 3.0 + DRAG_WIDTH + new_tab.x + 8.0;
    let lane = Lane {
        vertical: false,
        start: left,
        room: strip.right() - taken - left,
        pinned: PINNED_TAB_WIDTH,
        loose: TAB_WIDTH,
    };
    let end = tabs(ui, view, palette, editing, actions, lane);

    let button = Rect::from_min_size(pos2(end + 6.0, strip.top() + 8.0), new_tab);
    let area = up_to(strip.top(), button);
    editing.strip_controls.push(area);
    if icon_button_in(ui, palette, area, button, Icon::Plus, "New tab", true).clicked() {
        actions.push(Action::NewTab);
    }
}

/// The toolbar as a title bar, for when the tabs are at the side.
fn title_toolbar(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let strip = ui.max_rect();
    editing.strip_controls = window_buttons(ui, view, palette, strip, actions);
    let mut area = strip;
    area.max.x -= WINDOW_BUTTON_WIDTH * 3.0 + (strip.width() * 0.1).max(DRAG_WIDTH);
    editing.strip_controls.push(area);
    let inside = UiBuilder::new().max_rect(area - TOOLBAR_MARGIN);
    ui.scope_builder(inside, |ui| toolbar(ui, view, palette, editing, actions));
}

/// The tabs as a list at the side.
fn side_tabs(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let area = ui.max_rect();
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let start = area.top() + SIDE_MARGIN;
    let lane = Lane {
        vertical: true,
        start,
        // The button for a new tab comes after them.
        room: area.bottom() - SIDE_MARGIN - SIDE_TAB_PITCH - start,
        pinned: SIDE_TAB_PITCH,
        loose: SIDE_TAB_PITCH..=SIDE_TAB_PITCH,
    };
    let end = tabs(ui, view, palette, editing, actions, lane);

    let button = side_tab(end, area.left(), area.right());
    let lead = Lead::Icon(Icon::Plus);
    let result = ui
        .push_id("new tab", |ui| {
            item(ui, palette, button, "New tab", lead, Shape::Row, None)
        })
        .inner;
    if result.clicked {
        actions.push(Action::NewTab);
    }
}

fn side_tab(top: f32, left: f32, right: f32) -> Rect {
    Rect::from_min_max(
        pos2(left + SIDE_MARGIN, top),
        pos2(right - SIDE_MARGIN, top + SIDE_TAB_PITCH - SIDE_TAB_GAP),
    )
}

/// The line that tabs stand in, from left to right or from top to bottom.
struct Lane {
    vertical: bool,
    start: f32,
    room: f32,
    /// How much of the line a pinned tab takes, if there is room.
    pinned: f32,
    /// The same for any other tab.
    loose: std::ops::RangeInclusive<f32>,
}

/// Draws the tabs, and returns where they end.
fn tabs(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
    lane: Lane,
) -> f32 {
    let strip = ui.max_rect();
    let start = lane.start;
    let along = |at: Pos2| if lane.vertical { at.y } else { at.x };
    let (least, most) = (*lane.loose.start(), *lane.loose.end());
    let room = lane.room.max(least);
    let count = view.tabs.iter().count();
    // Pinned tabs are always in view. The others get the room that is left.
    let pinned = view.tabs.pinned();
    let loose = count - pinned;
    let pin_pitch = ((room - least) / pinned.max(1) as f32).clamp(1.0, lane.pinned);
    let pins_end = start + pinned as f32 * pin_pitch;
    let room = room - (pins_end - start);
    let pitch = (room / loose.max(1) as f32).clamp(least, most);
    let visible = ((room / pitch) as usize).max(1).min(loose);

    // The wheel moves through tabs that do not fit. Otherwise the active one stays in view.
    let active = view.tabs.active().id;
    if editing.strip_seen != (active, count) {
        editing.strip_seen = (active, count);
        let index = view.tabs.iter().position(|tab| tab.id == active);
        if let Some(index) = index.unwrap_or_default().checked_sub(pinned) {
            editing.first_tab = editing
                .first_tab
                .clamp((index + 1).saturating_sub(visible), index);
        }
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
    editing.first_tab = editing.first_tab.min(loose - visible);

    // A tab that is pulled away from the others gets a window of its own.
    if let Some(drag) = &editing.drag
        && view.can_pull_out
        && count > 1
        && let Some(tab) = view.tabs.iter().find(|tab| tab.id == drag.tab)
        && !tab.pinned
        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
        && !pull_area(ui, strip, lane.vertical).contains(pointer)
        && ui.input(|input| input.pointer.primary_down())
    {
        actions.push(Action::PullOut(drag.tab, drag.grip));
        editing.drag = None;
    }

    // While a tab is dragged, the strip already shows the order that letting go would give.
    let mut order: Vec<&Tab> = view.tabs.iter().collect();
    let mut held = None;
    if let Some(drag) = &mut editing.drag
        && let Some(from) = order.iter().position(|tab| tab.id == drag.tab)
        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
    {
        // A pinned tab moves among the pinned ones, and any other among the rest.
        let (start, pitch, places) = if from < pinned {
            (start, pin_pitch, pinned)
        } else {
            (pins_end, pitch, visible)
        };
        let at = along(pointer) - along(drag.grip.to_pos2()) * pitch;
        let last = start + (places - 1) as f32 * pitch;
        let first = if from < pinned {
            editing.first_tab
        } else if at < start - 4.0 {
            editing.first_tab.saturating_sub(1)
        } else if at > last + 4.0 {
            (editing.first_tab + 1).min(loose - visible)
        } else {
            editing.first_tab
        };
        if first != editing.first_tab {
            let now = ui.input(|input| input.time);
            if now >= drag.scroll_at {
                editing.first_tab = first;
                drag.scroll_at = now + SCROLL_STEP;
            }
            let wait = std::time::Duration::from_secs_f64(drag.scroll_at - now);
            ui.ctx().request_repaint_after(wait);
        }
        let at = at.clamp(start, last);
        let before = if from < pinned {
            0
        } else {
            pinned + editing.first_tab
        };
        let to = before + ((at - start) / pitch).round() as usize;
        let tab = order.remove(from);
        order.insert(to, tab);
        held = Some((tab, at, to));
    }

    let first = pinned + editing.first_tab;
    let shown = first..first + visible;
    let make_room = if view.settings.low_end {
        0.0
    } else {
        MAKE_ROOM
    };
    let mut places = Vec::with_capacity(pinned + visible);
    for (slot, tab) in order.iter().enumerate() {
        let mut place = slot as f32;
        if let Some((held, ..)) = held {
            place = ui
                .ctx()
                .animate_value_with_time(place_id(tab), place, make_room);
            if held.id == tab.id {
                continue;
            }
        }
        if slot < pinned {
            places.push((*tab, start + place * pin_pitch));
        } else if shown.contains(&slot) {
            places.push((*tab, pins_end + (place - first as f32) * pitch));
        }
    }
    // The dragged tab comes last, so that it is on top.
    places.extend(held.map(|(tab, at, _)| (tab, at)));

    for (tab, at) in places {
        let pitch = if tab.pinned { pin_pitch } else { pitch };
        let rect = if lane.vertical {
            let mut rect = side_tab(at, strip.left(), strip.right());
            rect.max.y = rect.max.y.min(at + pitch);
            rect
        } else {
            Rect::from_min_max(
                pos2(at, strip.top() + ABOVE_TABS),
                pos2(at + pitch, strip.bottom()),
            )
        };
        let held = held.filter(|(held, ..)| held.id == tab.id);
        if !lane.vertical {
            editing.strip_controls.push(up_to(strip.top(), rect));
        }
        let lead = match tab {
            Tab { muted: true, .. } => Lead::Icon(Icon::Muted),
            Tab { audio: true, .. } => Lead::Icon(Icon::Sound),
            _ => match view.favicons.get(ui.ctx(), &tab.url) {
                // A sleeping tab looks faded.
                Some(icon) if !tab.awake => Lead::Asleep(icon),
                // A pinned tab has no title next to it, so it needs its letter to be told apart.
                None if !tab.awake && !tab.is_blank() && !tab.pinned => Lead::Icon(Icon::Moon),
                icon => Lead::Site(icon),
            },
        };
        let selected = held.is_some() || tab.id == active && !view.settings_open;
        let shape = if lane.vertical {
            Shape::SideTab { selected }
        } else {
            Shape::Tab { selected }
        };
        let result = ui
            .push_id(tab.id, |ui| {
                item(
                    ui,
                    palette,
                    rect,
                    &tab.label(),
                    lead,
                    shape,
                    // On a pinned tab, it would take the place of the icon.
                    (!tab.pinned).then_some("Close tab"),
                )
            })
            .inner;
        if let Some((_, _, to)) = held {
            if !result.dragged {
                editing.drag = None;
                // Escape also ends a drag, and leaves the tab where it was.
                let dropped = ui.input(|input| input.pointer.primary_released());
                if dropped && view.tabs.iter().nth(to).is_some_and(|at| at.id != tab.id) {
                    actions.push(Action::MoveTab(tab.id, to));
                }
            }
        } else if result.drag_started {
            let origin = ui.input(|input| input.pointer.press_origin());
            let grip = origin.map(|origin| {
                ((origin - rect.min) / rect.size()).clamp(Vec2::ZERO, Vec2::splat(1.0))
            });
            // There is nowhere to put the only tab, so it takes the window along.
            let alone = count == 1;
            editing.drag = grip.filter(|_| !alone).map(|grip| Drag {
                tab: tab.id,
                grip,
                scroll_at: 0.0,
            });
            // Forget where the tabs were in an earlier drag.
            for (slot, tab) in view.tabs.iter().enumerate() {
                ui.ctx()
                    .animate_value_with_time(place_id(tab), slot as f32, 0.0);
            }
            actions.push(Action::SelectTab(tab.id));
            actions.extend(
                grip.filter(|_| alone)
                    .map(|grip| Action::PullOut(tab.id, grip)),
            );
        } else if (tab.audio || tab.muted) && !tab.pinned && view.engine.can_mute() && {
            let rect = Rect::from_center_size(lead_center(rect), vec2(24.0, 24.0));
            let id = ui.id().with(("mute", tab.id));
            let label = if tab.muted { "Unmute tab" } else { "Mute tab" };
            let response = ui.interact(rect, id, Sense::click());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            response.clicked()
        } {
            actions.push(Action::ToggleMute(tab.id));
        } else if result.secondary_clicked {
            actions.push(Action::TabMenu(tab.id));
        } else if result.removed || result.middle_clicked {
            actions.push(Action::CloseTab(tab.id));
        } else if result.clicked {
            actions.push(Action::SelectTab(tab.id));
        }
    }

    if lane.vertical && pinned > 0 && loose > 0 {
        let line = Stroke::new(1.0_f32, palette.control);
        let across = strip.shrink2(vec2(SIDE_MARGIN * 2.0, 0.0)).x_range();
        ui.painter()
            .hline(across, pins_end - SIDE_TAB_GAP / 2.0, line);
    }
    editing.tab_layout = Some(TabLayout {
        vertical: lane.vertical,
        area: strip,
        start: pins_end,
        pitch,
        first,
        visible,
    });
    pins_end + visible as f32 * pitch
}

/// Where a dragged tab still belongs to its window. Along the tabs, that is as far as the window goes.
fn pull_area(ui: &Ui, strip: Rect, vertical: bool) -> Rect {
    let mut area = ui.ctx().content_rect();
    if vertical {
        area.min.x = strip.left();
        area.max.x = strip.right();
    } else {
        area.min.y = strip.top();
        area.max.y = strip.bottom();
    }
    area.expand(PULL_OUT)
}

/// The same rectangle, but starting at `top`.
fn up_to(top: f32, rect: Rect) -> Rect {
    rect.with_min_y(top)
}

fn place_id(tab: &Tab) -> Id {
    Id::new(("tab place", tab.id))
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
            bookmark_row(ui, view, palette, bookmark, actions);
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
                            bookmark_row(ui, view, palette, bookmark, actions);
                        }
                    });
                });
            }
        }
    });
}

fn bookmark_row(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    bookmark: &Bookmark,
    actions: &mut Vec<Action>,
) {
    // Reading the icons of a thousand bookmarks can wait until they are scrolled to.
    let place = Rect::from_min_size(ui.cursor().min, vec2(1.0, ROW_HEIGHT));
    let icon = ui
        .is_rect_visible(place)
        .then(|| view.favicons.get(ui.ctx(), &bookmark.url))
        .flatten();
    let result = ui
        .push_id(&bookmark.url, |ui| {
            row(
                ui,
                palette,
                &bookmark.title,
                Lead::Site(icon),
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
    /// The icon of a site, or the first letter of the label if it has none.
    Site(Option<TextureId>),
    Asleep(TextureId),
}

struct RowResult {
    clicked: bool,
    middle_clicked: bool,
    secondary_clicked: bool,
    removed: bool,
    drag_started: bool,
    dragged: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Row,
    Tab { selected: bool },
    SideTab { selected: bool },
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
    let selected = matches!(
        shape,
        Shape::Tab { selected: true } | Shape::SideTab { selected: true }
    );
    let (area, sense) = match shape {
        Shape::Row => (rect, Sense::click()),
        Shape::SideTab { .. } => (rect, Sense::click_and_drag()),
        Shape::Tab { .. } => (
            up_to(rect.top() - ABOVE_TABS, rect),
            Sense::click_and_drag(),
        ),
    };
    let response = ui.interact(area, ui.id().with("item"), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));

    let dragging = ui.ctx().dragged_id().is_some();
    let hovered = response.hovered() || !dragging && ui.rect_contains_pointer(area);
    let painter = ui.painter_at(rect);
    let corners = match shape {
        Shape::Row | Shape::SideTab { .. } => CornerRadius::same(6),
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
        let bar = if let Shape::SideTab { .. } = shape {
            Rect::from_min_size(
                pos2(rect.left(), rect.top() + 9.0),
                vec2(3.0, rect.height() - 18.0),
            )
        } else {
            Rect::from_min_size(
                pos2(rect.left() + 10.0, rect.top()),
                vec2(rect.width() - 20.0, 2.0),
            )
        };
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
    let lead_rect = Rect::from_center_size(lead_center(rect), vec2(18.0, 18.0));
    match lead {
        Lead::Icon(icon) => icon.paint(&painter, lead_rect, color),
        Lead::Site(icon) => site_icon(&painter, palette, lead_rect, label, icon),
        Lead::Asleep(icon) => {
            painter.image(
                icon,
                lead_rect.shrink(1.0),
                WHOLE,
                Color32::WHITE.gamma_multiply(0.4),
            );
        }
    }

    let mut result = RowResult {
        clicked: response.clicked(),
        middle_clicked: response.middle_clicked(),
        secondary_clicked: response.secondary_clicked(),
        removed: false,
        drag_started: response.drag_started_by(egui::PointerButton::Primary),
        dragged: response.dragged(),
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
    let galley = line(ui, label, 13.5, color, text_width);
    let position = pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(position, galley, color);
    result
}

/// The middle of the icon at the start of a tab or a row. A pinned tab is no wider than its icon.
fn lead_center(rect: Rect) -> Pos2 {
    let x = (rect.width() / 2.0).min(PINNED_TAB_WIDTH / 2.0);
    pos2(rect.left() + x, rect.center().y)
}

/// All of a texture.
const WHOLE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

fn site_icon(
    painter: &egui::Painter,
    palette: Palette,
    rect: Rect,
    label: &str,
    icon: Option<TextureId>,
) {
    if let Some(icon) = icon {
        painter.image(icon, rect.shrink(1.0), WHOLE, Color32::WHITE);
        return;
    }
    painter.rect_filled(rect, 5.0, palette.hover);
    let letter = label.chars().find(|c| c.is_alphanumeric()).unwrap_or('•');
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter.to_uppercase(),
        FontId::proportional(11.0),
        palette.text,
    );
}

fn default_warning(ui: &mut Ui, view: &View, palette: Palette, actions: &mut Vec<Action>) {
    ui.horizontal_centered(|ui| {
        ui.add_space(4.0);
        ui.label(RichText::new("RustySearch isn't your default browser").color(Color32::WHITE));
        ui.add_space(4.0);
        let button = egui::Button::new(RichText::new("Make default").color(palette.accent))
            .fill(Color32::WHITE)
            .stroke(Stroke::NONE);
        if ui.add(button).clicked() {
            actions.push(Action::ChooseDefaultBrowser);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (_, rect) = ui.allocate_space(vec2(28.0, 28.0));
            let button = ui.interact(rect, ui.id().with("dismiss warning"), Sense::click());
            button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Dismiss"));
            if button.hovered() || button.has_focus() {
                let shade = Color32::from_white_alpha(48);
                ui.painter().rect_filled(rect, 6.0, shade);
            }
            Icon::Close.paint(ui.painter(), rect, Color32::WHITE);
            if button.clicked() {
                actions.push(Action::Change(Settings {
                    default_warning: false,
                    ..view.settings.clone()
                }));
            }
        });
    });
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
    icon_button_in(ui, palette, rect, rect, icon, label, enabled)
}

/// A button that also takes clicks around it, in all of `area`.
fn icon_button_in(
    ui: &mut Ui,
    palette: Palette,
    area: Rect,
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
    let response = ui.interact(area, ui.id().with(label), sense);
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
                let button = egui::Button::new(RichText::new("Update").color(Color32::WHITE))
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
            let label = if tab.reading {
                "Show the whole page"
            } else {
                "Reading mode"
            };
            let (_, rect) = ui.allocate_space(vec2(32.0, 32.0));
            if tab.reading {
                ui.painter()
                    .rect_filled(rect, 6.0, palette.accent.gamma_multiply(0.3));
            }
            let button = icon_button_at(ui, palette, rect, Icon::Article, label, view.shows_page());
            if button.on_hover_text(format!("{label} (F9)")).clicked() {
                actions.push(Action::ToggleReading);
            }
            if view.zoom != zoom::USUAL && view.shows_page() {
                let label = format!("{}%", view.zoom);
                let button = ui.add(egui::Button::new(label).frame_when_inactive(false));
                button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Reset zoom"));
                if button.clicked() {
                    actions.push(Action::ResetZoom);
                }
            }
            ui.add_space(4.0);
            address_bar(ui, view, tab, editing, actions);
        });
    });
}

fn address_bar(
    ui: &mut Ui,
    view: &View,
    tab: &Tab,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    let id = Id::new("address");
    // Follow the page, unless the user is in the middle of typing in the same tab.
    if !editing.address_focused || editing.last_tab != Some(tab.id) {
        editing.address.clone_from(&tab.url);
        editing.last_tab = Some(tab.id);
        editing.stop_suggesting();
    } else if !editing.suggestions.is_empty() {
        let (down, up) = ui.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            (
                input.consume_key(none, Key::ArrowDown),
                input.consume_key(none, Key::ArrowUp),
            )
        });
        if down != up {
            editing.choose_next(down);
            let end = editing.address.chars().count();
            select(ui, id, end, end);
        }
    }
    let response = field(ui, id, &mut editing.address, ui.available_width(), 14.0);

    if response.changed() {
        let longer = editing.address.chars().count() > editing.typed.chars().count();
        editing.typed.clone_from(&editing.address);
        editing.chosen = None;
        editing.suggestions =
            history::suggest(&editing.typed, view.tabs, view.bookmarks, view.history);
        // Finishing the name after a character was deleted would bring it right back.
        editing.completion = longer
            .then(|| history::complete(&editing.typed, view.bookmarks, view.history))
            .flatten();
        if let Some(completion) = &editing.completion {
            // The added part is selected, so that typing on replaces it.
            editing.address.clone_from(&completion.text);
            let typed = editing.typed.chars().count();
            select(ui, id, typed, editing.address.chars().count());
            ui.ctx().request_repaint();
        }
    }

    if std::mem::take(&mut editing.focus_address) {
        response.request_focus();
        select(ui, id, 0, editing.address.chars().count());
    } else if response.gained_focus() {
        select(ui, id, 0, editing.address.chars().count());
        editing.typed.clear();
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
        if let Some(suggestion) = editing.chosen.and_then(|i| editing.suggestions.get(i)) {
            open_suggestion(suggestion, tab, actions);
        } else if let Some(completion) = &editing.completion
            && completion.text == editing.address
        {
            actions.push(Action::Open(completion.url.clone()));
        } else {
            actions.push(Action::Go(editing.address.clone()));
        }
        editing.stop_suggesting();
    }
    editing.address_focused = response.has_focus();
}

fn open_suggestion(suggestion: &Suggestion, current: &Tab, actions: &mut Vec<Action>) {
    match suggestion.tab {
        Some(tab) => {
            actions.push(Action::SelectTab(tab));
            if current.is_blank() {
                actions.push(Action::CloseTab(current.id));
            }
        }
        None => actions.push(Action::Open(suggestion.url.clone())),
    }
}

/// The list below the address bar. The page moves down for it, as nothing of ours can cover a page.
fn suggestion_list(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    editing: &mut Editing,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut opened = false;
    for (index, suggestion) in editing.suggestions.iter().enumerate() {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_HEIGHT));
        let response = ui.interact(rect, ui.id().with(index), Sense::click());
        let label = if suggestion.title.is_empty() {
            history::short(&suggestion.url)
        } else {
            &suggestion.title
        };
        let chosen = editing.chosen == Some(index);
        response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, label));
        let painter = ui.painter_at(rect);
        if chosen || response.hovered() {
            painter.rect_filled(rect, 6.0, palette.hover);
        }
        let lead =
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
        site_icon(
            &painter,
            palette,
            lead,
            label,
            view.favicons.get(ui.ctx(), &suggestion.url),
        );

        let mut right = rect.right() - 12.0;
        let note = match suggestion {
            Suggestion { tab: Some(_), .. } => "Switch to tab",
            Suggestion { saved: true, .. } => "Bookmark",
            _ => "",
        };
        if !note.is_empty() {
            let font = FontId::proportional(12.0);
            let place = pos2(right, rect.center().y);
            let drawn = painter.text(place, Align2::RIGHT_CENTER, note, font, palette.accent);
            right = drawn.left() - 12.0;
        }
        let left = rect.left() + 38.0;
        let title = line(ui, label, 13.5, palette.text, (right - left) * 0.6);
        let address_left = left + title.size().x + 10.0;
        let place = |x: f32, height: f32| pos2(x, rect.center().y - height / 2.0);
        painter.galley(place(left, title.size().y), title, palette.text);
        if !suggestion.title.is_empty() && right - address_left > 40.0 {
            let short = history::short(&suggestion.url);
            let address = line(ui, short, 12.0, palette.muted, right - address_left);
            painter.galley(
                place(address_left, address.size().y),
                address,
                palette.muted,
            );
        }

        // A press already takes the focus from the address bar, which closes this list. So it
        // cannot wait for the button to come up again.
        let pressed = ui.input(|input| {
            let pointer = &input.pointer;
            pointer.primary_pressed() && pointer.interact_pos().is_some_and(|at| rect.contains(at))
        });
        if pressed || response.clicked() {
            open_suggestion(suggestion, view.tabs.active(), actions);
            opened = true;
        }
    }
    if opened {
        editing.stop_suggesting();
        editing.address_focused = false;
        ui.ctx()
            .memory_mut(|memory| memory.surrender_focus(Id::new("address")));
    }
}

/// One line of text that ends in dots if it does not fit.
fn line(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> Arc<egui::Galley> {
    let font = FontId::proportional(size);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.fonts_mut(|fonts| fonts.layout_job(job))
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

fn select(ui: &Ui, id: Id, from: usize, to: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let range = CCursorRange::two(CCursor::new(from), CCursor::new(to));
    state.cursor.set_char_range(Some(range));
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
                        if bookmark_tile(ui, view, palette, bookmark, tile).clicked() {
                            actions.push(Action::Open(bookmark.url.clone()));
                        }
                    }
                },
            );
            ui.add_space(gap);
        }
    });
}

fn bookmark_tile(
    ui: &mut Ui,
    view: &View,
    palette: Palette,
    bookmark: &Bookmark,
    size: Vec2,
) -> Response {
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
    let middle = rect.center() - vec2(0.0, 11.0);
    if let Some(icon) = view.favicons.get(ui.ctx(), &bookmark.url) {
        let place = Rect::from_center_size(middle, vec2(26.0, 26.0));
        site_icon(&painter, palette, place, title, Some(icon));
    } else {
        let letter = title.chars().find(|c| c.is_alphanumeric()).unwrap_or('•');
        painter.text(
            middle,
            Align2::CENTER_CENTER,
            letter.to_uppercase(),
            FontId::proportional(22.0),
            palette.text,
        );
    }
    let galley = line(ui, title, 12.0, palette.muted, size.x - 16.0);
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
                    setting(ui, palette, "Tabs", "Across the top, or in a list at the side.", |ui| {
                        ui.selectable_value(&mut changed.vertical_tabs, true, "Side");
                        ui.selectable_value(&mut changed.vertical_tabs, false, "Top");
                    });
                    app_icons(ui, palette, &mut changed.app_icon);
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
                            tick_box(ui, palette, &mut changed.block_ads, "");
                        },
                    );
                    let note = "For suggestions in the address bar. The list never leaves this PC.";
                    setting(ui, palette, "Remember visited pages", note, |ui| {
                        tick_box(ui, palette, &mut changed.history, "");
                        let some = view.history.iter().next().is_some();
                        if ui.add_enabled(some, egui::Button::new("Forget all")).clicked() {
                            actions.push(Action::ClearHistory);
                        }
                    });
                    // Windows only knows the copies that were installed.
                    if view.update.is_some() {
                        let note = "Opens links from other apps here. You pick it in Windows Settings.";
                        setting(ui, palette, "Default browser", note, |ui| {
                            if ui.button("Choose").clicked() {
                                actions.push(Action::ChooseDefaultBrowser);
                            }
                        });
                    }
                    setting(ui, palette, "Reopen tabs", "Bring back your tabs when RustySearch starts.", |ui| {
                        tick_box(ui, palette, &mut changed.restore_tabs, "");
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

                card(ui, palette, "Performance", |ui| {
                    setting(
                        ui,
                        palette,
                        "Low-end mode",
                        "For weaker PCs. Background tabs sleep after 2 minutes at most, and tabs and pages leave out animations.",
                        |ui| {
                            tick_box(ui, palette, &mut changed.low_end, "");
                        },
                    );
                    setting(
                        ui,
                        palette,
                        "Put background tabs to sleep",
                        "A sleeping tab uses no memory and reloads when you open it. Before that, it stands still after 15 seconds. With Never, background tabs keep running. Tabs that play sound or download stay awake.",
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
                    setting(
                        ui,
                        palette,
                        "Memory limit",
                        "Above this, the background tabs you left first go to sleep early. The page in front, tabs you left less than a minute ago, and tabs that play sound or download are left alone.",
                        |ui| {
                            choice(
                                ui,
                                "memory limit",
                                &mut changed.memory_limit,
                                &[
                                    (1000, "1 GB"),
                                    (2000, "2 GB"),
                                    (4000, "4 GB"),
                                    (0, "No limit"),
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

/// The icons to choose from. There are too many to fit next to their title.
fn app_icons(ui: &mut Ui, palette: Palette, chosen: &mut AppIcon) {
    const SIZE: f32 = 44.0;
    let note = "Shown in the taskbar, on the desktop and in the Start menu.";
    setting(ui, palette, "App icon", note, |ui| {
        ui.label(RichText::new(chosen.name()).color(palette.muted));
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for icon in AppIcon::ALL {
            let (rect, response) =
                ui.allocate_exact_size(vec2(SIZE + 14.0, SIZE + 14.0), Sense::click());
            let selected = *chosen == icon;
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::Button, true, selected, icon.name())
            });
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 10.0, palette.hover);
            }
            if selected {
                let ring = Stroke::new(2.0_f32, palette.accent);
                ui.painter()
                    .rect_stroke(rect, 10.0, ring, StrokeKind::Inside);
            }
            app_icon(
                ui,
                icon,
                Rect::from_center_size(rect.center(), vec2(SIZE, SIZE)),
            );
            if response.on_hover_text(icon.name()).clicked() {
                *chosen = icon;
            }
        }
    });
    ui.add_space(4.0);
}

pub fn app_icon(ui: &Ui, icon: AppIcon, rect: Rect) {
    if let Some(texture) = icon.texture(ui.ctx(), rect.width()) {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(texture, rect, whole, Color32::WHITE);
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
        Status::Failed => "Could not look for updates just now.".into(),
        Status::Ready(installer) => {
            format!("Version {} is ready.", installer.version)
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
    if let Some(shown) = view.filters
        && let Some(date) = filters::date(shown.version)
    {
        let note = if shown.going_back {
            "Going back takes a minute. Reload pages after that.".into()
        } else if shown.can_go_back {
            format!("From {date}. If they break videos or sites, go back to the ones before.")
        } else {
            format!("From {date}.")
        };
        setting(ui, palette, "Ad filters", &note, |ui| {
            let button = egui::Button::new("Go back");
            if shown.can_go_back && ui.add_enabled(!shown.going_back, button).clicked() {
                actions.push(Action::GoBackFilters);
            }
        });
    }
    let note = "Downloads new versions and ad filters while RustySearch is open. A new version is installed the next time you open it.";
    setting(ui, palette, "Update automatically", note, |ui| {
        tick_box(ui, palette, &mut changed.auto_update, "");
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

/// A box to tick, as high as a button so that it lines up with one. The outline keeps an empty one
/// easy to see.
pub fn tick_box(ui: &mut Ui, palette: Palette, ticked: &mut bool, label: &str) {
    let text = (!label.is_empty()).then(|| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter()
            .layout_no_wrap(label.to_owned(), font, palette.text)
    });
    let width = 20.0 + text.as_ref().map_or(0.0, |text| 8.0 + text.size().x);
    let height =
        ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
    let (area, mut response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    if response.clicked() {
        *ticked = !*ticked;
        response.mark_changed();
    }
    let on = *ticked;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), on, label)
    });
    if let Some(text) = text {
        let corner = egui::pos2(area.left() + 28.0, area.center().y - text.size().y / 2.0);
        ui.painter().galley(corner, text, palette.text);
    }
    let rect = Rect::from_center_size(
        area.left_center() + egui::vec2(10.0, 0.0),
        egui::Vec2::splat(18.0),
    );
    let (fill, outline) = match (on, response.hovered() || response.has_focus()) {
        (true, false) => (palette.accent, palette.accent),
        (true, true) => (palette.accent, palette.text),
        (false, false) => (palette.control, palette.muted),
        (false, true) => (palette.hover, palette.text),
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        4,
        fill,
        Stroke::new(1.0_f32, outline),
        egui::StrokeKind::Inside,
    );
    if on {
        let tick = [(-4.0, 0.0), (-1.0, 3.5), (4.5, -3.5)];
        let points = tick.map(|(x, y)| rect.center() + egui::vec2(x, y));
        painter.line(points.to_vec(), Stroke::new(2.0_f32, Color32::WHITE));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{SavedTab, Session};

    /// The interface with `count` tabs, in a window 1000 points wide.
    struct Strip {
        context: egui::Context,
        tabs: Tabs,
        editing: Editing,
        can_pull_out: bool,
        settings: Settings,
        history: History,
        zoom: u16,
        default_warning: bool,
        favicons: Favicons,
        actions: Vec<Action>,
        time: f64,
    }

    impl Strip {
        fn new(count: usize) -> Self {
            let tabs = (1..=count).map(|number| SavedTab {
                title: String::new(),
                url: number.to_string(),
                pinned: false,
            });
            let mut strip = Self {
                context: egui::Context::default(),
                tabs: Tabs::restore(Session {
                    tabs: tabs.collect(),
                    active: 0,
                }),
                editing: Editing::default(),
                can_pull_out: true,
                settings: Settings::default(),
                history: History::default(),
                zoom: 100,
                default_warning: false,
                favicons: Favicons::new("nowhere".into()),
                actions: Vec::new(),
                time: 0.0,
            };
            strip.frame(Vec::new());
            strip
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let view = View {
                engine: EngineKind::WebView2,
                other_installed: false,
                can_pull_out: self.can_pull_out,
                settings: &self.settings,
                tabs: &self.tabs,
                bookmarks: &[],
                history: &self.history,
                zoom: self.zoom,
                favicons: &self.favicons,
                settings_open: false,
                fullscreen: false,
                maximized: false,
                leaving: None,
                notice: None,
                default_warning: self.default_warning,
                update: None,
                filters: None,
                memory: None,
            };
            let mut actions = Vec::new();
            let editing = &mut self.editing;
            let _ = self.context.run_ui(input, |ui| {
                actions.extend(show(ui, &view, editing, &mut |_, _| {}));
            });
            for action in actions {
                match action {
                    Action::SelectTab(id) => self.tabs.select(id),
                    Action::MoveTab(id, index) => self.tabs.move_to(id, index),
                    Action::CloseTab(id) => self.tabs.close(id),
                    other => self.actions.push(other),
                }
            }
        }

        fn point(&mut self, x: f32) {
            self.frame(vec![egui::Event::PointerMoved(pos2(x, 25.0))]);
        }

        fn button(&mut self, x: f32, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton {
                pos: pos2(x, 25.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }

        fn hold(&mut self, from: f32, to: f32) {
            self.point(from);
            self.button(from, true);
            self.point((from + to) / 2.0);
            self.point(to);
        }

        fn order(&self) -> String {
            let urls: Vec<_> = self.tabs.iter().map(|tab| tab.url.as_str()).collect();
            urls.join(" ")
        }
    }

    /// The address bar of a new tab, in a browser that has visited two pages.
    fn address_bar() -> Strip {
        let mut strip = Strip::new(1);
        strip.history.visit("https://www.youtube.com/watch?v=1");
        strip.history.visit("https://yoga.example/");
        strip.history.visit("https://yoga.example/");
        strip.editing.focus_address();
        strip.frame(Vec::new());
        strip.frame(Vec::new());
        strip
    }

    fn key(key: Key) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]
    }

    fn text(text: &str) -> Vec<egui::Event> {
        vec![egui::Event::Text(text.into())]
    }

    #[test]
    fn typing_finishes_the_name_of_a_site() {
        let mut strip = address_bar();
        strip.frame(text("y"));
        assert_eq!(strip.editing.address, "yoga.example");
        strip.frame(text("o"));
        strip.frame(text("u"));
        assert_eq!(strip.editing.address, "youtube.com");
        strip.frame(key(Key::Enter));
        let url = "https://www.youtube.com/".into();
        assert_eq!(strip.actions, [Action::Open(url)]);
        assert!(!strip.editing.suggesting());
    }

    #[test]
    fn a_click_selects_the_whole_address() {
        let mut strip = address_bar();
        let address = "https://example.com/a/long/address";
        strip.tabs.active_mut().url = address.into();
        strip.frame(key(Key::Escape));
        strip.frame(Vec::new());
        let at = pos2(300.0, TAB_STRIP_HEIGHT + 22.0);
        let press = |pressed| {
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]
        };
        strip.frame(vec![egui::Event::PointerMoved(at)]);
        strip.frame(press(true));
        // A click takes several frames, and the hand is never quite still.
        strip.frame(Vec::new());
        strip.frame(vec![egui::Event::PointerMoved(at + vec2(1.0, 0.0))]);
        strip.frame(press(false));
        strip.frame(Vec::new());
        strip.frame(text("x"));
        assert_eq!(strip.editing.address, "x");
    }

    #[test]
    fn deleting_does_not_finish_the_name_again() {
        let mut strip = address_bar();
        strip.frame(text("you"));
        strip.frame(key(Key::Backspace));
        assert_eq!(strip.editing.address, "you");
        strip.frame(key(Key::Enter));
        assert_eq!(strip.actions, [Action::Go("you".into())]);
    }

    #[test]
    fn arrows_pick_a_suggestion() {
        let mut strip = address_bar();
        strip.frame(text("watch"));
        assert_eq!(strip.editing.suggestions.len(), 1);
        strip.frame(key(Key::ArrowDown));
        let url = "https://www.youtube.com/watch?v=1";
        assert_eq!(strip.editing.address, url);
        strip.frame(key(Key::ArrowDown));
        assert_eq!(strip.editing.address, "watch");
        strip.frame(key(Key::ArrowUp));
        strip.frame(key(Key::Enter));
        assert_eq!(strip.actions, [Action::Open(url.into())]);
    }

    #[test]
    fn a_press_opens_a_suggestion() {
        let mut strip = address_bar();
        strip.frame(text("watch"));
        let at = pos2(300.0, TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + 15.0);
        strip.frame(vec![egui::Event::PointerMoved(at)]);
        strip.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        let url = "https://www.youtube.com/watch?v=1";
        assert_eq!(strip.actions, [Action::Open(url.into())]);
        strip.frame(Vec::new());
        assert!(!strip.editing.suggesting());
        assert_eq!(strip.editing.address, "1", "shows the page's address again");
    }

    #[test]
    fn the_speaker_mutes_and_the_other_button_opens_a_menu() {
        let mut strip = Strip::new(3);
        let id = strip.tabs.iter().nth(1).unwrap().id;
        strip.tabs.get_mut(id).unwrap().audio = true;
        strip.point(248.0);
        strip.button(248.0, true);
        strip.button(248.0, false);
        assert_eq!(strip.actions, [Action::ToggleMute(id)]);
        assert_eq!(
            strip.tabs.active().url,
            "1",
            "the tab stays in the background"
        );

        strip.actions.clear();
        for pressed in [true, false] {
            strip.frame(vec![egui::Event::PointerButton {
                pos: pos2(300.0, 25.0),
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        assert_eq!(strip.actions, [Action::TabMenu(id)]);
    }

    #[test]
    fn a_click_on_the_zoom_resets_it() {
        let mut strip = Strip::new(1);
        // Left of the settings, the star and reading mode.
        let at = pos2(864.0, TAB_STRIP_HEIGHT + 22.0);
        for zoom in [100, 125] {
            strip.zoom = zoom;
            strip.frame(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                strip.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
            let expected: &[Action] = if zoom == 100 {
                &[]
            } else {
                &[Action::ResetZoom]
            };
            assert_eq!(strip.actions, expected);
        }
    }

    #[test]
    fn the_default_browser_warning_has_two_buttons() {
        let mut strip = Strip::new(1);
        strip.default_warning = true;
        strip.frame(Vec::new());
        let y = TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + WARNING_HEIGHT / 2.0;
        for x in [320.0, 976.0] {
            let at = pos2(x, y);
            strip.frame(vec![egui::Event::PointerMoved(at)]);
            strip.frame(vec![button_at(at, true)]);
            strip.frame(vec![button_at(at, false)]);
        }
        let dismissed = Settings {
            default_warning: false,
            ..Settings::default()
        };
        assert_eq!(
            strip.actions,
            [Action::ChooseDefaultBrowser, Action::Change(dismissed)]
        );
    }

    #[test]
    fn the_article_button_needs_a_page() {
        let mut strip = Strip::new(1);
        let at = pos2(902.0, TAB_STRIP_HEIGHT + 22.0);
        for url in ["", "https://example.com/"] {
            strip.tabs.active_mut().url = url.into();
            strip.frame(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                strip.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
            let expected: &[Action] = if url.is_empty() {
                &[]
            } else {
                &[Action::ToggleReading]
            };
            assert_eq!(strip.actions, expected);
        }
    }

    // Three tabs fill the room at their full width, so they start at 8, 228 and 448.

    #[test]
    fn dragging_moves_a_tab_and_selects_it() {
        let mut strip = Strip::new(3);
        strip.hold(300.0, 540.0);
        assert_eq!(strip.order(), "1 2 3", "nothing moves before the drop");
        assert_eq!(strip.tabs.active().url, "2");
        strip.button(540.0, false);
        assert_eq!(strip.order(), "1 3 2");

        strip.hold(500.0, -40.0);
        strip.button(-40.0, false);
        assert_eq!(strip.order(), "2 1 3");
        assert_eq!(strip.tabs.active().url, "2");
    }

    #[test]
    fn the_top_edge_belongs_to_the_tabs() {
        let mut strip = Strip::new(3);
        // The last tab ends at 668, and the button for a new one starts at 674.
        for x in [300.0, 690.0] {
            let at = pos2(x, 0.0);
            let controls = &strip.editing.strip_controls;
            assert!(controls.iter().any(|rect| rect.contains(at)));
            strip.frame(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                strip.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
        }
        assert_eq!(strip.tabs.active().url, "2");
        assert_eq!(strip.actions, [Action::NewTab]);
    }

    #[test]
    fn a_small_move_is_a_click() {
        let mut strip = Strip::new(3);
        strip.hold(300.0, 303.0);
        strip.button(303.0, false);
        assert_eq!(strip.order(), "1 2 3");
        assert_eq!(strip.tabs.active().url, "2");
        assert!(strip.editing.drag.is_none());
    }

    #[test]
    fn escape_puts_the_tab_back() {
        let mut strip = Strip::new(3);
        strip.hold(100.0, 540.0);
        strip.frame(vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        strip.point(560.0);
        strip.button(560.0, false);
        assert_eq!(strip.order(), "1 2 3");
        assert!(strip.editing.drag.is_none());
    }

    #[test]
    fn a_tab_that_closes_while_dragged_is_let_go() {
        let mut strip = Strip::new(3);
        strip.hold(100.0, 540.0);
        strip.tabs.close(strip.tabs.active().id);
        strip.point(300.0);
        strip.button(300.0, false);
        assert_eq!(strip.order(), "2 3");
        strip.hold(100.0, 330.0);
        strip.button(330.0, false);
        assert_eq!(strip.order(), "3 2");
    }

    #[test]
    fn pinned_tabs_are_narrow_and_keep_to_themselves() {
        let mut strip = Strip::new(4);
        let ids: Vec<_> = strip.tabs.iter().map(|tab| tab.id).collect();
        strip.tabs.set_pinned(ids[0], true);
        strip.tabs.set_pinned(ids[1], true);
        strip.frame(Vec::new());
        // The pinned ones start at 8 and 48, and the others at 88 and 308.
        strip.hold(28.0, 500.0);
        strip.button(500.0, false);
        assert_eq!(strip.order(), "2 1 3 4");
        strip.hold(400.0, 20.0);
        strip.button(20.0, false);
        assert_eq!(strip.order(), "2 1 4 3");
        assert_eq!(strip.tabs.active().url, "4");
        strip.point(28.0);
        strip.button(28.0, true);
        strip.button(28.0, false);
        assert_eq!(strip.tabs.active().url, "2");
    }

    #[test]
    fn pinned_tabs_leave_room_for_the_others() {
        let mut strip = Strip::new(60);
        let ids: Vec<_> = strip.tabs.iter().map(|tab| tab.id).collect();
        for id in &ids[..59] {
            strip.tabs.set_pinned(*id, true);
        }
        strip.frame(Vec::new());
        let last = strip.editing.strip_controls.iter().rev().nth(1).unwrap();
        assert!(last.right() < 1000.0 - WINDOW_BUTTON_WIDTH * 3.0);

        // Nothing but pinned tabs.
        strip.tabs.set_pinned(ids[59], true);
        strip.frame(Vec::new());
    }

    #[test]
    fn a_full_strip_scrolls_along() {
        let mut strip = Strip::new(30);
        strip.hold(40.0, 990.0);
        for _ in 0..200 {
            strip.point(990.0);
        }
        strip.button(990.0, false);
        assert_eq!(strip.tabs.iter().last().unwrap().url, "1");
        assert_eq!(strip.tabs.active().url, "1");
    }

    /// Moves the pointer through `points` with the button held from the first one on.
    fn hold_through(strip: &mut Strip, points: &[Pos2]) {
        strip.frame(vec![egui::Event::PointerMoved(points[0])]);
        strip.frame(vec![button_at(points[0], true)]);
        for point in &points[1..] {
            strip.frame(vec![egui::Event::PointerMoved(*point)]);
        }
    }

    fn button_at(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn a_tab_pulled_away_leaves_the_window() {
        let mut strip = Strip::new(3);
        let id = strip.tabs.iter().nth(1).unwrap().id;
        // Half way along the second tab, which is 220 wide.
        let from = pos2(338.0, 23.0);
        hold_through(&mut strip, &[from, pos2(338.0, 60.0)]);
        assert!(strip.actions.is_empty(), "still close to the others");
        strip.frame(vec![egui::Event::PointerMoved(pos2(338.0, 90.0))]);
        assert_eq!(
            strip.actions,
            [Action::PullOut(id, vec2(0.5, 0.5))],
            "leaves once"
        );
        strip.frame(vec![egui::Event::PointerMoved(pos2(338.0, 200.0))]);
        assert_eq!(strip.actions.len(), 1);
        assert!(!strip.editing.dragging());
        assert_eq!(
            held_at(false, vec2(0.5, 0.5)),
            pos2(118.0, 23.0),
            "the new window keeps it under the pointer"
        );
    }

    #[test]
    fn tabs_that_cannot_leave_stay() {
        let far = [pos2(20.0, 25.0), pos2(20.0, 60.0), pos2(20.0, 300.0)];
        let mut strip = Strip::new(3);
        strip.can_pull_out = false;
        hold_through(&mut strip, &far);
        assert!(strip.actions.is_empty());

        let mut strip = Strip::new(3);
        strip.tabs.set_pinned(strip.tabs.active().id, true);
        strip.frame(Vec::new());
        hold_through(&mut strip, &far);
        assert!(strip.actions.is_empty());
    }

    #[test]
    fn the_only_tab_takes_the_window_along() {
        let mut strip = Strip::new(1);
        hold_through(&mut strip, &[pos2(118.0, 23.0), pos2(130.0, 25.0)]);
        let id = strip.tabs.active().id;
        assert_eq!(strip.actions, [Action::PullOut(id, vec2(0.5, 0.5))]);
        assert!(!strip.editing.dragging());
    }

    #[test]
    fn a_dropped_tab_lands_between_the_others() {
        let mut strip = Strip::new(3);
        let place = |strip: &Strip, x, y| strip.editing.drop_place(pos2(x, y));
        assert_eq!(place(&strip, 2.0, 20.0), Some(0));
        assert_eq!(place(&strip, 300.0, 20.0), Some(1));
        assert_eq!(place(&strip, 800.0, 20.0), Some(3));
        assert_eq!(place(&strip, 300.0, 60.0), None);

        strip.settings.vertical_tabs = true;
        strip.frame(Vec::new());
        assert_eq!(place(&strip, 300.0, 20.0), None);
        assert_eq!(place(&strip, 100.0, 100.0), Some(1));
        assert_eq!(place(&strip, 100.0, 500.0), Some(3));
    }

    #[test]
    fn vertical_tabs_work_like_the_others() {
        let mut strip = Strip::new(3);
        strip.settings.vertical_tabs = true;
        strip.frame(Vec::new());
        assert_eq!(strip.editing.title_height, TOOLBAR_HEIGHT);
        // They start at 52, 88 and 124, and the button for a new one at 160.
        let click = |strip: &mut Strip, at| {
            strip.frame(vec![egui::Event::PointerMoved(at)]);
            strip.frame(vec![button_at(at, true)]);
            strip.frame(vec![button_at(at, false)]);
        };
        click(&mut strip, pos2(60.0, 105.0));
        assert_eq!(strip.tabs.active().url, "2");
        click(&mut strip, pos2(60.0, 177.0));
        assert_eq!(strip.actions, [Action::NewTab]);
        strip.actions.clear();

        let down = [pos2(60.0, 69.0), pos2(60.0, 100.0), pos2(60.0, 141.0)];
        hold_through(&mut strip, &down);
        strip.frame(vec![button_at(down[2], false)]);
        assert_eq!(strip.order(), "2 3 1");

        let id = strip.tabs.iter().next().unwrap().id;
        let away = [pos2(110.0, 69.0), pos2(200.0, 69.0), pos2(300.0, 69.0)];
        hold_through(&mut strip, &away);
        assert_eq!(strip.actions, [Action::PullOut(id, vec2(0.5, 0.5))]);
        assert_eq!(held_at(true, vec2(0.5, 0.5)), pos2(110.0, 69.0));
    }

    #[test]
    fn many_vertical_tabs_leave_room_for_the_button() {
        let mut strip = Strip::new(40);
        strip.settings.vertical_tabs = true;
        strip.tabs.select_index(usize::MAX);
        strip.frame(Vec::new());
        let tabs = strip.editing.tab_layout.unwrap();
        assert_eq!(tabs.first + tabs.visible, 40, "the active tab is in view");
        let end = tabs.start + tabs.visible as f32 * tabs.pitch;
        assert!(end + SIDE_TAB_PITCH <= 600.0);
    }
}
