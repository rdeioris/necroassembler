//! GP0 commands: how many words each takes, and what they say as text.

use super::vram;

#[derive(Clone, Copy, Default)]
pub struct Xfer {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub i: u32,
}

impl Xfer {
    pub fn from(words: &[u32]) -> Xfer {
        Xfer {
            x: words[1] & 0x3FF,
            y: (words[1] >> 16) & 0x1FF,
            w: ((words[2] & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1,
            h: (((words[2] >> 16) & 0xFFFF).wrapping_sub(1) & 0x1FF) + 1,
            i: 0,
        }
    }
    /// The VRAM byte offset of the next halfword, and whether the transfer is over after it.
    pub fn next(&mut self) -> (usize, bool) {
        let (dx, dy) = (self.i % self.w, self.i / self.w);
        self.i += 1;
        (vram::at((self.x + dx) as i32, (self.y + dy) as i32), self.i >= self.w * self.h)
    }
}

/// Words a GP0 command takes, itself included (usize::MAX: until the polyline terminator).
pub fn params(cmd: u32) -> usize {
    match cmd {
        0x02 => 3,
        0x20..=0x3F => {
            let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
            let n = if q { 4 } else { 3 };
            1 + n * (1 + t as usize) + if g { n - 1 } else { 0 }
        }
        0x40..=0x5F => {
            if cmd & 8 != 0 {
                usize::MAX
            } else if cmd & 0x10 != 0 {
                4
            } else {
                3
            }
        }
        0x60..=0x7F => 2 + (cmd & 4 != 0) as usize + ((cmd >> 3) & 3 == 0) as usize,
        0x80..=0x9F => 4,
        0xA0..=0xDF => 3,
        _ => 1,
    }
}

pub fn xy(w: u32) -> String {
    let x = ((w & 0x7FF) as i32) << 21 >> 21;
    let y = (((w >> 16) & 0x7FF) as i32) << 21 >> 21;
    format!("({x},{y})")
}

pub fn rgb15(c: u32) -> u16 {
    (((c >> 3) & 0x1F) | (((c >> 11) & 0x1F) << 5) | (((c >> 19) & 0x1F) << 10)) as u16
}

fn capitalised(s: String) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// A GP0 command and its parameters as text.
pub fn describe(words: &[u32]) -> String {
    let w0 = words[0];
    let cmd = w0 >> 24;
    let attrs = |g: bool, t: bool, s: bool| {
        let mut a = vec![if g { "Gouraud" } else { "flat" }];
        if t {
            a.push("textured");
        }
        if s {
            a.push("semi-transparent");
        }
        a.join(" ")
    };
    let text = match cmd {
        0x00 => "nop".into(),
        0x01 => "clear texture cache".into(),
        0x02 => {
            let (w, h) = (((words[2] & 0x3FF) + 0xF) & !0xF, (words[2] >> 16) & 0x1FF);
            format!("fill {} {w}x{h} with colour {:06X}", xy(words[1] & 0x01FF_03F0), w0 & 0xFF_FFFF)
        }
        0x1F => "interrupt request".into(),
        0x20..=0x3F => {
            let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
            let n = if q { 4 } else { 3 };
            let verts: Vec<String> =
                (0..n).map(|k| xy(words[1 + k * (1 + t as usize) + if g { k } else { 0 }])).collect();
            format!("{} {} {}", attrs(g, t, cmd & 2 != 0), if q { "quad" } else { "triangle" }, verts.join(" "))
        }
        0x40..=0x5F => {
            let g = cmd & 0x10 != 0;
            if cmd & 8 != 0 {
                let points = if g { words.len() / 2 } else { words.len() - 1 };
                format!("{} polyline, {points} points", attrs(g, false, cmd & 2 != 0))
            } else {
                format!("{} line {} {}", attrs(g, false, cmd & 2 != 0), xy(words[1]), xy(words[if g { 3 } else { 2 }]))
            }
        }
        0x60..=0x7F => {
            let t = cmd & 4 != 0;
            let size = match (cmd >> 3) & 3 {
                0 => {
                    let s = words[2 + t as usize];
                    format!("{}x{}", s & 0x3FF, (s >> 16) & 0x1FF)
                }
                1 => "1x1".into(),
                2 => "8x8".into(),
                _ => "16x16".into(),
            };
            format!("{}rectangle {} {size}", if t { "textured " } else { "" }, xy(words[1]))
        }
        0x80..=0x9F => {
            let s = words[3];
            format!("VRAM copy {} to {} {}x{}", xy(words[1]), xy(words[2]), s & 0xFFFF, s >> 16)
        }
        0xA0..=0xDF => {
            let x = Xfer::from(words);
            let what = if cmd < 0xC0 { "CPU to VRAM" } else { "VRAM to CPU" };
            format!("{what} ({},{}) {}x{}", x.x, x.y, x.w, x.h)
        }
        0xE1 => format!(
            "draw mode: texture page ({},{}), {} colours",
            (w0 & 0xF) * 64,
            ((w0 >> 4) & 1) * 256,
            ["16", "256", "15-bit", "15-bit"][((w0 >> 7) & 3) as usize]
        ),
        0xE2 => "texture window".into(),
        0xE3 => format!("drawing area top left ({},{})", w0 & 0x3FF, (w0 >> 10) & 0x3FF),
        0xE4 => format!("drawing area bottom right ({},{})", w0 & 0x3FF, (w0 >> 10) & 0x3FF),
        0xE5 => format!(
            "drawing offset ({},{})",
            ((w0 & 0x7FF) as i32) << 21 >> 21,
            (((w0 >> 11) & 0x7FF) as i32) << 21 >> 21
        ),
        0xE6 => "mask bits".into(),
        c => format!("unknown command {c:02X}h"),
    };
    capitalised(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_commands() {
        let tri = [0x30F0_A000, 0x0014_000A, 0x0000_0000, 0x0028_012C, 0x0000_0000, 0x00DC_00A0];
        assert_eq!(describe(&tri), "Gouraud triangle (10,20) (300,40) (160,220)");
        let quad = [0x2C80_8080, 0, 0, 0x0000_0040, 0, 0x0040_0000, 0, 0x0040_0040, 0];
        assert_eq!(describe(&quad), "Flat textured quad (0,0) (64,0) (0,64) (64,64)");
        assert_eq!(describe(&[0x0200_FF00, 0x0010_0020, 0x0008_0010]), "Fill (32,16) 16x8 with colour 00FF00");
        assert_eq!(describe(&[0xA000_0000, 0x0000_0140, 0x0040_0040]), "CPU to VRAM (320,0) 64x64");
        assert_eq!(describe(&[0x6500_0000, 0xFFF0_0005, 0, 0x0010_0008]), "Textured rectangle (5,-16) 8x16");
    }
}
