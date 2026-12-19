use super::prelude::*;
use gpui::App;

impl Showcase {
    fn record_button_click(&mut self, label: SharedString, cx: &mut Context<Self>) {
        let count = match &self.last_button_clicked {
            Some((prev, n)) if *prev == label => n + 1,
            _ => 1,
        };
        self.last_button_clicked = Some((label, count));
        self.notify_content(cx);
    }

    pub(crate) fn render_buttons_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = self.weak_entity_handle();
        let variants_label = cx.t(TranslationKey::LabelVariants);
        let sizes_label = cx.t(TranslationKey::LabelSizes);
        let states_label = cx.t(TranslationKey::LabelStates);
        let section_title = cx.t(TranslationKey::SectionButtons);

        let primary = cx.t(TranslationKey::ButtonPrimary);
        let secondary = cx.t(TranslationKey::ButtonSecondary);
        let destructive = cx.t(TranslationKey::ButtonDestructive);
        let ghost = cx.t(TranslationKey::ButtonGhost);
        let outline = cx.t(TranslationKey::ButtonOutline);

        let disabled = cx.t(TranslationKey::LabelDisabled);
        let selected = cx.t(TranslationKey::LabelSelected);

        let on_tap = |label: &'static str| {
            let entity = entity.clone();
            move |_window: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.record_button_click(SharedString::from(label), cx);
                });
            }
        };

        let selected_entity = entity.clone();
        let button_selected_demo = self.button_selected_demo;

        let mut root = VStack::new()
            .spacing(StackSpacing::Lg)
            .scrollable_on_mobile(false)
            .child(self.section_header(section_title))
            // Button Variants
            .child(
                VStack::new()
                    .spacing(StackSpacing::Sm)
                    .scrollable_on_mobile(false)
                    .child(Text::new(variants_label).weight(TextWeight::Medium))
                    .child(
                        HStack::new()
                            .spacing(StackSpacing::Md)
                            .wrap(true)
                            .scrollable_on_mobile(false)
                            .child(
                                Button::new("btn-primary", primary)
                                    .variant(ButtonVariant::Primary)
                                    .on_click(on_tap("Primary")),
                            )
                            .child(
                                Button::new("btn-secondary", secondary)
                                    .variant(ButtonVariant::Secondary)
                                    .on_click(on_tap("Secondary")),
                            )
                            .child(
                                Button::new("btn-destructive", destructive)
                                    .variant(ButtonVariant::Destructive)
                                    .on_click(on_tap("Destructive")),
                            )
                            .child(
                                Button::new("btn-ghost", ghost)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(on_tap("Ghost")),
                            )
                            .child(
                                Button::new("btn-outline", outline)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(on_tap("Outline")),
                            ),
                    ),
            )
            // Button Sizes
            .child(
                VStack::new()
                    .spacing(StackSpacing::Sm)
                    .scrollable_on_mobile(false)
                    .child(Text::new(sizes_label).weight(TextWeight::Medium))
                    .child(
                        HStack::new()
                            .spacing(StackSpacing::Md)
                            .align(StackAlign::End)
                            .wrap(true)
                            .scrollable_on_mobile(false)
                            .child(
                                Button::new("btn-xs", "Extra Small")
                                    .size(ButtonSize::Xs)
                                    .on_click(on_tap("Extra Small")),
                            )
                            .child(
                                Button::new("btn-sm", "Small")
                                    .size(ButtonSize::Sm)
                                    .on_click(on_tap("Small")),
                            )
                            .child(
                                Button::new("btn-md", "Medium")
                                    .size(ButtonSize::Md)
                                    .on_click(on_tap("Medium")),
                            )
                            .child(
                                Button::new("btn-lg", "Large")
                                    .size(ButtonSize::Lg)
                                    .on_click(on_tap("Large")),
                            ),
                    ),
            )
            // Button States
            .child(
                VStack::new()
                    .spacing(StackSpacing::Sm)
                    .scrollable_on_mobile(false)
                    .child(Text::new(states_label).weight(TextWeight::Medium))
                    .child(
                        HStack::new()
                            .spacing(StackSpacing::Md)
                            .wrap(true)
                            .scrollable_on_mobile(false)
                            .child(Button::new("btn-disabled", disabled).disabled(true))
                            .child(
                                Button::new("btn-selected", selected)
                                    .selected(button_selected_demo)
                                    .on_click(move |_window, cx| {
                                        selected_entity.update(cx, |this, cx| {
                                            this.button_selected_demo = !this.button_selected_demo;
                                            this.record_button_click(
                                                SharedString::from("Selected"),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-icon", "With Icon")
                                    .icon_left("*")
                                    .on_click(on_tap("With Icon")),
                            ),
                    ),
            );

        if let Some((label, count)) = &self.last_button_clicked {
            root = root.child(
                Text::new(format!("Clicked: {label} ({count})"))
                    .size(TextSize::Sm)
                    .muted(true),
            );
        }

        root
    }
}
