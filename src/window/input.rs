//! Mouse, keyboard, wheel and input methods: which of them belong to Aegis, and which to
//! the page.

use std::time::Instant;

use servo::{
    Code, CompositionEvent, CompositionState, DevicePoint, ImeEvent, InputEvent, Key, KeyState,
    KeyboardEvent, Location, Modifiers, MouseButton as PageButton, MouseButtonAction,
    MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, NamedKey, RenderingContext,
    WheelDelta, WheelEvent, WheelMode,
};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{
    Key as WinitKey, KeyCode, KeyLocation, ModifiersState, NamedKey as WinitNamedKey, PhysicalKey,
};
use winit::window::{CursorIcon, ResizeDirection};

use super::wheel::{add_turn, magnified, with_control};
use super::{Browser, Do, Tab};
use crate::palette::{Action, COMMANDS};
use crate::shortcuts;

impl Browser {
    /// The place of the mouse, as the interface counts it.
    fn mouse_in_points(&self) -> egui::Pos2 {
        let scale = self.egui.egui_ctx.pixels_per_point();
        egui::pos2(self.mouse.x / scale, self.mouse.y / scale)
    }

    /// Whether something of Aegis lies above the page, where the mouse is.
    fn is_covered(&self) -> bool {
        let ctx = &self.egui.egui_ctx;
        if self.side.contains(self.mouse_in_points()) {
            return true;
        }
        let layer = ctx.layer_id_at(self.mouse_in_points());
        self.menu.is_some()
            || egui::Popup::is_any_open(ctx)
            || layer.is_some_and(|l| l.order != egui::Order::Background)
    }

    pub(super) fn over_page(&self) -> bool {
        self.tab().is_some_and(|t| t.page().is_none())
            && self.border.is_none()
            && self.page.contains(self.mouse)
            && !self.is_covered()
    }

    /// Windows does this for windows with a title bar of its own.
    fn border_under(&self, mouse: DevicePoint) -> Option<ResizeDirection> {
        let size = self.window.inner_size();
        if self.window.is_maximized() || self.full.is_some() {
            return None;
        }
        let scale = self.window.scale_factor() as f32;
        border(
            (mouse.x, mouse.y),
            (size.width as f32, size.height as f32),
            scale,
        )
    }

    /// Sends the page a part of the way that the wheel still has to go, so that it glides.
    pub(super) fn glide(&mut self) {
        let (x, y) = self.wheel;
        if (x, y) == (0.0, 0.0) {
            return;
        }
        let passed = self.wheel_at.elapsed().as_secs_f64();
        self.wheel_at = Instant::now();
        let part = if self.moving {
            self.movement.part(passed)
        } else {
            1.0
        };
        let step = |left: f64| if left.abs() < 1.0 { left } else { left * part };
        let (dx, dy) = (step(x), step(y));
        self.wheel = (x - dx, y - dy);
        self.send_wheel(dx, dy);
        self.window.request_redraw();
    }

    /// Steps of the wheel, or parts of them from a touchpad.
    fn turn(&mut self, x: f64, y: f64) {
        let tor = self.engine().preset().uses_tor();
        let (dx, dy) = self.movement.step(Instant::now(), x, y, tor);
        if with_control() || self.modifiers.control_key() {
            self.wheel = (0.0, 0.0);
            // Two fingers that move apart enlarge the page like a glass, and a wheel lays it out
            // anew in another size.
            if self.movement.fine {
                if let Some(tab) = self.tab() {
                    let at = self.point_in_page();
                    tab.view.adjust_pinch_zoom(magnified(y), at);
                }
                self.window.request_redraw();
            } else if y != 0.0 {
                self.act(Do::Run(if y > 0.0 {
                    Action::ZoomIn
                } else {
                    Action::ZoomOut
                }));
            }
            return;
        }
        if self.wheel == (0.0, 0.0) {
            self.wheel_at = Instant::now();
        }
        let scale = self.window.scale_factor();
        self.wheel.0 = add_turn(self.wheel.0, dx * scale);
        self.wheel.1 = add_turn(self.wheel.1, dy * scale);
        self.window.request_redraw();
    }

