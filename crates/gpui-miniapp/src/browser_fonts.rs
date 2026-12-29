// Rust guideline compliant 2026-02-21
use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub(crate) struct BrowserFonts;

#[cfg(feature = "bundled-fonts")]
const EMBEDDED_FONTS: &[(&str, &[u8])] = &[
    (
        "fonts/dejavu/DejaVuSans.ttf",
        include_bytes!("../../assets/fonts/dejavu/DejaVuSans.ttf"),
    ),
    (
        "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
        crate::misc::IBM_PLEX_SANS_REGULAR,
    ),
    (
        "fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf",
        include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    ),
    (
        "fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf",
        include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    ),
    (
        "fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf",
        include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf"),
    ),
    ("fonts/lilex/Lilex-Regular.ttf", crate::misc::LILEX_REGULAR),
    (
        "fonts/lilex/Lilex-Bold.ttf",
        include_bytes!("../../assets/fonts/lilex/Lilex-Bold.ttf"),
    ),
    (
        "fonts/lilex/Lilex-Italic.ttf",
        include_bytes!("../../assets/fonts/lilex/Lilex-Italic.ttf"),
    ),
    (
        "fonts/lilex/Lilex-BoldItalic.ttf",
        include_bytes!("../../assets/fonts/lilex/Lilex-BoldItalic.ttf"),
    ),
];

#[cfg(all(not(feature = "bundled-fonts"), feature = "minimal-font"))]
const EMBEDDED_FONTS: &[(&str, &[u8])] = &[(
    "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
    crate::misc::IBM_PLEX_SANS_REGULAR,
)];

#[cfg(not(any(feature = "bundled-fonts", feature = "minimal-font")))]
const EMBEDDED_FONTS: &[(&str, &[u8])] = &[];

impl AssetSource for BrowserFonts {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(EMBEDDED_FONTS
            .iter()
            .find_map(|(font_path, bytes)| (*font_path == path).then_some(Cow::Borrowed(*bytes))))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let prefix = path.trim_end_matches('/');
        Ok(EMBEDDED_FONTS
            .iter()
            .filter_map(|(font_path, _)| {
                let matches = prefix.is_empty()
                    || font_path
                        .strip_prefix(prefix)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
                matches.then(|| SharedString::from(*font_path))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_NINE_FONT_PATHS: [&str; 9] = [
        "fonts/dejavu/DejaVuSans.ttf",
        "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
        "fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf",
        "fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf",
        "fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf",
        "fonts/lilex/Lilex-Regular.ttf",
        "fonts/lilex/Lilex-Bold.ttf",
        "fonts/lilex/Lilex-Italic.ttf",
        "fonts/lilex/Lilex-BoldItalic.ttf",
    ];

    #[test]
    fn browser_fonts_load_and_list_respect_font_features() {
        let assets = BrowserFonts;
        let listed = assets.list("fonts").expect("list should succeed");
        let listed_root = assets.list("").expect("root list should succeed");
        assert_eq!(listed, listed_root);

        #[cfg(feature = "bundled-fonts")]
        {
            assert_eq!(listed.len(), 9);
            for path in ALL_NINE_FONT_PATHS {
                assert!(
                    listed.iter().any(|entry| entry.as_ref() == path),
                    "missing {path} from BrowserFonts::list"
                );
                let bytes = assets
                    .load(path)
                    .expect("load should succeed")
                    .unwrap_or_else(|| panic!("expected bundled bytes for {path}"));
                assert!(!bytes.is_empty());
            }
            assert_eq!(
                assets
                    .list("fonts/lilex/")
                    .expect("subdir list should succeed")
                    .len(),
                4
            );
            assert_eq!(
                assets
                    .list("fonts/ibm-plex-sans")
                    .expect("subdir list should succeed")
                    .len(),
                4
            );
            assert_eq!(
                assets
                    .list("fonts/dejavu")
                    .expect("subdir list should succeed")
                    .len(),
                1
            );
        };

        #[cfg(all(not(feature = "bundled-fonts"), feature = "minimal-font"))]
        {
            assert_eq!(
                listed.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
                vec!["fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"]
            );
            for path in ALL_NINE_FONT_PATHS {
                let loaded = assets.load(path).expect("load should succeed");
                assert_eq!(
                    loaded.is_some(),
                    path == "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                );
            }
        }

        #[cfg(not(any(feature = "bundled-fonts", feature = "minimal-font")))]
        {
            assert!(listed.is_empty());
            for path in ALL_NINE_FONT_PATHS {
                assert!(assets.load(path).expect("load should succeed").is_none());
            }
        }

        assert!(assets.list("fonts/ibm").expect("list").is_empty());
        assert!(assets.list("other").expect("list").is_empty());
        assert!(assets.load("fonts/missing.ttf").expect("load").is_none());
    }
}
