use crate::diagnostics::{self, Event, Modal, Stage};
use eframe::egui;

use crate::{
    action::CommanderAction,
    input,
    settings::{ControllerOverride, Theme},
    state::AppState,
    theme::ThemeColors,
    ui::button_images::{ButtonImages, ControllerType},
};

pub const APP_TITLE: &str = "PadCommander 掌机版";

pub struct PadCommanderApp {
    state: AppState,
    last_modal: Option<Modal>,
    last_focus: Option<bool>,
    input_manager: input::InputManager,
}

impl PadCommanderApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = AppState::new();
        apply_ui_scale(&cc.egui_ctx, state.settings.ui_scale);
        crate::theme::install_fonts(&cc.egui_ctx);
        configure_visuals(&cc.egui_ctx, &state.settings);
        egui_extras::install_image_loaders(&cc.egui_ctx);

        Self {
            state,
            last_modal: None,
            last_focus: None,
            input_manager: input::InputManager::new(),
        }
    }

    fn handle_action(&mut self, ctx: &egui::Context, action: CommanderAction) {
        diagnostics::stage(Stage::Dispatch);
        let result = self.state.dispatch_action(action);

        if result.quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for PadCommanderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        diagnostics::heartbeat();
        diagnostics::stage(Stage::Tasks);
        let ctx = ui.ctx().clone();
        let focused = ctx.input(|i| i.focused);
        if self.last_focus.replace(focused) != Some(focused) {
            diagnostics::record(Event::Focus(focused));
        }
        apply_ui_scale(&ctx, self.state.settings.ui_scale);
        configure_visuals(&ctx, &self.state.settings);
        self.state.poll_tasks();

        diagnostics::stage(Stage::Input);
        let actions = self.input_manager.collect_actions(
            &ctx,
            input::InputContext {
                #[cfg(windows)]
                shell_menu: self.state.shell_menu.is_some(),
                #[cfg(not(windows))]
                shell_menu: false,
                text_input: self.state.text_dialog_is_open(),
                settings: self.state.settings_dialog_is_open(),
                favourites: self.state.favourites_dialog_is_open(),
                servers: self.state.ftp_servers_dialog_is_open(),
                modal: self.state.modal_is_active(),
                input_help: self.state.show_input_help,
            },
        );
        for action in actions {
            self.handle_action(&ctx, action);
        }

        diagnostics::stage(Stage::Render);
        let effective_ct = match self.state.settings.controller_override {
            ControllerOverride::Auto => self.input_manager.controller_type(),
            ControllerOverride::Xbox => ControllerType::Xbox,
            ControllerOverride::PlayStation4 => ControllerType::PlayStation4,
            ControllerOverride::PlayStation5 => ControllerType::PlayStation5,
            ControllerOverride::NintendoSwitch => ControllerType::NintendoSwitch,
        };
        let button_images = ButtonImages::for_controller(effective_ct);
        for action in crate::ui::show(ui, &self.state, &button_images) {
            self.handle_action(&ctx, action);
        }

        diagnostics::stage(Stage::Shell);
        // Drain the final frame of menu input before returning focus to the file list.
        #[cfg(windows)]
        if let Some(menu) = &self.state.shell_menu
            && let Some((status, refresh)) = menu.poll()
        {
            self.state.shell_menu = None;
            self.state.dialog = crate::state::DialogState::None;
            if refresh {
                self.state.dispatch_action(CommanderAction::Refresh);
            }
            self.state.status = status;
        }
        let modal = self.state.diagnostic_modal();
        if self.last_modal.replace(modal) != Some(modal) {
            diagnostics::record(Event::Dialog(modal));
        }
        diagnostics::stage(Stage::Idle);
        ctx.request_repaint_after(input::GAMEPAD_POLL_INTERVAL);
    }
}

pub(crate) fn apply_ui_scale(ctx: &egui::Context, ui_scale: f32) {
    // Keep the same logical workspace on a 1280x800 handheld at any OS DPI.
    let pixels = ctx.content_rect().size() * ctx.pixels_per_point();
    let fit = (pixels.x / 1280.).min(pixels.y / 800.).max(1.);
    let native = ctx.native_pixels_per_point().unwrap_or(1.);
    ctx.set_pixels_per_point(native.min(fit) * ui_scale);
}

pub(crate) fn configure_visuals(ctx: &egui::Context, settings: &crate::settings::Settings) {
    let theme = settings.theme;
    let tc = ThemeColors::for_settings(settings);
    let mut visuals = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    visuals.panel_fill = tc.bg;
    visuals.window_fill = tc.pane_active;
    visuals.faint_bg_color = tc.chip;
    visuals.extreme_bg_color = tc.field;
    visuals.selection.bg_fill = tc.focused_fill;
    visuals.selection.stroke = egui::Stroke::new(1.5_f32, tc.focused_stroke);
    visuals.hyperlink_color = tc.accent;
    visuals.override_text_color = Some(tc.text);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, tc.line);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(8);
    }
    visuals.widgets.inactive.bg_fill = tc.chip;
    visuals.widgets.inactive.weak_bg_fill = tc.chip;
    visuals.widgets.hovered.bg_fill = tc.line;
    visuals.widgets.hovered.weak_bg_fill = tc.line;
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| tc.configure_text_styles(style));
}
