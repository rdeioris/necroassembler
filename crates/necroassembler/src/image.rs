//! Indexed (palette) image loading for tile directives: uncompressed BMP (1/4/8 bpp) and
//! palette PNG.

pub struct IndexedImage {
    pub width: usize,
    pub height: usize,
    /// One palette index per pixel, row-major, top row first.
    pub pixels: Vec<u8>,
}

pub fn load(data: &[u8]) -> Result<IndexedImage, String> {
    if data.starts_with(b"BM") {
        load_bmp(data)
    } else if data.starts_with(b"\x89PNG") {
        load_png(data)
    } else {
        Err("unsupported image format (use an indexed BMP or PNG)".into())
    }
}

fn u16le(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).ok_or_else(|| "truncated BMP".to_string())
}

fn u32le(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "truncated BMP".to_string())
}

fn load_bmp(d: &[u8]) -> Result<IndexedImage, String> {
    let offset = u32le(d, 10)? as usize;
    let width = u32le(d, 18)? as i32;
    let height = u32le(d, 22)? as i32;
    let bpp = u16le(d, 28)?;
    let compression = u32le(d, 30)?;
    if compression != 0 {
        return Err("compressed BMP files are not supported".into());
    }
    if !matches!(bpp, 1 | 4 | 8) {
        return Err(format!("only indexed BMP files are supported (this one has {} bits per pixel)", bpp));
    }
    let (w, h) = (width.unsigned_abs() as usize, height.unsigned_abs() as usize);
    let bottom_up = height > 0;
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    let mut pixels = vec![0u8; w * h];
    for y in 0..h {
        let src_row = if bottom_up { h - 1 - y } else { y };
        let row = d.get(offset + src_row * stride..offset + (src_row + 1) * stride).ok_or("truncated BMP")?;
        for x in 0..w {
            pixels[y * w + x] = match bpp {
                8 => row[x],
                4 => (row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 0xf,
                _ => (row[x / 8] >> (7 - x % 8)) & 1,
            };
        }
    }
    Ok(IndexedImage { width: w, height: h, pixels })
}

fn load_png(d: &[u8]) -> Result<IndexedImage, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(d));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.color_type != png::ColorType::Indexed {
        return Err("only indexed (palette) PNG files are supported".into());
    }
    let (w, h) = (info.width as usize, info.height as usize);
    let depth = info.bit_depth as usize;
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let stride = frame.line_size;
    let mut pixels = vec![0u8; w * h];
    for y in 0..h {
        let row = &buf[y * stride..(y + 1) * stride];
        for x in 0..w {
            pixels[y * w + x] = match depth {
                8 => row[x],
                4 => (row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 0xf,
                2 => (row[x / 4] >> (6 - 2 * (x % 4))) & 3,
                _ => (row[x / 8] >> (7 - x % 8)) & 1,
            };
        }
    }
    Ok(IndexedImage { width: w, height: h, pixels })
}

/// How the bitplanes of an 8x8 tile are laid out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TileLayout {
    /// Each row: plane0, plane1, ... (Game Boy 2bpp, Master System 4bpp).
    RowInterleaved,
    /// All 8 rows of plane0, then all 8 rows of plane1 (NES).
    PlaneSequential,
    /// Chunky pixels, leftmost pixel in the high bits (Mega Drive 4bpp: 4 bytes per row).
    Packed,
    /// Chunky pixels, leftmost pixel in the low bits (Game Boy Advance 4bpp).
    PackedLowFirst,
}

