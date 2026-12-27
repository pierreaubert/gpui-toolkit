use super::editor_theme::EditorTheme;
use super::misc::{Color, contrast_ratio, readable_text_color};

/// Minimum contrast ratio for WCAG AA normal text.
pub const WCAG_AA_MIN_RATIO: f32 = 4.5;

/// One failing foreground/background pairing with a suggested fix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContrastIssue {
    /// Pair identifier, e.g. `"text_primary/background"`.
    pub pair: &'static str,
    /// Measured contrast ratio.
    pub ratio: f32,
    /// Nearest foreground color that passes WCAG AA against the background.
    pub suggested: Color,
}

/// Search lightness around `foreground` for the nearest color reaching
/// `WCAG_AA_MIN_RATIO` against `background`.
///
/// Uses binary search over both `[l, 1.0]` and `[0.0, l]` (explicitly checking
/// endpoints `0.0` and `1.0`) and keeps the smallest lightness delta that
/// passes, preserving the input alpha channel. Returns `None` when no lightness
/// adjustment reaches the target (e.g. a translucent foreground with very low
/// alpha).
pub fn nearest_passing_color(foreground: Color, background: Color) -> Option<Color> {
    nearest_passing_color_all(foreground, &[background])
}

fn passes_all(candidate: Color, backgrounds: &[Color]) -> bool {
    backgrounds
        .iter()
        .all(|&bg| contrast_ratio(candidate, bg) >= WCAG_AA_MIN_RATIO)
}

fn candidate_at_lightness(h: f32, s: f32, l: f32, alpha: u8) -> Color {
    let mut c = Color::from_hsl(h, s, l.clamp(0.0, 1.0));
    c.a = alpha;
    c
}

/// Find the color with the same `(h, s, alpha)` as `foreground` and minimum
/// `|L - l_orig|` in `[0.0, 1.0]` that achieves `WCAG_AA_MIN_RATIO` against
/// every background in `backgrounds` simultaneously.
fn nearest_passing_color_all(foreground: Color, backgrounds: &[Color]) -> Option<Color> {
    if backgrounds.is_empty() || passes_all(foreground, backgrounds) {
        return Some(foreground);
    }

    let (h, s, l) = foreground.to_hsl();
    let alpha = foreground.a;
    let mut best: Option<(f32, Color)> = None;

    // Search lighter branch `[l, 1.0]`, explicitly testing endpoint `L = 1.0`.
    let white_end = candidate_at_lightness(h, s, 1.0, alpha);
    if passes_all(white_end, backgrounds) {
        let mut lo = l;
        let mut hi = 1.0_f32;
        let mut passing = white_end;
        for _ in 0..24 {
            let mid = f32::midpoint(lo, hi);
            let cand = candidate_at_lightness(h, s, mid, alpha);
            if passes_all(cand, backgrounds) {
                hi = mid;
                passing = cand;
            } else {
                lo = mid;
            }
        }
        best = Some(((hi - l).abs(), passing));
    }

    // Search darker branch `[0.0, l]`, explicitly testing endpoint `L = 0.0`.
    let black_end = candidate_at_lightness(h, s, 0.0, alpha);
    if passes_all(black_end, backgrounds) {
        let mut lo = 0.0_f32;
        let mut hi = l;
        let mut passing = black_end;
        for _ in 0..24 {
            let mid = f32::midpoint(lo, hi);
            let cand = candidate_at_lightness(h, s, mid, alpha);
            if passes_all(cand, backgrounds) {
                lo = mid;
                passing = cand;
            } else {
                hi = mid;
            }
        }
        let delta = (l - lo).abs();
        if best.is_none_or(|(best_delta, _)| delta < best_delta) {
            best = Some((delta, passing));
        }
    }

    best.map(|(_, color)| color)
}

