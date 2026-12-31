//! The parts that all of Aegis's interface is made of: buttons, rows, switches, fields and
//! lists. Each has its hover, press, focus and disabled state here, and its name for screen
//! readers, so that they are the same everywhere.

use egui::{
    Align, Button, Color32, ComboBox, Frame, Id, Layout, Margin, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetText, WidgetType, vec2,
};

use super::motion;
use super::shorten;
use crate::theme::{self, colors, icon, size};

pub(super) fn white(text: &str) -> RichText {
    RichText::new(text)
        .font(theme::strong(13.0))
        .color(Color32::WHITE)
}

/// Says to a screen reader what a widget without text is.
pub(super) fn name_it(response: &Response, kind: WidgetType, on: bool, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(kind, on, name));
}

/// Tells a screen reader the name of a field whose label stands beside it.
pub(super) fn called(field: Response, name: &str) -> Response {
    field
        .ctx
        .accesskit_node_builder(field.id, |node| node.set_label(name));
    field
}

/// Draws text in `area` without moving what comes next.
pub(super) fn write_in(ui: &mut Ui, area: egui::Rect, layout: Layout, text: RichText) {
    ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout))
        .add(egui::Label::new(text).truncate().selectable(false));
}

/// The title of one of Aegis's own pages.
pub(super) fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::headline(30.0)));
}

/// Turns the list around by what the wheel did beside it.
pub(super) fn turn_by(ui: &Ui, wheel: egui::Vec2) {
    if wheel.y != 0.0 {
        let at_once = egui::style::ScrollAnimation::none();
        ui.scroll_with_delta_animation(vec2(0.0, wheel.y), at_once);
    }
}

/// Adds something with another style. Unlike `Ui::scope`, it lets a row begin a new line.
fn styled<T>(
    ui: &mut Ui,
    change: impl FnOnce(&mut egui::Style),
    add: impl FnOnce(&mut Ui) -> T,
) -> T {
    let before = ui.style().clone();
    change(ui.style_mut());
    let result = add(ui);
    ui.set_style(before);
    result
}

/// The surface of a button, at rest and under the pointer.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub rest: Color32,
    pub over: Color32,
    pub edge: Color32,
    pub corners: f32,
}

impl Look {
    /// Only its text or icon, until the pointer comes.
    pub fn bare() -> Self {
        let over = colors().overlay;
        Self {
            rest: Color32::TRANSPARENT,
            over: over.gamma_multiply(0.75),
            edge: Color32::TRANSPARENT,
            corners: size::ROUND,
        }
    }

    /// For what lies in the address field, whose corners it follows.
    pub fn inside(self) -> Self {
        Self {
            corners: size::FIELD - 3.0,
            ..self
        }
    }

    fn raised() -> Self {
        let c = colors();
        Self {
            rest: c.raised,
            over: c.overlay,
            edge: c.edge,
            corners: size::ROUND,
        }
    }

    pub fn filled(color: Color32) -> Self {
        Self {
            rest: color,
            over: color.lerp_to_gamma(Color32::WHITE, 0.12),
            edge: Color32::TRANSPARENT,
            corners: size::ROUND,
        }
    }
}

/// Adds a button whose surface fades between its states. All buttons go through here.
pub(super) fn faded(ui: &mut Ui, can: bool, button: Button, look: Look) -> Response {
    let behind = ui.painter().add(egui::Shape::Noop);
    let button = button.fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
    // The surface is ours, so the button must not draw one of its own.
    let plain = |style: &mut egui::Style| {
        let widgets = &mut style.visuals.widgets;
        for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            state.weak_bg_fill = Color32::TRANSPARENT;
            state.bg_stroke = Stroke::NONE;
        }
    };
    let response = styled(ui, plain, |ui| ui.add_enabled(can, button));
    let ctx = ui.ctx();
    let over = motion::state(ctx, response.id.with("over"), response.hovered());
    let held = response.is_pointer_button_down_on();
    let held = motion::state(ctx, response.id.with("held"), held);
    let c = colors();
    let edge = if response.has_focus() {
        c.accent
    } else {
        look.edge
    };
    let fill = look
        .rest
        .lerp_to_gamma(look.over, over)
        .lerp_to_gamma(c.base, 0.25 * held);
    let part = if can { 1.0 } else { 0.5 };
    let surface = egui::epaint::RectShape::new(
        response.rect,
        look.corners,
        fill.gamma_multiply(part),
        theme::line(edge.gamma_multiply(part)),
        StrokeKind::Inside,
    );
    ui.painter().set(behind, surface);
    motion::press(ui, behind, response.rect, held);
    response
}

