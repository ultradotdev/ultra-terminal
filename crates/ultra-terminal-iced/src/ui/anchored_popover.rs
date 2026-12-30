use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, window};

fn resolve_popover_position(
    anchor: Rectangle,
    popover: Size,
    bounds: Size,
    gap: f32,
    safety_inset: f32,
) -> Point {
    let desired_x = anchor.x + anchor.width - popover.width;
    let below_y = anchor.y + anchor.height + gap;
    let above_y = anchor.y - gap - popover.height;
    let bottom_limit = (bounds.height - safety_inset - popover.height).max(safety_inset);
    let fits_below = below_y + popover.height <= bounds.height - safety_inset;
    let y = if fits_below { below_y } else { above_y }.clamp(safety_inset, bottom_limit);
    let right_limit = (bounds.width - safety_inset - popover.width).max(safety_inset);
    let x = desired_x.clamp(safety_inset, right_limit);

    Point::new(x, y)
}

pub struct AnchoredPopover<'a, Message> {
    anchor: Element<'a, Message>,
    popover: Element<'a, Message>,
    open: bool,
    dismiss: Message,
    gap: f32,
    safety_inset: f32,
}

impl<'a, Message> AnchoredPopover<'a, Message> {
    pub fn new(
        anchor: impl Into<Element<'a, Message>>,
        popover: impl Into<Element<'a, Message>>,
        open: bool,
        dismiss: Message,
    ) -> Self {
        Self {
            anchor: anchor.into(),
            popover: popover.into(),
            open,
            dismiss,
            gap: 0.0,
            safety_inset: 0.0,
        }
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn safety_inset(mut self, safety_inset: f32) -> Self {
        self.safety_inset = safety_inset;
        self
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for AnchoredPopover<'_, Message>
where
    Message: Clone,
{
    fn children(&self) -> Vec<widget::Tree> {
        vec![
            widget::Tree::new(&self.anchor),
            widget::Tree::new(&self.popover),
        ]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&[self.anchor.as_widget(), self.popover.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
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
        self.anchor.as_widget_mut().update(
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
        self.anchor.as_widget().mouse_interaction(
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
        self.anchor.as_widget().draw(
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
        self.anchor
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
        let mut children = tree.children.iter_mut();
        let anchor_tree = children.next().expect("anchor tree");
        let popover_tree = children.next().expect("popover tree");
        let anchor_overlay = self.anchor.as_widget_mut().overlay(
            anchor_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let popover_overlay = self.open.then(|| {
            let mut anchor_bounds = layout.bounds();
            anchor_bounds.x += translation.x;
            anchor_bounds.y += translation.y;
            overlay::Element::new(Box::new(PopoverOverlay {
                anchor_bounds,
                popover: &mut self.popover,
                tree: popover_tree,
                dismiss: self.dismiss.clone(),
                gap: self.gap,
                safety_inset: self.safety_inset,
            }))
        });

        if anchor_overlay.is_some() || popover_overlay.is_some() {
            Some(
                overlay::Group::with_children(
                    anchor_overlay.into_iter().chain(popover_overlay).collect(),
                )
                .overlay(),
            )
        } else {
            None
        }
    }
}

impl<'a, Message> From<AnchoredPopover<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(popover: AnchoredPopover<'a, Message>) -> Self {
        Element::new(popover)
    }
}

struct PopoverOverlay<'a, 'b, Message> {
    anchor_bounds: Rectangle,
    popover: &'b mut Element<'a, Message>,
    tree: &'b mut widget::Tree,
    dismiss: Message,
    gap: f32,
    safety_inset: f32,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for PopoverOverlay<'_, '_, Message>
where
    Message: Clone,
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let available = Size::new(
            (bounds.width - self.safety_inset * 2.0).max(0.0),
            (bounds.height - self.safety_inset * 2.0).max(0.0),
        );
        let popover = self.popover.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, available),
        );
        let popover_size = popover.size();
        let position = resolve_popover_position(
            self.anchor_bounds,
            popover_size,
            bounds,
            self.gap,
            self.safety_inset,
        );

        layout::Node::with_children(bounds, vec![popover.move_to(position)])
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let popover_layout = layout.children().next().expect("popover layout");
        let outside_press = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)))
            && !cursor.is_over(popover_layout.bounds());
        let focus_left = matches!(event, Event::Window(window::Event::Unfocused));

        if outside_press || focus_left {
            shell.publish(self.dismiss.clone());
            shell.capture_event();
            return;
        }

        self.popover.as_widget_mut().update(
            self.tree,
            event,
            popover_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &popover_layout.bounds(),
        );

        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)))
            && cursor.is_over(popover_layout.bounds())
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let popover_layout = layout.children().next().expect("popover layout");
        if cursor.is_over(popover_layout.bounds()) {
            self.popover.as_widget().mouse_interaction(
                self.tree,
                popover_layout,
                cursor,
                &popover_layout.bounds(),
                renderer,
            )
        } else {
            mouse::Interaction::Idle
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let popover_layout = layout.children().next().expect("popover layout");
        self.popover.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            popover_layout,
            cursor,
            &popover_layout.bounds(),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let popover_layout = layout.children().next().expect("popover layout");
        self.popover
            .as_widget_mut()
            .operate(self.tree, popover_layout, renderer, operation);
    }

    fn index(&self) -> f32 {
        20.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn below_trailing_position_is_clamped_to_the_window_safety_inset() {
        let window = Size::new(300.0, 220.0);
        let anchor = Rectangle {
            x: 260.0,
            y: 40.0,
            width: 32.0,
            height: 32.0,
        };
        let popover = Size::new(248.0, 120.0);
        let position = resolve_popover_position(anchor, popover, window, 4.0, 8.0);
        assert_eq!(position, Point::new(44.0, 76.0));
    }

    #[test]
    fn popover_flips_above_when_below_does_not_fit() {
        let window = Size::new(500.0, 220.0);
        let anchor = Rectangle {
            x: 300.0,
            y: 180.0,
            width: 32.0,
            height: 32.0,
        };
        let popover = Size::new(248.0, 120.0);
        let position = resolve_popover_position(anchor, popover, window, 4.0, 8.0);
        assert_eq!(position.y, 56.0);
    }
}