    fn send_wheel(&self, x: f64, y: f64) {
        let delta = WheelDelta {
            x,
            y,
            z: 0.0,
            mode: WheelMode::DeltaPixel,
        };
        let at = self.point_in_page();
        self.send(InputEvent::Wheel(WheelEvent::new(
            delta,
            at.into(),
            page_modifiers(self.modifiers),
        )));
    }

    fn point_in_page(&self) -> DevicePoint {
        self.mouse - self.page.origin.to_vector()
    }

    pub(super) fn send(&self, event: InputEvent) {
        if let Some(tab) = self.tab() {
            tab.view.notify_input_event(event);
        }
    }

    pub(super) fn on_event(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::RedrawRequested => return self.draw(),
            WindowEvent::Resized(size) => {
                // The page of a minimized window rests, like one in another tab.
                let minimized = self.window.is_minimized() == Some(true);
                if minimized != self.minimized {
                    self.minimized = minimized;
                    if let Some(tab) = self.tab() {
                        if minimized {
                            tab.view.hide();
                        } else {
                            tab.view.show();
                        }
                    }
                    self.look_after_camera();
                    self.apply_look();
                }
                if !minimized {
                    self.window_context.resize(*size);
                    self.window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for tab in &self.tabs {
                    tab.view
                        .set_hidpi_scale_factor(euclid::Scale::new(*scale_factor as f32));
                }
            }
            WindowEvent::ThemeChanged(_) => self.apply_look(),
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event: key, .. } => {
                if self.shortcut(key) {
                    return;
                }
                if self.page_has_keys {
                    self.send(InputEvent::Keyboard(page_key(key, self.modifiers)));
                    return;
                }
            }
            WindowEvent::Ime(ime) if self.page_has_keys && self.ime.is_some() => {
                self.compose(ime);
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let was_over = self.over_page();
                self.mouse = point(*position);
                let border = self.border_under(self.mouse);
                if border != self.border {
                    self.border = border;
                    self.window
                        .set_cursor(border.map_or(CursorIcon::Default, CursorIcon::from));
                }
                if self.over_page() {
                    let at = self.point_in_page();
                    self.send(InputEvent::MouseMove(MouseMoveEvent::new(at.into())));
                    // The page draws what changes in it, and Aegis has nothing new to show.
                    let busy = self.egui.egui_ctx.egui_is_using_pointer() || self.tooltip.is_some();
                    if was_over && !busy {
                        let waiting = &mut self.egui.egui_winit.egui_input_mut().events;
                        waiting.pop_if(|e| matches!(e, egui::Event::PointerMoved(_)));
                        let _ = self.egui.on_window_event(&self.window, &event);
                        return;
                    }
                } else if was_over {
                    self.wheel = (0.0, 0.0);
                    self.tooltip = None;
                    self.send(InputEvent::MouseLeftViewport(
                        MouseLeftViewportEvent::default(),
                    ));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.click(*state == ElementState::Pressed, *button) {
                    return;
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.over_page() => {
                match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        self.turn(f64::from(*x), f64::from(*y));
                    }
                    MouseScrollDelta::PixelDelta(p) => self.send_wheel(p.x, p.y),
                }
                return;
            }
            _ => {}
        }
        if self.egui.on_window_event(&self.window, &event).repaint {
            self.window.request_redraw();
        }
    }

    /// Returns whether the interface must not see the click.
    fn click(&mut self, pressed: bool, button: MouseButton) -> bool {
        if let (true, MouseButton::Left, Some(border)) = (pressed, button, self.border) {
            // Fails only where a window cannot be resized this way.
            let _ = self.window.drag_resize_window(border);
            return true;
        }
        match button {
            MouseButton::Back if pressed => self.act(Do::Run(Action::Back)),
            MouseButton::Forward if pressed => self.act(Do::Run(Action::Forward)),
            _ => {}
        }
        // A press beside the menu only closes it, and the page does not see it.
        if pressed && self.menu.is_some() {
            let layer = self.egui.egui_ctx.layer_id_at(self.mouse_in_points());
            if layer.is_none_or(|l| l.order == egui::Order::Background) {
                self.menu = None;
                self.window.request_redraw();
                return true;
            }
        }
        let over = self.over_page();
        if pressed {
            self.page_has_keys = over && !self.is_warned();
        }
        if over {
            let button = match button {
                MouseButton::Left => PageButton::Primary,
                MouseButton::Right => PageButton::Secondary,
                MouseButton::Middle => PageButton::Auxiliary,
                _ => return true,
            };
            let action = if pressed {
                MouseButtonAction::Down
            } else {
                MouseButtonAction::Up
            };
            let at = self.point_in_page();
            self.send(InputEvent::MouseButton(MouseButtonEvent::new(
                action,
                button,
                at.into(),
            )));
        }
        false
    }

