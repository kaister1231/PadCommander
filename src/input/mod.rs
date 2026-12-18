use crate::diagnostics::{Event, Key, Navigation, record};
use eframe::egui;
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};
use std::time::{Duration, Instant};

use crate::{
    action::{CommanderAction, FocusDirection, TextInputAction},
    ui::button_images::ControllerType,
};

pub const GAMEPAD_POLL_INTERVAL: Duration = Duration::from_millis(16);

const INITIAL_REPEAT_DELAY: Duration = Duration::from_millis(325);
const REPEAT_INTERVAL: Duration = Duration::from_millis(70);

/// Which screen or dialog has input focus; decides what each key and button means.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputContext {
    pub text_input: bool,
    pub settings: bool,
    pub favourites: bool,
    pub servers: bool,
    pub modal: bool,
    pub shell_menu: bool,
    pub input_help: bool,
}

pub struct InputManager {
    keyboard: KeyboardInputManager,
    gamepad: GamepadInputManager,
}

impl InputManager {
    pub fn new() -> Self {
        Self {
            keyboard: KeyboardInputManager::default(),
            gamepad: GamepadInputManager::new(),
        }
    }

    pub fn controller_type(&self) -> ControllerType {
        self.gamepad.controller_type()
    }

    pub fn collect_actions(
        &mut self,
        ctx: &egui::Context,
        context: InputContext,
    ) -> Vec<CommanderAction> {
        let now = Instant::now();
        let mut actions = self.keyboard.collect_actions(ctx, now, context);
        actions.extend(self.gamepad.poll_actions(now, context));
        actions
    }
}

#[derive(Default)]
struct KeyboardInputManager {
    arrow_up: RepeatState,
    arrow_down: RepeatState,
}

