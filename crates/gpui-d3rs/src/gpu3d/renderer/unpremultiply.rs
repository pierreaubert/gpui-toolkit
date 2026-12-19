/// 20-bit fixed-point reciprocal table for integer alpha unpremultiplication.
///
/// For `alpha in 1..=254`, `UNPREMUL_RECIP[alpha] = ceil((255 << 20) / alpha)`.
/// For any channel `c < alpha`, `((c * UNPREMUL_RECIP[alpha] + (1 << 19)) >> 20)`
/// matches exact rational rounding `((c * 255) as f64 / alpha as f64).round().min(255.0) as u8`
/// bit-for-bit across all 256×256 `(c, alpha)` combinations with zero float ops
/// or integer divisions in the pixel loop.
const UNPREMUL_SHIFT: u32 = 20;
const UNPREMUL_HALF: u32 = 1 << (UNPREMUL_SHIFT - 1);

const UNPREMUL_RECIP: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut alpha: u32 = 1;
    while alpha < 255 {
        table[alpha as usize] = (255u32 << UNPREMUL_SHIFT).div_ceil(alpha);
        alpha += 1;
    }
    table
};

#[inline]
const fn unpremultiply_channel(channel: u8, alpha: u8, recip: u32) -> u8 {
    if channel >= alpha {
        u8::MAX
    } else {
        (((channel as u32) * recip + UNPREMUL_HALF) >> UNPREMUL_SHIFT) as u8
    }
}

pub(super) fn unpremultiply_rgba(pixels: &mut [u8]) {
    for rgba in pixels.as_chunks_mut::<4>().0 {
        let alpha = rgba[3];
        if alpha == 0 || alpha == u8::MAX {
            continue;
        }

        let recip = UNPREMUL_RECIP[usize::from(alpha)];
        rgba[0] = unpremultiply_channel(rgba[0], alpha, recip);
        rgba[1] = unpremultiply_channel(rgba[1], alpha, recip);
        rgba[2] = unpremultiply_channel(rgba[2], alpha, recip);
    }
}

/// Fused single-pass readback from a row-padded WGPU staging buffer.
///
/// Unpads `bytes_per_row` rows directly into a tightly packed `width * height * 4`
/// buffer, optionally applying LUT unpremultiplication and RGBA→BGRA swizzle in
/// the same pass so no extra full-frame passes are required.
pub(super) fn readback_unpadded_pixels(
    src: &[u8],
    width: u32,
    height: u32,
    bytes_per_row: u32,
    unpremultiply_alpha: bool,
    swizzle_bgra: bool,
) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    let stride = bytes_per_row as usize;
    let total_bytes = row_bytes * (height as usize);

    if !unpremultiply_alpha && !swizzle_bgra {
        let mut pixels = Vec::with_capacity(total_bytes);
        for row in 0..height as usize {
            let start = row * stride;
            pixels.extend_from_slice(&src[start..start + row_bytes]);
        }
        return pixels;
    }

    let mut pixels = vec![0u8; total_bytes];
    match (unpremultiply_alpha, swizzle_bgra) {
        (true, true) => {
            for row in 0..height as usize {
                let src_start = row * stride;
                let dst_start = row * row_bytes;
                let src_row = &src[src_start..src_start + row_bytes];
                let dst_row = &mut pixels[dst_start..dst_start + row_bytes];
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0)
                {
                    let a = src_px[3];
                    if a == 0 || a == u8::MAX {
                        *dst_px = [src_px[2], src_px[1], src_px[0], a];
                    } else {
                        let recip = UNPREMUL_RECIP[usize::from(a)];
                        *dst_px = [
                            unpremultiply_channel(src_px[2], a, recip),
                            unpremultiply_channel(src_px[1], a, recip),
                            unpremultiply_channel(src_px[0], a, recip),
                            a,
                        ];
                    }
                }
            }
        }
        (true, false) => {
            for row in 0..height as usize {
                let src_start = row * stride;
                let dst_start = row * row_bytes;
                let src_row = &src[src_start..src_start + row_bytes];
                let dst_row = &mut pixels[dst_start..dst_start + row_bytes];
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0)
                {
                    let a = src_px[3];
                    if a == 0 || a == u8::MAX {
                        *dst_px = *src_px;
                    } else {
                        let recip = UNPREMUL_RECIP[usize::from(a)];
                        *dst_px = [
                            unpremultiply_channel(src_px[0], a, recip),
                            unpremultiply_channel(src_px[1], a, recip),
                            unpremultiply_channel(src_px[2], a, recip),
                            a,
                        ];
                    }
                }
            }
        }
        (false, true) => {
            for row in 0..height as usize {
                let src_start = row * stride;
                let dst_start = row * row_bytes;
                let src_row = &src[src_start..src_start + row_bytes];
                let dst_row = &mut pixels[dst_start..dst_start + row_bytes];
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0)
                {
                    *dst_px = [src_px[2], src_px[1], src_px[0], src_px[3]];
                }
            }
        }
        (false, false) => unreachable!(),
    }

    pixels
}

#[doc(hidden)]
pub fn unpremultiply_rgba_for_testing(pixels: &mut [u8]) {
    unpremultiply_rgba(pixels);
}

#[doc(hidden)]
pub fn readback_unpadded_pixels_for_testing(
    src: &[u8],
    width: u32,
    height: u32,
    bytes_per_row: u32,
    unpremultiply_alpha: bool,
    swizzle_bgra: bool,
) -> Vec<u8> {
    readback_unpadded_pixels(
        src,
        width,
        height,
        bytes_per_row,
        unpremultiply_alpha,
        swizzle_bgra,
    )
}