impl EditorTheme {
    /// All failing WCAG AA pairings checked by [`EditorTheme::validate_accessibility`],
    /// each with the nearest passing foreground suggestion.
    ///
    /// Returns an empty vec when the theme passes validation. If preserving a
    /// translucent foreground's alpha cannot reach WCAG AA, the suggestion
    /// falls back to the nearest opaque passing foreground (or black/white).
    pub fn accessibility_issues(&self) -> Vec<ContrastIssue> {
        let pairs: [(&'static str, Color, Color); 3] = [
            (
                "text_primary/background",
                self.text_primary,
                self.background,
            ),
            ("text_primary/surface", self.text_primary, self.surface),
            ("text_on_accent/accent", self.text_on_accent, self.accent),
        ];
        pairs
            .into_iter()
            .filter_map(|(pair, foreground, background)| {
                let ratio = contrast_ratio(foreground, background);
                if ratio >= WCAG_AA_MIN_RATIO {
                    return None;
                }
                let suggested = nearest_passing_color(foreground, background)
                    .or_else(|| {
                        let opaque = Color::new(foreground.r, foreground.g, foreground.b, 255);
                        nearest_passing_color(opaque, background)
                    })
                    .unwrap_or_else(|| readable_text_color(background));
                Some(ContrastIssue {
                    pair,
                    ratio,
                    suggested,
                })
            })
            .collect()
    }

    /// Suggested foreground fix for one `pair` id from [`Self::accessibility_issues`].
    /// Returns `None` for passing or unknown pairs.
    pub fn suggested_contrast_fix(&self, pair: &str) -> Option<Color> {
        self.accessibility_issues()
            .into_iter()
            .find(|issue| issue.pair == pair)
            .map(|issue| issue.suggested)
    }

    /// Return a copy with each failing foreground replaced by its nearest
    /// passing color. `text_primary` is solved jointly against both
    /// `background` and `surface` so fixing one never clobbers the other.
    pub fn auto_fix_contrast(mut self) -> Self {
        if (contrast_ratio(self.text_primary, self.background) < WCAG_AA_MIN_RATIO
            || contrast_ratio(self.text_primary, self.surface) < WCAG_AA_MIN_RATIO)
            && let Some(fixed_text) =
                nearest_passing_color_all(self.text_primary, &[self.background, self.surface])
                    .or_else(|| {
                        let opaque = Color::new(
                            self.text_primary.r,
                            self.text_primary.g,
                            self.text_primary.b,
                            255,
                        );
                        nearest_passing_color_all(opaque, &[self.background, self.surface])
                    })
        {
            self.text_primary = fixed_text;
        }
        if contrast_ratio(self.text_on_accent, self.accent) < WCAG_AA_MIN_RATIO {
            self.text_on_accent = nearest_passing_color(self.text_on_accent, self.accent)
                .or_else(|| {
                    let opaque = Color::new(
                        self.text_on_accent.r,
                        self.text_on_accent.g,
                        self.text_on_accent.b,
                        255,
                    );
                    nearest_passing_color(opaque, self.accent)
                })
                .unwrap_or_else(|| readable_text_color(self.accent));
        }
        self
    }

    /// Count failing WCAG AA pairings directly with three `contrast_ratio()`
    /// checks (zero `Vec` allocations, zero `nearest_passing_color` search).
    pub fn accessibility_issue_count(&self) -> usize {
        let mut count = 0_usize;
        if contrast_ratio(self.text_primary, self.background) < WCAG_AA_MIN_RATIO {
            count += 1;
        }
        if contrast_ratio(self.text_primary, self.surface) < WCAG_AA_MIN_RATIO {
            count += 1;
        }
        if contrast_ratio(self.text_on_accent, self.accent) < WCAG_AA_MIN_RATIO {
            count += 1;
        }
        count
    }

    /// Zero-allocation static badge string for the three checked WCAG AA pairs.
    pub fn accessibility_badge_static(&self) -> &'static str {
        match self.accessibility_issue_count() {
            0 => "WCAG AA: pass",
            1 => "WCAG AA: 1 issue(s)",
            2 => "WCAG AA: 2 issue(s)",
            _ => "WCAG AA: 3 issue(s)",
        }
    }

    /// One-line editor badge: `"WCAG AA: pass"` or `"WCAG AA: N issue(s)"`.
    pub fn accessibility_badge(&self) -> String {
        self.accessibility_badge_static().to_string()
    }
}