impl KeyboardInputManager {
    fn collect_actions(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        context: InputContext,
    ) -> Vec<CommanderAction> {
        ctx.input(|input| {
            let mut actions = Vec::new();

            if !context.text_input {
                for event in &input.events {
                    let egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } = event
                    else {
                        continue;
                    };
                    let key = match key {
                        egui::Key::Enter => Key::Enter,
                        egui::Key::Escape => Key::Escape,
                        egui::Key::Backspace => Key::Backspace,
                        egui::Key::ArrowUp => Key::ArrowUp,
                        egui::Key::ArrowDown => Key::ArrowDown,
                        egui::Key::ArrowLeft => Key::ArrowLeft,
                        egui::Key::ArrowRight => Key::ArrowRight,
                        egui::Key::Tab => Key::Tab,
                        egui::Key::Home => Key::Home,
                        egui::Key::End => Key::End,
                        egui::Key::PageUp => Key::PageUp,
                        egui::Key::PageDown => Key::PageDown,
                        egui::Key::F1 => Key::F1,
                        egui::Key::F3 => Key::F3,
                        egui::Key::F9 => Key::F9,
                        egui::Key::F10 => Key::F10,
                        _ => continue,
                    };
                    record(Event::Button {
                        key,
                        down: *pressed,
                        lag_ms: 0,
                    });
                }
            }
            // The native popup already receives keyboard input while it owns focus.
            if context.shell_menu {
                if input.key_pressed(egui::Key::Escape) {
                    actions.push(CommanderAction::Cancel);
                }
                return actions;
            }
            if context.text_input {
                for event in &input.events {
                    if let egui::Event::Text(text) | egui::Event::Paste(text) = event
                        && !text.is_empty()
                        && !text.contains(char::is_control)
                    {
                        actions.push(CommanderAction::TextInput(TextInputAction::Insert(
                            text.clone(),
                        )));
                    }
                }

                actions.extend(self.arrow_up.update(
                    input.key_down(egui::Key::ArrowUp),
                    now,
                    CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Up)),
                ));
                actions.extend(self.arrow_down.update(
                    input.key_down(egui::Key::ArrowDown),
                    now,
                    CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Down)),
                ));

                if input.key_pressed(egui::Key::ArrowLeft) {
                    actions.push(CommanderAction::TextInput(TextInputAction::CursorLeft));
                }

                if input.key_pressed(egui::Key::ArrowRight) {
                    actions.push(CommanderAction::TextInput(TextInputAction::CursorRight));
                }

                if input.key_pressed(egui::Key::Backspace) {
                    actions.push(CommanderAction::TextInput(TextInputAction::Backspace));
                }

                if input.key_pressed(egui::Key::Enter) {
                    actions.push(CommanderAction::TextInput(TextInputAction::Submit));
                }

                if input.key_pressed(egui::Key::Escape) {
                    actions.push(CommanderAction::TextInput(TextInputAction::Cancel));
                }

                if input.modifiers.ctrl && input.key_pressed(egui::Key::Q) {
                    actions.push(CommanderAction::QuitDevelopment);
                }

                return actions;
            }

            if context.input_help {
                if input.key_pressed(egui::Key::Escape) {
                    actions.push(CommanderAction::Cancel);
                }
                if input.key_pressed(egui::Key::F1) {
                    actions.push(CommanderAction::ToggleInputHelp);
                }
                if input.modifiers.ctrl && input.key_pressed(egui::Key::Q) {
                    actions.push(CommanderAction::QuitDevelopment);
                }
                return actions;
            }

            actions.extend(self.arrow_up.update(
                input.key_down(egui::Key::ArrowUp),
                now,
                CommanderAction::MoveSelectionUp,
            ));
            actions.extend(self.arrow_down.update(
                input.key_down(egui::Key::ArrowDown),
                now,
                CommanderAction::MoveSelectionDown,
            ));

            if input.key_pressed(egui::Key::Tab) {
                actions.push(CommanderAction::SwitchPane);
            }

            if input.key_pressed(egui::Key::PageUp) {
                actions.push(CommanderAction::MoveSelectionPageUp);
            }

            if input.key_pressed(egui::Key::PageDown) {
                actions.push(CommanderAction::MoveSelectionPageDown);
            }

            if input.key_pressed(egui::Key::Home) {
                actions.push(CommanderAction::MoveSelectionHome);
            }

            if input.key_pressed(egui::Key::End) {
                actions.push(CommanderAction::MoveSelectionEnd);
            }

            if input.key_pressed(egui::Key::Enter) {
                actions.push(CommanderAction::OpenSelected);
            }

            if context.settings && input.key_pressed(egui::Key::ArrowLeft) {
                actions.push(CommanderAction::AdjustFocusedSettingLeft);
            }

            if context.settings && input.key_pressed(egui::Key::ArrowRight) {
                actions.push(CommanderAction::AdjustFocusedSettingRight);
            }

            if input.key_pressed(egui::Key::Escape) {
                actions.push(CommanderAction::Cancel);
            }

            if input.modifiers.alt && input.key_pressed(egui::Key::ArrowRight) {
                actions.push(CommanderAction::GoForward);
            }
            if input.modifiers.alt && input.key_pressed(egui::Key::ArrowLeft) {
                actions.push(CommanderAction::GoBack);
            }
            if input.key_pressed(egui::Key::Backspace) {
                actions.push(CommanderAction::GoParent);
            }

            if input.key_pressed(egui::Key::Space) {
                actions.push(CommanderAction::ToggleMarkSelected);
            }

            if input.key_pressed(egui::Key::F1) {
                actions.push(CommanderAction::ToggleInputHelp);
            }

            if input.key_pressed(egui::Key::F3)
                || (input.modifiers.ctrl && input.key_pressed(egui::Key::D))
            {
                actions.push(CommanderAction::OpenFavourites);
            }

            // Ctrl+F is Total Commander's FTP connect shortcut.
            if input.modifiers.ctrl && input.key_pressed(egui::Key::F) {
                actions.push(CommanderAction::ConnectFtp);
            }

            if input.key_pressed(egui::Key::F9) {
                actions.push(CommanderAction::OpenCommandPalette);
            }

            if input.key_pressed(egui::Key::F10) {
                actions.push(CommanderAction::OpenSettings);
            }

            if input.key_pressed(egui::Key::Insert) {
                if context.favourites {
                    actions.push(CommanderAction::AddFavourite);
                } else if context.servers {
                    actions.push(CommanderAction::AddFtpServer);
                }
            }

            if input.key_pressed(egui::Key::F2) {
                actions.push(CommanderAction::Rename);
            }

            if input.key_pressed(egui::Key::F5) {
                actions.push(CommanderAction::CopyToOtherPane);
            }

            if input.key_pressed(egui::Key::F6) {
                actions.push(CommanderAction::MoveToOtherPane);
            }

            if input.key_pressed(egui::Key::F7) {
                actions.push(CommanderAction::CreateFolder);
            }

            if input.key_pressed(egui::Key::F8) || input.key_pressed(egui::Key::Delete) {
                actions.push(if context.favourites {
                    CommanderAction::RemoveFavourite
                } else if context.servers {
                    CommanderAction::RemoveFtpServer
                } else {
                    CommanderAction::Delete
                });
            }

            if input.modifiers.ctrl && input.key_pressed(egui::Key::R) {
                actions.push(CommanderAction::Refresh);
            }

            if input.modifiers.ctrl && input.key_pressed(egui::Key::N) {
                actions.push(CommanderAction::CreateFile);
            }

            if input.modifiers.ctrl && input.key_pressed(egui::Key::T) {
                actions.push(CommanderAction::CreateTextFile);
            }

            if input.modifiers.ctrl && input.key_pressed(egui::Key::Q) {
                actions.push(CommanderAction::QuitDevelopment);
            }

            actions
        })
    }
}

