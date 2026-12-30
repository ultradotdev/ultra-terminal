use iced::Element;
use iced::widget::column;

use crate::app::Message;
use crate::app::commands::{CommandId, CommandRequest, CommandTarget};
use crate::workspace::ProjectId;

use super::controls::{self, ActionKind};
use super::metrics::Metrics;

pub struct ProjectRowMenu;

impl ProjectRowMenu {
    pub const ACTION_COUNT: usize = 3;
    pub const RETARGET: &'static str = "Retarget to terminal CWD";
    pub const NEW_FROM_CWD: &'static str = "New project from terminal CWD";

    pub fn action(id: ProjectId, index: usize) -> Message {
        let command = match index.min(Self::ACTION_COUNT - 1) {
            0 => "project.retarget",
            1 => "project.new-from-terminal-cwd",
            _ => "project.close",
        };
        Message::CommandRequested(CommandRequest {
            id: CommandId(command),
            target: CommandTarget {
                project_id: Some(id),
                ..CommandTarget::default()
            },
        })
    }

    pub fn view(id: ProjectId, focused_index: usize, width: f32) -> Element<'static, Message> {
        let actions = column![
            controls::menu_row_with_state(
                Self::RETARGET,
                Self::action(id, 0),
                ActionKind::Neutral,
                focused_index == 0,
            ),
            controls::menu_row_with_state(
                Self::NEW_FROM_CWD,
                Self::action(id, 1),
                ActionKind::Neutral,
                focused_index == 1,
            ),
            controls::menu_row_with_state(
                "Close project",
                Self::action(id, 2),
                ActionKind::Danger,
                focused_index == 2,
            ),
        ]
        .spacing(Metrics::SPACE_1);
        controls::overlay_menu_items_at_width(actions.into(), width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_menu_keyboard_indices_map_to_the_expected_actions() {
        let project_id = 17;
        assert!(matches!(
            ProjectRowMenu::action(project_id, 0),
            Message::Workbench(crate::app::WorkbenchMessage::CommandRequested(request))
                if request.id == CommandId("project.retarget")
                    && request.target.project_id == Some(project_id)
        ));
        assert!(matches!(
            ProjectRowMenu::action(project_id, 1),
            Message::Workbench(crate::app::WorkbenchMessage::CommandRequested(request))
                if request.id == CommandId("project.new-from-terminal-cwd")
                    && request.target.project_id == Some(project_id)
        ));
        assert!(matches!(
            ProjectRowMenu::action(project_id, 2),
            Message::Workbench(crate::app::WorkbenchMessage::CommandRequested(request))
                if request.id == CommandId("project.close")
                    && request.target.project_id == Some(project_id)
        ));
    }

    #[test]
    fn out_of_range_keyboard_indices_resolve_to_the_last_action() {
        assert!(matches!(
            ProjectRowMenu::action(17, usize::MAX),
            Message::Workbench(crate::app::WorkbenchMessage::CommandRequested(request))
                if request.id == CommandId("project.close")
        ));
    }
}
