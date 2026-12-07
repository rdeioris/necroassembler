//! The GPU against reference VRAM images from JaCzekanski's ps1-tests (MIT licence, see
//! tests/data/gpu). Each test rebuilds one ps1-tests program's GP0 and GP1 commands, rewritten
//! from its main.c (the file is cited above each test), feeds them to the GPU with no CPU, and
//! compares VRAM on the 5-bit channels (the images have no mask bit). A failure lists the first
//! differing pixels and writes the VRAM and a diff, as PPM images, under target/gpu-hardware/.

use necro_vm::psx::gpu::Gpu;
use necro_vm::Trace;
use std::path::Path;

fn reference(name: &str) -> Vec<u16> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gpu").join(format!("{name}.rle"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e} (run tools/vm/import-gpu-tests.py)", path.display()));
    let mut out = Vec::with_capacity(1024 * 512);
    for pair in bytes.as_chunks::<4>().0 {
        let (n, v) = (u16::from_le_bytes([pair[0], pair[1]]), u16::from_le_bytes([pair[2], pair[3]]));
        out.extend(std::iter::repeat_n(v, n as usize));
    }
    assert_eq!(out.len(), 1024 * 512, "{name}.rle");
    out
}

/// A GPU fed one command at a time, waiting for each to finish, as the ps1-tests programs do.
struct Feed {
    g: Gpu,
    t: Trace,
    c: u64,
}

impl Feed {
    fn new() -> Feed {
        let mut f = Feed { g: Gpu::new(), t: Trace::default(), c: 0 };
        f.gp1(0x0000_0000);
        f
    }
    fn gp0(&mut self, words: &[u32]) {
        for &w in words {
            while self.g.stat_fifo_full() {
                self.tick();
            }
            self.g.gp0(w, self.c, &mut self.t);
        }
        while !self.g.idle() {
            self.tick();
        }
    }
    fn gp1(&mut self, w: u32) {
        self.g.gp1(w, self.c, &mut self.t);
    }
    fn tick(&mut self) {
        self.g.tick(self.c, &mut self.t);
        self.c += 1;
    }
    /// One fill command, as common/gpu.cpp's fillRect sends it.
    fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: u32) {
        self.gp0(&[0x0200_0000 | rgb, (y << 16) | x, (h << 16) | w]);
    }
    /// common/gpu.cpp's clearScreenColor(r, g, b): four fills covering VRAM (the last one's width,
    /// 0x3F1, is rounded up to 0x400 by the fill command).
    fn clear_screen(&mut self, rgb: u32) {
        self.fill(0, 0, 512, 256, rgb);
        self.fill(512, 0, 512, 256, rgb);
        self.fill(0, 256, 512, 256, rgb);
        self.fill(512, 256, 0x3F1, 256, rgb);
    }
}

fn compare(name: &str, f: &Feed) {
    compare_except(name, f, &|_, _| false);
}

