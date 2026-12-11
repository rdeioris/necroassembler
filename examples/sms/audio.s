; Audio: a short looping tune on the SN76489 sound chip, with a level meter for each channel.
; Tone channel 0 plays an arpeggio, tone channel 1 the bass and the noise channel the drums; a
; sequencer called once a frame starts the notes and fades their volume. A sprite marks the step.
;
;   necro -t sms -o audio.sms examples/sms/audio.s

; The PSG is written through port $7F (PSG): no reads, no timing rules. Two kinds of byte:
;   latch  %1 CC T DDDD   channel CC (0-2 tone, 3 noise), T = 0 tone/noise or 1 volume, 4 bits
;   data   %0 - DDDDDD    the upper 6 bits of the last latched channel's 10-bit tone value
; A tone of value N sounds at 3579545 / (32 x N) Hz, so lower N = higher note (N up to 1023:
; nothing below 110 Hz). Volume is an attenuation: 0 is the loudest, 15 silence.

NAMES   = $3800
SAT     = $3F00
BAR     = 64                    ; tiles: the font is 0-58, then 3 solid tiles (colours 2, 3, 4)
MARK    = 67                    ; and the step marker (a sprite)
TEMPO   = 9                     ; frames per step

; RAM
wait    = $C000                 ; frames until the next step
step    = $C001                 ; 0-31
levels  = $C010                 ; loudness 0-63 of tone 0, tone 1 and noise (4 x the volume)
decays  = $C013                 ; how much each one loses per frame
stride  = $C016

.org $0 $7FFF
.cartridge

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
        LD A,$9F                ; silence all four channels first: the PSG's power-on state is
        OUT (PSG),A             ; undefined and it may be humming already
        LD A,$BF
        OUT (PSG),A
        LD A,$DF
        OUT (PSG),A
        LD A,$FF
        OUT (PSG),A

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
        LD HL,BAR*32
        CALL vram_write
        LD C,2                 ; tiles 64-66: solid colours 2, 3, 4 (see video.s)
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
        CP 5
        JR NZ,.solid
        LD HL,marker            ; tile 67 follows
        LD B,8
        LD DE,4
        CALL chunky_to_planar

        LD HL,texts
        CALL print_texts

        LD HL,levels            ; all quiet
        LD B,6
.zero:  LD (HL),0
        INC HL
        DJNZ .zero
        XOR A
        LD (step),A
        INC A
        LD (wait),A

        IN A,(VDPCTRL)          ; clear the frame interrupt flagged while the display was off:
                                ; with it pending, the interrupt would come at once, mid-picture
        LD A,$E0
        OUT (VDPCTRL),A
        LD A,CMD_REG|1
        OUT (VDPCTRL),A
        EI

loop:   HALT
        CALL draw               ; VRAM in the vertical blank
        CALL music              ; the PSG at any time
        JR loop

; ---------------------------------------------------------------- the sequencer

music:
        LD HL,wait
        DEC (HL)
        CALL Z,next_step

        ; fade: level -= decay, then volume = level / 4 and attenuation = 15 - volume
        LD HL,levels
        LD DE,decays
        LD BC,3<<8 | $90        ; B = 3 channels, C = latch for tone 0's volume (%1 00 1 0000)
.chan:  LD A,(DE)
        INC DE
        CPL
        INC A                   ; -decay
        ADD A,(HL)
        JR C,.keep              ; no borrow (a carry here): still positive
        XOR A
.keep:  LD (HL),A
        INC HL
        RRCA
        RRCA
        AND $0F                 ; volume 0-15
        XOR $0F                 ; attenuation = 15 - volume
        OR C
        OUT (PSG),A
        LD A,C
        ADD A,$20               ; next channel
        CP $D0                  ; tone 2 is not used: skip it to the noise channel ($F0)
        JR NZ,.nskip
        LD A,$F0
.nskip: LD C,A
        DJNZ .chan
        RET

next_step:
        LD (HL),TEMPO
        LD A,(step)             ; HL = song + step * 3
        LD L,A
        LD H,0
        LD D,H
        LD E,L
        ADD HL,HL
        ADD HL,DE
        LD DE,song
        ADD HL,DE

        LD A,(HL)               ; melody: tone 0
        INC HL
        OR A
        JR Z,.nomel
        LD C,$80                ; latch: channel 0, tone
        CALL set_tone
        LD A,60                 ; full volume, then a slow fade
        LD (levels+0),A
        LD A,2
        LD (decays+0),A
.nomel: LD A,(HL)               ; bass: tone 1
        INC HL
        OR A
        JR Z,.nobass
        LD C,$A0                ; channel 1, tone
        CALL set_tone
        LD A,56
        LD (levels+1),A
        LD A,1
        LD (decays+1),A
.nobass:
        LD A,(HL)               ; drum: 1 snare, 2 hi-hat
        OR A
        JR Z,.nodrum
        CP 1
        LD A,$E5                ; noise: %1 11 0 0 1 01: white noise, clock / 1024
        LD BC,60<<8 | 5         ; loud, fading fast
        JR Z,.snare
        LD A,$E4                ; white noise, clock / 512: higher
        LD BC,36<<8 | 9         ; quieter and shorter
.snare: OUT (PSG),A             ; writing the noise register also restarts its shift register
        LD A,B
        LD (levels+2),A
        LD A,C
        LD (decays+2),A
.nodrum:
        LD A,(step)
        INC A
        AND 31
        LD (step),A
        RET

