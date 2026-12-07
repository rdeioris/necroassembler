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
    for pair in bytes.chunks_exact(4) {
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
    let want = reference(name);
    let got: Vec<u16> = (0..1024 * 512).map(|i| f.g.vram.read16(i * 2) & 0x7FFF).collect();
    let bad: Vec<usize> = (0..want.len()).filter(|&i| want[i] != got[i]).collect();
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
