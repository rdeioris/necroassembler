; The FM sound unit (crates/necro-vm/tests/sms_sound.rs): the detection through the audio control
; port $F2 as SMS Power's FM Chip Detection page does it, then, with the unit found, a piano note
; on channel 1 and the rhythm section's bass drum, snare and hi-hat, with the PSG and the FM both
; heard; without it, a PSG tone only. $C000-$C001 hold $600D (little-endian: $0D, $60) once
; everything is written, or the number of the first check that failed in $C000 with $00 in $C001.
;
;  $C002  1 if the FM unit was found, 0 if not
;  $C003  $F2 read back after the detection wrote its result there (FM only), masked to bits 1-0
;
;  1  with the unit, $F2 reads back 3 after 3 is written
;
;   necro -t sms -o fm.sms tests/vm/sms/fm.s

RESULT  = $C000                 ; 2 bytes
HAS_FM  = $C002
F2_BACK = $C003

FM_ADDR = $F0
FM_DATA = $F1
AUDIO   = $F2
MEMCTL  = $3E
MEM_ON  = $AB                   ; the cartridge, the RAM and the I/O chip enabled
IO_OFF  = MEM_ON | %00000100    ; the I/O chip disabled

.org $0 $7FFF
.cartridge

        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $66
        RETN

main:
        XOR A
        LD (F2_BACK),A
        CALL detect
        LD (HAS_FM),A

        LD A,$9F                ; the PSG: tone 0 period $0FE (about 440 Hz) at volume 0
        OUT (PSG),A
        LD A,$8E
        OUT (PSG),A
        LD A,$0F
        OUT (PSG),A
        LD A,$90
        OUT (PSG),A

        LD A,(HAS_FM)
        OR A
        JR Z,pass

        LD A,3                  ; the PSG and the FM
        OUT (AUDIO),A
        IN A,(AUDIO)
        AND %00000011
        LD (F2_BACK),A
        LD D,1                  ; check 1
        CP 3
        JR NZ,fail

        LD HL,piano
        LD B,3
        CALL fm_writes
        CALL wait
        LD HL,rhythm
        LD B,5
        CALL fm_writes
        CALL wait
        LD HL,rhythm_off        ; the keys up, then the snare and the hi-hat again
        LD B,2
        CALL fm_writes
        CALL wait

pass:   LD HL,$600D
        LD (RESULT),HL
.halt:  JR .halt

fail:   LD A,D
        LD (RESULT),A
        XOR A
        LD (RESULT+1),A
.halt:  JR .halt

; A = 1 if the FM unit answers: with the I/O chip disabled, 0 and 1 are written to $F2 in turn
; seven times and each read, masked to bits 2-0, must give back what was written. The result is
; left in $F2 (1: the FM only) and the I/O chip enabled again.
detect:
        LD A,IO_OFF
        OUT (MEMCTL),A
        LD BC,$0700             ; B the passes, C the matches
.loop:  LD A,B
        AND 1
        LD E,A
        OUT (AUDIO),A
        IN A,(AUDIO)
        AND %00000111
        CP E
        JR NZ,.next
        INC C
.next:  DJNZ .loop
        LD A,C
        CP 7
        LD A,0
        JR NZ,.done
        INC A
.done:  OUT (AUDIO),A
        LD E,A
        LD A,MEM_ON
        OUT (MEMCTL),A
        LD A,E
        RET

; B register/value pairs from HL written to the YM2413, each write followed by more than the 84
; T-states the manual asks for after a data write.
fm_writes:
        LD A,(HL)
        OUT (FM_ADDR),A
        INC HL
        LD A,(HL)
        OUT (FM_DATA),A
        INC HL
        PUSH BC
        LD B,8                  ; 7 x 13 + 8 = 99 T-states
.wait:  DJNZ .wait
        POP BC
        DJNZ fm_writes
        RET

; About 36,400 T-states (10 ms).
wait:
        LD BC,1400
.loop:  DEC BC
        LD A,B
        OR C
        JR NZ,.loop
        RET

; Channel 1: F-number $122 at block 4 (A4), the piano at volume 0, keyed on.
piano:
        .db $10, $22
        .db $30, $30
        .db $20, %00011001

; Rhythm mode: the volumes (BD 0; HH 2, SD 0; TOM 4, TCY 4), its channels' frequencies, then the
; bass drum, the snare and the hi-hat keyed.
rhythm:
        .db $36, $00
        .db $37, $20
        .db $38, $44
        .db $16, $20
        .db $0E, %00111001

rhythm_off:
        .db $0E, %00100000
        .db $0E, %00101001
