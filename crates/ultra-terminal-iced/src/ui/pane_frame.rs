use iced::widget::{column, container, stack};
use iced::{Element, Length};

use super::primitives;
use super::workspace_grid::PaneHeaderPlacement;

pub struct PaneFrameContent<'a, Message> {
    pub header: Element<'a, Message>,
    pub body: Element<'a, Message>,
    pub status: Option<Element<'a, Message>>,
    pub local_overlay: Option<Element<'a, Message>>,
}

pub struct PaneFrame;

impl PaneFrame {
    pub fn view<'a, Message: 'a>(
        content: PaneFrameContent<'a, Message>,
        header_placement: PaneHeaderPlacement,
        body_padding: iced::Padding,
    ) -> Element<'a, Message> {
        let PaneFrameContent {
            header,
            body,
            status,
            local_overlay,
        } = content;
        let mut slots = column![]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill);
        if header_placement == PaneHeaderPlacement::Interior {
            slots = slots.push(header);
        }
        slots = slots.push(
            container(body)
                .padding(body_padding)
                .style(crate::palette::workspace_gap)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true),
        );
        if let Some(status) = status {
            slots = slots.push(status);
        }
        let base: Element<'a, Message> = primitives::bounded_region(slots);
        let frame: Element<'a, Message> = if let Some(local_overlay) = local_overlay {
            stack![
                base,
                container(local_overlay)
                    .width(Length::Fill)
                    .height(Length::Fill)
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            base
        };
        frame
    }
}
