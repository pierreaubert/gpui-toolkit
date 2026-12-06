use std::f64::consts::PI;

/// Symbol type for data markers.
///
/// # Example
///
/// ```
/// use d3rs::shape::symbol::{Symbol, SymbolType};
///
/// let circle = Symbol::new(SymbolType::Circle, 64.0);
/// let path = circle.generate();
/// assert!(!path.is_empty());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SymbolType {
    /// Circle symbol
    #[default]
    Circle,
    /// Cross (plus sign)
    Cross,
    /// Diamond shape
    Diamond,
    /// Square shape
    Square,
    /// Star with 5 points
    Star,
    /// Triangle pointing up
    Triangle,
    /// Triangle pointing down
    TriangleDown,
    /// Triangle pointing left
    TriangleLeft,
    /// Triangle pointing right
    TriangleRight,
    /// X shape (rotated cross)
    Wye,
}

/// Get the radius for a symbol with the given size.
///
/// This is useful for positioning labels or calculating hit areas.
pub fn symbol_radius(symbol_type: SymbolType, size: f64) -> f64 {
    match symbol_type {
        SymbolType::Circle => (size / PI).sqrt(),
        SymbolType::Square => size.sqrt() / 2.0,
        SymbolType::Diamond => (size / 2.0).sqrt() * 2.0_f64.sqrt(),
        SymbolType::Cross => (size / 5.0).sqrt() * 3.0,
        SymbolType::Star => {
            let ka = 0.890_813_091_529_285_2;
            (size * ka).sqrt()
        }
        SymbolType::Triangle
        | SymbolType::TriangleDown
        | SymbolType::TriangleLeft
        | SymbolType::TriangleRight => (size / (3.0_f64.sqrt() * 3.0)).sqrt() * 2.0,
        SymbolType::Wye => (size / (3.0 + 3.0_f64.sqrt())).sqrt() * 2.0,
    }
}