/// Like `compare`, but pixels for which `skip(x, y)` is true are not compared (text drawn with a font
/// that isn't reproduced here).
fn compare_except(name: &str, f: &Feed, skip: &dyn Fn(usize, usize) -> bool) {
    let want = reference(name);
    let got: Vec<u16> = (0..1024 * 512).map(|i| f.g.vram.read16(i * 2) & 0x7FFF).collect();
    let bad: Vec<usize> = (0..want.len()).filter(|&i| want[i] != got[i] && !skip(i % 1024, i / 1024)).collect();
    if bad.is_empty() {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/gpu-hardware");
    std::fs::create_dir_all(&dir).unwrap();
    let ppm = |px: &dyn Fn(usize) -> [u8; 3]| {
        let mut out = b"P6\n1024 512\n255\n".to_vec();
        for i in 0..1024 * 512 {
            out.extend(px(i));
        }
        out
    };
    let rgb = |v: u16| [((v & 31) << 3) as u8, (((v >> 5) & 31) << 3) as u8, (((v >> 10) & 31) << 3) as u8];
    std::fs::write(dir.join(format!("{name}-got.ppm")), ppm(&|i| rgb(got[i]))).unwrap();
    std::fs::write(dir.join(format!("{name}-diff.ppm")), ppm(&|i| if want[i] == got[i] { [0, 0, 0] } else { [255, 0, 255] })).unwrap();
    let first: Vec<String> = bad.iter().take(8).map(|&i| format!("({},{}) want {:04X} got {:04X}", i % 1024, i / 1024, want[i], got[i])).collect();
    panic!("{name}: {} pixels differ; first: {}; images in {}", bad.len(), first.join(", "), dir.display());
}

/// ps1-tests gpu/triangle/main.c: three Gouraud triangles (red, green, blue corners) on white,
/// the last with dithering. Its drawTriangle converts the float vertex heights to int by
/// truncation; setDithering sends E1h (drawing to the display area allowed, dither bit as asked).
#[test]
fn triangle() {
    let mut f = Feed::new();
    // initVideo(320, 240): PutDrawEnv of a full-VRAM drawing area at offset 0
    f.gp0(&[0xE300_0000, 0xE400_0000 | (511 << 10) | 1023, 0xE500_0000]);
    f.clear_screen(0xFF_FFFF);
    let tri = |f: &mut Feed, cx: i32, cy: i32, a: i32| {
        let h = a as f32 * 0.866025;
        let x = [cx - a / 2, cx + a / 2, cx];
        let y = [(cy as f32 + h / 2.0) as i32, (cy as f32 + h / 2.0) as i32, (cy as f32 - h / 2.0) as i32];
        let xy = |k: usize| ((y[k] as u32 & 0xFFFF) << 16) | (x[k] as u32 & 0xFFFF);
        f.gp0(&[0x3000_00FF, xy(0), 0x0000_FF00, xy(1), 0x00FF_0000, xy(2)]);
    };
    let tpage = |dither: u32| 0xE100_0000 | (1 << 10) | (dither << 9);
    f.gp0(&[tpage(0)]);
    tri(&mut f, 160, 120, 240);
    tri(&mut f, 768, 256, 500);
    f.gp0(&[tpage(1)]);
    tri(&mut f, 160, 360, 240);
    compare("triangle", &f);
}

fn xy(x: i32, y: i32) -> u32 {
    ((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF)
}

fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

/// initVideo(w, h) as far as the GPU is concerned: the draw environment of common/gpu.cpp.
fn init_video(f: &mut Feed) {
    f.gp0(&[0xE300_0000, 0xE400_0000 | (511 << 10) | 1023, 0xE500_0000]);
}

/// psxgpu's setDrawTPage(&e, 1, dithering, getTPage(tp, abr, x, y)): E1h with drawing to the display area on.
fn e1(f: &mut Feed, tp: u32, abr: u32, x: u32, y: u32, dither: u32) {
    let tpage = (tp << 7) | (abr << 5) | ((y & 0x100) >> 4) | ((x & 0x3FF) >> 6) | ((y & 0x200) << 2);
    f.gp0(&[0xE100_0000 | (tpage & 0x9FF) | (dither << 9) | (1 << 10)]);
}

/// A TIM image (the 16-bit ones ps1-tests uploads): its VRAM rectangle (x, y, w, h) and pixels.
fn tim(bytes: &[u8]) -> ((u32, u32, u32, u32), Vec<u16>) {
    let h = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as u32;
    assert_eq!(bytes[0], 0x10);
    assert_eq!(bytes[4], 2, "15-bit, no CLUT");
    let rect = (h(12), h(14), h(16), h(18));
    let px = bytes[20..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>();
    assert_eq!(px.len() as u32, rect.2 * rect.3);
    (rect, px)
}

/// LoadImage: a CPU to VRAM transfer of the image.
fn load_image(f: &mut Feed, rect: (u32, u32, u32, u32), px: &[u16]) {
    let mut cmd = vec![0xA000_0000, (rect.1 << 16) | rect.0, (rect.3 << 16) | rect.2];
    cmd.extend(px.chunks(2).map(|c| c[0] as u32 | (*c.get(1).unwrap_or(&0) as u32) << 16));
    f.gp0(&cmd);
}

const LENA: &[u8] = include_bytes!("data/gpu/lena.tim");
const CUBE: &[u8] = include_bytes!("data/gpu/cube.tim");

/// psxgpu's DrawPrim of a primitive struct, `len` words after the tag.
fn tile(f: &mut Feed, code: u32, c: u32, x: i32, y: i32, w: u32, h: u32) {
    f.gp0(&[(code << 24) | c, xy(x, y), (h << 16) | w]);
}

/// ps1-tests gpu/quad/main.c: five semi-transparent flat quads (black centre, four coloured sides
/// that must meet the centre without seams) on white, then two rows of eight 16x16 quads.
#[test]
fn quad() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0xFF_FFFF);
    let q = |f: &mut Feed, c: u32, p: [(i32, i32); 4]| {
        f.gp0(&[0x2A00_0000 | c, xy(p[0].0, p[0].1), xy(p[1].0, p[1].1), xy(p[2].0, p[2].1), xy(p[3].0, p[3].1)]);
    };
    let (w, h) = (320, 240);
    let x = [48, 176, 64, 208];
    let y = [48, 32, 144, 160];
    q(&mut f, rgb(0, 0, 0), [(x[0], y[0]), (x[1], y[1]), (x[2], y[2]), (x[3], y[3])]);
    q(&mut f, rgb(255, 0, 0), [(0, 0), (x[0], y[0]), (0, h), (x[2], y[2])]);
    q(&mut f, rgb(0, 255, 0), [(0, 0), (w, 0), (x[0], 48), (x[1], y[1])]);
    q(&mut f, rgb(0, 0, 255), [(x[1], y[1]), (w, 0), (x[3], y[3]), (w, h)]);
    q(&mut f, rgb(255, 0, 255), [(x[2], y[2]), (x[3], y[3]), (0, h), (w, h)]);
    for yy in 0..2 {
        for xx in 0..8 {
            let s = 16;
            let c = if yy == 0 { 0xA0 } else { 0xFF };
            let (px, py) = (64 + s * xx, 192 + s * yy);
            q(&mut f, rgb(c * (xx as u32 & 1), c * ((xx as u32 >> 1) & 1), c * ((xx as u32 >> 2) & 1)),
              [(px, py), (px + s, py), (px, py + s), (px + s, py + s)]);
        }
    }
    compare("quad", &f);
}

/// ps1-tests gpu/lines/main.c, one frame: lines of every slope, flat and Gouraud, dithered or not,
/// poly-lines, and a 16-sided circle. The Gouraud poly-line's fourth colour is an uninitialised
/// stack variable on the console, so that segment (on the diagonal of its box) is not compared.
#[test]
fn lines() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0xFF_FFFF);
    let line = |f: &mut Feed, c: u32, a: (i32, i32), b: (i32, i32)| f.gp0(&[0x4000_0000 | c, xy(a.0, a.1), xy(b.0, b.1)]);
    let gline = |f: &mut Feed, c0: u32, c1: u32, a: (i32, i32), b: (i32, i32)| f.gp0(&[0x5000_0000 | c0, xy(a.0, a.1), c1, xy(b.0, b.1)]);
    e1(&mut f, 0, 0, 0, 0, 0);
    // horizontalLines(16, 16)
    for y in 0..10 {
        line(&mut f, 0, (16, 16 + y * 8), (16 + 80, 16 + y * 8 + y));
    }
    // verticalLines(110, 16)
    for x in 0..10 {
        line(&mut f, 0, (110 + x * 8, 16), (110 + x * 8 + x, 16 + 80));
    }
    // horizontalLines2(200, 16)
    for y in 0..20 {
        line(&mut f, 0, (200, 16 + y * 4), (200 + y, 16 + y * 4 + 1));
    }
    e1(&mut f, 0, 0, 0, 0, 0);
    let flat = |f: &mut Feed, sx: i32, sy: i32| {
        for i in 0..64 {
            line(f, rgb(0xAA, 0, 0), (sx, sy + i), (sx + i, sy + i));
        }
    };
    let gouraud = |f: &mut Feed, sx: i32, sy: i32| {
        for i in 0..64 {
            gline(f, rgb(0, 0, 0), rgb(0xFF, 0, 0), (sx, sy + i), (sx + i, sy + i));
        }
    };
    flat(&mut f, 16, 100);
    gouraud(&mut f, 16, 166);
    e1(&mut f, 0, 0, 0, 0, 1);
    flat(&mut f, 84, 100);
    gouraud(&mut f, 84, 166);
    let flat_multi = |f: &mut Feed, sx: i32, sy: i32, semi: u32| {
        f.gp0(&[0x4800_0000 | (semi << 25) | rgb(0xAA, 0, 0), xy(sx, sy), xy(sx + 32, sy), xy(sx + 32, sy + 32), xy(sx, sy), 0x5555_5555]);
    };
    flat_multi(&mut f, 150, 100, 0);
    flat_multi(&mut f, 210, 100, 1);
    let g_multi = |f: &mut Feed, sx: i32, sy: i32, semi: u32| {
        f.gp0(&[0x5800_0000 | (semi << 25) | rgb(0xFF, 0, 0), xy(sx, sy), rgb(0, 0xFF, 0), xy(sx + 32, sy), rgb(0, 0xFF, 0xFF),
                xy(sx + 32, sy + 32), GARBAGE, xy(sx, sy), 0x5555_5555]);
    };
    g_multi(&mut f, 150, 140, 0);
    g_multi(&mut f, 210, 140, 1);
    // circle(200, 200, 140, 16)
    let (cx, cy, scale, segs) = (200, 200, 140, 16);
    let angle = 2 * 2048 / segs;
    // exact rounded sine and cosine, not the SDK's table: dividing by 140 hides the difference
    let isin = |a: i32| (4096.0 * (a as f64 * std::f64::consts::PI / 2048.0).sin()).round() as i32;
    let icos = |a: i32| (4096.0 * (a as f64 * std::f64::consts::PI / 2048.0).cos()).round() as i32;
    for s in 0..segs {
        let (a0, a1) = (angle * s - angle / 2, angle * s + angle / 2);
        line(&mut f, 0, (cx + icos(a0) / scale, cy + isin(a0) / scale), (cx + icos(a1) / scale, cy + isin(a1) / scale));
    }
    // the poly-lines' last segment runs along the diagonal of its 32x32 box
    compare_except("lines", &f, &|x, y| [(150, 140), (210, 140)].iter().any(|&(sx, sy)| x >= sx && y >= sy && x - sx == y - sy && x - sx <= 32));
}

