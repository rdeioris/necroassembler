; The sound's levels, for tools/vm/compare.py --wav (Task 14 settled timing.rs's sound estimates
; with it): a run of segments, each half a second of one sound and a sixth of a second of silence
; after it, to be measured in each machine's recording. The 68000 holds the Z80's bus and drives
; the YM2612 and the PSG itself; the vertical blank interrupt counts the frames. Nothing is
; checked here: $FF0000 holds $600D when the last segment is over. Recorded with compare.py --wav
; --frames 900, which exits 1 only because BlastEm's 900-frame trace ends partway round a loop
; (its memories match both references'): not a regression.
;
;  0  a sync beep: the PSG's tone 0 at 200 Hz, volume 0 (loudest), for 10 frames; the segments
;     are timed from its start
;  1  the DAC: a 200 Hz square between $00 and $FF, with channel 6's pan as it powers on ($B6
;     not written yet)
;  2  the same with $B6 = $C0 (left and right)
;  3  the DAC between $80 and $81 (a step above zero)
;  4  between $7F and $80 (the step across zero: the ladder's gap)
;  5  between $7E and $7F (a step below zero)
;  6  between $60 and $A0
;  7  between $00 and $FF with $B6 = $80: left only (does the right side carry the ladder?)
;  8  the PSG's tone 0 at 200 Hz (period 559), volume 0: its level against the DAC's
;  9  tone 0 at period 0, its volume switched between 0 and 15 at 200 Hz (period 0's output)
; 10  the same at period 1
; 11  FM: channel 1, algorithm 7, operator 4 alone at full level, 440 Hz, AM off
; 12  the same with AM on and AMS 3, the LFO off ($22 = 0)
; 13  the same with the LFO on at its slowest (3.98 Hz), for a second
; 14  the LFO off again ($22 = 0), the tone held
; 15  channel 3 in CSM mode, timer A loaded (every 100 samples) but not enabled ($27 = $81)
; 16  the same with timer A enabled ($27 = $85)
; 17  the F-number's high byte latch: channel 2 set up as channel 1, $A5 = $2C (channel 2: block
;     5), then $A4 = $1C (channel 1: block 3), then $A1 (channel 2's low byte): 880 Hz if each
;     register has its own latch, 220 Hz if the two share one
; 18  PM: channel 1 at F-number 2047, block 6 (3327 Hz), FMS 7, the LFO at its slowest, for a
;     second
; 19  the same at F-number 1024, block 7 (3329 Hz), where PM can't carry the F-number past 11 bits

RESULT          equ     $FF0000
FRAMES          equ     $FF0002                 ; the vertical blanks so far
BUSREQ          equ     $A11100
RESET           equ     $A11200
YM              equ     $A04000
PSG_PORT        equ     $C00011
VDP_CTRL        equ     $C00004

SEGMENT         equ     30                      ; frames
GAP             equ     10
HALF            equ     1910                    ; delay loops (10 clocks each) for half of 200 Hz

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank                  ; $78: level 6
                dcb.l   33, fault
                .cartridge
                .cartridge_title "NECRO VM SOUND LEVELS"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                move.w  #$8004,VDP_CTRL         ; reg 0: HINT off
                move.w  #$8124,VDP_CTRL         ; reg 1: display off, VINT on, V28
                clr.w   RESULT
                clr.w   FRAMES
                lea     PSG_PORT,a3
                move.b  #$9F,(a3)               ; the PSG's four channels silent
                move.b  #$BF,(a3)
                move.b  #$DF,(a3)
                move.b  #$FF,(a3)
                move.w  #$0100,BUSREQ           ; the Z80's bus, the Z80 and the YM2612 out of reset
                move.w  #$0100,RESET
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                lea     YM,a4
                move.w  #$2500,sr               ; the vertical blank interrupt on

                bsr     next_frame
                move.w  #559,d2                 ; 0: the sync beep
                moveq   #10,d6
                bsr     psg_tone
                moveq   #GAP,d6
                bsr     wait

                move.w  #$2B80,d0               ; DAC on
                bsr     ym0
                move.w  #$00FF,d2               ; 1: $00/$FF, the pan as it powers on
                bsr     dac_segment
                move.w  #$B6C0,d0               ; 2: $B6 = $C0
                bsr     ym1
                move.w  #$00FF,d2
                bsr     dac_segment
                move.w  #$8081,d2               ; 3
                bsr     dac_segment
                move.w  #$7F80,d2               ; 4
                bsr     dac_segment
                move.w  #$7E7F,d2               ; 5
                bsr     dac_segment
                move.w  #$60A0,d2               ; 6
                bsr     dac_segment
                move.w  #$B680,d0               ; 7: left only
                bsr     ym1
                move.w  #$00FF,d2
                bsr     dac_segment
                move.w  #$B6C0,d0
                bsr     ym1
                move.w  #$2B00,d0               ; DAC off
                bsr     ym0

                move.w  #559,d2                 ; 8: the PSG's tone
                moveq   #SEGMENT,d6
                bsr     psg_tone
                moveq   #GAP,d6
                bsr     wait
                moveq   #0,d2                   ; 9: period 0, the volume switched
                bsr     psg_switched
                moveq   #1,d2                   ; 10: period 1
                bsr     psg_switched

                lea     fm_tone(pc),a0          ; 11: FM, AM off
                bsr     ym_list
                move.w  #$6C00,d0               ; op4: AM off, D1R 0
                bsr     ym0
                bsr     fm_segment
                move.w  #$6C80,d0               ; 12: AM on, the LFO off
                bsr     ym0
                bsr     fm_segment
                move.w  #$6C80,d0               ; 13: the LFO on, 3.98 Hz, for a second
                bsr     ym0
                move.w  #$2208,d0
                bsr     ym0
                move.w  #$28F0,d0
                bsr     ym0
                moveq   #2*SEGMENT,d6
                bsr     wait
                move.w  #$2200,d0               ; 14: the LFO off again, the tone held
                bsr     ym0
                moveq   #SEGMENT,d6
                bsr     wait
                move.w  #$2800,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait

                lea     csm_tone(pc),a0         ; 15: CSM, timer A not enabled
                bsr     ym_list
                move.w  #$2781,d0
                bsr     ym0
                moveq   #SEGMENT,d6
                bsr     wait
                move.w  #$2700,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait
                move.w  #$2785,d0               ; 16: timer A enabled
                bsr     ym0
                moveq   #SEGMENT,d6
                bsr     wait
                move.w  #$2700,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait

                lea     fm_tone2(pc),a0         ; 17: the F-number latch
                bsr     ym_list
                move.w  #$A52C,d0
                bsr     ym0
                move.w  #$A41C,d0
                bsr     ym0
                move.w  #$A13B,d0
                bsr     ym0
                move.w  #$28F1,d0               ; channel 2 on
                bsr     ym0
                moveq   #SEGMENT,d6
                bsr     wait
                move.w  #$2801,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait

                move.w  #$B4C7,d0               ; 18: PM, FMS 7
                bsr     ym0
                move.w  #$A437,d0               ; block 6, F-number 2047
                bsr     ym0
                move.w  #$A0FF,d0
                bsr     ym0
                move.w  #$2208,d0
                bsr     ym0
                move.w  #$28F0,d0
                bsr     ym0
                moveq   #2*SEGMENT,d6
                bsr     wait
                move.w  #$2800,d0
                bsr     ym0
                move.w  #$2200,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait

                move.w  #$A43C,d0               ; 19: block 7, F-number 1024
                bsr     ym0
                move.w  #$A000,d0
                bsr     ym0
                move.w  #$2208,d0
                bsr     ym0
                move.w  #$28F0,d0
                bsr     ym0
                moveq   #2*SEGMENT,d6
                bsr     wait
                move.w  #$2800,d0
                bsr     ym0
                move.w  #$2200,d0
                bsr     ym0
                moveq   #GAP,d6
                bsr     wait

                move.w  #$600D,RESULT
.done:          bra.s   .done

; dac_segment: d2 = the two DAC values (high byte, low byte), a 200 Hz square for SEGMENT frames,
; then $80 (silence) for GAP frames.
dac_segment:    move.w  #$2A80,d0
                bsr     ym0                     ; leaves $2A latched at port 0
                move.w  FRAMES,d7
                add.w   #SEGMENT,d7
.square:        move.w  d2,d1
                lsr.w   #8,d1
                bsr.s   .write
                move.b  d2,d1
                bsr.s   .write
                cmp.w   FRAMES,d7
                bhi.s   .square
                moveq   #-128,d1                ; $80
                bsr.s   .write
                moveq   #GAP,d6
                bra     wait
.write:         btst    #7,(a4)
                bne.s   .write
                move.b  d1,1(a4)
                move.w  #HALF,d0
.delay:         dbra    d0,.delay
                rts

; psg_tone: d2 = tone 0's period, played at volume 0 for d6 frames.
psg_tone:       move.b  d2,d0
                andi.b  #$0F,d0
                ori.b   #$80,d0
                move.b  d0,(a3)
                move.w  d2,d0
                lsr.w   #4,d0
                move.b  d0,(a3)
                move.b  #$90,(a3)
                bsr.s   wait
                move.b  #$9F,(a3)
                rts

; psg_switched: d2 = tone 0's period; its volume switched between 0 and 15 at 200 Hz for SEGMENT
; frames, then GAP frames of silence.
psg_switched:   move.b  d2,d0
                andi.b  #$0F,d0
                ori.b   #$80,d0
                move.b  d0,(a3)
                move.w  d2,d0
                lsr.w   #4,d0
                move.b  d0,(a3)
                move.w  FRAMES,d7
                add.w   #SEGMENT,d7
.square:        move.b  #$90,(a3)
                move.w  #HALF,d0
.on:            dbra    d0,.on
                move.b  #$9F,(a3)
                move.w  #HALF,d0
.off:           dbra    d0,.off
                cmp.w   FRAMES,d7
                bhi.s   .square
                moveq   #GAP,d6
                bra.s   wait

; fm_segment: channel 1 keyed on for SEGMENT frames, then off for GAP frames.
fm_segment:     move.w  #$28F0,d0
                bsr.s   ym0
                moveq   #SEGMENT,d6
                bsr.s   wait
                move.w  #$2800,d0
                bsr.s   ym0
                moveq   #GAP,d6
                ; falls through

; wait: d6 = frames to wait.
wait:           move.w  FRAMES,d7
                add.w   d6,d7
.wait:          cmp.w   FRAMES,d7
                bhi.s   .wait
                rts

next_frame:     moveq   #1,d6
                bra.s   wait

; ym0, ym1: d0 = register (high byte) and value (low byte), written to port 0 or port 1.
ym0:            btst    #7,(a4)
                bne.s   ym0
                move.w  d0,-(sp)
                move.b  (sp)+,(a4)              ; the register
.busy:          btst    #7,(a4)
                bne.s   .busy
                move.b  d0,1(a4)
                rts
ym1:            btst    #7,(a4)
                bne.s   ym1
                move.w  d0,-(sp)
                move.b  (sp)+,2(a4)
.busy:          btst    #7,(a4)
                bne.s   .busy
                move.b  d0,3(a4)
                rts

; ym_list: a0 = a list of register, value words for port 0, ended by 0.
ym_list:        move.w  (a0)+,d0
                beq.s   .done
                bsr.s   ym0
                bra.s   ym_list
.done:          rts

vblank:         addq.w  #1,FRAMES
                rte
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

; Channel 1 (operator registers +0 op1, +4 op3, +8 op2, +12 op4): algorithm 7, operators 1-3
; silent, operator 4 at total level 0, multiple 1, attack 31, no decay, release 15; A4 (block 4,
; F-number 1083); AMS 3 and both sides.
fm_tone:        dc.w    $2200, $2700, $3001, $3401, $3801, $3C01
                dc.w    $407F, $447F, $487F, $4C00, $501F, $541F, $581F, $5C1F
                dc.w    $6000, $6400, $6800, $6C00, $7000, $7400, $7800, $7C00
                dc.w    $800F, $840F, $880F, $8C0F, $9000, $9400, $9800, $9C00
                dc.w    $B007, $B4F0, $A424, $A03B, 0
; Channel 2 the same (+1), with no frequency.
fm_tone2:       dc.w    $3101, $3501, $3901, $3D01
                dc.w    $417F, $457F, $497F, $4D00, $511F, $551F, $591F, $5D1F
                dc.w    $6100, $6500, $6900, $6D00, $7100, $7500, $7900, $7D00
                dc.w    $810F, $850F, $890F, $8D0F, $9100, $9500, $9900, $9D00
                dc.w    $B107, $B5C0, 0
; Channel 3 the same (+2), with its operator 4's own frequency ($A6, $A2: channel 3's own in CSM
; mode), and timer A at 924 (an overflow every 100 samples).
csm_tone:       dc.w    $3203, $3603, $3A03, $3E03
                dc.w    $427F, $467F, $4A7F, $4E00, $521F, $561F, $5A1F, $5E1F
                dc.w    $6200, $6600, $6A00, $6E00, $7200, $7600, $7A00, $7E00
                dc.w    $820F, $860F, $8A0F, $8E0F, $9200, $9600, $9A00, $9E00
                dc.w    $B207, $B6C0, $A624, $A23B, $24E7, $2500, 0
