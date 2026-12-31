use iced::widget::{column, container, mouse_area, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle};

use crate::agents::{AgentProviderDescriptor, AgentProviderId};
use crate::workspace::{PaneWorkspaceScope, WorkspaceTabId};

use super::anchored_popover::AnchoredPopover;
use super::controls;
use super::icons::Icon;
use super::metrics::{Metrics, Typography};
use super::primitives;
use super::primitives::TabLevel;

pub struct AdaptiveTabStrip;

#[derive(Clone, Debug)]
pub enum PaneTabStripAction {
    Select(WorkspaceTabId),
    Press(WorkspaceTabId),
    PointerMoved(WorkspaceTabId, Point),
    Close(WorkspaceTabId),
    MoveToNewProject(WorkspaceTabId),
    Add,
    NewPreview,
    NewAgent(AgentProviderId),
    ToggleNavigator,
    DismissNavigator,
    SplitRight,
    SplitDown,
    ClosePane,
    ViewportChanged(f32),
    WindowDragRequested,
    DesignLabToggled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneTabKind {
    Shell,
    File,
    Agent,
    Preview,
}

impl PaneTabKind {
    pub fn icon(self) -> Icon {
        match self {
            Self::Shell => Icon::Code,
            Self::File => Icon::File,
            Self::Agent => Icon::Agent,
            Self::Preview => Icon::Preview,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaneTabPresentation {
    pub id: WorkspaceTabId,
    pub kind: PaneTabKind,
    pub label: String,
    pub navigator_label: String,
    pub tooltip: String,
    pub selected: bool,
    pub focused: bool,
    pub dirty: bool,
    pub close_enabled: bool,
    pub dragging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBarPresentation {
    Fits,
    Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabBarTrailingClusterPlan {
    pub primary_action_slot: Option<Rectangle>,
    pub navigator_slot: Rectangle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdaptiveTabBarPlan {
    pub presentation: TabBarPresentation,
    pub viewport_width: f32,
    pub strip_width: f32,
    pub trailing_cluster: TabBarTrailingClusterPlan,
}

impl AdaptiveTabBarPlan {
    pub fn for_tabs(available_width: f32, tabs: &[PaneTabPresentation]) -> Self {
        let tab_width = tabs
            .iter()
            .map(|tab| controls::resolved_tab_width(&tab.label, TabLevel::Workspace, tab.dirty))
            .sum::<f32>()
            + Metrics::TAB_GAP * tabs.len().saturating_sub(1) as f32;
        AdaptiveTabBarPlan::resolve(available_width, tab_width, true)
    }

    pub fn resolve(available_width: f32, tabs_width: f32, has_primary_action: bool) -> Self {
        let available_width = available_width.max(0.0);
        let tabs_width = tabs_width.max(0.0);
        let primary_width = has_primary_action.then_some(Metrics::CONTROL);
        let internal_gap = if has_primary_action {
            Metrics::TAB_GAP
        } else {
            0.0
        };
        let cluster_width =
            primary_width.unwrap_or(0.0) + internal_gap + Metrics::TAB_NAVIGATOR_SLOT;
        let fixed_width =
            Metrics::TAB_STRIP_LEADING_INSET + Metrics::TAB_GAP + cluster_width + Metrics::TAB_GAP;
        let fitted_width = fixed_width + tabs_width;
        let presentation = if fitted_width <= available_width {
            TabBarPresentation::Fits
        } else {
            TabBarPresentation::Overflow
        };
        let viewport_width = match presentation {
            TabBarPresentation::Fits => tabs_width,
            TabBarPresentation::Overflow => (available_width - fixed_width).max(0.0),
        };
        let cluster_x = Metrics::TAB_STRIP_LEADING_INSET + viewport_width + Metrics::TAB_GAP;
        let primary_action_slot = primary_width.map(|width| Rectangle {
            x: cluster_x,
            y: 0.0,
            width,
            height: Metrics::HEADER,
        });
        let navigator_x = cluster_x
            + primary_width.unwrap_or(0.0)
            + if has_primary_action {
                Metrics::TAB_GAP
            } else {
                0.0
            };

        Self {
            presentation,
            viewport_width,
            strip_width: match presentation {
                TabBarPresentation::Fits => fitted_width,
                TabBarPresentation::Overflow => available_width.max(fixed_width),
            },
            trailing_cluster: TabBarTrailingClusterPlan {
                primary_action_slot,
                navigator_slot: Rectangle {
                    x: navigator_x,
                    y: 0.0,
                    width: Metrics::TAB_NAVIGATOR_SLOT,
                    height: Metrics::HEADER,
                },
            },
        }
    }
}

pub struct TabNavigatorItem<Message> {
    pub label: String,
    pub tooltip: String,
    pub selected: bool,
    pub on_select: Option<Message>,
}

pub struct TabNavigatorSection<Message> {
    pub label: String,
    pub items: Vec<TabNavigatorItem<Message>>,
    pub empty_label: Option<String>,
}

pub struct TabNavigator;

impl TabNavigator {
    pub fn menu<'a, Message: Clone + 'a>(
        sections: Vec<TabNavigatorSection<Message>>,
    ) -> Element<'a, Message> {
        let mut contents = column![].spacing(0);
        for section in sections {
            contents = contents.push(controls::menu_section_label(section.label));
            if section.items.is_empty() {
                if let Some(empty_label) = section.empty_label {
                    contents = contents.push(controls::menu_empty_row(empty_label));
                }
                continue;
            }
            for item in section.items {
                contents = contents.push(match item.on_select {
                    Some(on_select) => controls::menu_row_with_state_and_tooltip(
                        item.label,
                        item.tooltip,
                        on_select,
                        controls::ActionKind::Neutral,
                        item.selected,
                    ),
                    None => controls::menu_empty_row(item.label),
                });
            }
        }
        controls::overlay_menu_items_at_width(contents.into(), Metrics::OVERLAY_MENU_WIDTH)
    }
}

impl TabBarTrailingClusterPlan {
    #[cfg(test)]
    fn bounds(self) -> Rectangle {
        let leading = self.primary_action_slot.unwrap_or(self.navigator_slot);
        Rectangle {
            x: leading.x,
            y: 0.0,
            width: self.navigator_slot.x + self.navigator_slot.width - leading.x,
            height: Metrics::HEADER,
        }
    }
}

impl AdaptiveTabStrip {
    pub fn pane_actions<'a>(
        tabs: Vec<PaneTabPresentation>,
        agent_providers: Vec<AgentProviderDescriptor>,
        scope: PaneWorkspaceScope,
        available_width: f32,
        navigator_open: bool,
        close_pane_enabled: bool,
    ) -> Element<'a, PaneTabStripAction> {
        let mut tab_row = row![]
            .spacing(Metrics::TAB_GAP)
            .height(primitives::StructuralRowRole::PaneTabBar.height())
            .align_y(Alignment::Center);
        for tab in &tabs {
            let tab_id = tab.id;
            if tab.dragging {
                let label =
                    controls::resolved_tab_label(&tab.label, TabLevel::Workspace, tab.dirty);
                tab_row = tab_row.push(
                    container(
                        row![
                            tab.kind.icon().text().size(Metrics::ICON),
                            text(label)
                                .size(Typography::PRIMARY)
                                .color(crate::palette::text_muted()),
                        ]
                        .spacing(Metrics::SPACE_2)
                        .align_y(Alignment::Center),
                    )
                    .width(controls::resolved_tab_width(
                        &tab.label,
                        TabLevel::Workspace,
                        tab.dirty,
                    ))
                    .height(primitives::StructuralRowRole::PaneTabBar.height())
                    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
                    .align_y(Alignment::Center)
                    .clip(true)
                    .style(crate::palette::tab_drag_origin),
                );
                continue;
            }
            tab_row = tab_row.push(crate::native_caret::accessible(
                format!(
                    "Tab {}{}",
                    tab.label,
                    if tab.dirty { " modified" } else { "" }
                ),
                tab.selected,
                crate::accessibility::Action::Tab(scope, tab.id),
                mouse_area(
                    controls::WorkspaceTab::view_with_close_enabled_pointer_owned(
                        tab.label.clone(),
                        tab.tooltip.clone(),
                        tab.selected,
                        tab.focused,
                        tab.dirty,
                        tab.close_enabled,
                        PaneTabStripAction::Close(tab.id),
                    ),
                )
                .on_press(PaneTabStripAction::Press(tab.id))
                .on_move(move |position| PaneTabStripAction::PointerMoved(tab_id, position))
                .interaction(iced::mouse::Interaction::Pointer),
            ));
        }
        let plan = AdaptiveTabBarPlan::for_tabs(available_width, &tabs);

        let viewport: Element<'_, PaneTabStripAction> = scrollable(tab_row)
            .id(pane_tab_scroll_id(scope))
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .height(primitives::StructuralRowRole::PaneTabBar.height())
            .width(plan.viewport_width)
            .on_scroll(|viewport| PaneTabStripAction::ViewportChanged(viewport.absolute_offset().x))
            .into();
        let strip = row![space().width(Metrics::TAB_STRIP_LEADING_INSET), viewport,]
            .spacing(0)
            .height(primitives::StructuralRowRole::PaneTabBar.height())
            .align_y(Alignment::Center);
        let navigator: Element<'_, PaneTabStripAction> = AnchoredPopover::new(
            controls::tab_icon_button(
                Icon::ChevronDown,
                if tabs
                    .iter()
                    .any(|tab| tab.selected && tab.kind == PaneTabKind::Shell)
                {
                    "Pane tabs — split the pane or move this tab to a new project"
                } else {
                    "Pane tabs"
                },
                PaneTabStripAction::ToggleNavigator,
            ),
            Self::pane_menu(tabs.clone(), agent_providers, close_pane_enabled),
            navigator_open,
            PaneTabStripAction::DismissNavigator,
        )
        .gap(Metrics::POPOVER_GAP)
        .safety_inset(Metrics::POPOVER_SAFETY_INSET)
        .into();
        strip
            .push(space().width(Metrics::TAB_GAP))
            .push(crate::native_caret::accessible(
                "New terminal tab",
                false,
                crate::accessibility::Action::AddTab(scope),
                controls::tab_icon_button(Icon::Add, "New terminal tab", PaneTabStripAction::Add),
            ))
            .push(space().width(Metrics::TAB_GAP))
            .push(container_slot(navigator))
            .push(space().width(Metrics::TAB_GAP))
            .width(plan.strip_width)
            .clip(true)
            .into()
    }

    fn pane_menu(
        tabs: Vec<PaneTabPresentation>,
        agent_providers: Vec<AgentProviderDescriptor>,
        close_pane_enabled: bool,
    ) -> Element<'static, PaneTabStripAction> {
        let mut actions = vec![
            TabNavigatorItem {
                label: "New Preview".to_owned(),
                tooltip: "Open a web Preview in this pane".to_owned(),
                selected: false,
                on_select: Some(PaneTabStripAction::NewPreview),
            },
            TabNavigatorItem {
                label: "Split Right".to_owned(),
                tooltip: "Create a shell pane to the right".to_owned(),
                selected: false,
                on_select: Some(PaneTabStripAction::SplitRight),
            },
            TabNavigatorItem {
                label: "Split Down".to_owned(),
                tooltip: "Create a shell pane below".to_owned(),
                selected: false,
                on_select: Some(PaneTabStripAction::SplitDown),
            },
            TabNavigatorItem {
                label: "Close Pane".to_owned(),
                tooltip: "Move or close this pane's contents".to_owned(),
                selected: false,
                on_select: close_pane_enabled.then_some(PaneTabStripAction::ClosePane),
            },
        ];
        if let Some(tab) = tabs
            .iter()
            .find(|tab| tab.selected && tab.kind == PaneTabKind::Shell)
        {
            actions.insert(
                0,
                TabNavigatorItem {
                    label: "Move Tab to New Project".to_owned(),
                    tooltip: "Use this tab’s current folder and keep its shell running".to_owned(),
                    selected: false,
                    on_select: Some(PaneTabStripAction::MoveToNewProject(tab.id)),
                },
            );
        }
        TabNavigator::menu(vec![
            TabNavigatorSection {
                label: "Pane".to_owned(),
                items: actions,
                empty_label: None,
            },
            TabNavigatorSection {
                label: "Shells".to_owned(),
                items: tabs
                    .iter()
                    .filter(|tab| tab.kind == PaneTabKind::Shell)
                    .map(|tab| TabNavigatorItem {
                        label: tab.navigator_label.clone(),
                        tooltip: tab.tooltip.clone(),
                        selected: tab.selected,
                        on_select: Some(PaneTabStripAction::Select(tab.id)),
                    })
                    .collect(),
                empty_label: Some("No shells open".to_owned()),
            },
            TabNavigatorSection {
                label: "Files".to_owned(),
                items: tabs
                    .iter()
                    .filter(|tab| tab.kind == PaneTabKind::File)
                    .map(|tab| TabNavigatorItem {
                        label: tab.label.clone(),
                        tooltip: tab.tooltip.clone(),
                        selected: tab.selected,
                        on_select: Some(PaneTabStripAction::Select(tab.id)),
                    })
                    .collect(),
                empty_label: Some("No files open".to_owned()),
            },
            TabNavigatorSection {
                label: "Previews".to_owned(),
                items: tabs
                    .iter()
                    .filter(|tab| tab.kind == PaneTabKind::Preview)
                    .map(|tab| TabNavigatorItem {
                        label: tab.label.clone(),
                        tooltip: tab.tooltip.clone(),
                        selected: tab.selected,
                        on_select: Some(PaneTabStripAction::Select(tab.id)),
                    })
                    .collect(),
                empty_label: Some("No previews open".to_owned()),
            },
            TabNavigatorSection {
                label: "Agent sessions".to_owned(),
                items: tabs
                    .iter()
                    .filter(|tab| tab.kind == PaneTabKind::Agent)
                    .map(|tab| TabNavigatorItem {
                        label: tab.label.clone(),
                        tooltip: tab.tooltip.clone(),
                        selected: tab.selected,
                        on_select: Some(PaneTabStripAction::Select(tab.id)),
                    })
                    .collect(),
                empty_label: Some("No agent sessions open".to_owned()),
            },
            TabNavigatorSection {
                label: "New Agent session".to_owned(),
                items: agent_providers
                    .into_iter()
                    .filter(|provider| provider.available())
                    .map(|provider| TabNavigatorItem {
                        label: provider.display_name,
                        tooltip: format!(
                            "Open a new Agent session with {}",
                            provider.executable_name
                        ),
                        selected: false,
                        on_select: Some(PaneTabStripAction::NewAgent(provider.id)),
                    })
                    .collect(),
                empty_label: Some("No Agent providers are available".to_owned()),
            },
        ])
    }
}

fn container_slot<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    iced::widget::container(content)
        .width(Metrics::TAB_NAVIGATOR_SLOT)
        .height(Metrics::HEADER)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

pub struct WorkbenchHeader;

impl WorkbenchHeader {
    pub fn tab_bar_width(
        pane_width: f32,
        leading_reservation: f32,
        trailing_reservation: f32,
        show_design_lab: bool,
    ) -> f32 {
        let design_lab_width = if cfg!(debug_assertions) && show_design_lab {
            Metrics::CONTROL + Metrics::SPACE_1
        } else {
            0.0
        };
        (pane_width - leading_reservation - trailing_reservation - design_lab_width)
            .max(0.0)
            .round()
    }