/// The Gouraud poly-line's fourth colour, left uninitialised by the program.
const GARBAGE: u32 = 0;

/// Frames of rectangles' endless loop drawn before its image is compared.
const FRAMES: usize = 64;

/// The libc rand() of the programs' SDK, seeded with srand(321) (or unseeded, 1): a linear
/// congruential generator returning its low 15 bits (found by fitting the sizes of the first
/// rectangles in the reference image; the high bits, as in the usual C library, don't fit).
struct Rand(u32);

impl Rand {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x41C6_4E6D).wrapping_add(12345);
        self.0 & 0x7FFF
    }
}

/// ps1-tests gpu/rectangles/main.c: every rectangle command 60h..7Fh with generated size and texture
/// coordinates, in four semi-transparency modes (the last three with dithering on, which rectangles
/// ignore), over the lena texture at (896,256). The program draws its frame in an endless loop
/// without clearing, and the image was taken after many frames (the semi-transparent rectangles
/// have blended with themselves until they settle), so the frame is drawn FRAMES times.
#[test]
fn rectangles() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0xFF_FFFF);
    let (r, px) = tim(LENA);
    load_image(&mut f, r, &px);
    for _ in 0..FRAMES {
        let mut rand = Rand(321);
        let mut draw = |f: &mut Feed, ox: i32, oy: i32| {
            for y in 0..12u32 {
                for x in 0..16u32 {
                    let ty = 0x60 + y * 16 + x;
                    if ty > 0x7F {
                        return;
                    }
                    let color = rgb(32 + (ty * 1831) % 192, 32 + (ty * 2923) % 192, 32 + (ty * 5637) % 192);
                    let mut w = vec![(ty << 24) | color, xy(ox + x as i32 * 20, oy + y as i32 * 20)];
                    if ty & 4 != 0 {
                        let u = rand.next() % 64;
                        let v = rand.next() % 64;
                        w.push((v << 8) | u);
                    }
                    if (ty & 0x18) >> 3 == 0 {
                        let wd = 10 + rand.next() % 10;
                        let h = 10 + rand.next() % 10;
                        w.push((h << 16) | wd);
                    }
                    f.gp0(&w);
                }
            }
        };
        for (k, (abr, dither)) in [(0, 0), (1, 1), (2, 1), (3, 1)].into_iter().enumerate() {
            e1(&mut f, 2, abr, r.0, r.1, dither);
            draw(&mut f, 0, 64 * k as i32);
        }
    }
    compare("rectangles", &f);
}

