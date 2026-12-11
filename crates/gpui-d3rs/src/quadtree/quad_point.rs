/// A point stored in the quadtree with its original data
#[derive(Debug, Clone)]
pub struct QuadPoint<T> {
    /// X coordinate
    pub x: f64,
    /// Y coordinate
    pub y: f64,
    /// Original data
    pub data: T,
    /// Next point in the same leaf (for coincident points)
    pub next: Option<Box<QuadPoint<T>>>,
}

impl<T> QuadPoint<T> {
    /// Create a new quadtree point
    pub fn new(x: f64, y: f64, data: T) -> Self {
        Self {
            x,
            y,
            data,
            next: None,
        }
    }
}

impl<T> Drop for QuadPoint<T> {
    fn drop(&mut self) {
        // Iteratively unlink coincident-point chains so dropping hundreds of
        // thousands of coincident points runs in O(1) stack space.
        let mut current = self.next.take();
        while let Some(mut boxed) = current {
            current = boxed.next.take();
        }
    }
}
