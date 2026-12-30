use super::super::*;

#[derive(Default)]
pub(crate) struct CaptureController {
    pub(in crate::app) latency: Option<latency::Probe>,
    pub path: Option<PathBuf>,
    pub ticks: u8,
}

impl CaptureController {
    pub(crate) fn subscription(&self) -> Subscription<Message> {
        if self.path.is_some() && self.ticks < 2 {
            time::every(Duration::from_millis(1_500)).map(|_| Message::CaptureTick)
        } else {
            Subscription::none()
        }
    }

    pub(crate) fn update(
        &mut self,
        message: CaptureMessage,
        focus_id: Option<&'static str>,
    ) -> ControllerResult<Message> {
        match message {
            CaptureMessage::CaptureTick => {
                self.ticks = self.ticks.saturating_add(1);
                if self.ticks < 2 {
                    return focus_id.map_or_else(ControllerResult::none, |id| {
                        ControllerResult::task(iced::widget::operation::focus(id))
                    });
                }
                ControllerResult::task(window::oldest().map(Message::CaptureWindowFound))
            }
            CaptureMessage::CaptureWindowFound(Some(id)) => {
                ControllerResult::task(window::screenshot(id).map(Message::CaptureReady))
            }
            CaptureMessage::CaptureWindowFound(None) => {
                ControllerResult::effect(AppEffect::Notify(NotificationRequest {
                    message: "Acceptance capture could not find the app window.".to_owned(),
                    error: true,
                }))
                .with_effect(AppEffect::Exit)
            }
            CaptureMessage::CaptureReady(screenshot) => {
                let Some(path) = self.path.clone() else {
                    return ControllerResult::none();
                };
                ControllerResult::task(Task::perform(
                    async move { crate::ui_capture::write(&path, &screenshot) },
                    Message::CaptureWritten,
                ))
            }
            CaptureMessage::CaptureWritten(result) => {
                match result {
                    Ok(path) => eprintln!("Iced acceptance capture: {}", path.display()),
                    Err(error) => eprintln!("Iced acceptance capture failed: {error}"),
                }
                ControllerResult::effect(AppEffect::Exit)
            }
        }
    }
}