    pub fn view_pane_actions<'a>(
        tabs: Vec<PaneTabPresentation>,
        agent_providers: Vec<AgentProviderDescriptor>,
        scope: PaneWorkspaceScope,
        pane_width: f32,
        leading_reservation: f32,
        trailing_reservation: f32,
        navigator_open: bool,
        close_pane_enabled: bool,
        show_design_lab: bool,
        allow_window_drag: bool,
    ) -> Element<'a, PaneTabStripAction> {
        let tab_bar_width = Self::tab_bar_width(
            pane_width,
            leading_reservation,
            trailing_reservation,
            show_design_lab,
        );
        let tab_bar = AdaptiveTabStrip::pane_actions(
            tabs,
            agent_providers,
            scope,
            tab_bar_width,
            navigator_open,
            close_pane_enabled,
        );
        let mut trailing = row![].spacing(Metrics::SPACE_1).align_y(Alignment::Center);
        #[cfg(debug_assertions)]
        if show_design_lab {
            trailing = trailing.push(controls::tab_icon_button(
                Icon::Components,
                "Design Lab",
                PaneTabStripAction::DesignLabToggled,
            ));
        }
        if trailing_reservation > 0.0 {
            trailing = trailing.push(space().width(trailing_reservation));
        }

        let empty_chrome: Element<'_, PaneTabStripAction> = if allow_window_drag {
            mouse_area(
                space()
                    .width(Length::Fill)
                    .height(primitives::StructuralRowRole::WindowTitlebar.height()),
            )
            .on_press(PaneTabStripAction::WindowDragRequested)
            .into()
        } else {
            space().width(Length::Fill).into()
        };

