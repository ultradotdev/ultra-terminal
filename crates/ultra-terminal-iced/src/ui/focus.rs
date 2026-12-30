use crate::documents::EditorViewId;
use crate::preview::PreviewViewId;
use crate::workspace::{
    AgentTabId, AgentTabScope, EditorViewScope, InspectorInstanceId, InspectorWorkspaceScope,
    PaneScope, TerminalTabId, TerminalTabScope,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusTarget {
    #[default]
    Terminal,
    Agent,
    Pane,
    Inspector,
    InspectorUtility,
    Editor,
    Preview,
    PreviewLocation,
    Preferences,
    QuickOpen,
    ProjectPicker,
    CommandPalette,
    LanguageSelector,
    ProjectMenu,
    Dialog,
}

impl FocusTarget {
    fn is_pane_relative(self) -> bool {
        matches!(
            self,
            Self::Terminal
                | Self::Agent
                | Self::Pane
                | Self::Inspector
                | Self::InspectorUtility
                | Self::Editor
                | Self::Preview
                | Self::PreviewLocation
                | Self::QuickOpen
                | Self::LanguageSelector
                | Self::Dialog
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusAddress {
    pub target: FocusTarget,
    pub scope: Option<PaneScope>,
    pub inspector_instance_id: Option<InspectorInstanceId>,
    pub terminal_tab_id: Option<TerminalTabId>,
    pub agent_tab_id: Option<AgentTabId>,
    pub editor_view_id: Option<EditorViewId>,
    pub preview_view_id: Option<PreviewViewId>,
}

#[derive(Clone, Debug)]
pub struct FocusController {
    current: FocusAddress,
    restore_stack: Vec<FocusAddress>,
    dispatch_scope: Option<PaneScope>,
    dispatch_inspector_scope: Option<InspectorWorkspaceScope>,
}

impl Default for FocusController {
    fn default() -> Self {
        Self {
            current: FocusAddress::default(),
            restore_stack: Vec::new(),
            dispatch_scope: None,
            dispatch_inspector_scope: None,
        }
    }
}

impl FocusController {
    pub fn is_terminal(&self) -> bool {
        self.current.target == FocusTarget::Terminal
    }

    pub fn is_in(&self, target: FocusTarget, scope: PaneScope) -> bool {
        self.current.target == target && self.current.scope == Some(scope)
    }

    pub fn is_inspector_target(&self, target: FocusTarget, scope: InspectorWorkspaceScope) -> bool {
        self.is_in(target, scope.into())
            && self.current.inspector_instance_id == Some(scope.instance_id)
    }

    pub fn is_document(&self, scope: EditorViewScope) -> bool {
        matches!(
            self.current.target,
            FocusTarget::Editor | FocusTarget::Pane | FocusTarget::Inspector
        ) && self.current.scope == Some(scope.into())
            && self.current.editor_view_id == Some(scope.view_id)
    }

    pub fn is_preview(
        &self,
        pane: PaneScope,
        inspector: Option<InspectorInstanceId>,
        view_id: PreviewViewId,
    ) -> bool {
        matches!(
            self.current.target,
            FocusTarget::Preview | FocusTarget::PreviewLocation
        ) && self.current.scope == Some(pane)
            && self.current.inspector_instance_id == inspector
            && self.current.preview_view_id == Some(view_id)
    }

    pub fn is_terminal_tab(&self, scope: TerminalTabScope) -> bool {
        self.current.target == FocusTarget::Terminal
            && self.current.scope == Some(scope.workspace.into())
            && self.current.terminal_tab_id == Some(scope.tab_id)
    }

    pub fn is_agent_tab(&self, scope: AgentTabScope) -> bool {
        self.current.target == FocusTarget::Agent
            && self.current.scope == Some(scope.workspace.into())
            && self.current.agent_tab_id == Some(scope.agent_tab_id)
    }

    pub fn address(&self) -> FocusAddress {
        self.current
    }

    pub fn command_context_address(&self) -> FocusAddress {
        if matches!(
            self.current.target,
            FocusTarget::CommandPalette
                | FocusTarget::ProjectPicker
                | FocusTarget::LanguageSelector
        ) {
            self.restore_stack.last().copied().unwrap_or(self.current)
        } else {
            self.current
        }
    }

    pub fn set_address(&mut self, address: FocusAddress) {
        self.current = address;
    }

    pub fn set_dispatch_scope(&mut self, scope: Option<PaneScope>) -> Option<PaneScope> {
        std::mem::replace(&mut self.dispatch_scope, scope)
    }

    pub fn set_dispatch_inspector_scope(
        &mut self,
        scope: Option<InspectorWorkspaceScope>,
    ) -> Option<InspectorWorkspaceScope> {
        std::mem::replace(&mut self.dispatch_inspector_scope, scope)
    }

    pub const fn dispatch_inspector_scope(&self) -> Option<InspectorWorkspaceScope> {
        self.dispatch_inspector_scope
    }

    fn address_for(&self, target: FocusTarget) -> FocusAddress {
        let inspector_scope = target
            .is_pane_relative()
            .then_some(self.dispatch_inspector_scope)
            .flatten();
        FocusAddress {
            target,
            scope: if target == FocusTarget::Dialog {
                inspector_scope.map(Into::into).or(self.dispatch_scope)
            } else if target.is_pane_relative() {
                inspector_scope
                    .map(Into::into)
                    .or(self.dispatch_scope)
                    .or(self.current.scope)
            } else {
                None
            },
            inspector_instance_id: inspector_scope.map(|scope| scope.instance_id),
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        }
    }

    pub fn set(&mut self, target: FocusTarget) {
        self.current = self.address_for(target);
    }

    pub fn set_in(&mut self, target: FocusTarget, scope: PaneScope) {
        self.current = FocusAddress {
            target,
            scope: Some(scope),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        };
    }

    pub fn set_inspector(&mut self, target: FocusTarget, scope: InspectorWorkspaceScope) {
        self.current = FocusAddress {
            target,
            scope: Some(scope.into()),
            inspector_instance_id: Some(scope.instance_id),
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        };
    }

    pub fn set_terminal(&mut self, scope: TerminalTabScope) {
        self.current = FocusAddress {
            target: FocusTarget::Terminal,
            scope: Some(scope.workspace.into()),
            inspector_instance_id: None,
            terminal_tab_id: Some(scope.tab_id),
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        };
    }

    pub fn set_agent(&mut self, scope: AgentTabScope) {
        self.current = FocusAddress {
            target: FocusTarget::Agent,
            scope: Some(scope.workspace.into()),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: Some(scope.agent_tab_id),
            editor_view_id: None,
            preview_view_id: None,
        };
    }

    pub fn set_editor(&mut self, scope: EditorViewScope) {
        self.current = FocusAddress {
            target: FocusTarget::Editor,
            scope: Some(PaneScope {
                project_id: scope.project_id,
                pane_id: scope.pane_id,
            }),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: Some(scope.view_id),
            preview_view_id: None,
        };
    }

    pub fn editor_scope(&self) -> Option<EditorViewScope> {
        let scope = self.current.scope?;
        (self.current.target == FocusTarget::Editor).then_some(EditorViewScope {
            project_id: scope.project_id,
            pane_id: scope.pane_id,
            view_id: self.current.editor_view_id?,
        })
    }

    pub fn capture(&mut self, target: FocusTarget) {
        let target = self.address_for(target);
        if self.current != target {
            self.restore_stack.push(self.current);
            self.current = target;
        }
    }

    pub fn capture_in(&mut self, target: FocusTarget, scope: PaneScope) {
        let target = FocusAddress {
            target,
            scope: Some(scope),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        };
        if self.current != target {
            self.restore_stack.push(self.current);
            self.current = target;
        }
    }

    pub fn capture_inspector(&mut self, target: FocusTarget, scope: InspectorWorkspaceScope) {
        let target = FocusAddress {
            target,
            scope: Some(scope.into()),
            inspector_instance_id: Some(scope.instance_id),
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: None,
            preview_view_id: None,
        };
        if self.current != target {
            self.restore_stack.push(self.current);
            self.current = target;
        }
    }

    pub fn capture_editor_overlay(&mut self, target: FocusTarget, scope: EditorViewScope) {
        let target = FocusAddress {
            target,
            scope: Some(PaneScope {
                project_id: scope.project_id,
                pane_id: scope.pane_id,
            }),
            inspector_instance_id: None,
            terminal_tab_id: None,
            agent_tab_id: None,
            editor_view_id: Some(scope.view_id),
            preview_view_id: None,
        };
        if self.current != target {
            self.restore_stack.push(self.current);
            self.current = target;
        }
    }

    pub fn dismiss(&mut self, target: FocusTarget) -> FocusTarget {
        if self.current.target == target {
            self.current = self.restore_stack.pop().unwrap_or_default();
        } else if let Some(index) = self
            .restore_stack
            .iter()
            .rposition(|candidate| candidate.target == target)
        {
            self.restore_stack.remove(index);
        }
        self.current.target
    }

    pub fn clear_transient(&mut self) {
        self.restore_stack.clear();
        if matches!(
            self.current.target,
            FocusTarget::Inspector
                | FocusTarget::InspectorUtility
                | FocusTarget::Preferences
                | FocusTarget::QuickOpen
                | FocusTarget::LanguageSelector
                | FocusTarget::CommandPalette
                | FocusTarget::ProjectMenu
                | FocusTarget::Dialog
        ) {
            self.current = self.address_for(FocusTarget::Terminal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_surfaces_restore_focus_in_lifo_order() {
        let mut focus = FocusController::default();
        focus.set(FocusTarget::Editor);
        focus.capture(FocusTarget::InspectorUtility);
        focus.capture(FocusTarget::QuickOpen);

        assert_eq!(
            focus.dismiss(FocusTarget::QuickOpen),
            FocusTarget::InspectorUtility
        );
        assert_eq!(
            focus.dismiss(FocusTarget::InspectorUtility),
            FocusTarget::Editor
        );
    }

    #[test]
    fn dismissing_inactive_surface_does_not_steal_focus() {
        let mut focus = FocusController::default();
        focus.capture(FocusTarget::Preferences);
        focus.capture(FocusTarget::Dialog);
        assert_eq!(focus.dismiss(FocusTarget::Preferences), FocusTarget::Dialog);
    }

    #[test]
    fn command_palette_restores_preferences_then_editor() {
        let mut focus = FocusController::default();
        focus.set(FocusTarget::Editor);
        focus.capture(FocusTarget::Preferences);
        focus.capture(FocusTarget::CommandPalette);

        assert_eq!(
            focus.dismiss(FocusTarget::CommandPalette),
            FocusTarget::Preferences
        );
        assert_eq!(focus.dismiss(FocusTarget::Preferences), FocusTarget::Editor);
    }

    #[test]
    fn pane_relative_focus_preserves_the_originating_scope() {
        let mut focus = FocusController::default();
        let scope = PaneScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
        };
        focus.set_dispatch_scope(Some(scope));
        focus.set(FocusTarget::Editor);
        focus.capture(FocusTarget::QuickOpen);

        assert_eq!(focus.address().scope, Some(scope));
        assert_eq!(focus.dismiss(FocusTarget::QuickOpen), FocusTarget::Editor);
        assert_eq!(focus.address().scope, Some(scope));
    }

    #[test]
    fn global_focus_targets_do_not_inherit_pane_scope() {
        let mut focus = FocusController::default();
        focus.set_dispatch_scope(Some(PaneScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
        }));
        focus.set(FocusTarget::Preferences);
        assert_eq!(focus.address().scope, None);
    }

    #[test]
    fn project_menu_restores_the_previous_valid_focus_target() {
        let mut focus = FocusController::default();
        let scope = PaneScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
        };
        focus.set_in(FocusTarget::Terminal, scope);
        focus.capture(FocusTarget::ProjectMenu);

        assert_eq!(focus.address().target, FocusTarget::ProjectMenu);
        assert_eq!(focus.address().scope, None);
        assert_eq!(
            focus.dismiss(FocusTarget::ProjectMenu),
            FocusTarget::Terminal
        );
        assert_eq!(focus.address().scope, Some(scope));
    }

    #[test]
    fn terminal_focus_identifies_the_exact_pane_and_tab() {
        let mut focus = FocusController::default();
        let first = TerminalTabScope {
            workspace: crate::workspace::PaneWorkspaceScope {
                project_id: 7,
                pane_id: crate::workspace::WorkspacePaneId(3),
            },
            tab_id: 11,
        };
        let other_tab = TerminalTabScope {
            tab_id: 12,
            ..first
        };
        let other_pane = TerminalTabScope {
            workspace: crate::workspace::PaneWorkspaceScope {
                pane_id: crate::workspace::WorkspacePaneId(4),
                ..first.workspace
            },
            tab_id: first.tab_id,
        };

        focus.set_terminal(first);

        assert!(focus.is_terminal_tab(first));
        assert!(!focus.is_terminal_tab(other_tab));
        assert!(!focus.is_terminal_tab(other_pane));
    }

    #[test]
    fn preview_focus_follows_the_view_and_location_through_dialogs() {
        let pane = PaneScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
        };
        let view = PreviewViewId(11);
        for target in [FocusTarget::Preview, FocusTarget::PreviewLocation] {
            for inspector in [None, Some(InspectorInstanceId(9))] {
                let mut focus = FocusController::default();
                focus.set_address(FocusAddress {
                    target,
                    scope: Some(pane),
                    inspector_instance_id: inspector,
                    preview_view_id: Some(view),
                    ..FocusAddress::default()
                });
                assert!(focus.is_preview(pane, inspector, view));
                assert!(!focus.is_preview(pane, inspector, PreviewViewId(12)));
                assert!(!focus.is_preview(pane, Some(InspectorInstanceId(10)), view));
                assert!(!focus.is_preview(
                    PaneScope {
                        project_id: 8,
                        ..pane
                    },
                    inspector,
                    view
                ));
                focus.capture(FocusTarget::Dialog);
                assert!(!focus.is_preview(pane, inspector, view));
                focus.dismiss(FocusTarget::Dialog);
                assert!(focus.is_preview(pane, inspector, view));
            }
        }
    }

    #[test]
    fn dialog_cancel_restores_the_exact_agent_tab() {
        let mut focus = FocusController::default();
        let scope = AgentTabScope {
            workspace: crate::workspace::PaneWorkspaceScope {
                project_id: 7,
                pane_id: crate::workspace::WorkspacePaneId(3),
            },
            workspace_tab_id: crate::workspace::WorkspaceTabId(11),
            agent_tab_id: 19,
        };
        focus.set_agent(scope);
        focus.capture(FocusTarget::Dialog);

        assert_eq!(focus.address().target, FocusTarget::Dialog);
        assert_eq!(focus.dismiss(FocusTarget::Dialog), FocusTarget::Agent);
        assert!(focus.is_agent_tab(scope));
    }

    #[test]
    fn command_palette_resolves_commands_against_its_captured_origin() {
        let mut focus = FocusController::default();
        let scope = TerminalTabScope {
            workspace: crate::workspace::PaneWorkspaceScope {
                project_id: 7,
                pane_id: crate::workspace::WorkspacePaneId(3),
            },
            tab_id: 11,
        };
        focus.set_terminal(scope);
        focus.capture(FocusTarget::CommandPalette);

        assert_eq!(focus.address().target, FocusTarget::CommandPalette);
        let context = focus.command_context_address();
        assert_eq!(context.target, FocusTarget::Terminal);
        assert_eq!(context.scope, Some(scope.workspace.into()));
        assert_eq!(context.terminal_tab_id, Some(scope.tab_id));
    }

    #[test]
    fn editor_focus_identifies_the_exact_view() {
        let mut focus = FocusController::default();
        let first = EditorViewScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
            view_id: EditorViewId(11),
        };
        let second = EditorViewScope {
            view_id: EditorViewId(12),
            ..first
        };

        focus.set_editor(first);

        assert_eq!(focus.editor_scope(), Some(first));
        focus.set_editor(second);
        assert_eq!(focus.editor_scope(), Some(second));
        focus.capture_editor_overlay(FocusTarget::LanguageSelector, second);
        assert_eq!(focus.editor_scope(), None);
        focus.capture(FocusTarget::Dialog);
        focus.dismiss(FocusTarget::Dialog);
        assert_eq!(focus.editor_scope(), None);
        focus.dismiss(FocusTarget::LanguageSelector);
        assert_eq!(focus.editor_scope(), Some(second));
        assert_eq!(focus.address().editor_view_id, Some(second.view_id));
    }

    #[test]
    fn inspector_body_and_utility_never_share_focus() {
        let scope = InspectorWorkspaceScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(4),
            instance_id: InspectorInstanceId(9),
        };
        let other = InspectorWorkspaceScope {
            instance_id: InspectorInstanceId(10),
            ..scope
        };
        let mut focus = FocusController::default();
        for target in [FocusTarget::Inspector, FocusTarget::InspectorUtility] {
            focus.set_inspector(target, scope);
            assert!(focus.is_inspector_target(target, scope));
            assert!(!focus.is_inspector_target(target, other));
            assert_ne!(
                focus.is_inspector_target(FocusTarget::Inspector, scope),
                focus.is_inspector_target(FocusTarget::InspectorUtility, scope)
            );
            focus.capture_inspector(FocusTarget::QuickOpen, scope);
            assert!(!focus.is_inspector_target(target, scope));
            focus.dismiss(FocusTarget::QuickOpen);
            assert!(focus.is_inspector_target(target, scope));
        }
    }

    #[test]
    fn inspector_focus_preserves_exact_instance_through_nested_surfaces() {
        let scope = InspectorWorkspaceScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(4),
            instance_id: InspectorInstanceId(9),
        };
        let mut focus = FocusController::default();
        focus.set_inspector(FocusTarget::Editor, scope);
        focus.capture_inspector(FocusTarget::QuickOpen, scope);

        assert_eq!(focus.address().scope, Some(scope.into()));
        assert_eq!(
            focus.address().inspector_instance_id,
            Some(scope.instance_id)
        );
        assert_eq!(focus.dismiss(FocusTarget::QuickOpen), FocusTarget::Editor);
        assert_eq!(
            focus.address().inspector_instance_id,
            Some(scope.instance_id)
        );
    }

    #[test]
    fn scoped_dispatch_addresses_dialogs_to_the_inspector_instance() {
        let scope = InspectorWorkspaceScope {
            project_id: 11,
            pane_id: crate::workspace::WorkspacePaneId(5),
            instance_id: InspectorInstanceId(12),
        };
        let mut focus = FocusController::default();
        focus.set_dispatch_scope(Some(scope.into()));
        focus.set_dispatch_inspector_scope(Some(scope));
        focus.capture(FocusTarget::Dialog);

        assert_eq!(focus.address().scope, Some(scope.into()));
        assert_eq!(
            focus.address().inspector_instance_id,
            Some(scope.instance_id)
        );
    }
}