/// ps1-tests gpu/transparency/main.c, one frame: four background strips, then for each of the four
/// blend modes 32 semi-transparent 8x8 tiles of 128-level colours.
#[test]
fn transparency() {
    let mut f = Feed::new();
    init_video(&mut f);
    // main.c's clearScreen() fills VRAM black, yet the reference is white everywhere outside the 320x240
    // screen (exactly 1024x512 - 320x240 pixels; the image and main.c differ for a reason not known), so the
    // off-screen white is reproduced here
    f.clear_screen(0xFF_FFFF);
    for (i, c) in [0u32, 64, 128, 255].into_iter().enumerate() {
        f.fill(80 * i as u32, 0, 80, 240, rgb(c, c, c));
    }
    for mode in 0..4u32 {
        e1(&mut f, 0, mode, 0, 0, 0);
        for x in 0..32u32 {
            let c = rgb(128 * (x & 1), 128 * ((x >> 1) & 1), 128 * ((x >> 2) & 1));
            tile(&mut f, 0x62, c, 1 + 10 * x as i32, 64 + 24 * mode as i32, 8, 8);
        }
    }
    compare("transparency", &f);
}

/// ps1-tests gpu/texture-overflow/main.c, one frame: a 256x128 sprite from the 15-bit texture page
/// at (896,256), whose right half is past the end of VRAM and wraps to x = 0 (where the cube is).
#[test]
fn texture_overflow() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0x00_00FF);
    for t in [LENA, CUBE] {
        let (r, px) = tim(t);
        load_image(&mut f, r, &px);
    }
    f.fill(0, 0, 320, 240, 0xFF_FFFF);
    e1(&mut f, 2, 0, 896, 256, 0);
    f.gp0(&[0x6400_0000 | rgb(128, 128, 128), xy(16, 16), 0, (128 << 16) | 256]);
    compare("texture-overflow", &f);
}