pub struct GamepadInputManager {
    gilrs: Option<Gilrs>,
    back: BackGesture,
    stick: Option<Button>,
    active_gamepad: Option<GamepadId>,
    controller_type: ControllerType,
    dpad_up_held: bool,
    dpad_down_held: bool,
    dpad_left_held: bool,
    dpad_right_held: bool,
    dpad_up: RepeatState,
    dpad_down: RepeatState,
    dpad_left: RepeatState,
    dpad_right: RepeatState,
}

impl GamepadInputManager {
    pub fn new() -> Self {
        Self {
            gilrs: Gilrs::new().ok(),
            active_gamepad: None,
            back: BackGesture::default(),
            stick: None,
            controller_type: ControllerType::default(),
            dpad_up_held: false,
            dpad_down_held: false,
            dpad_left_held: false,
            dpad_right_held: false,
            dpad_up: RepeatState::default(),
            dpad_down: RepeatState::default(),
            dpad_left: RepeatState::default(),
            dpad_right: RepeatState::default(),
        }
    }

    pub fn controller_type(&self) -> ControllerType {
        self.controller_type
    }

    pub fn poll_actions(&mut self, now: Instant, context: InputContext) -> Vec<CommanderAction> {
        let mut actions = Vec::new();

        let events = if let Some(gilrs) = &mut self.gilrs {
            let mut events = Vec::new();
            while let Some(event) = gilrs.next_event() {
                let rt = matches!(event.event, EventType::ButtonPressed(Button::East, _))
                    && gilrs.gamepad(event.id).is_pressed(Button::RightTrigger2);
                events.push((event, rt));
            }
            gilrs.inc();
            events
        } else {
            Vec::new()
        };

        let browsing = matches!(
            action_for_button(Button::East, context),
            Some(CommanderAction::GoBack)
        );
        if !browsing {
            self.back = BackGesture::default();
        }
        for (event, rt) in events {
            if self.active_gamepad != Some(event.id) {
                self.back = BackGesture::default();
            }
            self.active_gamepad = Some(event.id);

            if !context.text_input {
                let down = matches!(event.event, EventType::ButtonPressed(..));
                let lag_ms = event.time.elapsed().unwrap_or_default().as_millis() as u64;
                match event.event {
                    EventType::ButtonPressed(button, _) | EventType::ButtonReleased(button, _) => {
                        log_button(button, down, lag_ms);
                    }
                    EventType::Connected => record(Event::Connected(true)),
                    EventType::Disconnected => record(Event::Connected(false)),
                    _ => {}
                }
            } else if matches!(event.event, EventType::Connected | EventType::Disconnected) {
                record(Event::Connected(matches!(
                    event.event,
                    EventType::Connected
                )));
            }
            match event.event {
                EventType::ButtonPressed(button, _) => {
                    if button == Button::East && browsing {
                        actions.extend(self.back.press(now, rt));
                        continue;
                    }
                    self.set_dpad_hold(button, true);
                    let repeated_dpad =
                        if context.text_input || context.settings || context.shell_menu {
                            matches!(
                                button,
                                Button::DPadUp
                                    | Button::DPadDown
                                    | Button::DPadLeft
                                    | Button::DPadRight
                            )
                        } else {
                            matches!(button, Button::DPadUp | Button::DPadDown)
                        };

                    if !repeated_dpad {
                        actions.extend(action_for_button(button, context));
                    }
                }
                EventType::ButtonReleased(button, _) => {
                    if button == Button::East {
                        actions.extend(self.back.poll(now, true));
                    }
                    self.set_dpad_hold(button, false);
                }
                EventType::Disconnected if self.active_gamepad == Some(event.id) => {
                    self.back = BackGesture::default();
                    self.active_gamepad = None;
                    self.controller_type = ControllerType::default();
                    self.dpad_up_held = false;
                    self.dpad_down_held = false;
                    self.dpad_left_held = false;
                    self.dpad_right_held = false;
                }
                EventType::Disconnected => {}
                EventType::Connected => {
                    self.active_gamepad = Some(event.id);
                    if let Some(gilrs) = &self.gilrs {
                        let name = gilrs.gamepad(event.id).name().to_owned();
                        self.controller_type = ControllerType::from_gamepad_name(&name);
                    }
                }
                _ => {}
            }
        }

        actions.extend(self.back.poll(now, false));
        let stick = self
            .gilrs
            .as_ref()
            .zip(self.active_gamepad)
            .and_then(|(g, id)| {
                let pad = g.gamepad(id);
                stick_direction(pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY))
            });
        if !context.text_input && stick != self.stick {
            for (direction, down) in [(self.stick, false), (stick, true)] {
                let key = match direction {
                    Some(Button::DPadUp) => Key::StickUp,
                    Some(Button::DPadDown) => Key::StickDown,
                    Some(Button::DPadLeft) => Key::StickLeft,
                    Some(Button::DPadRight) => Key::StickRight,
                    _ => continue,
                };
                record(Event::Button {
                    key,
                    down,
                    lag_ms: 0,
                });
            }
        }
        if browsing && stick != self.stick {
            match stick {
                Some(Button::DPadLeft) => {
                    actions.push(CommanderAction::ActivatePane(crate::state::PaneSide::Left))
                }
                Some(Button::DPadRight) => {
                    actions.push(CommanderAction::ActivatePane(crate::state::PaneSide::Right))
                }
                _ => {}
            }
        }
        self.stick = stick;
        if context.text_input {
            actions.extend(self.dpad_up.update(
                self.dpad_up_held || stick == Some(Button::DPadUp),
                now,
                CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Up)),
            ));
            actions.extend(self.dpad_down.update(
                self.dpad_down_held || stick == Some(Button::DPadDown),
                now,
                CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Down)),
            ));
            actions.extend(self.dpad_left.update(
                self.dpad_left_held || stick == Some(Button::DPadLeft),
                now,
                CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Left)),
            ));
            actions.extend(self.dpad_right.update(
                self.dpad_right_held || stick == Some(Button::DPadRight),
                now,
                CommanderAction::TextInput(TextInputAction::MoveKeyFocus(FocusDirection::Right)),
            ));
        } else if context.settings {
            actions.extend(self.dpad_left.update(
                self.dpad_left_held || stick == Some(Button::DPadLeft),
                now,
                CommanderAction::AdjustFocusedSettingLeft,
            ));
            actions.extend(self.dpad_right.update(
                self.dpad_right_held || stick == Some(Button::DPadRight),
                now,
                CommanderAction::AdjustFocusedSettingRight,
            ));
            actions.extend(self.dpad_up.update(
                self.dpad_up_held || stick == Some(Button::DPadUp),
                now,
                CommanderAction::MoveSelectionUp,
            ));
            actions.extend(self.dpad_down.update(
                self.dpad_down_held || stick == Some(Button::DPadDown),
                now,
                CommanderAction::MoveSelectionDown,
            ));
        } else if !context.input_help {
            if context.shell_menu {
                actions.extend(self.dpad_left.update(
                    self.dpad_left_held || stick == Some(Button::DPadLeft),
                    now,
                    CommanderAction::MenuLeft,
                ));
                actions.extend(self.dpad_right.update(
                    self.dpad_right_held || stick == Some(Button::DPadRight),
                    now,
                    CommanderAction::MenuRight,
                ));
            }
            actions.extend(self.dpad_up.update(
                self.dpad_up_held || stick == Some(Button::DPadUp),
                now,
                CommanderAction::MoveSelectionUp,
            ));
            actions.extend(self.dpad_down.update(
                self.dpad_down_held || stick == Some(Button::DPadDown),
                now,
                CommanderAction::MoveSelectionDown,
            ));
        }

        actions
    }

    fn set_dpad_hold(&mut self, button: Button, is_held: bool) {
        match button {
            Button::DPadUp => self.dpad_up_held = is_held,
            Button::DPadDown => self.dpad_down_held = is_held,
            Button::DPadLeft => self.dpad_left_held = is_held,
            Button::DPadRight => self.dpad_right_held = is_held,
            _ => {}
        }
    }
}

