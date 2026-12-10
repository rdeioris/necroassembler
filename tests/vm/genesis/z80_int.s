; The Z80's interrupt (crates/necro-vm/tests/genesis_programs.rs): the VDP asserts the Z80's INT
; at the start of vertical blank and holds it for a while; the Z80 (mode 1) takes it at $0038 each
; time its interrupts are on and the line is held. The Z80 program (hand-assembled bytes below, the
; Z80 mnemonics in the comments) waits for one INT a frame and counts the interrupts it takes
; then (E, incremented by the handler at $0038, `INC E; JP (HL)`, HL picking how the handler
; goes on). $FF0010 holds the count of each check, a byte each:
;
;  1  from HALT, the handler `INC E; JP (HL); EI; RET` (35 T-states with the 13 of the
;     interrupt's acknowledge): it takes the INT again each time it returns, while INT is held,
;     so the count measures how long the line is held
;  2  the same with 6 NOPs before the EI (59 T-states)
;  3  with 12 NOPs (83 T-states)
;  4  from HALT, the handler `INC E; JP (HL); RET` (interrupts left off), then `EI; DI` over and
;     over: an interrupt is taken only after the instruction that follows EI, so none is (1)
;  5  the same with `EI; NOP; DI`: taken after each NOP while INT is held
;  6  interrupts off for about 560 T-states after the first is taken, then on: INT is over (1)
;  7  off for about 50 T-states, then on: INT is still held, and taken once more (2)
;
; The 68000 starts the Z80 in the first frame, waits for 7 vertical blanks and about 20 lines
; more, and copies the Z80's $1000-$101F there. $FF0000 holds $600D, or the number of the first
; check that failed:
;
;  1  the Z80 finished ($A5 at its $1010)

RESULT          equ     $FF0000
COPY            equ     $FF0010                 ; the Z80's $1000-$101F
BUSREQ          equ     $A11100
RESET           equ     $A11200
Z80_RAM         equ     $A00000
VDP_CTRL        equ     $C00004
VDP_HV          equ     $C00008

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM Z80 INT"

start:          move.w  #$2700,sr               ; the 68000 takes no interrupt
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_CTRL,a1
                lea     VDP_HV,a2
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8124,(a1)             ; reg 1: display off, VINT on, V28
                move.w  #$8C81,(a1)             ; reg 12: H40

                move.w  #$0100,BUSREQ           ; the bus, with the Z80 out of reset
                move.w  #$0100,RESET
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                lea     z80_code(pc),a0
                lea     Z80_RAM,a3
                move.w  #z80_end-z80_code-1,d1
.load:          move.b  (a0)+,(a3)+
                dbra    d1,.load
                lea     Z80_RAM+$1000,a3        ; the results' area, cleared
                moveq   #32-1,d1
.clear:         clr.b   (a3)+
                dbra    d1,.clear
                move.w  #$0000,RESET            ; reset, and the Z80 starts again at $0000
                moveq   #64,d1
.hold:          dbra    d1,.hold
                move.w  #$0100,RESET
                move.w  #$0000,BUSREQ

                moveq   #7-1,d6                 ; 7 vertical blanks: line 224, V counter E0h
.frame:         cmp.b   #$E0,(a2)
                beq.s   .frame
.vblank:        cmp.b   #$E0,(a2)
                bne.s   .vblank
                dbra    d6,.frame
                move.w  #1000-1,d0              ; about 20 lines
.later:         dbra    d0,.later

                moveq   #1,d7                   ; check 1
                move.w  #$0100,BUSREQ
.grant2:        btst    #0,BUSREQ
                bne.s   .grant2
                lea     Z80_RAM+$1000,a0
                lea     COPY,a3
                moveq   #32-1,d1
.copy:          move.b  (a0)+,(a3)+
                dbra    d1,.copy
                move.w  #$0000,BUSREQ
                cmp.b   #$A5,COPY+$10
                bne.s   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

; =============================================================================================
; The Z80 program, copied to Z80 address $0000 (the address of each line is in its comment).
; =============================================================================================
z80_code:
                dc.b    $F3                     ; $0000 start: DI
                dc.b    $ED,$56                 ; $0001 IM 1
                dc.b    $31,$00,$1F             ; $0003 LD SP,$1F00
                dc.b    $DD,$21,$00,$10         ; $0006 LD IX,$1000                 the results
                dc.b    $C3,$3A,$00             ; $000A JP main
                dcb.b   43,0                    ; up to $0038
                dc.b    $1C                     ; $0038 irq: INC E                  counts the interrupts taken
                dc.b    $E9                     ; $0039 JP (HL)                     the rest of the handler: a chain below
                dc.b    $21,$AB,$00             ; $003A main: LD HL,chain0          check 1: the handler is INC E, JP (HL), EI, RET
                dc.b    $CD,$8B,$00             ; $003D CALL measure
                dc.b    $21,$A5,$00             ; $0040 LD HL,chain6                check 2: 6 NOPs more
                dc.b    $CD,$8B,$00             ; $0043 CALL measure
                dc.b    $21,$9F,$00             ; $0046 LD HL,chain12               check 3: 12 NOPs more
                dc.b    $CD,$8B,$00             ; $0049 CALL measure
                dc.b    $21,$AD,$00             ; $004C LD HL,no_ei                 checks 4-7: the handler is INC E, JP (HL), RET
                dc.b    $CD,$9A,$00             ; $004F CALL wait_int               check 4: EI; DI over and over while INT is held
                dc.b    $06,$64                 ; $0052 LD B,100
                dc.b    $FB                     ; $0054 ei_di: EI
                dc.b    $F3                     ; $0055 DI
                dc.b    $10,$FC                 ; $0056 DJNZ ei_di
                dc.b    $CD,$94,$00             ; $0058 CALL record
                dc.b    $CD,$9A,$00             ; $005B CALL wait_int               check 5: EI; NOP; DI over and over
                dc.b    $06,$64                 ; $005E LD B,100
                dc.b    $FB                     ; $0060 ei_nop: EI
                dc.b    $00                     ; $0061 NOP
                dc.b    $F3                     ; $0062 DI
                dc.b    $10,$FB                 ; $0063 DJNZ ei_nop
                dc.b    $CD,$94,$00             ; $0065 CALL record
                dc.b    $CD,$9A,$00             ; $0068 CALL wait_int               check 6: interrupts off for about 560 T-states, then on
                dc.b    $06,$28                 ; $006B LD B,40
                dc.b    $10,$FE                 ; $006D off: DJNZ off
                dc.b    $FB                     ; $006F EI
                dc.b    $06,$64                 ; $0070 LD B,100
                dc.b    $10,$FE                 ; $0072 on: DJNZ on
                dc.b    $F3                     ; $0074 DI
                dc.b    $CD,$94,$00             ; $0075 CALL record
                dc.b    $CD,$9A,$00             ; $0078 CALL wait_int               check 7: interrupts off for about 50 T-states, then on
                dc.b    $FB                     ; $007B EI
                dc.b    $06,$64                 ; $007C LD B,100
                dc.b    $10,$FE                 ; $007E on2: DJNZ on2
                dc.b    $F3                     ; $0080 DI
                dc.b    $CD,$94,$00             ; $0081 CALL record
                dc.b    $3E,$A5                 ; $0084 LD A,$A5
                dc.b    $32,$10,$10             ; $0086 LD ($1010),A                done
                dc.b    $18,$FE                 ; $0089 done: JR done
                dc.b    $1E,$00                 ; $008B measure: LD E,0
                dc.b    $FB                     ; $008D EI
                dc.b    $76                     ; $008E HALT
                dc.b    $06,$00                 ; $008F LD B,0
                dc.b    $10,$FE                 ; $0091 wait: DJNZ wait
                dc.b    $F3                     ; $0093 DI
                dc.b    $DD,$73,$00             ; $0094 record: LD (IX+0),E
                dc.b    $DD,$23                 ; $0097 INC IX
                dc.b    $C9                     ; $0099 RET
                dc.b    $1E,$00                 ; $009A wait_int: LD E,0
                dc.b    $FB                     ; $009C EI
                dc.b    $76                     ; $009D HALT
                dc.b    $C9                     ; $009E RET
                dc.b    $00                     ; $009F chain12: NOP
                dc.b    $00                     ; $00A0 NOP
                dc.b    $00                     ; $00A1 NOP
                dc.b    $00                     ; $00A2 NOP
                dc.b    $00                     ; $00A3 NOP
                dc.b    $00                     ; $00A4 NOP
                dc.b    $00                     ; $00A5 chain6: NOP
                dc.b    $00                     ; $00A6 NOP
                dc.b    $00                     ; $00A7 NOP
                dc.b    $00                     ; $00A8 NOP
                dc.b    $00                     ; $00A9 NOP
                dc.b    $00                     ; $00AA NOP
                dc.b    $FB                     ; $00AB chain0: EI
                dc.b    $C9                     ; $00AC RET
                dc.b    $C9                     ; $00AD no_ei: RET
z80_end:
                even
