; Shared by the tests/vm/nes programs, which tools/vm/compare.py --target nes runs in necro-vm and
; in MAME and whose 2 KB of RAM it compares. Included right after `.org $C000`; the including
; program defines `main` (jumped to once the PPU has warmed up), `nmi` and `irq`.
;
; Each program measures something timing-sensitive, stores the results from $0300 on and ends at
; `finish`, which writes $A5 to DONE and spins: the RAM is the same however long it is run after.
; The measurements start from `sync`, which lines the CPU up with the vertical blank to the dot,
; and use only the routines in the timed page below, whose cycle counts are exact (none of their
; branches crosses a page).
;
; Cycle times in the comments: T is the cycle of sync's last $2002 read, the first read that sees
; the vertical blank flag: it starts on the dot the flag rises on (or the first dot such a read
; sees it set, if a read on that dot doesn't), and every frame later (rendering off) the flag rises
; 29780 2/3 cycles later again: a read in cycle T + 29781 starts one dot after it.

sync_n  = $00                   ; frames sync's fine loops took (cleared by finish: it depends on the power-on)
sweep   = $01                   ; the measurement being made: an index into the program's tables
DONE    = $07FF                 ; $A5 once the results are all stored
RESULTS = $0300

; Power-on: $07F0-$07FE are cleared here (power.s keeps its power-on values there and enters at
; init instead), then init clears the rest of the RAM.
reset:
    LDA #0
    LDX #14
.keep:
    STA $07F0,X
    DEX
    BPL .keep

; IRQs masked, the frame counter's IRQ inhibited, the stack at $01FF, NMIs and rendering off, the
; APU's channels and the DMC's IRQ off; RAM $0000-$07EF cleared; then two vertical blanks, after
; which the PPU takes register writes.
init:
    SEI
    CLD
    LDX #$40
    STX JOY2
    LDX #$FF
    TXS
    INX
    STX PPUCTRL
    STX PPUMASK
    STX DMC_FREQ
    STX SND_CHN
    TXA
.clear:
    STA $0000,X
    STA $0100,X
    STA $0200,X
    STA $0300,X
    STA $0400,X
    STA $0500,X
    STA $0600,X
    CPX #$F0
    BCS .high
    STA $0700,X
.high:
    INX
    BNE .clear
    BIT PPUSTATUS
.vbl1:
    BIT PPUSTATUS
    BPL .vbl1
.vbl2:
    BIT PPUSTATUS
    BPL .vbl2
    JMP main

; The end: sync_n cleared (how many frames the syncs took depends on where the PPU started), DONE =
; $A5, and spin.
finish:
    LDA #0
    STA sync_n
    LDA #$A5
    STA DONE
.spin:
    JMP .spin

; Fills the PPU's $2000-$2FFF (the four nametables and their attribute tables, whatever the
; mirroring) with A. Rendering must be off.
fill_nametables:
    LDX #$20
    STX PPUADDR
    LDX #$00
    STX PPUADDR
    LDY #16
.fill:
    STA PPUDATA
    INX
    BNE .fill
    DEY
    BNE .fill
    RTS

; ----------------------------------------------------------------------------------------------
; The timed page. Cycle counts include the JSR (6) and the RTS (6).
; ----------------------------------------------------------------------------------------------
.align 256

; 5 * X + 11 cycles (X = 1-255; X = 0 is 256). X ends 0.
wait_x:
    DEX
    BNE wait_x
    RTS

; 1283 * Y + 11 cycles (Y = 1-255). X and Y end 0.
wait_y:
    LDX #253
    JSR wait_x                  ; 1276
    DEY
    BNE wait_y
    RTS

; 31 + (A & 15) cycles: each of A's low four bits adds its weight through a taken branch.
dfrac:
    LSR A
    BCS .b0                     ; bit 0: 3 cycles instead of 2
.b0:
    LSR A
    BCC .b1                     ; bit 1 clear: 3 cycles
    BCS .b1                     ; set: 2 + 3
.b1:
    LSR A
    BCC .b2                     ; bit 2 clear: 3 cycles
    NOP                         ; set: 2 + 2 + 3
    BCS .b2
.b2:
    LSR A
    BCC .b3                     ; bit 3 clear: 3 cycles
    NOP                         ; set: 2 + 2 + 2 + 2 + 3
    NOP
    NOP
    BCS .b3
.b3:
    RTS

; Lines the CPU up with the vertical blank. A coarse loop waits for the flag to read set (the read
; lands 0-6 cycles after it rose). Then a loop of exactly 29780 cycles, a frame less 2/3 of a cycle
; (2 dots), reads it again each frame, each read 2 dots earlier in the frame than the last, until
; one reads it clear: that read was 1 or 2 dots before the flag rose (a read on the dot before
; stops it rising that frame: it reads clear either way). Then one of 29781 cycles, 1 dot later each
; frame (the first 2 dots earlier still), until a read sees it set: that one (cycle T) starts on the
; first dot a read sees the flag on. Returns at T + 9; sync_n counts both loops' frames. Rendering
; must be off (a frame of 341 x 262 dots).
sync:
    LDA #0
    STA sync_n
    BIT PPUSTATUS
.coarse:
    BIT PPUSTATUS
    BPL .coarse
.early:
    LDY #23
    JSR wait_y                  ; 29520
    LDX #45
    JSR wait_x                  ; 236
    NOP
    NOP
    NOP
    NOP
    INC sync_n                  ; 5
    BIT PPUSTATUS               ; reads on its 4th cycle
    BMI .early                  ; 2 + 29520 + 2 + 236 + 8 + 5 + 4 + 3 = 29780
.late:
    LDY #23
    JSR wait_y                  ; 29520
    LDX #45
    JSR wait_x                  ; 236
    NOP
    NOP
    NOP
    BIT sync_n                  ; 3
    INC sync_n                  ; 5
    BIT PPUSTATUS
    BPL .late                   ; 2 + 29520 + 2 + 236 + 9 + 5 + 4 + 3 = 29781 (29780 from .early)
    RTS

; The polls: X counts 9-cycle rounds until a read sees the flag. With the JSR starting at cycle S,
; round k reads at S + 13 + 9 * (k - 1) (poll_overflow: S + 15 + 9 * (k - 1)).
; The vertical blank flag ($2002 bit 7).
poll_vbl:
    LDX #0
.round:
    INX
    BIT PPUSTATUS
    BPL .round
    RTS

; Sprite 0 hit ($2002 bit 6).
poll_hit:
    LDX #0
.round:
    INX
    BIT PPUSTATUS
    BVC .round
    RTS

; Sprite overflow ($2002 bit 5).
poll_overflow:
    LDA #$20
    LDX #0
.round:
    INX
    BIT PPUSTATUS
    BEQ .round
    RTS

; The frame interrupt flag ($4015 bit 6; reading clears it).
poll_frame_irq:
    LDX #0
.round:
    INX
    BIT SND_CHN
    BVC .round
    RTS
