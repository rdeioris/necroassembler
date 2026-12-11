; The 3-button pad in port 1 (crates/necro-vm/tests/genesis_programs.rs): the test presses Up, B and
; Start through Machine::input before the first clock. The program drives TH (bit 6 of port 1,
; an output) high and low and keeps what each read of the data register answered, bits 5-0 only:
;
;   $FF0002  TH high: C B Right Left Down Up, active low   -> $2E (B and Up pressed)
;   $FF0003  TH low:  Start A 0 0 Down Up, active low      -> $12 (Start and Up pressed)
;   $FF0004  port 2, nothing plugged in                    -> $3F
;   $FF0000  $600D when the control register read back what was written

RESULT          equ     $FF0000
PORT1_DATA      equ     $A10003
PORT2_DATA      equ     $A10005
PORT1_CTRL      equ     $A10009

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM PAD"

start:          move.w  #$2700,sr
                move.b  #$40,PORT1_CTRL         ; TH is an output, the rest inputs
                moveq   #1,d7
                cmp.b   #$40,PORT1_CTRL
                bne.s   fail

                move.b  #$40,PORT1_DATA         ; TH high
                move.b  PORT1_DATA,d0
                and.b   #$3F,d0
                move.b  d0,$FF0002

                move.b  #$00,PORT1_DATA         ; TH low
                move.b  PORT1_DATA,d0
                and.b   #$3F,d0
                move.b  d0,$FF0003

                move.b  PORT2_DATA,d0
                and.b   #$3F,d0
                move.b  d0,$FF0004

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault
