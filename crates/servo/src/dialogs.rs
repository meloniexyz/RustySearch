//! Things a page asks the browser to show: message boxes, drop-down lists, menus and sign-in forms.

use egui::{Area, Button, Frame, Id, Key, Modal, Order, RichText, ScrollArea, Ui};
use servo::{
    AuthenticationRequest, ContextMenu, ContextMenuItem, DeviceIntRect, EmbedderControl,
    EmbedderControlId, PermissionRequest, SelectElement, SelectElementOption,
    SelectElementOptionOrOptgroup, SimpleDialog,
};

const MENU_WIDTH: f32 = 180.0;

pub enum Dialog {
    Simple(SimpleDialog),
    Select(SelectElement),
    Menu(ContextMenu),
    SignIn {
        request: AuthenticationRequest,
        name: String,
        password: String,
    },
    Permission(PermissionRequest),
}

enum Answer {
    Yes,
    No,
}

impl Dialog {
    /// Controls that RustySearch does not support are dropped, which tells the page they were
    /// dismissed.
    pub fn from_control(control: EmbedderControl) -> Option<Self> {
        match control {
            EmbedderControl::SimpleDialog(dialog) => Some(Self::Simple(dialog)),
            EmbedderControl::SelectElement(select) => Some(Self::Select(select)),
            EmbedderControl::ContextMenu(menu) => Some(Self::Menu(menu)),
            _ => None,
        }
    }

    pub fn sign_in(request: AuthenticationRequest) -> Self {
        Self::SignIn {
            request,
            name: String::new(),
            password: String::new(),
        }
    }

    pub fn is(&self, id: EmbedderControlId) -> bool {
        match self {
            Self::Select(select) => select.id() == id,
            Self::Menu(menu) => menu.id() == id,
            _ => false,
        }
    }

    /// Shows the dialog. Returns it back for as long as it stays open.
    pub fn show(self, ui: &mut Ui, page: egui::Rect) -> Option<Self> {
        match self {
            Self::Simple(dialog) => simple(ui, dialog),
            Self::Select(select) => self::select(ui, page, select),
            Self::Menu(menu) => self::menu(ui, page, menu),
            Self::SignIn {
                request,
                mut name,
                mut password,
            } => {
                let site = request.url().origin().unicode_serialization();
                let answer = ask(ui, &site, "Sign in", |ui| {
                    ui.label("This site is asking you to sign in.");
                    ui.add(egui::TextEdit::singleline(&mut name).hint_text("User name"));
                    let field = egui::TextEdit::singleline(&mut password);
                    ui.add(field.password(true).hint_text("Password"));
                });
                match answer {
                    Some(Answer::Yes) => request.authenticate(name, password),
                    Some(Answer::No) => {}
                    None => {
                        return Some(Self::SignIn {
                            request,
                            name,
                            password,
                        });
                    }
                }
                None
            }
            Self::Permission(request) => {
                let message = format!("Let this page use {:?}?", request.feature());
                match ask(ui, "Permission", "Allow", |ui| drop(ui.label(message))) {
                    Some(Answer::Yes) => request.allow(),
                    Some(Answer::No) => request.deny(),
                    None => return Some(Self::Permission(request)),
                }
                None
            }
        }
    }
}

fn ask(ui: &Ui, title: &str, yes: &str, content: impl FnOnce(&mut Ui)) -> Option<Answer> {
    let mut answer = None;
    Modal::new(Id::new("page-dialog")).show(ui.ctx(), |ui| {
        ui.set_width(340.0);
        ui.label(RichText::new(title).size(16.0).strong());
        ui.add_space(6.0);
        ScrollArea::vertical().max_height(300.0).show(ui, content);
        ui.add_space(10.0);
        egui::Sides::new().show(
            ui,
            |_| {},
            |ui| {
                if ui.button(yes).clicked() || ui.input(|input| input.key_pressed(Key::Enter)) {
                    answer = Some(Answer::Yes);
                }
                if ui.button("Cancel").clicked() || ui.input(|input| input.key_pressed(Key::Escape))
                {
                    answer = Some(Answer::No);
                }
            },
        );
    });
    answer
}

