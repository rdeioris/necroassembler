//! Runs tests/vm/psx/*.s on the machine: each program checks itself and writes 600Dh, or the
//! number of the first failing check, to 801F0000h.

mod common;

use common::{assemble, result, PASS};
use necro_vm::psx::Psx;
use necro_vm::Timeline;

fn check(name: &str) {
    let exe = assemble(&format!("tests/vm/psx/{name}.s"));
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    for _ in 0..200 {
        if let Some(s) = t.run(100_000) {
            panic!("{name}: stopped at cycle {}: {s:?}", t.cycle());
        }
        if result(&t.m) != 0 {
            break;
        }
    }
    assert_eq!(result(&t.m), PASS, "{name}: check {} failed (cycle {})", result(&t.m), t.cycle());
}

#[test]
fn cpu() {
    check("cpu");
}

#[test]
fn exceptions() {
    check("exceptions");
}

#[test]
fn irq_timers() {
    check("irq_timers");
}

#[test]
fn dma() {
    check("dma");
}

#[test]
fn gpu() {
    check("gpu");
}

#[test]
fn gpu_dma() {
    check("gpu_dma");
}

#[test]
fn gte() {
    check("gte");
}

#[test]
fn spu() {
    check("spu");
}