/// The surface behind the one that is chosen among its neighbors. It glides from one to the
/// next, so that the eye can follow. Make it before them, and draw it after them.
pub(super) struct Chosen {
    behind: egui::layers::ShapeIdx,
    id: Id,
    area: Option<Rect>,
}

impl Chosen {
    pub fn new(ui: &Ui, id: Id) -> Self {
        let behind = ui.painter().add(egui::Shape::Noop);
        let area = None;
        Self { behind, id, area }
    }

    /// Says where one of them is, and whether it is chosen.
    pub fn see(&mut self, on: bool, area: Rect) {
        if on {
            self.area = Some(area);
        }
    }

    /// Draws it in this color. Returns where it is now.
    pub fn draw(self, ui: &Ui, color: Color32) -> Option<Rect> {
        let ctx = ui.ctx();
        let shown = motion::state(ctx, self.id, self.area.is_some());
        // It moves among them, not over the screen, when all of them are scrolled.
        let corner = ui.max_rect().min.to_vec2();
        let last = self.id.with("last");
        let goal = self.area.map(|area| area.translate(-corner));
        let goal = goal.or_else(|| ctx.data(|d| d.get_temp(last)));
        let (x, y) = (self.id.with("x"), self.id.with("y"));
        let Some(goal) = goal.filter(|_| shown > 0.0) else {
            motion::forget(ctx, x);
            motion::forget(ctx, y);
            return None;
        };
        ctx.data_mut(|d| d.insert_temp(last, goal));
        let across = motion::follow(ctx, x, goal.x_range());
        let along = motion::follow(ctx, y, goal.y_range());
        let area = Rect::from_x_y_ranges(across, along).translate(corner);
        let color = color.gamma_multiply(shown);
        let surface = egui::epaint::RectShape::filled(area, size::ROUND, color);
        ui.painter().set(self.behind, surface);
        Some(area)
    }
}

/// What lies behind something that is chosen.
pub(super) fn chosen_color() -> Color32 {
    colors().overlay.gamma_multiply(0.75)
}

pub(super) fn button(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    button_if(ui, true, text)
}

pub(super) fn button_if(ui: &mut Ui, can: bool, text: impl Into<WidgetText>) -> Response {
    faded(ui, can, Button::new(text.into()), Look::raised())
}

/// The button that Aegis recommends. There is at most one in a panel.
pub(super) fn primary(ui: &mut Ui, text: &str) -> Response {
    let c = colors();
    let text = white(text).color(c.on_primary);
    let look = Look {
        over: c.primary.lerp_to_gamma(c.quiet, 0.25),
        ..Look::filled(c.primary)
    };
    faded(ui, true, Button::new(text), look)
}

/// A button in a color that means something, such as that of a Cell.
pub(super) fn colored(ui: &mut Ui, text: &str, color: Color32) -> Response {
    faded(ui, true, Button::new(white(text)), Look::filled(color))
}

/// A button that is only an icon. Its name appears when the pointer rests on it.
pub(super) fn icon_button(ui: &mut Ui, can: bool, icon: char, name: &str) -> Response {
    let sign = theme::icon(icon, size::ICON);
    icon_button_in(ui, can, sign, name, Look::bare())
}

