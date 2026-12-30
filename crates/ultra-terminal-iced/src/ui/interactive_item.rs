use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget};
use iced::{Background, Border, Element, Event, Length, Rectangle, Size, Vector};

use crate::palette;

use super::metrics::Metrics;
use super::primitives::{InteractiveItemStyle, ItemState, SelectionIndicatorRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ItemVisualState {
    engaged: bool,
    hover_within: bool,
    focus_within: bool,
}

fn resolve_visual_state(state: ItemState, pointer_within: bool) -> ItemVisualState {
    ItemVisualState {
        engaged: state.selected || state.expanded,
        hover_within: !state.pointer_feedback_blocked
            && (state.interaction.hovered || pointer_within),
        focus_within: state.interaction.focused,
    }
}

pub struct InteractiveItemSurface<'a, Message> {
    content: Element<'a, Message>,
    state: ItemState,
    contract: InteractiveItemStyle,
}

impl<'a, Message> InteractiveItemSurface<'a, Message> {
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        state: ItemState,
        contract: InteractiveItemStyle,
    ) -> Self {
        Self {
            content: content.into(),
            state,
            contract,
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for InteractiveItemSurface<'_, Message> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let visual = resolve_visual_state(self.state, cursor.is_over(bounds));
        let roles = palette::workbench();
        let chrome = palette::chrome();
        let is_tab = self.contract == InteractiveItemStyle::WORKSPACE_TAB
            || self.contract == InteractiveItemStyle::CONTENT_TAB;
        let background = if is_tab {
            if visual.engaged {
                Some(if visual.focus_within {
                    roles.surface_selected
                } else {
                    chrome.tab_active_background
                })
            } else if visual.hover_within || visual.focus_within {
                Some(chrome.tab_hover_background)
            } else {
                Some(chrome.tab_inactive_background)
            }
        } else if visual.engaged && visual.focus_within {
            Some(palette::controls().button_selected_hover_background)
        } else if visual.engaged {
            Some(roles.surface_selected)
        } else if visual.hover_within || visual.focus_within {
            Some(roles.surface_hover)
        } else {
            self.contract.idle_tone.map(palette::surface_tone)
        };

        if let Some(background) = background {
            // Keep the full hit target; only the painted surface is inset.
            let inset = self.contract.selection_inset.value();
            let (dx, dy) = if is_tab {
                (
                    Metrics::SPACE_1,
                    (bounds.height - Metrics::CONTROL).max(0.0) / 2.0,
                )
            } else {
                (inset, inset * 0.25)
            };
            let bounds = Rectangle {
                x: bounds.x + dx,
                y: bounds.y + dy,
                width: (bounds.width - 2.0 * dx).max(0.0),
                height: (bounds.height - 2.0 * dy).max(0.0),
            };
            renderer::Renderer::fill_quad(
                renderer,
                renderer::Quad {
                    bounds,
                    border: Border {
                        radius: self.contract.corners.resolved(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(palette::color(background)),
            );
        }

        if self.state.selected && self.contract.indicator == SelectionIndicatorRole::LeadingAccent {
            renderer::Renderer::fill_quad(
                renderer,
                renderer::Quad {
                    bounds: Rectangle {
                        width: Metrics::SELECTION_INDICATOR,
                        ..bounds
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(palette::color(
                    if self.contract == InteractiveItemStyle::AGENT_SESSION_ROW {
                        palette::agents().thinking_label
                    } else {
                        roles.accent_primary
                    },
                )),
            );
        }

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message> From<InteractiveItemSurface<'a, Message>> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(surface: InteractiveItemSurface<'a, Message>) -> Self {
        Element::new(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::primitives::{InteractionState, InteractiveItemStyle};

    fn state(selected: bool, expanded: bool, blocked: bool) -> ItemState {
        ItemState {
            interaction: InteractionState::default(),
            selected,
            expanded,
            pointer_feedback_blocked: blocked,
        }
    }

    #[test]
    fn pointer_anywhere_inside_the_composite_counts_as_hover_within() {
        let visual = resolve_visual_state(state(false, false, false), true);
        assert!(visual.hover_within);
        assert!(!visual.engaged);
    }

    #[test]
    fn selected_and_expanded_states_are_not_replaced_by_child_hover() {
        assert!(resolve_visual_state(state(true, false, false), true).engaged);
        assert!(resolve_visual_state(state(false, true, false), true).engaged);
    }

    #[test]
    fn an_open_overlay_blocks_hover_without_clearing_the_owning_row() {
        let obscured = resolve_visual_state(state(false, false, true), true);
        assert!(!obscured.hover_within);
        assert!(!obscured.engaged);

        let owner = resolve_visual_state(state(false, true, true), true);
        assert!(!owner.hover_within);
        assert!(owner.engaged);
    }

    #[test]
    fn focus_within_engages_the_parent_without_claiming_selection() {
        let mut focused = state(false, false, false);
        focused.interaction.focused = true;
        let visual = resolve_visual_state(focused, false);
        assert!(visual.focus_within);
        assert!(!visual.engaged);
    }

    #[test]
    fn embedded_action_feedback_is_distinct_from_both_parent_states() {
        let theme = iced::Theme::CatppuccinFrappe;
        let hover =
            palette::embedded_action_button(&theme, iced::widget::button::Status::Hovered, false)
                .background;
        let open =
            palette::embedded_action_button(&theme, iced::widget::button::Status::Active, true)
                .background;
        let selected_parent = Some(Background::Color(palette::color(
            palette::workbench().surface_selected,
        )));
        let hovered_parent = Some(Background::Color(palette::color(
            palette::workbench().surface_hover,
        )));

        assert!(hover.is_some());
        assert!(open.is_some());
        assert_ne!(hover, selected_parent);
        assert_ne!(hover, hovered_parent);
        assert_ne!(open, selected_parent);
    }

    #[test]
    fn project_selection_matches_the_rounded_overlay_radius() {
        assert_eq!(
            InteractiveItemStyle::PROJECT_ROW.corners.radius.value(),
            Metrics::RADIUS_OVERLAY
        );
    }
}