    /// Text that an input method composes, such as for Japanese.
    fn compose(&mut self, ime: &Ime) {
        let composition = |state, data: &str| {
            let data = data.to_owned();
            InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data }))
        };
        match ime {
            Ime::Enabled => {}
            Ime::Preedit(text, _) => {
                if !std::mem::replace(&mut self.composing, !text.is_empty()) && !text.is_empty() {
                    self.send(composition(CompositionState::Start, ""));
                }
                self.send(composition(CompositionState::Update, text));
            }
            Ime::Commit(text) => {
                self.composing = false;
                self.send(composition(CompositionState::End, text));
            }
            Ime::Disabled => {
                self.composing = false;
                self.send(InputEvent::Ime(ImeEvent::Dismissed));
            }
        }
    }

    /// Aegis's own keys, which pages never see. Returns whether it was one.
    fn shortcut(&mut self, key: &KeyEvent) -> bool {
        if key.state != ElementState::Pressed {
            return false;
        }
        let pressed = shortcuts::written(&key.logical_key, key.physical_key, self.modifiers);
        let escape = key.logical_key == WinitKey::Named(WinitNamedKey::Escape);
        // The settings wait for the new keys of a command.
        if let Some(id) = self.pages.capturing {
            self.window.request_redraw();
            if escape {
                self.pages.capturing = None;
            } else if let (Some(pressed), Some(command)) =
                (pressed, COMMANDS.iter().find(|c| c.id == id))
            {
                let mut changed = self.engine().with_profile(|p| p.settings.shortcuts.clone());
                match shortcuts::change(command, &pressed, &mut changed) {
                    Ok(()) => {
                        self.pages.capturing = None;
                        self.change_settings(|s| s.shortcuts = changed);
                    }
                    Err(e) => self.pages.capture_error = Some(e),
                }
            } else if !matches!(
                key.logical_key,
                WinitKey::Named(
                    WinitNamedKey::Control
                        | WinitNamedKey::Shift
                        | WinitNamedKey::Alt
                        | WinitNamedKey::AltGraph
                        | WinitNamedKey::Super
                )
            ) {
                let e = "Hold Ctrl or Alt with this key, or use F1 to F12.";
                self.pages.capture_error = Some(e.into());
            }
            return true;
        }
        if escape && self.modifiers.is_empty() {
            return self.escape();
        }
        let Some(pressed) = pressed else {
            return false;
        };
        let settings = self.engine().with_profile(|p| p.settings.clone());
        let action = match shortcuts::find(&pressed, &settings.shortcuts) {
            Some(command) if command.is_available(self.scope(&settings)) => command.action,
            Some(_) => return false,
            None => match pressed.as_str() {
                "F5" => Action::Reload,
                "F6" => Action::Address,
                "F3" | "Shift+F3" if self.find.is_some() => {
                    self.act(Do::Find(Some(self.modifiers.shift_key())));
                    return true;
                }
                keys => {
                    // Ctrl+1 to Ctrl+8 show that tab, and Ctrl+9 the last one.
                    let digit = keys.strip_prefix("Ctrl+").and_then(|d| d.parse().ok());
                    let Some(digit @ 1..=9) = digit else {
                        return false;
                    };
                    let last = self.tabs.len().saturating_sub(1);
                    let index: usize = if digit == 9 { last } else { digit - 1 };
                    if index <= last {
                        self.act(Do::Show(index));
                    }
                    return true;
                }
            },
        };
        let repeats = matches!(
            action,
            Action::NextTab
                | Action::PreviousTab
                | Action::ZoomIn
                | Action::ZoomOut
                | Action::Back
                | Action::Forward
        );
        if repeats || !key.repeat {
            self.act(Do::Run(action));
        }
        true
    }

    /// Closes the topmost thing. Returns whether there was one.
    fn escape(&mut self) -> bool {
        self.window.request_redraw();
        // The interface closes its own menus and text fields.
        let typing = self.editing || self.pages.start.editing;
        if egui::Popup::is_any_open(&self.egui.egui_ctx) || typing {
            return false;
        }
        if self.menu.take().is_some() {
            self.page_has_keys = true;
        } else if self.find.is_some() {
            self.close_find();
        } else if self.panel.is_some() {
            self.act(Do::Dismiss);
        } else if self.full.is_some() {
            self.leave_full_screen();
        } else if self.page_has_keys && self.tab().is_some_and(|t| self.is_loading(t)) {
            self.act(Do::Run(Action::Stop));
        } else {
            return false;
        }
        true
    }

    pub(super) fn is_loading(&self, tab: &Tab) -> bool {
        tab.page().is_none() && self.engine().is_loading(&tab.view)
    }
}
/// The edge of a window at `(x, y)`, if any. Corners reach further, to be easy to hit.
fn border((x, y): (f32, f32), size: (f32, f32), scale: f32) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let near = |reach: f32| {
        let reach = reach * scale;
        (
            x < reach,
            x >= size.0 - reach,
            y < reach,
            y >= size.1 - reach,
        )
    };
    let (left, right, top, bottom) = near(5.0);
    if !(left || right || top || bottom) {
        return None;
    }
    Some(match near(12.0) {
        (true, _, true, _) => NorthWest,
        (true, _, _, true) => SouthWest,
        (_, true, true, _) => NorthEast,
        (_, true, _, true) => SouthEast,
        _ if left => West,
        _ if right => East,
        _ if top => North,
        _ => South,
    })
}