fn simple(ui: &Ui, mut dialog: SimpleDialog) -> Option<Dialog> {
    // Named as the page's own words, so that a page cannot pass them off as the browser's.
    let answer = ask(ui, "This page says", "OK", |ui| match &mut dialog {
        SimpleDialog::Alert(alert) => drop(ui.label(alert.message())),
        SimpleDialog::Confirm(confirm) => drop(ui.label(confirm.message())),
        SimpleDialog::Prompt(prompt) => {
            ui.label(prompt.message());
            let mut value = prompt.current_value().to_owned();
            if ui.text_edit_singleline(&mut value).changed() {
                prompt.set_current_value(&value);
            }
        }
    });
    match (answer, dialog) {
        (None, dialog) => return Some(Dialog::Simple(dialog)),
        (Some(_), SimpleDialog::Alert(alert)) => alert.confirm(),
        (Some(Answer::Yes), SimpleDialog::Confirm(confirm)) => confirm.confirm(),
        (Some(Answer::No), SimpleDialog::Confirm(confirm)) => confirm.dismiss(),
        (Some(Answer::Yes), SimpleDialog::Prompt(prompt)) => prompt.confirm(),
        (Some(Answer::No), SimpleDialog::Prompt(prompt)) => prompt.dismiss(),
    }
    None
}

fn select(ui: &Ui, page: egui::Rect, mut select: SelectElement) -> Option<Dialog> {
    let multiple = select.allow_select_multiple();
    let mut chosen = select.selected_options();
    let mut done = false;
    let anchor = to_points(ui, page, select.position());
    let response = Area::new(Id::new("page-select"))
        .fixed_pos(anchor.left_bottom())
        .constrain_to(page)
        .order(Order::Foreground)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(anchor.width().max(MENU_WIDTH));
                let mut option = |ui: &mut Ui, option: &SelectElementOption| {
                    let selected = chosen.contains(&option.id);
                    let button = Button::selectable(selected, &option.label);
                    if ui.add_enabled(!option.is_disabled, button).clicked() {
                        if !multiple {
                            chosen = vec![option.id];
                            done = true;
                        } else if selected {
                            chosen.retain(|id| *id != option.id);
                        } else {
                            chosen.push(option.id);
                        }
                    }
                };
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for entry in select.options() {
                        match entry {
                            SelectElementOptionOrOptgroup::Option(entry) => option(ui, entry),
                            SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                ui.label(RichText::new(label).strong());
                                options.iter().for_each(|entry| option(ui, entry));
                            }
                        }
                    }
                });
            });
        })
        .response;
    let escaped = ui.input(|input| input.key_pressed(Key::Escape));
    select.select(chosen);
    if done || escaped || response.clicked_elsewhere() {
        select.submit();
        return None;
    }
    Some(Dialog::Select(select))
}

fn menu(ui: &Ui, page: egui::Rect, menu: ContextMenu) -> Option<Dialog> {
    let mut chosen = None;
    let anchor = to_points(ui, page, menu.position());
    let response = Area::new(Id::new("page-menu"))
        .fixed_pos(anchor.left_bottom())
        .constrain_to(page)
        .order(Order::Foreground)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(MENU_WIDTH);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    for item in menu.items() {
                        match item {
                            ContextMenuItem::Item {
                                label,
                                action,
                                enabled,
                            } => {
                                let button = Button::selectable(false, label);
                                if ui.add_enabled(*enabled, button).clicked() {
                                    chosen = Some(*action);
                                }
                            }
                            ContextMenuItem::Separator => drop(ui.separator()),
                        }
                    }
                });
            });
        })
        .response;
    let escaped = ui.input(|input| input.key_pressed(Key::Escape));
    if let Some(action) = chosen {
        menu.select(action);
    } else if escaped || response.clicked_elsewhere() {
        menu.dismiss();
    } else {
        return Some(Dialog::Menu(menu));
    }
    None
}

/// Converts an area on the page, in physical pixels, to its place in the window.
fn to_points(ui: &Ui, page: egui::Rect, area: DeviceIntRect) -> egui::Rect {
    let scale = ui.ctx().pixels_per_point();
    let point = |x: i32, y: i32| page.min + egui::vec2(x as f32, y as f32) / scale;
    egui::Rect::from_min_max(point(area.min.x, area.min.y), point(area.max.x, area.max.y))
}