pub(super) fn icon_button_in(
    ui: &mut Ui,
    can: bool,
    sign: RichText,
    name: &str,
    look: Look,
) -> Response {
    // In a lower row it is lower, too, so that it never makes the row higher.
    let height = ui.spacing().interact_size.y.min(30.0);
    let button = Button::new(sign).min_size(vec2(32.0, height));
    let padding = |style: &mut egui::Style| style.spacing.button_padding = vec2(8.0, 4.0);
    let response = styled(ui, padding, |ui| faded(ui, can, button, look));
    name_it(&response, WidgetType::Button, can, name);
    response.on_hover_text(name)
}

/// An icon that is on or off, such as one that opens a part of the window.
pub(super) fn icon_toggle(ui: &mut Ui, on: bool, icon: char, name: &str) -> Response {
    let mut look = Look::bare();
    if on {
        look.rest = chosen_color();
    }
    toggle_in(ui, on, icon, name, look)
}

/// An icon among others, of which one may be on. [`Chosen`] draws what lies behind it.
pub(super) fn icon_choice(ui: &mut Ui, on: bool, icon: char, name: &str) -> Response {
    toggle_in(ui, on, icon, name, Look::bare())
}

fn toggle_in(ui: &mut Ui, on: bool, icon: char, name: &str, look: Look) -> Response {
    let mut sign = theme::icon(icon, size::ICON);
    if on {
        sign = sign.color(colors().accent);
    }
    let response = icon_button_in(ui, true, sign, name, look);
    say_chosen(&response, on);
    response
}

pub(super) fn say_chosen(response: &Response, on: bool) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_toggled(on.into()));
}

/// A line that can be clicked: an icon, a name, and a note at its end.
pub(super) fn row(
    ui: &mut Ui,
    on: bool,
    sign: Option<char>,
    name: &str,
    note: impl Into<RichText>,
    space: egui::Vec2,
) -> Response {
    let mut look = Look::bare();
    if on {
        look.rest = chosen_color();
    }
    row_in(ui, on, sign, name, note, space, look)
}

/// A line among others, of which one is chosen. [`Chosen`] draws what lies behind it.
pub(super) fn choice_row(
    ui: &mut Ui,
    on: bool,
    sign: char,
    name: &str,
    note: &str,
    space: egui::Vec2,
) -> Response {
    row_in(ui, on, Some(sign), name, note, space, Look::bare())
}

fn row_in(
    ui: &mut Ui,
    on: bool,
    sign: Option<char>,
    name: &str,
    note: impl Into<RichText>,
    space: egui::Vec2,
    look: Look,
) -> Response {
    let c = colors();
    let note = note.into().small().color(c.quiet);
    let name = RichText::new(shorten(name, 160)).color(c.text);
    let button = match sign {
        Some(sign) => {
            let color = if on { c.accent } else { c.quiet };
            let sign = theme::icon(sign, size::ICON_SMALL).color(color);
            Button::new((sign, name))
        }
        None => Button::new(name),
    };
    let button = button.right_text(note).truncate().min_size(space);
    // Higher rows belong to something larger, and their icons stand below its own.
    let (side, gap) = if space.y > 36.0 {
        (15.0, 15.0)
    } else {
        (8.0, 9.0)
    };
    let padding = |style: &mut egui::Style| {
        style.spacing.button_padding = vec2(side, 3.0);
        style.spacing.icon_spacing = gap;
    };
    styled(ui, padding, |ui| faded(ui, true, button, look))
}

/// A line in a menu, with its shortcut.
pub(super) fn menu_row(ui: &mut Ui, can: bool, text: &str, keys: &str) -> bool {
    let keys = RichText::new(keys).small().color(colors().quiet);
    let row = Button::new(text)
        .right_text(keys)
        .min_size(vec2(ui.available_width(), 28.0));
    let padding = |style: &mut egui::Style| style.spacing.button_padding = vec2(8.0, 3.0);
    styled(ui, padding, |ui| {
        faded(ui, can, row, Look::bare()).clicked()
    })
}

