//! The Mega Drive's lanes, in display order: the 68000 and its bus first, then the VDP, the Z80,
//! the sound chips, the audio and the pad. `bus`, `IRQ` and `pad` are shared with the PlayStation. The `Z80`
//! lane has a run per Z80 instruction, its stops for the bus request and its bank window's waits,
//! and points for its interrupts, bus requests, resets and bank writes.

use crate::Lane;

/// The Mega Drive's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::M68k,
        Lane::Bus,
        Lane::Wait,
        Lane::Exception,
        Lane::Irq,
        Lane::Vdp,
        Lane::Slots,
        Lane::Fifo,
        Lane::VdpDma,
        Lane::Line,
        Lane::Z80,
        Lane::Ym,
        Lane::Psg,
        Lane::Audio,
        Lane::Pad,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifteen_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(names.len(), 15);
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 15, "{names:?}");
        assert_eq!(names[0], "68k");
        assert_eq!(names[names.len() - 3..], ["PSG", "Audio", "pad"]);
    }
}