; A = note (index in tones), C = the channel's tone latch ($80, $A0 or $C0)
set_tone:
        PUSH HL
        ADD A,A
        LD E,A
        LD D,0
        LD HL,tones-2           ; note 1 is the first entry
        ADD HL,DE
        LD E,(HL)
        INC HL
        LD D,(HL)               ; DE = the 10-bit tone value
        LD A,E
        AND $0F
        OR C
        OUT (PSG),A             ; latch byte: the low 4 bits
        LD A,E
        LD B,4                  ; A = DE >> 4
.shift: SRL D
        RRA
        DJNZ .shift
        AND $3F
        OUT (PSG),A             ; data byte: the upper 6 bits
        POP HL
        RET

; ---------------------------------------------------------------- the meters

draw:
        LD HL,NAMES + (8*32+10)*2
        LD A,(levels+0)
        LD E,BAR
        CALL meter
        LD HL,NAMES + (11*32+10)*2
        LD A,(levels+1)
        LD E,BAR+1
        CALL meter
        LD HL,NAMES + (14*32+10)*2
        LD A,(levels+2)
        LD E,BAR+2
        CALL meter

        LD HL,SAT               ; the marker under the step being played
        CALL vram_write
        LD A,148
        OUT (VDPDATA),A
        LD A,$D0
        OUT (VDPDATA),A
        LD HL,SAT+$80
        CALL vram_write
        LD A,(step)
        DEC A                   ; step has already moved on to the next one
        AND 31
        ADD A,A
        ADD A,A
        ADD A,A
        OUT (VDPDATA),A
        LD A,MARK
        OUT (VDPDATA),A
        RET

; HL = name table address, A = level 0-63, E = tile: 16 entries, level / 4 of them lit
meter:
        CALL vram_write_a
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

; vram_write keeping A
vram_write_a:
        PUSH AF
        CALL vram_write
        POP AF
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

; One hex digit per pixel to planar rows (see video.s). HL = source, B = rows, DE = row stride.
chunky_to_planar:
        LD (stride),DE
.row:   PUSH BC
        LD C,1
.plane: PUSH HL
        LD B,4
.pair:  LD A,(HL)
        INC HL
        LD D,A
        LD A,C
        RLCA
        RLCA
        RLCA
        RLCA
        AND D
        ADD A,$FF
        RL E
        LD A,D
        AND C
        ADD A,$FF
        RL E
        DJNZ .pair
        LD A,E
        OUT (VDPDATA),A
        POP HL
        SLA C
        BIT 4,C
        JR Z,.plane
        LD DE,(stride)
        ADD HL,DE
        POP BC
        DJNZ .row
        RET

; ---------------------------------------------------------------- data

palette:
        ; background: 2 cyan (melody), 3 orange (bass), 4 pink (drums)
        .db $10, $3F, $3C, $0B, $27, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $3F, $0F, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00

marker: ; an arrow pointing up, sprite colour 2
        .db $00, $02, $20, $00
        .db $00, $22, $22, $00
        .db $02, $22, $22, $20
        .db $22, $22, $22, $22
        .db $00, $22, $22, $00
        .db $00, $22, $22, $00
        .db $00, $22, $22, $00
        .db $00, $00, $00, $00

; tone values of the natural notes from A2 (110 Hz) to A5: 3579545 / (32 x frequency)
N_A2 = 1
N_B2 = 2
N_C3 = 3
N_D3 = 4
N_E3 = 5
N_F3 = 6
N_G3 = 7
N_A3 = 8
N_B3 = 9
N_C4 = 10
N_D4 = 11
N_E4 = 12
N_F4 = 13
N_G4 = 14
N_A4 = 15
N_B4 = 16
N_C5 = 17
N_D5 = 18
N_E5 = 19
N_F5 = 20
N_G5 = 21
N_A5 = 22
tones:
        .dw 1017, 906, 855, 762, 679, 641, 571        ; A2 B2 C3 D3 E3 F3 G3
        .dw 508, 453, 428, 381, 339, 320, 285         ; A3 B3 C4 D4 E4 F4 G4
        .dw 254, 226, 214, 190, 170, 160, 143, 127    ; A4 B4 C5 D5 E5 F5 G5 A5

SN = 1                          ; snare
HH = 2                          ; hi-hat
; 32 steps: melody, bass, drum (0 = nothing new)
song:
        .db N_A4,N_A2,SN, N_C5,0,0, N_E5,N_E3,HH, N_A5,0,0
        .db N_G5,N_A2,SN, N_E5,0,0, N_C5,N_E3,HH, N_E5,0,HH
        .db N_F4,N_F3,SN, N_A4,0,0, N_C5,N_C4,HH, N_F5,0,0
        .db N_E5,N_F3,SN, N_C5,0,0, N_A4,N_C4,HH, N_C5,0,HH
        .db N_G4,N_G3,SN, N_B4,0,0, N_D5,N_D4,HH, N_G5,0,0
        .db N_F5,N_G3,SN, N_D5,0,0, N_B4,N_D4,HH, N_D5,0,HH
        .db N_E5,N_E3,SN, N_D5,0,0, N_C5,N_B3,HH, N_B4,0,0
        .db N_C5,N_E3,SN, N_B4,0,0, N_A4,N_B2,HH, 0,0,HH

texts:
        .dw NAMES + (3*32+8)*2
        .asciiz "AUDIO: PSG TUNE"
        .dw NAMES + (8*32+2)*2
        .asciiz "TONE 0"
        .dw NAMES + (11*32+2)*2
        .asciiz "TONE 1"
        .dw NAMES + (14*32+2)*2
        .asciiz "NOISE"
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