/// A box to tick, in the accent color when it is on.
pub(super) fn tick(ui: &mut Ui, on: &mut bool, text: impl Into<String>) -> Response {
    ui.scope(|ui| {
        let c = colors();
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.bg_fill = if *on { c.primary } else { c.base };
            state.bg_stroke = theme::line(if *on { c.primary } else { c.quiet });
            state.corner_radius = egui::CornerRadius::same(4);
        }
        widgets.hovered.bg_stroke = theme::line(c.accent);
        if *on {
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                state.fg_stroke.color = c.on_primary;
            }
        }
        // The text keeps its color, only the mark has that of the box.
        ui.checkbox(on, RichText::new(text).color(c.text))
    })
    .inner
}

/// A switch, which is on when its knob is at the right.
pub(super) fn toggle(ui: &mut Ui, can: bool, on: &mut bool, name: &str) {
    let c = colors();
    let sense = if can { Sense::click() } else { Sense::hover() };
    // As high as the buttons beside it make it look right.
    let high = (ui.spacing().interact_size.y * 0.66).round().max(20.0);
    let (area, mut answer) = ui.allocate_exact_size(vec2((high * 1.8).round(), high), sense);
    if answer.clicked() {
        *on = !*on;
        answer.mark_changed();
    }
    let state = *on;
    answer.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, can, state, name.to_owned()));
    let way = motion::state(ui.ctx(), answer.id, state);
    let over = answer.hovered() || answer.has_focus();
    let track = c.overlay.lerp_to_gamma(c.primary, way);
    let edge = match (state, over && can) {
        (_, true) => c.accent,
        (true, false) => c.primary,
        (false, false) => c.solid,
    };
    let knob = c.text.lerp_to_gamma(c.on_primary, way);
    let fade = if can { 1.0 } else { 0.5 };
    let painter = ui.painter();
    painter.rect(
        area,
        high / 2.0,
        track.gamma_multiply(fade),
        theme::line(edge.gamma_multiply(fade)),
        StrokeKind::Inside,
    );
    let x = egui::lerp(area.left() + high / 2.0..=area.right() - high / 2.0, way);
    let middle = egui::pos2(x, area.center().y);
    painter.circle_filled(middle, high * 0.3, knob.gamma_multiply(fade));
}

/// A button that is one of several choices. Tells a screen reader whether it is chosen.
pub(super) fn option(ui: &mut Ui, on: bool, text: impl Into<WidgetText>) -> Response {
    let c = colors();
    let mut look = Look::bare();
    let chosen = ui.next_auto_id().with("chosen");
    let way = motion::state(ui.ctx(), chosen, on);
    look.rest = Color32::TRANSPARENT.lerp_to_gamma(c.overlay, way);
    option_in(ui, on, text, look)
}

fn option_in(ui: &mut Ui, on: bool, text: impl Into<WidgetText>, look: Look) -> Response {
    let response = faded(ui, true, Button::new(text.into()), look);
    say_chosen(&response, on);
    response
}

pub(super) fn pick<T: PartialEq>(ui: &mut Ui, value: &mut T, choice: T, name: &str) -> Response {
    let on = *value == choice;
    let color = if on { colors().text } else { colors().quiet };
    let button = option(ui, on, RichText::new(name).color(color));
    if button.clicked() {
        *value = choice;
    }
    button
}

/// Choices beside each other, of which one is taken.
pub(super) fn segments<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, all: &[(T, &str)]) {
    let c = colors();
    Frame::NONE
        .fill(c.base)
        .stroke(theme::line(c.edge))
        .corner_radius(size::ROUND + 2.0)
        .inner_margin(2.0)
        .show(ui, |ui| {
            // The row may run from right to left.
            let backwards = ui.layout().prefer_right_to_left();
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().interact_size.y -= 4.0;
            ui.spacing_mut().button_padding.y = 3.0;
            let mut chosen = Chosen::new(ui, ui.unique_id().with("chosen"));
            let mut add = |(choice, name): &(T, &str)| {
                let on = *value == *choice;
                let color = if on { c.text } else { c.quiet };
                let text = RichText::new(*name).color(color);
                let button = option_in(ui, on, text, Look::bare());
                chosen.see(on, button.rect);
                if button.clicked() {
                    *value = *choice;
                }
            };
            if backwards {
                all.iter().rev().for_each(&mut add);
            } else {
                all.iter().for_each(&mut add);
            }
            chosen.draw(ui, c.overlay);
        });
}

