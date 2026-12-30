use super::super::*;

pub(crate) struct DesignLabController {
    pub text: String,
    pub editor: CodeSurface,
    pub markdown: crate::ui::markdown_preview::MarkdownPreview,
    pub diff: GitDiff,
    pub files_mode_selected: bool,
}

impl DesignLabController {
    pub(crate) fn update(&mut self, message: DesignLabMessage) -> ControllerResult<Message> {
        match message {
            DesignLabMessage::DesignLabTextChanged(value) => self.text = value,
            DesignLabMessage::DesignLabEditorEvent(event) => {
                return ControllerResult::task(
                    self.editor
                        .update(&event)
                        .map(Message::DesignLabEditorEvent),
                );
            }
            DesignLabMessage::DesignLabInspectorModeSelected(files_selected) => {
                self.files_mode_selected = files_selected;
            }
            DesignLabMessage::DesignLabToggled => {
                return ControllerResult::effect(AppEffect::Route(AppRoute::ToggleDesignLab));
            }
        }
        ControllerResult::none()
    }
}