/// Converts an image into 8x8 tiles, left to right, top to bottom.
pub fn tiles(img: &IndexedImage, bpp: u32, layout: TileLayout) -> Result<Vec<u8>, String> {
    if !img.width.is_multiple_of(8) || !img.height.is_multiple_of(8) {
        return Err(format!("image size must be a multiple of 8 (got {}x{})", img.width, img.height));
    }
    let max = (1u32 << bpp) - 1;
    if let Some(p) = img.pixels.iter().find(|p| **p as u32 > max) {
        return Err(format!("palette index {} does not fit in {} bits per pixel", p, bpp));
    }
    let mut out = Vec::new();
    for ty in 0..img.height / 8 {
        for tx in 0..img.width / 8 {
            let plane_row = |plane: u32, y: usize| -> u8 {
                let mut b = 0u8;
                for x in 0..8 {
                    let p = img.pixels[(ty * 8 + y) * img.width + tx * 8 + x] as u32;
                    b |= (((p >> plane) & 1) as u8) << (7 - x);
                }
                b
            };
            match layout {
                TileLayout::RowInterleaved => {
                    for y in 0..8 {
                        for plane in 0..bpp {
                            out.push(plane_row(plane, y));
                        }
                    }
                }
                TileLayout::PlaneSequential => {
                    for plane in 0..bpp {
                        for y in 0..8 {
                            out.push(plane_row(plane, y));
                        }
                    }
                }
                TileLayout::Packed | TileLayout::PackedLowFirst => {
                    let per_byte = 8 / bpp as usize;
                    for y in 0..8 {
                        for x0 in (0..8).step_by(per_byte) {
                            let mut b = 0u8;
                            for k in 0..per_byte {
                                let p = img.pixels[(ty * 8 + y) * img.width + tx * 8 + x0 + k];
                                b |= if layout == TileLayout::Packed {
                                    p << (8 - bpp as usize * (k + 1))
                                } else {
                                    p << (bpp as usize * k)
                                };
                            }
                            out.push(b);
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

fn check_tiles(img: &IndexedImage, size: usize) -> Result<(), String> {
    if !img.width.is_multiple_of(size) || !img.height.is_multiple_of(size) {
        return Err(format!("image size must be a multiple of {} (got {}x{})", size, img.width, img.height));
    }
    match img.pixels.iter().find(|p| **p > 15) {
        Some(p) => Err(format!("palette index {} in a tile of 16 colours", p)),
        None => Ok(()),
    }
}

/// The Neo Geo's 8x8 fix tiles: columns of two pixels, from top to bottom, the left pixel in the low
/// half; the right half's columns come first.
pub fn fix_tiles(img: &IndexedImage) -> Result<Vec<u8>, String> {
    check_tiles(img, 8)?;
    let mut out = Vec::with_capacity(img.pixels.len() / 2);
    for ty in (0..img.height).step_by(8) {
        for tx in (0..img.width).step_by(8) {
            for x in [4, 6, 0, 2] {
                for y in 0..8 {
                    let at = (ty + y) * img.width + tx + x;
                    out.push(img.pixels[at] | img.pixels[at + 1] << 4);
                }
            }
        }
    }
    Ok(out)
}

/// The Neo Geo's 16x16 sprite tiles: 8x8 blocks in the order top right, bottom right, top left, bottom
/// left, each row's leftmost pixel in bit 0. A row is planes 0 and 1 in the C1 ROM and 2 and 3 in C2, whose
/// bytes alternate here: planes 0, 2, 1, 3.
pub fn sprite_tiles(img: &IndexedImage) -> Result<Vec<u8>, String> {
    check_tiles(img, 16)?;
    let mut out = Vec::with_capacity(img.pixels.len() / 2);
    for ty in (0..img.height).step_by(16) {
        for tx in (0..img.width).step_by(16) {
            for (bx, by) in [(8, 0), (8, 8), (0, 0), (0, 8)] {
                for y in 0..8 {
                    let at = (ty + by + y) * img.width + tx + bx;
                    for plane in [0, 2, 1, 3] {
                        out.push((0..8).fold(0, |b, x| b | (img.pixels[at + x] >> plane & 1) << x));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Shared implementation of tile directives: `.tiles "file"`.
pub fn tile_directive(
    ctx: &mut crate::asm::Ctx,
    args: &[crate::parse::Operand],
    span: crate::diag::Span,
    bpp: u32,
    layout: TileLayout,
) -> crate::diag::Result<()> {
    if args.len() != 1 {
        return Err(ctx.error(span, "expected one image file name"));
    }
    let path = crate::directives::string_arg(ctx, &args[0])?;
    let data = ctx.read_file(&path, args[0].span)?;
    let img = load(&data).map_err(|e| ctx.error(args[0].span, format!("{}: {}", path, e)))?;
    let bytes = tiles(&img, bpp, layout).map_err(|e| ctx.error(args[0].span, format!("{}: {}", path, e)))?;
    ctx.emit(&bytes);
    Ok(())
}
