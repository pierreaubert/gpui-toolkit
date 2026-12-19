use image::{Frame, RgbaImage};

/// Wrap already-swizzled BGRA readback bytes into a GPUI `RenderImage` frame
/// without an extra pixel pass.
pub(super) fn surface_image_frame_bgra(
    width: u32,
    height: u32,
    bgra_pixels: Vec<u8>,
) -> Option<Frame> {
    RgbaImage::from_raw(width, height, bgra_pixels).map(Frame::new)
}

#[cfg(test)]
pub(super) fn surface_image_frame(width: u32, height: u32, mut pixels: Vec<u8>) -> Option<Frame> {
    // WGPU readback is RGBA; GPUI RenderImage frames use BGRA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    surface_image_frame_bgra(width, height, pixels)
}

#[cfg(test)]
mod image_tests {
    use super::{surface_image_frame, surface_image_frame_bgra};

    #[test]
    fn surface_image_preserves_red_blue_and_alpha() {
        let frame = surface_image_frame(2, 1, vec![253, 14, 13, 255, 0, 0, 168, 128])
            .expect("two complete pixels");
        assert_eq!(frame.buffer().as_raw(), &[13, 14, 253, 255, 168, 0, 0, 128]);

        let bgra_frame = surface_image_frame_bgra(2, 1, vec![13, 14, 253, 255, 168, 0, 0, 128])
            .expect("two complete BGRA pixels");
        assert_eq!(bgra_frame.buffer().as_raw(), frame.buffer().as_raw());
    }
}