fn point(position: PhysicalPosition<f64>) -> DevicePoint {
    DevicePoint::new(position.x as f32, position.y as f32)
}

fn page_modifiers(state: ModifiersState) -> Modifiers {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::CONTROL, state.control_key());
    modifiers.set(Modifiers::SHIFT, state.shift_key());
    modifiers.set(Modifiers::ALT, state.alt_key());
    modifiers.set(Modifiers::META, state.super_key());
    modifiers
}

/// Both libraries name keys after the W3C standard, so names carry over; only
/// the Windows key and the space bar are spelled differently.
fn page_key(key: &KeyEvent, modifiers: ModifiersState) -> KeyboardEvent {
    let value = match &key.logical_key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(WinitNamedKey::Space) => Key::Character(" ".into()),
        WinitKey::Named(WinitNamedKey::Super) => Key::Named(NamedKey::Meta),
        WinitKey::Named(named) => Key::Named(
            format!("{named:?}")
                .parse()
                .unwrap_or(NamedKey::Unidentified),
        ),
        _ => Key::Named(NamedKey::Unidentified),
    };
    let code = match key.physical_key {
        PhysicalKey::Code(KeyCode::SuperLeft) => Code::MetaLeft,
        PhysicalKey::Code(KeyCode::SuperRight) => Code::MetaRight,
        PhysicalKey::Code(code) => format!("{code:?}").parse().unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    };
    KeyboardEvent::new_without_event(
        if key.state == ElementState::Pressed {
            KeyState::Down
        } else {
            KeyState::Up
        },
        value,
        code,
        match key.location {
            KeyLocation::Standard => Location::Standard,
            KeyLocation::Left => Location::Left,
            KeyLocation::Right => Location::Right,
            KeyLocation::Numpad => Location::Numpad,
        },
        page_modifiers(modifiers),
        key.repeat,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_edge_of_a_window_resizes_it() {
        use ResizeDirection::*;
        let at = |x, y| border((x, y), (1000.0, 800.0), 2.0);
        assert_eq!(at(500.0, 400.0), None);
        assert_eq!(at(20.0, 20.0), None);
        assert_eq!(at(9.0, 400.0), Some(West));
        assert_eq!(at(10.0, 400.0), None);
        assert_eq!(at(999.0, 400.0), Some(East));
        assert_eq!(at(500.0, 0.0), Some(North));
        assert_eq!(at(500.0, 799.0), Some(South));
        assert_eq!(at(20.0, 1.0), Some(NorthWest));
        assert_eq!(at(999.0, 780.0), Some(SouthEast));
    }
}
