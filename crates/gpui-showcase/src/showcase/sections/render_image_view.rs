use super::prelude::*;
use std::sync::{Arc, OnceLock};

fn demo_image() -> Arc<gpui::Image> {
    static IMAGE: OnceLock<Arc<gpui::Image>> = OnceLock::new();
    Arc::clone(IMAGE.get_or_init(|| {
        Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            include_bytes!("../../../../gpui-ui-kit/docs/images/3.png").to_vec(),
        ))
    }))
}

impl Showcase {
    pub(crate) fn render_image_view_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section_title = cx.t(TranslationKey::SectionImageView);
        let _theme = cx.theme();
        let image = demo_image();

        VStack::new()
            .spacing(StackSpacing::Lg)
            .child(self.section_header(section_title))
            // Different sizes
            .child(Text::new("Various sizes:").weight(TextWeight::Semibold))
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(
                        ImageView::new("img-sm")
                            .size(px(64.0))
                            .rounded(px(8.0))
                            .placeholder_icon("S"),
                    )
                    .child(
                        ImageView::new("img-md")
                            .size(px(128.0))
                            .rounded(px(12.0))
                            .placeholder_icon("M"),
                    )
                    .child(
                        ImageView::new("img-lg")
                            .size(px(200.0))
                            .rounded(px(16.0))
                            .placeholder_icon("L"),
                    )
                    .build(),
            )
            // With border
            .child(Text::new("With border:").weight(TextWeight::Semibold))
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(
                        ImageView::new("img-border")
                            .size(px(128.0))
                            .rounded(px(8.0))
                            .show_border(true)
                            .placeholder_icon("B"),
                    )
                    .child(
                        ImageView::new("img-circle")
                            .size(px(128.0))
                            .rounded(px(64.0))
                            .show_border(true)
                            .placeholder_icon("C"),
                    )
                    .build(),
            )
            // Fit modes
            .child(Text::new("Fit modes (Cover, Contain, Fill):").weight(TextWeight::Semibold))
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(
                        Field::new("img-cover-field").label("Cover").child(
                            ImageView::new("img-cover")
                                .source(image.clone())
                                .alt("Toolkit screenshot")
                                .width(px(120.0))
                                .height(px(80.0))
                                .fit(ImageFit::Cover)
                                .show_border(true),
                        ),
                    )
                    .child(
                        Field::new("img-contain-field").label("Contain").child(
                            ImageView::new("img-contain")
                                .source(image.clone())
                                .alt("Toolkit screenshot")
                                .width(px(120.0))
                                .height(px(80.0))
                                .fit(ImageFit::Contain)
                                .show_border(true),
                        ),
                    )
                    .child(
                        Field::new("img-fill-field").label("Fill").child(
                            ImageView::new("img-fill")
                                .source(image)
                                .alt("Toolkit screenshot")
                                .width(px(120.0))
                                .height(px(80.0))
                                .fit(ImageFit::Fill)
                                .show_border(true),
                        ),
                    )
                    .build(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_image_reuses_cached_arc_and_image_id() {
        let first = demo_image();
        let second = demo_image();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.id(), second.id());
    }
}