/// ps1-tests gpu/uv-interpolation/main.c: 256 one-pixel-high flat textured quads of growing width
/// whose texture coordinates run from one texel (red) to the next (green), then the same with
/// Gouraud colour, without and with dithering.
#[test]
fn uv_interpolation() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0);
    e1(&mut f, 0, 0, 0, 0, 0);
    f.gp0(&[0xA000_0000, 512, 0x0001_0002, 0x03E0_001F]); // vramPut(512, 0, 0x001F) and (513, 0, 0x03E0)
    // u = 512 is cut to 8 bits by the primitive's u fields: 0, and u + 1: 1; the page is x = 512
    let tpage = (2 << 7) | 8;
    for i in 0..256 {
        let (x, y, w) = (0, i, i);
        f.gp0(&[0x2C00_0000 | rgb(0x80, 0x80, 0x80), xy(x, y), 0, xy(x + w, y), (tpage << 16) | 1, xy(x, y + 1), 0,
                xy(x + w, y + 1), 1]);
    }
    let grad = |f: &mut Feed, ox: i32, oy: i32| {
        for i in 0..256 {
            let (x, y, w) = (ox, oy + i, i);
            f.gp0(&[0x3800_00FF, xy(x, y), rgb(0, 255, 0), xy(x + w, y), rgb(255, 0, 0), xy(x, y + 1), rgb(0, 255, 0), xy(x + w, y + 1)]);
        }
    };
    grad(&mut f, 0, 256);
    e1(&mut f, 0, 0, 0, 0, 1);
    grad(&mut f, 256, 256);
    compare("uv-interpolation", &f);
}