/// A button that opens a list, with an arrow like that of the other icons.
pub(super) fn combo(name: &str) -> ComboBox {
    ComboBox::from_id_salt(name).icon(|ui, area, _, _| {
        let (middle, sign) = (egui::Align2::CENTER_CENTER, icon::DOWN);
        let font = theme::icons(10.0);
        ui.painter()
            .text(area.center(), middle, sign, font, colors().quiet);
    })
}

/// A list to choose from. A value that is not in it is shown as it is.
pub(super) fn list<T: PartialEq + Clone>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    all: &[(T, String)],
    other: &str,
) {
    let shown = all.iter().find(|(choice, _)| choice == value);
    let list = combo(name)
        .selected_text(shown.map_or(other, |(_, name)| name.as_str()))
        .show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (choice, name) in all {
                let on = value == choice;
                let sign = if on { icon::CHECK } else { ' ' };
                let space = vec2(ui.available_width(), 28.0);
                let line = row(ui, on, Some(sign), name, "", space);
                say_chosen(&line, on);
                if line.clicked() {
                    value.clone_from(choice);
                    ui.close();
                }
            }
        });
    called(list.response, name);
}

pub(super) fn numbers(all: &[u32], name: impl Fn(u32) -> String) -> Vec<(u32, String)> {
    all.iter().map(|n| (*n, name(*n))).collect()
}

/// A field for words to look for. `focus` leads the keyboard there once.
pub(super) fn search_field(
    ui: &mut Ui,
    text: &mut String,
    focus: &mut bool,
    hint: &str,
    width: f32,
) -> Response {
    let c = colors();
    let field = ui
        .scope(|ui| {
            ui.visuals_mut().extreme_bg_color = c.raised;
            ui.add(
                TextEdit::singleline(text)
                    .hint_text(hint)
                    .margin(Margin {
                        left: 28,
                        right: 8,
                        top: 6,
                        bottom: 6,
                    })
                    .desired_width(ui.available_width().min(width)),
            )
        })
        .inner;
    let mut sign = field.rect;
    sign.max.x = sign.min.x + 28.0;
    let middle = Layout::centered_and_justified(egui::Direction::TopDown);
    let look = theme::icon(icon::SEARCH, size::ICON_SMALL).color(c.quiet);
    write_in(ui, sign, middle, look);
    if std::mem::take(focus) {
        field.request_focus();
    }
    called(field, hint)
}

/// Says why a list is empty, and what to do about it.
pub(super) fn empty(ui: &mut Ui, sign: char, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(40.0);
        ui.label(theme::icon(sign, 26.0).color(colors().quiet));
        ui.add_space(4.0);
        ui.label(RichText::new(title).font(theme::strong(14.0)));
        ui.weak(text);
    });
}

/// The name of a group in a list, in small quiet letters.
pub(super) fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    let text = RichText::new(text)
        .font(theme::strong(12.0))
        .color(colors().quiet);
    ui.add(egui::Label::new(text).truncate().selectable(false));
}

/// The way from right to left in one line, as high as a row.
pub(super) fn from_right<T>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> T) -> T {
    let space = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(space, Layout::right_to_left(Align::Center), add)
        .inner
}

pub(super) fn bytes(count: u64) -> String {
    let count = count as f64;
    match count {
        0.0..1e3 => format!("{count} bytes"),
        1e3..1e6 => format!("{:.0} KB", count / 1e3),
        1e6..1e9 => format!("{:.1} MB", count / 1e6),
        _ => format!("{:.2} GB", count / 1e9),
    }
}
