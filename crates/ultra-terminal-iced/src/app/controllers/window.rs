use super::super::*;

pub(crate) struct WindowController {
    pub pending_close: Option<window::Id>,
    pub closing_after_geometry_sample: Option<window::Id>,
    pub state: WindowStateController,
    pub preview_window_id: Option<window::Id>,
    #[cfg(target_os = "macos")]
    pub native_chrome_refresh_due: Option<Instant>,
    pub last_reported_size: Size,
    pub backing_scale: f32,
    pub focused: bool,
}

impl WindowController {
    pub(crate) fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            window::open_events().map(Message::WindowOpened),
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            window::close_requests().map(Message::WindowCloseRequested),
            window::events().filter_map(|(id, event)| match event {
                window::Event::Moved(position) => Some(Message::WindowMoved(id, position)),
                window::Event::Rescaled(scale) => Some(Message::WindowScaleChanged(id, scale)),
                window::Event::Focused => Some(Message::WindowFocused),
                window::Event::Unfocused => Some(Message::WindowUnfocused),
                _ => None,
            }),
        ];
        if self.state.has_pending_timer() {
            subscriptions
                .push(time::every(Duration::from_millis(50)).map(|_| Message::WindowGeometryTick));
        }
        #[cfg(target_os = "macos")]
        if self.native_chrome_refresh_due.is_some() {
            subscriptions.push(
                time::every(Duration::from_millis(32))
                    .map(|_| Message::NativeWindowChromeRefreshTick),
            );
        }
        Subscription::batch(subscriptions)
    }

    pub(crate) fn update(
        &mut self,
        message: WindowMessage,
        launch_mode: &LaunchMode,
    ) -> ControllerResult<Message> {
        match message {
            WindowMessage::WindowDragRequested => {
                ControllerResult::task(window::latest().map(Message::WindowDragFound))
            }
            WindowMessage::WindowDragFound(Some(id)) => ControllerResult::task(window::drag(id)),
            WindowMessage::WindowDragFound(None) => ControllerResult::none(),
            WindowMessage::WindowOpened(id) => {
                self.preview_window_id = Some(id);
                self.state.opened(id, Instant::now());
                ControllerResult::task(self.apply_native_window_chrome(id, launch_mode))
            }
            #[cfg(target_os = "macos")]
            WindowMessage::NativeWindowChromeApplied(result) => {
                let should_report_geometry = self.native_chrome_refresh_due.is_none();
                if let Ok(report) = &result {
                    self.backing_scale = report.backing_scale as f32;
                }
                match result {
                    Ok(report) if should_report_geometry => {
                        eprintln!(
                            "Iced native preview geometry: {}",
                            serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_owned())
                        );
                        if let Some(path) = std::env::var_os("ULTRA_ICED_GEOMETRY_PATH")
                            && let Err(error) = report.write_json(std::path::Path::new(&path))
                        {
                            eprintln!("Iced native preview geometry warning: {error}");
                        }
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!("Iced native preview chrome warning: {error}"),
                }
                ControllerResult::none()
            }
            #[cfg(target_os = "macos")]
            WindowMessage::NativeWindowChromeRefreshTick => {
                let now = Instant::now();
                if self
                    .native_chrome_refresh_due
                    .is_some_and(|refresh_due| now >= refresh_due)
                {
                    self.native_chrome_refresh_due = None;
                    if let Some(id) = self.preview_window_id {
                        return ControllerResult::task(
                            self.apply_native_window_chrome(id, launch_mode),
                        );
                    }
                }
                ControllerResult::none()
            }
            WindowMessage::WindowResized(id, size) => {
                self.last_reported_size = size;
                self.state.schedule(Instant::now());
                #[cfg(target_os = "macos")]
                if self.preview_window_id == Some(id)
                    && self.native_window_chrome(launch_mode).is_some()
                {
                    self.native_chrome_refresh_due =
                        Some(Instant::now() + Duration::from_millis(120));
                }
                ControllerResult::effect(AppEffect::Route(AppRoute::WindowResized { id, size }))
            }
            WindowMessage::WindowMoved(id, _) => {
                if self.state.active_window() == Some(id) {
                    self.state.schedule(Instant::now());
                }
                ControllerResult::none()
            }
            WindowMessage::WindowScaleChanged(id, scale) => {
                if self.state.active_window() == Some(id) {
                    self.backing_scale = scale.max(1.0);
                    self.state.schedule(Instant::now());
                    #[cfg(target_os = "macos")]
                    if self.native_window_chrome(launch_mode).is_some() {
                        self.native_chrome_refresh_due =
                            Some(Instant::now() + Duration::from_millis(120));
                    }
                }
                ControllerResult::none()
            }
            WindowMessage::NormalWindowWidthChanged(width) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::NormalWindowWidth(width)),
            ),
            WindowMessage::NormalWindowHeightChanged(height) => ControllerResult::effect(
                AppEffect::ApplySettings(SettingsPatch::NormalWindowHeight(height)),
            ),
            message => ControllerResult::effect(AppEffect::Route(AppRoute::Window(message))),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn native_window_chrome(&self, launch_mode: &LaunchMode) -> Option<MacWindowChrome> {
        let uses_native_chrome = launch_mode
            .workbench_scenario()
            .is_none_or(WorkbenchPreviewScenario::uses_native_chrome);
        uses_native_chrome.then_some(MacWindowChrome {
            constrain_to_screen: !launch_mode.is_fixture(),
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn apply_native_window_chrome(
        &self,
        id: window::Id,
        launch_mode: &LaunchMode,
    ) -> Task<Message> {
        let Some(chrome) = self.native_window_chrome(launch_mode) else {
            return Task::none();
        };
        if self
            .preview_window_id
            .is_some_and(|preview_id| preview_id != id)
        {
            return Task::none();
        }
        window::run(id, move |native_window| chrome.apply(native_window))
            .map(Message::NativeWindowChromeApplied)
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn apply_native_window_chrome(
        &self,
        _id: window::Id,
        _launch_mode: &LaunchMode,
    ) -> Task<Message> {
        Task::none()
    }
}
