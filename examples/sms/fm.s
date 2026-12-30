; FM: a looping tune on the YM2413 of the Japanese Master System's FM sound unit, with rhythm.
; The program first looks for the unit through the audio control port $F2. Found, it turns it on
; and plays three melodic channels (a vibraphone, a synth bass and an organ) over the rhythm
; section's bass drum, snare and hi-hat; not found, it says so and plays the same tune on the PSG.
; A meter per channel lights up when the channel is keyed.
;
;   necro -t sms -o fm.sms examples/sms/fm.s
;   necro-vm --target sms fm.sms --model sms1 --region japan --fm --frames 600 --wav fm.wav
;   necro-vm --target sms fm.sms --model sms2 --no-fm --frames 600 --wav psg.wav

; The FM unit answers on three ports:
;   $F0  address: the YM2413 register the next data write sets
;   $F1  data
;   $F2  audio control: bits 1-0 = 0 the PSG only (power on), 1 the FM only, 3 both
; The YM2413 needs time between writes: 12 Z80 cycles after an address write, 84 after a data
; write (fm_write waits more than that). Its registers:
;   $10-$18  channel 0-8: the F-number's low 8 bits
;   $20-$28  channel 0-8: bit 5 sustain, 4 key on, 3-1 the block (octave), 0 the F-number's bit 8
;   $30-$38  channel 0-8: bits 7-4 the instrument (1-15, 0 the user's), 3-0 the attenuation
;   $0E      bit 5 rhythm mode: channels 6-8 become five drums keyed by bits 4-0, BD SD TOM TCY HH
; A note sounds at F-number x 49716 / 2^(19 - block) Hz.

NAMES   = $3800
SAT     = $3F00
BAR     = 64                    ; tiles: the font is 0-58, then 4 solid tiles (colours 2-5)
TEMPO   = 8                     ; frames per step

FM_ADDR = $F0
FM_DATA = $F1
AUDIO   = $F2
MEMCTL  = $3E
MEM_ON  = $AB                   ; port $3E: the cartridge, the RAM and the I/O chip enabled
IO_OFF  = MEM_ON | %00000100    ; the I/O chip disabled

BD      = %00010000             ; the drums' bits in register $0E (and in the song)
SD      = %00001000
HH      = %00000001

; RAM
wait    = $C000                 ; frames until the next step
step    = $C001                 ; 0-31
has_fm  = $C002                 ; 1 if the FM unit was found
levels  = $C010                 ; loudness 0-63 of the three melodic channels, BD, SD and HH
decays  = $C016                 ; how much each one loses per frame

.org $0 $7FFF
.cartridge
.cartridge_region 3             ; a Japanese Master System: the console the FM unit was sold for

; ---------------------------------------------------------------- vectors
        DI
        IM 1
        LD SP,$DFF0
        JP main

.goto $38
        PUSH AF
        IN A,(VDPCTRL)
        POP AF
        EI
        RETI

.goto $66
        RETN

; ---------------------------------------------------------------- main
main:
        LD A,$9F                ; silence the PSG's four channels
        OUT (PSG),A
        LD A,$BF
        OUT (PSG),A
        LD A,$DF
        OUT (PSG),A
        LD A,$FF
        OUT (PSG),A

        CALL detect
        LD (has_fm),A

        CALL vdp_init
        XOR A
        OUT (VDPCTRL),A
        LD A,CMD_CRAM
        OUT (VDPCTRL),A
        LD HL,palette
        LD BC,32<<8 | VDPDATA
        OTIR

        LD HL,0
        CALL vram_write
        LD D,1
        CALL load_font
        LD HL,BAR*32            ; tiles 64-67: solid colours 2, 3, 4, 5
        CALL vram_write
        LD C,2
.solid: LD B,8
.srow:  LD A,C
        LD D,4
.plane: RRCA
        LD E,A
        SBC A,A
        OUT (VDPDATA),A
        LD A,E
        DEC D
        JR NZ,.plane
        DJNZ .srow
        INC C
        LD A,C
        CP 6
        JR NZ,.solid

        LD HL,texts
        CALL print_texts
        LD HL,fm_texts
        LD A,(has_fm)
        OR A
        JR NZ,.found
        LD HL,psg_texts
.found: CALL print_texts

        LD A,(has_fm)
        OR A
        JR Z,.nofm
        LD A,1                  ; the FM only: the PSG stays silent anyway
        OUT (AUDIO),A
        LD HL,fm_setup
        LD B,(fm_setup_end-fm_setup)/2
.setup: LD A,(HL)
        INC HL
        LD E,(HL)
        INC HL
        CALL fm_write
        DJNZ .setup
.nofm:
        LD HL,start_levels      ; all quiet, and how fast each meter falls
        LD DE,levels
        LD BC,12
        LDIR
        XOR A
        LD (step),A
        INC A
        LD (wait),A

        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off
        LD A,$E0                ; display and frame interrupt on
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT
        CALL draw               ; VRAM in the vertical blank
        CALL music              ; the sound chips at any time
        JR loop

; ---------------------------------------------------------------- the FM unit

; A = 1 if the FM unit answers (SMS Power's FM Chip Detection): with the I/O chip disabled, 0 and
; 1 are written to $F2 in turn seven times and each read, masked to bits 2-0, must give back what
; was written. Without the unit the port reads something else. $F2 is left at 0, the PSG only.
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
        XOR A
        OUT (AUDIO),A
        LD A,MEM_ON
        OUT (MEMCTL),A
        LD A,C
        CP 7
        LD A,0
        RET NZ
        INC A
        RET

; Writes E to YM2413 register A, then waits: 11 + 4 + 4 cycles from the address to the data,
; more than 84 from the data to whatever comes next.
fm_write:
        OUT (FM_ADDR),A
        NOP
        LD A,E
        OUT (FM_DATA),A
        PUSH BC
        LD B,6                  ; 5 x 13 + 8
.wait:  DJNZ .wait
        POP BC
        RET

fm_setup:
        .db $0E, %00100000      ; rhythm mode, no drum keyed
        .db $16, $20            ; the drums' pitches (channels 6-8), as Sega's games set them
        .db $17, $50
        .db $18, $C0
        .db $26, $05
        .db $27, $05
        .db $28, $01
        .db $36, $01            ; BD attenuation 1
        .db $37, $32            ; HH 3, SD 2
        .db $38, $FF            ; TOM and TCY unused: silent
        .db $30, $C1            ; channel 0: instrument 12, the vibraphone
        .db $31, $D0            ; channel 1: 13, the synth bass
        .db $32, $83            ; channel 2: 8, the organ, softer
fm_setup_end:

; ---------------------------------------------------------------- the sequencer

music:
        LD HL,wait
        DEC (HL)
        CALL Z,next_step

        LD HL,levels            ; fade: level -= decay, not below 0
        LD DE,decays
        LD B,6
.fade:  LD A,(DE)
        INC DE
        CPL
        INC A
        ADD A,(HL)
        JR C,.keep
        XOR A
.keep:  LD (HL),A
        INC HL
        DJNZ .fade

        LD A,(has_fm)           ; the FM's notes fade by themselves; the PSG's are faded here
        OR A
        RET NZ
        LD HL,levels            ; tones 0-2: attenuation = 15 - level / 4
        LD C,$90                ; tone 0's volume latch
        LD B,3
.tone:  LD A,(HL)
        INC HL
        CALL psg_volume
        LD A,C
        ADD A,$20
        LD C,A
        DJNZ .tone
        LD A,(HL)               ; the noise: the loudest of the three drums
        INC HL
        CP (HL)
        JR NC,.sd
        LD A,(HL)
.sd:    INC HL
        CP (HL)
        JR NC,.hh
        LD A,(HL)
.hh:    LD C,$F0                ; C = $F0, the noise's volume latch
                                ; fall through
; A = level 0-63, C = a volume latch
psg_volume:
        RRCA
        RRCA
        AND $0F
        XOR $0F
        OR C
        OUT (PSG),A
        RET

next_step:
        LD (HL),TEMPO
        LD A,(step)             ; HL = song + step * 4
        ADD A,A
        ADD A,A
        LD L,A
        LD H,0
        LD DE,song
        ADD HL,DE

        LD C,0                  ; the three melodic channels
.chan:  LD A,(HL)
        INC HL
        OR A
        CALL NZ,play_note
        INC C
        LD A,C
        CP 3
        JR NZ,.chan

        LD A,(HL)               ; the drums
        OR A
        CALL NZ,play_drums

        LD A,(step)
        INC A
        AND 31
        LD (step),A
        RET

; A = note (1-40, the index in notes), C = channel 0-2. Keeps HL and C.
play_note:
        PUSH HL
        ADD A,A
        ADD A,A
        LD E,A
        LD D,0
        LD HL,notes-4
        ADD HL,DE               ; HL = the note's PSG tone value, then its FM word
        LD A,(has_fm)
        OR A
        JR Z,.psg

        INC HL
        INC HL
        LD E,(HL)               ; the F-number's low 8 bits
        INC HL
        LD D,(HL)               ; the block and the F-number's bit 8
        LD A,$20                ; key off first, so the note starts again
        OR C
        PUSH DE
        LD E,D
        CALL fm_write
        POP DE
        LD A,$10
        OR C
        CALL fm_write           ; the F-number
        LD A,D
        OR %00010000            ; key on
        LD E,A
        LD A,$20
        OR C
        CALL fm_write
        JR .meter

.psg:   LD E,(HL)
        INC HL
        LD D,(HL)               ; DE = the 10-bit tone value
        LD A,C                  ; latch: %1 CC 0 DDDD
        RRCA
        RRCA
        RRCA
        OR $80
        LD B,A
        LD A,E
        AND $0F
        OR B
        OUT (PSG),A
        LD A,E
        LD B,4                  ; A = DE >> 4
.shift: SRL D
        RRA
        DJNZ .shift
        AND $3F
        OUT (PSG),A

.meter: LD HL,levels            ; the meter full
        LD B,0
        ADD HL,BC
        LD (HL),60
        POP HL
        RET

; A = the drums to hit, BD, SD and HH bits.
play_drums:
        LD D,A
        LD HL,levels+3          ; their meters
        BIT 4,D
        JR Z,.nobd
        LD (HL),60
.nobd:  INC HL
        BIT 3,D
        JR Z,.nosd
        LD (HL),56
.nosd:  INC HL
        BIT 0,D
        JR Z,.nohh
        LD (HL),40
.nohh:  LD A,(has_fm)
        OR A
        JR Z,.psg
        LD A,$0E                ; keys up, then the hits: a drum sounds as its bit goes to 1
        LD E,%00100000
        CALL fm_write
        LD A,D
        OR %00100000
        LD E,A
        LD A,$0E
        JP fm_write

.psg:   LD A,$E6                ; one noise channel: BD (white noise, clock / 2048) first,
        BIT 4,D                 ; then SD (/ 1024), then HH (/ 512)
        JR NZ,.noise
        LD A,$E5
        BIT 3,D
        JR NZ,.noise
        LD A,$E4
.noise: OUT (PSG),A
        RET

; ---------------------------------------------------------------- the meters

draw:
        LD HL,NAMES + (7*32+14)*2
        LD DE,levels
        LD C,BAR
        LD B,6
.meter: PUSH BC
        PUSH HL
        LD A,(DE)
        INC DE
        PUSH DE
        LD E,C
        CALL meter
        POP DE
        POP HL
        LD BC,2*32*2            ; two rows down
        ADD HL,BC
        POP BC
        LD A,C                  ; the next colour, the drums all the last
        CP BAR+3
        JR Z,.same
        INC C
.same:  DJNZ .meter
        RET

; HL = name table address, A = level 0-63, E = tile: 16 entries, level / 4 of them lit
meter:
        PUSH AF
        CALL vram_write
        POP AF
        RRCA
        RRCA
        AND $0F
        LD D,A                  ; lit
        LD B,16
.ent:   LD A,D
        OR A
        LD A,E
        JR NZ,.lit
        XOR A                   ; the space
        INC D                   ; keep D at 0
.lit:   DEC D
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        DJNZ .ent
        RET

; ---------------------------------------------------------------- VDP routines

vdp_registers:
        .db $04,CMD_REG|0
        .db $80,CMD_REG|1
        .db $FF,CMD_REG|2
        .db $FF,CMD_REG|3
        .db $FF,CMD_REG|4
        .db $FF,CMD_REG|5
        .db $FB,CMD_REG|6
        .db $00,CMD_REG|7
        .db $00,CMD_REG|8
        .db $00,CMD_REG|9
        .db $FF,CMD_REG|10
vdp_registers_end:

vdp_init:
        IN A,(VDPCTRL)
        LD HL,vdp_registers
        LD BC,(vdp_registers_end-vdp_registers)<<8 | VDPCTRL
        OTIR
        LD HL,0
        CALL vram_write
        LD BC,$4000
.clear: XOR A
        OUT (VDPDATA),A
        DEC BC
        LD A,B
        OR C
        JR NZ,.clear
        LD HL,SAT
        CALL vram_write
        LD A,$D0
        OUT (VDPDATA),A
        RET

vram_write:
        LD A,L
        OUT (VDPCTRL),A
        LD A,H
        OR CMD_VRAM
        OUT (VDPCTRL),A
        RET

print_texts:
.next:  LD E,(HL)
        INC HL
        LD D,(HL)
        INC HL
        LD A,D
        OR E
        RET Z
        EX DE,HL
        CALL vram_write
        EX DE,HL
.char:  LD A,(HL)
        INC HL
        OR A
        JR Z,.next
        SUB 32
        OUT (VDPDATA),A
        XOR A
        OUT (VDPDATA),A
        JR .char

load_font:
        LD HL,font
        LD BC,59*8
.row:   PUSH BC
        LD E,(HL)
        INC HL
        LD C,D
        LD B,4
.plane: XOR A
        RRC C
        JR NC,.zero
        LD A,E
.zero:  OUT (VDPDATA),A
        DJNZ .plane
        POP BC
        DEC BC
        LD A,B
        OR C
        JR NZ,.row
        RET


; ---------------------------------------------------------------- data

palette:
        ; background: 2 cyan, 3 orange, 4 green (the melodic channels), 5 pink (the drums)
        .db $10, $3F, $3C, $0B, $0C, $27, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $3F, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

start_levels:
        .db 0, 0, 0, 0, 0, 0
        .db 1, 2, 1, 6, 6, 8    ; per frame: the vibraphone, bass, organ, BD, SD, HH

; Each note's PSG tone value (3579545 / (32 x frequency)) and its YM2413 word: the F-number in
; bits 8-0 and the block in bits 11-9, so the high byte is register $2n's low bits.
notes:
        .dw 1017, $0522         ; A2: block 2, F-number 290
        .dw 960, $0533          ; A#2: block 2, F-number 307
        .dw 906, $0546          ; B2: block 2, F-number 326
        .dw 855, $0559          ; C3: block 2, F-number 345
        .dw 807, $056D          ; C#3: block 2, F-number 365
        .dw 762, $0583          ; D3: block 2, F-number 387
        .dw 719, $059A          ; D#3: block 2, F-number 410
        .dw 679, $05B3          ; E3: block 2, F-number 435
        .dw 641, $05CC          ; F3: block 2, F-number 460
        .dw 605, $05E8          ; F#3: block 2, F-number 488
        .dw 571, $0702          ; G3: block 3, F-number 258
        .dw 539, $0712          ; G#3: block 3, F-number 274
        .dw 508, $0722          ; A3: block 3, F-number 290
        .dw 480, $0733          ; A#3: block 3, F-number 307
        .dw 453, $0746          ; B3: block 3, F-number 326
        .dw 428, $0759          ; C4: block 3, F-number 345
        .dw 404, $076D          ; C#4: block 3, F-number 365
        .dw 381, $0783          ; D4: block 3, F-number 387
        .dw 360, $079A          ; D#4: block 3, F-number 410
        .dw 339, $07B3          ; E4: block 3, F-number 435
        .dw 320, $07CC          ; F4: block 3, F-number 460
        .dw 302, $07E8          ; F#4: block 3, F-number 488
        .dw 285, $0902          ; G4: block 4, F-number 258
        .dw 269, $0912          ; G#4: block 4, F-number 274
        .dw 254, $0922          ; A4: block 4, F-number 290
        .dw 240, $0933          ; A#4: block 4, F-number 307
        .dw 226, $0946          ; B4: block 4, F-number 326
        .dw 214, $0959          ; C5: block 4, F-number 345
        .dw 202, $096D          ; C#5: block 4, F-number 365
        .dw 190, $0983          ; D5: block 4, F-number 387
        .dw 180, $099A          ; D#5: block 4, F-number 410
        .dw 170, $09B3          ; E5: block 4, F-number 435
        .dw 160, $09CC          ; F5: block 4, F-number 460
        .dw 151, $09E8          ; F#5: block 4, F-number 488
        .dw 143, $0B02          ; G5: block 5, F-number 258
        .dw 135, $0B12          ; G#5: block 5, F-number 274
        .dw 127, $0B22          ; A5: block 5, F-number 290
        .dw 120, $0B33          ; A#5: block 5, F-number 307
        .dw 113, $0B46          ; B5: block 5, F-number 326
        .dw 107, $0B59          ; C6: block 5, F-number 345

N_A2    = 1                     ; the notes used, by their index in notes
N_C3    = 4
N_D3    = 6
N_E3    = 8
N_F3    = 9
N_G3    = 11
N_A3    = 13
N_B3    = 15
N_C4    = 16
N_D4    = 18
N_E4    = 20
N_F4    = 21
N_G4    = 23
N_A4    = 25
N_B4    = 27
N_C5    = 28
N_D5    = 30
N_E5    = 32
N_F5    = 33
N_G5    = 35
N_C6    = 40

; 32 steps, a bar of C, A minor, F and G: the vibraphone, the bass, the organ (0 = nothing new)
; and the drums
song:
        .db N_E5,N_C3,N_E4,BD|HH,  0,0,0,HH,  N_G5,0,0,SD|HH,  N_E5,N_C3,0,HH
        .db N_C5,N_G3,N_G4,BD|HH,  0,0,0,BD,  N_D5,N_C3,0,SD|HH,  N_E5,0,0,HH
        .db N_C5,N_A2,N_C4,BD|HH,  0,0,0,HH,  N_A4,0,0,SD|HH,  N_C5,N_A2,0,HH
        .db N_E5,N_E3,N_E4,BD|HH,  0,0,0,BD,  N_D5,N_A2,0,SD|HH,  N_C5,0,0,HH
        .db N_A4,N_F3,N_A3,BD|HH,  0,0,0,HH,  N_C5,0,0,SD|HH,  N_F5,N_F3,0,HH
        .db N_E5,N_C4,N_C4,BD|HH,  0,0,0,BD,  N_C5,N_F3,0,SD|HH,  N_A4,0,0,HH
        .db N_B4,N_G3,N_B3,BD|HH,  0,0,0,HH,  N_D5,0,0,SD|HH,  N_G5,N_G3,0,HH
        .db N_F5,N_D3,N_D4,BD|HH,  N_E5,0,0,BD,  N_D5,N_G3,0,SD|HH,  N_B4,N_D3,0,SD

texts:
        .dw NAMES + (2*32+7)*2
        .asciiz "FM: A YM2413 TUNE"
        .dw 0

fm_texts:
        .dw NAMES + (4*32+5)*2
        .asciiz "YM2413 FOUND: FM ONLY"
        .dw NAMES + (7*32+2)*2
        .asciiz "CH0 VIBES"
        .dw NAMES + (9*32+2)*2
        .asciiz "CH1 BASS"
        .dw NAMES + (11*32+2)*2
        .asciiz "CH2 ORGAN"
        .dw NAMES + (13*32+2)*2
        .asciiz "BASS DRUM"
        .dw NAMES + (15*32+2)*2
        .asciiz "SNARE"
        .dw NAMES + (17*32+2)*2
        .asciiz "HI-HAT"
        .dw NAMES + (21*32+3)*2
        .asciiz "RHYTHM MODE: CH 6-8 DRUMS"
        .dw 0

psg_texts:
        .dw NAMES + (4*32+3)*2
        .asciiz "NO FM UNIT: THE PSG PLAYS"
        .dw NAMES + (7*32+2)*2
        .asciiz "TONE 0"
        .dw NAMES + (9*32+2)*2
        .asciiz "TONE 1"
        .dw NAMES + (11*32+2)*2
        .asciiz "TONE 2"
        .dw NAMES + (13*32+2)*2
        .asciiz "NOISE BD"
        .dw NAMES + (15*32+2)*2
        .asciiz "NOISE SD"
        .dw NAMES + (17*32+2)*2
        .asciiz "NOISE HH"
        .dw NAMES + (21*32+3)*2
        .asciiz "SN76489: 3 SQUARES, 1 NOISE"
        .dw 0

; our own 5x7 font in 8x8 cells, ASCII 32 to 90
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $10, $10, $10, $00, $10, $00
        .db $28, $28, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $20, $00, $00, $00, $00, $00
        .db $08, $10, $20, $20, $20, $10, $08, $00
        .db $20, $10, $08, $08, $08, $10, $20, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $10, $10, $7C, $10, $10, $00, $00
        .db $00, $00, $00, $00, $30, $10, $20, $00
        .db $00, $00, $00, $7C, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $30, $30, $00
        .db $00, $04, $08, $10, $20, $40, $00, $00
        .db $38, $44, $4C, $54, $64, $44, $38, $00
        .db $10, $30, $10, $10, $10, $10, $38, $00
        .db $38, $44, $04, $08, $10, $20, $7C, $00
        .db $7C, $08, $10, $08, $04, $44, $38, $00
        .db $08, $18, $28, $48, $7C, $08, $08, $00
        .db $7C, $40, $78, $04, $04, $44, $38, $00
        .db $18, $20, $40, $78, $44, $44, $38, $00
        .db $7C, $04, $08, $10, $20, $20, $20, $00
        .db $38, $44, $44, $38, $44, $44, $38, $00
        .db $38, $44, $44, $3C, $04, $08, $30, $00
        .db $00, $30, $30, $00, $30, $30, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $7C, $00, $7C, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $04, $08, $10, $00, $10, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $44, $7C, $44, $44, $44, $00
        .db $78, $44, $44, $78, $44, $44, $78, $00
        .db $38, $44, $40, $40, $40, $44, $38, $00
        .db $78, $44, $44, $44, $44, $44, $78, $00
        .db $7C, $40, $40, $78, $40, $40, $7C, $00
        .db $7C, $40, $40, $78, $40, $40, $40, $00
        .db $38, $44, $40, $5C, $44, $44, $3C, $00
        .db $44, $44, $44, $7C, $44, $44, $44, $00
        .db $38, $10, $10, $10, $10, $10, $38, $00
        .db $1C, $08, $08, $08, $08, $48, $30, $00
        .db $44, $48, $50, $60, $50, $48, $44, $00
        .db $40, $40, $40, $40, $40, $40, $7C, $00
        .db $44, $6C, $54, $54, $44, $44, $44, $00
        .db $44, $44, $64, $54, $4C, $44, $44, $00
        .db $38, $44, $44, $44, $44, $44, $38, $00
        .db $78, $44, $44, $78, $40, $40, $40, $00
        .db $38, $44, $44, $44, $54, $48, $34, $00
        .db $78, $44, $44, $78, $50, $48, $44, $00
        .db $3C, $40, $40, $38, $04, $04, $78, $00
        .db $7C, $10, $10, $10, $10, $10, $10, $00
        .db $44, $44, $44, $44, $44, $44, $38, $00
        .db $44, $44, $44, $44, $44, $28, $10, $00
        .db $44, $44, $44, $54, $54, $54, $28, $00
        .db $44, $44, $28, $10, $28, $44, $44, $00
        .db $44, $44, $28, $10, $10, $10, $10, $00
        .db $7C, $04, $08, $10, $20, $40, $7C, $00