fn log_button(button: Button, down: bool, lag_ms: u64) {
    let key = match button {
        Button::South => Key::A,
        Button::East => Key::B,
        Button::North => Key::Y,
        Button::RightTrigger2 => Key::RT,
        Button::LeftTrigger => Key::LB,
        Button::RightTrigger => Key::RB,
        Button::LeftThumb => Key::LeftThumb,
        Button::Select => Key::Select,
        Button::Start => Key::Start,
        Button::DPadUp => Key::Up,
        Button::DPadDown => Key::Down,
        Button::DPadLeft => Key::Left,
        Button::DPadRight => Key::Right,
        _ => return,
    };
    record(Event::Button { key, down, lag_ms });
}

#[derive(Default)]
struct BackGesture(Option<Instant>);

impl BackGesture {
    fn press(&mut self, now: Instant, rt: bool) -> Option<CommanderAction> {
        self.0 = (!rt).then_some(now);
        if rt {
            record(Event::Gesture {
                decision: Navigation::Forward,
                held_ms: 0,
            });
        }
        rt.then_some(CommanderAction::GoForward)
    }
    fn poll(&mut self, now: Instant, released: bool) -> Option<CommanderAction> {
        let duration = now.duration_since(self.0?);
        let held = duration >= Duration::from_millis(500);
        if !released && !held {
            return None;
        }
        self.0 = None;
        record(Event::Gesture {
            decision: if held {
                Navigation::Parent
            } else {
                Navigation::Back
            },
            held_ms: duration.as_millis() as u64,
        });
        Some(if held {
            CommanderAction::GoParent
        } else {
            CommanderAction::GoBack
        })
    }
}
fn stick_direction(x: f32, y: f32) -> Option<Button> {
    if x.abs().max(y.abs()) < 0.55 {
        return None;
    }
    Some(if x.abs() > y.abs() {
        if x > 0. {
            Button::DPadRight
        } else {
            Button::DPadLeft
        }
    } else if y > 0. {
        Button::DPadUp
    } else {
        Button::DPadDown
    })
}

