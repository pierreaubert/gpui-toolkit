// Rust guideline compliant 2026-02-21
use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub(crate) struct BrowserFonts;

impl AssetSource for BrowserFonts {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        #[cfg(feature = "bundled-fonts")]
        {
            Ok(match path {
                "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => {
                    Some(Cow::Borrowed(crate::misc::IBM_PLEX_SANS_REGULAR))
                }
                "fonts/lilex/Lilex-Regular.ttf" => Some(Cow::Borrowed(crate::misc::LILEX_REGULAR)),
                _ => None,
            })
        }
        #[cfg(all(not(feature = "bundled-fonts"), feature = "minimal-font"))]
        {
            Ok((path == "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf")
                .then_some(Cow::Borrowed(crate::misc::IBM_PLEX_SANS_REGULAR)))
        }
        #[cfg(not(any(feature = "bundled-fonts", feature = "minimal-font")))]
        {
            let _ = path;
            Ok(None)
        }
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
