//! GP0 commands: how many words each takes, and what they say as text.

use super::pixel::{clut_attr, page_attr};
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
            w: size_of(words[2]).0,
            h: size_of(words[2]).1,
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

/// The width and height a transfer's size word asks for: zero wraps to the maximum (1024 x 512).
pub fn size_of(w: u32) -> (u32, u32) {
    (((w & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1, (((w >> 16) & 0xFFFF).wrapping_sub(1) & 0x1FF) + 1)
}

/// The index in a polygon command's words of vertex `k`'s coordinates.
/// Flat: cmd, xy0, [uv0], xy1, [uv1], ...  Gouraud: cmd(colour0), xy0, [uv0], colour1, xy1, [uv1], ...
pub fn vertex_at(cmd: u32, k: usize) -> usize {
    let (g, t) = (cmd & 0x10 != 0, cmd & 4 != 0);
    if g { k * (2 + t as usize) + 1 } else { 1 + k * (1 + t as usize) }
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

/// What a command is called, without its parameters (`describe`'s first words).
pub fn name(cmd: u32) -> String {
    let attrs = |g: bool, t: bool, s: bool| {
        let mut a = vec![if g { "Gouraud" } else { "Flat" }];
        if t {
            a.push("textured");
        }
        if s {
            a.push("semi-transparent");
        }
        a.join(" ")
    };
    let (g, t, s) = (cmd & 0x10 != 0, cmd & 4 != 0, cmd & 2 != 0);
    match cmd {
        0x00 => "Nop".into(),
        0x01 => "Clear texture cache".into(),
        0x02 => "Fill".into(),
        0x1F => "Interrupt request".into(),
        0x20..=0x3F => format!("{} {}", attrs(g, t, s), if cmd & 8 != 0 { "quad" } else { "triangle" }),
        0x40..=0x5F => format!("{} {}", attrs(g, false, s), if cmd & 8 != 0 { "polyline" } else { "line" }),
        0x60..=0x7F => {
            let size = [" ", " 1x1", " 8x8", " 16x16"][((cmd >> 3) & 3) as usize];
            let kind = format!("{}ectangle", if t { "Textured r" } else { "R" });
            if size == " " { kind } else { format!("{kind}{size}") }
        }
        0x80..=0x9F => "VRAM copy".into(),
        0xA0..=0xBF => "CPU to VRAM".into(),
        0xC0..=0xDF => "VRAM to CPU".into(),
        0xE1 => "Draw mode".into(),
        0xE2 => "Texture window".into(),
        0xE3 => "Drawing area top left".into(),
        0xE4 => "Drawing area bottom right".into(),
        0xE5 => "Drawing offset".into(),
        0xE6 => "Mask bits".into(),
        c => format!("Unknown command {c:02X}h"),
    }
}

/// The role of each word of a command, `words[0]` its command word, as far as it has arrived.
pub fn roles(words: &[u32]) -> Vec<String> {
    let cmd = words[0] >> 24;
    (0..words.len()).map(|i| role(cmd, i, words)).collect()
}

fn role(cmd: u32, i: usize, words: &[u32]) -> String {
    if i == 0 {
        return format!("{cmd:02X} {}", name(cmd));
    }
    let w = words[i];
    let colour = |w: u32| format!("colour {:06X}", w & 0xFF_FFFF);
    let texcoord = |w: u32| format!("texcoord ({},{})", w & 0xFF, (w >> 8) & 0xFF);
    let clut = |w: u32| {
        let (x, y) = clut_attr(w >> 16);
        format!("{} + CLUT ({x},{y})", texcoord(w))
    };
    let size = |w: u32, round: bool| {
        let (w, h) = if round { (((w & 0x3FF) + 0xF) & !0xF, (w >> 16) & 0x1FF) } else { size_of(w) };
        format!("size {w}x{h}")
    };
    let parameter = || "parameter".to_string();
    match cmd {
        0x02 => match i {
            1 => format!("top left {}", xy(w & 0x01FF_03F0)),
            2 => size(w, true),
            _ => parameter(),
        },
        0x20..=0x3F => {
            let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
            for k in 0..if q { 4 } else { 3 } {
                let at = vertex_at(cmd, k);
                if g && k > 0 && i == at - 1 {
                    return colour(w);
                } else if i == at {
                    return format!("vertex {k} {}", xy(w));
                } else if t && i == at + 1 {
                    return match k {
                        0 => clut(w),
                        1 => {
                            let ((x, y), depth, _) = page_attr(w >> 16);
                            format!("{} + page ({x},{y}) {}", texcoord(w), ["4-bit", "8-bit", "15-bit"][depth as usize])
                        }
                        _ => texcoord(w),
                    };
                }
            }
            parameter()
        }
        0x40..=0x5F => {
            // flat: cmd, xy, xy, ...  Gouraud: cmd(colour), xy, colour, xy, ...
            if cmd & 0x10 == 0 {
                format!("vertex {} {}", i - 1, xy(w))
            } else if i % 2 == 1 {
                format!("vertex {} {}", i / 2, xy(w))
            } else {
                colour(w)
            }
        }
        0x60..=0x7F => {
            let t = cmd & 4 != 0;
            match i {
                1 => format!("vertex {}", xy(w)),
                2 if t => clut(w),
                _ if i == 2 + t as usize && (cmd >> 3) & 3 == 0 => size(w, false),
                _ => parameter(),
            }
        }
        0x80..=0x9F => match i {
            1 => format!("from {}", xy(w)),
            2 => format!("to {}", xy(w)),
            3 => size(w, false),
            _ => parameter(),
        },
        0xA0..=0xDF => match i {
            1 => format!("at ({},{})", w & 0x3FF, (w >> 16) & 0x1FF),
            2 => size(w, false),
            _ => parameter(),
        },
        _ => parameter(),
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
                format!("{} polyline from {}", attrs(g, false, cmd & 2 != 0), xy(words[1]))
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

    #[test]
    fn roles_name_each_word_as_far_as_it_has_arrived() {
        let quad = [0x2C80_8080, 0x0000_0000, 0x7FC0_0000, 0x0000_0040, 0x000A_0800];
        assert_eq!(roles(&quad), [
            "2C Flat textured quad", "vertex 0 (0,0)", "texcoord (0,0) + CLUT (0,511)",
            "vertex 1 (64,0)", "texcoord (0,8) + page (640,0) 4-bit",
        ]);
        let tri = [0x3000_00FF, 0x0000_0000, 0x0000_FF00];
        assert_eq!(roles(&tri), ["30 Gouraud triangle", "vertex 0 (0,0)", "colour 00FF00"]);
        assert_eq!(roles(&[0x0200_0000, 0x0010_0020, 0x0008_0010]), ["02 Fill", "top left (32,16)", "size 16x8"]);
        assert_eq!(roles(&[0x6500_0000, 0x0001_0002, 0x0003_0004, 0x0010_0008]),
                   ["65 Textured rectangle", "vertex (2,1)", "texcoord (4,0) + CLUT (48,0)", "size 8x16"]);
    }

    #[test]
    fn names_leave_out_the_coordinates() {
        assert_eq!(name(0x38), "Gouraud quad");
        assert_eq!(name(0x34), "Gouraud textured triangle");
        assert_eq!(name(0x02), "Fill");
        assert_eq!(name(0x78), "Rectangle 16x16");
        assert_eq!(name(0x7F), "Textured rectangle 16x16");
        assert_eq!(name(0x80), "VRAM copy");
        assert_eq!(name(0xA0), "CPU to VRAM");
        assert_eq!(name(0xC0), "VRAM to CPU");
        assert_eq!(name(0xE1), "Draw mode");
    }
}