pub(crate) fn action_for_button(button: Button, context: InputContext) -> Option<CommanderAction> {
    if context.text_input {
        return match button {
            Button::South => Some(CommanderAction::TextInput(TextInputAction::PressFocusedKey)),
            Button::East => Some(CommanderAction::TextInput(TextInputAction::Cancel)),
            Button::West => Some(CommanderAction::TextInput(TextInputAction::Backspace)),
            Button::North => Some(CommanderAction::TextInput(TextInputAction::ToggleSymbols)),
            Button::Start => Some(CommanderAction::TextInput(TextInputAction::Submit)),
            Button::LeftTrigger => Some(CommanderAction::TextInput(TextInputAction::CursorLeft)),
            Button::RightTrigger => Some(CommanderAction::TextInput(TextInputAction::CursorRight)),
            _ => None,
        };
    }

    if context.input_help {
        return match button {
            Button::East => Some(CommanderAction::Cancel),
            Button::Select => Some(CommanderAction::ToggleInputHelp),
            _ => None,
        };
    }

    if context.settings {
        return match button {
            Button::DPadLeft => Some(CommanderAction::AdjustFocusedSettingLeft),
            Button::DPadRight => Some(CommanderAction::AdjustFocusedSettingRight),
            Button::South | Button::Start => Some(CommanderAction::Confirm),
            Button::East => Some(CommanderAction::Cancel),
            _ => None,
        };
    }

    if context.favourites {
        return match button {
            Button::South => Some(CommanderAction::OpenFocusedFavourite),
            Button::East => Some(CommanderAction::Cancel),
            Button::West => Some(CommanderAction::RemoveFavourite),
            Button::North => Some(CommanderAction::AddFavourite),
            _ => None,
        };
    }

    if context.servers {
        return match button {
            Button::South => Some(CommanderAction::Confirm),
            Button::East => Some(CommanderAction::Cancel),
            Button::West => Some(CommanderAction::RemoveFtpServer),
            Button::North => Some(CommanderAction::AddFtpServer),
            _ => None,
        };
    }

    if context.modal {
        return match button {
            Button::South => Some(CommanderAction::OpenSelected),
            Button::East => Some(CommanderAction::Cancel),
            _ => None,
        };
    }

    match button {
        Button::DPadLeft | Button::DPadRight => Some(CommanderAction::SwitchPane),
        Button::LeftTrigger => Some(CommanderAction::MoveSelectionPageUp),
        Button::RightTrigger => Some(CommanderAction::MoveSelectionPageDown),
        Button::South => Some(CommanderAction::OpenSelected),
        Button::East => Some(CommanderAction::GoBack),
        Button::West => Some(CommanderAction::ToggleMarkSelected),
        Button::North => Some(CommanderAction::OpenCommandPalette),
        Button::Start => Some(CommanderAction::OpenSettings),
        Button::Select => Some(CommanderAction::ToggleInputHelp),
        Button::LeftThumb => Some(CommanderAction::OpenFavourites),
        Button::RightThumb => Some(CommanderAction::ConnectFtp),
        _ => None,
    }
}

