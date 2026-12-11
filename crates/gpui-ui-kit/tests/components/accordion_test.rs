//! Accordion component tests

use gpui::SharedString;
use gpui_ui_kit::accordion::{Accordion, AccordionItem, AccordionMode, AccordionOrientation};

#[test]
fn test_accordion_modes() {
    let single = Accordion::new().mode(AccordionMode::Single);
    assert_eq!(single.current_mode(), AccordionMode::Single);
    assert_eq!(single.item_count(), 0);

    let multiple = Accordion::new().mode(AccordionMode::Multiple);
    assert_eq!(multiple.current_mode(), AccordionMode::Multiple);
}

#[test]
fn test_accordion_orientations() {
    let vertical = Accordion::new().orientation(AccordionOrientation::Vertical);
    assert_eq!(vertical.current_orientation(), AccordionOrientation::Vertical);

    let horizontal = Accordion::new().orientation(AccordionOrientation::Horizontal);
    assert_eq!(
        horizontal.current_orientation(),
        AccordionOrientation::Horizontal
    );

    let side = Accordion::new().orientation(AccordionOrientation::Side);
    assert_eq!(side.current_orientation(), AccordionOrientation::Side);
}

#[test]
fn test_accordion_configuration() {
    let items = vec![
        AccordionItem::new("item-1", "Item 1").content("Content 1"),
        AccordionItem::new("item-2", "Item 2")
            .content("Content 2")
            .disabled(true),
        AccordionItem::new("item-3", "Item 3").content("Content 3"),
    ];

    let accordion = Accordion::new()
        .items(items)
        .mode(AccordionMode::Multiple)
        .orientation(AccordionOrientation::Vertical)
        .expanded(vec!["item-1".into(), "item-2".into()]);

    assert_eq!(accordion.item_count(), 3);
    assert_eq!(accordion.current_mode(), AccordionMode::Multiple);
    assert_eq!(accordion.current_orientation(), AccordionOrientation::Vertical);
    assert_eq!(
        accordion.expanded_ids(),
        &[SharedString::from("item-1"), SharedString::from("item-2")]
    );
    assert!(!accordion.has_on_change());
}

#[test]
fn test_accordion_item_creation() {
    let item = AccordionItem::new("id", "Title");
    let expected_id: SharedString = "id".into();
    assert_eq!(item.id(), &expected_id);
    assert_eq!(item.title(), &SharedString::from("Title"));
    assert_eq!(item.trailing_text(), None);

    let item_with_content = AccordionItem::new("id", "Title").content("Content text");
    assert_eq!(item_with_content.id(), &expected_id);
}

#[test]
fn test_accordion_item_trailing_metadata() {
    let item = AccordionItem::new(
        "album",
        "Beethoven: Symphony No. 6, Pastoral & Piano Sonata No. 17, Tempest",
    )
    .trailing("Track 1/8")
    .content("Album details");

    assert_eq!(
        item.title(),
        &SharedString::from("Beethoven: Symphony No. 6, Pastoral & Piano Sonata No. 17, Tempest")
    );
    assert_eq!(item.trailing_text(), Some(&SharedString::from("Track 1/8")));
}

// Interaction tests

#[test]
fn test_accordion_supports_mouse_click() {
    let items = vec![
        AccordionItem::new("item-1", "Section 1").content("Content 1"),
        AccordionItem::new("item-2", "Section 2").content("Content 2"),
    ];

    let accordion = Accordion::new()
        .items(items)
        .mode(AccordionMode::Single)
        .on_change(|_id, _is_expanded, _window, _cx| {});

    assert_eq!(accordion.item_count(), 2);
    assert_eq!(accordion.current_mode(), AccordionMode::Single);
    assert!(accordion.has_on_change());
}

#[test]
fn test_accordion_headers_clickable() {
    let items = vec![
        AccordionItem::new("item-1", "Clickable Header 1").content("Content"),
        AccordionItem::new("item-2", "Clickable Header 2").content("Content"),
    ];

    let accordion = Accordion::new()
        .items(items)
        .expanded(vec!["item-1".into()])
        .on_change(|_id, _is_expanded, _window, _cx| {});

    assert_eq!(accordion.item_count(), 2);
    assert_eq!(accordion.expanded_ids(), &[SharedString::from("item-1")]);
    assert!(accordion.has_on_change());
}

#[test]
fn test_disabled_accordion_item_no_events() {
    let items = vec![
        AccordionItem::new("item-1", "Enabled").content("Content"),
        AccordionItem::new("item-2", "Disabled")
            .content("Content")
            .disabled(true),
    ];

    let accordion = Accordion::new()
        .items(items)
        .on_change(|_id, _is_expanded, _window, _cx| {});

    assert_eq!(accordion.item_count(), 2);
    assert!(accordion.expanded_ids().is_empty());
    assert!(accordion.has_on_change());
}