/// ps1-tests gpu/clipping/main.cpp: six quads and rectangles clipped by E3h/E4h to 80x24 boxes (a
/// red outline is drawn first with clipping off and must be fully overdrawn): top/left clip, right/
/// bottom clip, for polygons and for rectangles, and a full-width one of each.
#[test]
fn clipping() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.clear_screen(0);
    f.fill(0, 0, 320, 240, 0xFF_FFFF);
    let mut rand = Rand(1);
    let clip = |f: &mut Feed, l: i32, t: i32, r: i32, b: i32| {
        f.gp0(&[0xE300_0000 | ((t as u32 & 0x3FF) << 10) | (l as u32 & 0x3FF)]);
        f.gp0(&[0xE400_0000 | (((b - 1) as u32 & 0x3FF) << 10) | ((r - 1) as u32 & 0x3FF)]);
    };
    let debug = |f: &mut Feed, l: i32, t: i32, r: i32, b: i32| {
        clip(f, 0, 0, 1023, 511);
        tile(f, 0x60, rgb(0xFF, 0, 0), l, t, (r - l) as u32, (b - t) as u32);
        clip(f, l, t, r, b);
    };
    // the C argument order of rand() calls is unspecified; the image decided r, g, b
    let random = |rand: &mut Rand| rgb(rand.next() % 255, rand.next() % 255, rand.next() % 255);
    let quad = |f: &mut Feed, rand: &mut Rand, x: i32, y: i32, w: i32, h: i32| {
        let c = random(rand);
        f.gp0(&[0x2800_0000 | c, xy(x, y), xy(x + w, y), xy(x, y + h), xy(x + w, y + h)]);
    };
    let (w, h) = (80, 24);
    let (x, mut y) = (120, 24);
    debug(&mut f, x, y, x + w, y + h);
    quad(&mut f, &mut rand, x - 4, y - 4, w + 4, h + 4);
    y += h + 8;
    debug(&mut f, x, y, x + w, y + h);
    quad(&mut f, &mut rand, x, y, w + 4, h + 4);
    y += h + 8;
    let rect = |f: &mut Feed, rand: &mut Rand, x: i32, y: i32, w: i32, h: i32| {
        let c = random(rand);
        tile(f, 0x60, c, x, y, w as u32, h as u32);
    };
    debug(&mut f, x, y, x + w, y + h);
    rect(&mut f, &mut rand, x - 4, y - 4, w + 4, h + 4);
    y += h + 8;
    debug(&mut f, x, y, x + w, y + h);
    rect(&mut f, &mut rand, x, y, w + 4, h + 4);
    y += h + 8;
    debug(&mut f, x, y, x + w, y + h);
    quad(&mut f, &mut rand, 0, y, 320, h);
    y += h + 8;
    debug(&mut f, x, y, x + w, y + h);
    rect(&mut f, &mut rand, 0, y, 320, h);
    compare("clipping", &f);
}

/// ps1-tests gpu/vram-to-vram-overlap/main.cpp: 16-pixel-or-smaller blocks of distinct pixels are
/// copied onto themselves shifted by -3..3 in x and -1..1 in y, for block sizes 2, 8, 15, 16 and
/// for 16 with the block placed one pixel right and/or down. The grid lines are drawn as the program
/// does; its text labels (a font the program loads at (960,0)) are not reproduced, so the font and
/// the label boxes are not compared.
#[test]
fn vram_to_vram_overlap() {
    let mut f = Feed::new();
    init_video(&mut f);
    f.gp0(&[0xE600_0000]);
    f.clear_screen(0);
    let cases = [2, 8, 15, 16, 16, 16, 16];
    let (cols, cell, margin) = (21, 42, 4);
    // the grid
    let line = |f: &mut Feed, a: (i32, i32), b: (i32, i32)| f.gp0(&[0x4000_0000 | 0xFF_FFFF, xy(a.0, a.1), xy(b.0, b.1)]);
    for size in 0..=cases.len() as i32 {
        line(&mut f, (0, size * cell), (cell * (cols + 1), size * cell));
    }
    for i in 0..=cols + 1 {
        line(&mut f, (i * cell, 0), (i * cell, cases.len() as i32 * cell));
    }
    // the test data
    for (t, &size) in cases.iter().enumerate() {
        for i in 0..cols {
            for y in 0..size {
                for x in 0..size {
                    let (px, py) = ((i + 1) * cell + margin + x, t as i32 * cell + margin + y);
                    f.gp0(&[0xA000_0000, xy(px, py), 0x0001_0001, (y * 2 * 32 + x * 2) as u32]);
                }
            }
            f.gp0(&[0x0100_0000]);
        }
    }
    // the copies
    for (t, &size) in cases.iter().enumerate() {
        let (xo, yo) = (if t == 4 || t == 6 { 1 } else { 0 }, if t == 5 || t == 6 { 1 } else { 0 });
        let mut i = 1;
        for y in -1..=1 {
            for x in -3..=3 {
                let (sx, sy) = (xo + i * cell + margin, yo + t as i32 * cell + margin);
                f.gp0(&[0x8000_0000, xy(sx, sy), xy(sx + x, sy + y), (size as u32) << 16 | size as u32]);
                f.gp0(&[0x0100_0000]);
                i += 1;
            }
        }
    }
    // text: "BLOCK / nn / x+1" at the left of each row, a "-3:-1"-style label under each block, and the font
    compare_except("vram-to-vram-overlap", &f, &|x, y| {
        let (t, ry) = (y / 42, y % 42);
        let label_left = x < 42 && ry >= 12 && t < 7;
        let label_under = (42..42 * 22).contains(&x) && (x - 4) % 42 < 40 && (32..40).contains(&ry) && t < 7;
        label_left || label_under || (x >= 960 && y < 48)
    });
}