        primitives::titlebar_slot(
            row![
                space().width(leading_reservation),
                tab_bar,
                empty_chrome,
                trailing,
            ]
            .spacing(0)
            .align_y(Alignment::Center)
            .clip(true),
            Length::Fill,
        )
    }
}

pub fn pane_tab_scroll_id(scope: PaneWorkspaceScope) -> iced::widget::Id {
    format!("terminal-tabs-{}-{}", scope.project_id, scope.pane_id.0).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_tab_scroll_ids_are_scoped_by_project_and_pane() {
        let first = pane_tab_scroll_id(PaneWorkspaceScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(3),
        });
        let other_pane = pane_tab_scroll_id(PaneWorkspaceScope {
            project_id: 7,
            pane_id: crate::workspace::WorkspacePaneId(4),
        });
        let other_project = pane_tab_scroll_id(PaneWorkspaceScope {
            project_id: 8,
            pane_id: crate::workspace::WorkspacePaneId(3),
        });

        assert_ne!(first, other_pane);
        assert_ne!(first, other_project);
    }

    #[test]
    fn fitted_terminal_tabs_place_new_tab_after_the_last_tab() {
        let tabs_width = 312.0;
        let plan = AdaptiveTabBarPlan::resolve(900.0, tabs_width, true);
        let cluster = plan.trailing_cluster;
        let primary = cluster.primary_action_slot.unwrap();

        assert_eq!(plan.presentation, TabBarPresentation::Fits);
        assert_eq!(plan.viewport_width, tabs_width);
        assert_eq!(
            primary.x,
            Metrics::TAB_STRIP_LEADING_INSET + tabs_width + Metrics::TAB_GAP
        );
        assert_eq!(
            cluster.navigator_slot.x,
            primary.x + primary.width + Metrics::TAB_GAP
        );
        assert_eq!(
            plan.strip_width,
            cluster.navigator_slot.x + cluster.navigator_slot.width + Metrics::TAB_GAP
        );
        assert_eq!(
            cluster.bounds().width,
            Metrics::CONTROL + Metrics::TAB_GAP + Metrics::TAB_NAVIGATOR_SLOT
        );
    }

    #[test]
    fn overflowing_terminal_tabs_keep_new_tab_then_navigator_at_the_trailing_edge() {
        let available = 420.0;
        let plan = AdaptiveTabBarPlan::resolve(available, 900.0, true);
        let cluster = plan.trailing_cluster;
        let primary = cluster.primary_action_slot.unwrap();

        assert_eq!(plan.presentation, TabBarPresentation::Overflow);
        assert_eq!(
            primary.x + primary.width + Metrics::TAB_GAP,
            cluster.navigator_slot.x
        );
        assert_eq!(
            cluster.navigator_slot.x + cluster.navigator_slot.width + Metrics::TAB_GAP,
            available
        );
        assert_eq!(plan.strip_width, available);
    }

    #[test]
    fn fitted_content_tabs_keep_a_permanent_navigator_without_a_primary_action() {
        let tabs_width = 240.0;
        let plan = AdaptiveTabBarPlan::resolve(600.0, tabs_width, false);
        let cluster = plan.trailing_cluster;

        assert_eq!(plan.presentation, TabBarPresentation::Fits);
        assert_eq!(cluster.primary_action_slot, None);
        assert_eq!(
            cluster.navigator_slot.x,
            Metrics::TAB_STRIP_LEADING_INSET + tabs_width + Metrics::TAB_GAP
        );
        assert_eq!(
            plan.strip_width,
            cluster.navigator_slot.x + Metrics::TAB_NAVIGATOR_SLOT + Metrics::TAB_GAP
        );
    }

    #[test]
    fn fitted_cluster_stays_put_until_tabs_cross_the_overflow_threshold() {
        let tabs_width = 312.0;
        let wide = AdaptiveTabBarPlan::resolve(900.0, tabs_width, true);
        let narrower = AdaptiveTabBarPlan::resolve(520.0, tabs_width, true);
        let threshold = wide.strip_width;
        let overflowing = AdaptiveTabBarPlan::resolve(threshold - 1.0, tabs_width, true);

        assert_eq!(wide.presentation, TabBarPresentation::Fits);
        assert_eq!(narrower.presentation, TabBarPresentation::Fits);
        assert_eq!(wide.trailing_cluster, narrower.trailing_cluster);
        assert_eq!(overflowing.presentation, TabBarPresentation::Overflow);
        assert_eq!(overflowing.strip_width, threshold - 1.0);
    }

    #[test]
    fn zero_width_viewport_preserves_the_complete_trailing_cluster() {
        let terminal_fixed_width = Metrics::TAB_STRIP_LEADING_INSET
            + Metrics::TAB_GAP
            + Metrics::CONTROL
            + Metrics::TAB_GAP
            + Metrics::TAB_NAVIGATOR_SLOT
            + Metrics::TAB_GAP;
        let plan = AdaptiveTabBarPlan::resolve(terminal_fixed_width, 900.0, true);

        assert_eq!(plan.presentation, TabBarPresentation::Overflow);
        assert_eq!(plan.viewport_width, 0.0);
        assert_eq!(
            plan.trailing_cluster.navigator_slot.x
                + plan.trailing_cluster.navigator_slot.width
                + Metrics::TAB_GAP,
            terminal_fixed_width
        );
    }
}