#[derive(Default)]
struct RepeatState {
    next_fire_at: Option<Instant>,
}

impl RepeatState {
    fn update(
        &mut self,
        is_held: bool,
        now: Instant,
        action: CommanderAction,
    ) -> Option<CommanderAction> {
        if !is_held {
            self.next_fire_at = None;
            return None;
        }

        match self.next_fire_at {
            None => {
                self.next_fire_at = Some(now + INITIAL_REPEAT_DELAY);
                Some(action)
            }
            Some(next_fire_at) if now >= next_fire_at => {
                self.next_fire_at = Some(now + REPEAT_INTERVAL);
                Some(action)
            }
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_loading_consumes_escape_but_does_not_replay_enter() {
        let mut keyboard = KeyboardInputManager::default();
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        for key in [egui::Key::Enter, egui::Key::Escape] {
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        }
        let context = InputContext {
            shell_menu: true,
            modal: true,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |_| {
            assert_eq!(
                keyboard.collect_actions(&ctx, Instant::now(), context),
                [CommanderAction::Cancel]
            );
        });
    }

    #[test]
    fn native_menu_routes_horizontal_repeat_and_cancel() {
        let context = InputContext {
            modal: true,
            shell_menu: true,
            ..Default::default()
        };
        let mut pad = GamepadInputManager::new();
        pad.gilrs = None;
        let now = Instant::now();
        pad.set_dpad_hold(Button::DPadRight, true);
        assert_eq!(pad.poll_actions(now, context), [CommanderAction::MenuRight]);
        assert!(pad.poll_actions(now, context).is_empty());
        assert_eq!(
            pad.poll_actions(now + INITIAL_REPEAT_DELAY, context),
            [CommanderAction::MenuRight]
        );
        pad.set_dpad_hold(Button::DPadRight, false);
        pad.set_dpad_hold(Button::DPadLeft, true);
        assert_eq!(
            pad.poll_actions(now + INITIAL_REPEAT_DELAY, context),
            [CommanderAction::MenuLeft]
        );
        assert_eq!(
            action_for_button(Button::East, context),
            Some(CommanderAction::Cancel)
        );
        assert_eq!(
            action_for_button(Button::South, context),
            Some(CommanderAction::OpenSelected)
        );
    }

    #[test]
    fn gestures_fire_once() {
        let mut b = BackGesture::default();
        let t = Instant::now();
        let later = t + Duration::from_millis(501);
        assert_eq!(b.press(t, false), None);
        assert_eq!(b.poll(t, true), Some(CommanderAction::GoBack));
        b.press(t, false);
        assert_eq!(b.poll(later, false), Some(CommanderAction::GoParent));
        assert_eq!(b.poll(later, true), None);
        assert_eq!(b.press(t, true), Some(CommanderAction::GoForward));
        assert_eq!(b.poll(later, true), None);
        assert_eq!(
            action_for_button(
                Button::East,
                InputContext {
                    modal: true,
                    ..Default::default()
                }
            ),
            Some(CommanderAction::Cancel)
        );
    }
    #[test]
    fn stick_dead_zone_and_repeat() {
        assert_eq!(stick_direction(0.4, -0.3), None);
        assert_eq!(stick_direction(-0.6, 0.9), Some(Button::DPadUp));
        let mut r = RepeatState::default();
        let t = Instant::now();
        let up = CommanderAction::MoveSelectionUp;
        assert!(r.update(true, t, up.clone()).is_some());
        assert!(r.update(true, t, up.clone()).is_none());
        assert!(r.update(true, t + INITIAL_REPEAT_DELAY, up).is_some());
    }
}
