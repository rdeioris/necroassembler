; The Z80's instructions on the Mega Drive (crates/necro-vm/tests/genesis_programs.rs): the 68000
; loads a Z80 program (hand-assembled bytes below, the Z80 mnemonics in the comments), lets it run
; and copies its RAM from $0E00 to work RAM at $FF0E00. The Z80 program reveals the flags'
; undocumented bits 3 and 5 (X and Y) and MEMPTR, the internal register only they show:
;
;  $0E00  F then A after each test (the `save` routine), in order: AF as reset left it ($FFFF,
;         Young's "The Undocumented Z80 Documented"); MEMPTR after LD A,(nn), LD (nn),A,
;         LD A,(BC) and (DE), LD (BC),A, LD DE,(nn), LD (nn),DE, ADD/ADC/SBC HL,rr, JP, CALL,
;         RET, EX (SP),HL, RLD, RRD, BIT n,(IX+d), CPI and CPD, each read back through BIT 0,(HL)
;         (X and Y from MEMPTR's high byte; for RLD, RRD, CPI and CPD MEMPTR, then their own
;         flags); LDI and LDD; SCF and CCF after POP AF, after a flag-setting CP and after a NOP
;         between (Q); INC, DEC and NEG overflowing; BIT 3,A; LD A,I; LD A,R
;  $0F00  $A5 once the Z80 is done
;  $1000  DAA for every A and each of the eight N, H, C inputs: AF pushed down from $1FFF (F at
;         the even address), the inputs F = $00, $01, $10, $11, $02, $03, $12, $13 in turn
;
; No I/O instruction (IN, INI and the like): no I/O port is wired to the Z80 on the Mega Drive.
; $FF0000 holds $600D, or the number of the first check that failed:
;
;  1  the Z80 finished within about 3 frames ($A5 at $0F00)

RESULT          equ     $FF0000
COPY            equ     $FF0E00                 ; the Z80's $0E00-$1FFF
BUSREQ          equ     $A11100
RESET           equ     $A11200
Z80_RAM         equ     $A00000

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM Z80 CPU"

start:          move.w  #$2700,sr
                move.w  #$0100,BUSREQ           ; the bus, with the Z80 out of reset
                move.w  #$0100,RESET
.grant:         btst    #0,BUSREQ
                bne.s   .grant
                lea     z80_code(pc),a0
                lea     Z80_RAM,a1
                move.w  #z80_end-z80_code-1,d1
.load:          move.b  (a0)+,(a1)+
                dbra    d1,.load
                lea     Z80_RAM+$0E00,a1        ; the results' area, cleared
                move.w  #$200-1,d1
.clear:         clr.b   (a1)+
                dbra    d1,.clear
                move.w  #$0000,RESET            ; reset, and the Z80 starts again at $0000
                moveq   #64,d1
.hold:          dbra    d1,.hold
                move.w  #$0100,RESET
                move.w  #$0000,BUSREQ

                move.l  #24000,d0               ; about 3.4 frames
.wait:          subq.l  #1,d0
                bne.s   .wait

                moveq   #1,d7                   ; check 1
                move.w  #$0100,BUSREQ
.grant2:        btst    #0,BUSREQ
                bne.s   .grant2
                lea     Z80_RAM+$0E00,a0
                lea     COPY,a1
                move.w  #$1200-1,d1
.copy:          move.b  (a0)+,(a1)+
                dbra    d1,.copy
                move.w  #$0000,BUSREQ
                cmp.b   #$A5,COPY+$100
                bne.w   fail

                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.fail:          bra.s   .fail
fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

; =============================================================================================
; The Z80 program, copied to Z80 address $0000 (the address of each line is in its comment).
; `save` stores AF at IY (F, then A) and moves IY on, keeping every register and flag.
; =============================================================================================
z80_code:
                dc.b    $F3                     ; $0000 start: DI
                dc.b    $31,$00,$0E             ; $0001 LD SP,$0E00                 the stack below the results
                dc.b    $FD,$21,$00,$0E         ; $0004 LD IY,$0E00                 save's pointer
                dc.b    $CD,$91,$01             ; $0008 CALL save                   AF as reset left it
                dc.b    $AF                     ; $000B XOR A                       then a known F (C clear)
                dc.b    $21,$A7,$01             ; $000C LD HL,zero                  BIT 0,(HL) reads a 00h
                dc.b    $3A,$27,$28             ; $000F LD A,($2827)                LD A,(nn): MEMPTR = nn+1 = 2828h
                dc.b    $CB,$46                 ; $0012 BIT 0,(HL)                  X and Y from MEMPTR's high byte
                dc.b    $CD,$91,$01             ; $0014 CALL save
                dc.b    $3A,$FF,$07             ; $0017 LD A,($07FF)                MEMPTR = 0800h, the carry into the high byte
                dc.b    $CB,$46                 ; $001A BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $001C CALL save
                dc.b    $3A,$1F,$20             ; $001F LD A,($201F)                MEMPTR = 2020h
                dc.b    $CB,$46                 ; $0022 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0024 CALL save
                dc.b    $3E,$28                 ; $0027 LD A,$28
                dc.b    $32,$00,$0D             ; $0029 LD ($0D00),A                LD (nn),A: MEMPTR = A, nn+1's low byte = 2801h
                dc.b    $CB,$46                 ; $002C BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $002E CALL save
                dc.b    $AF                     ; $0031 XOR A
                dc.b    $32,$00,$0D             ; $0032 LD ($0D00),A                MEMPTR = 0001h
                dc.b    $CB,$46                 ; $0035 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0037 CALL save
                dc.b    $01,$FF,$27             ; $003A LD BC,$27FF
                dc.b    $0A                     ; $003D LD A,(BC)                   LD A,(BC): MEMPTR = BC+1 = 2800h
                dc.b    $CB,$46                 ; $003E BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0040 CALL save
                dc.b    $11,$FF,$07             ; $0043 LD DE,$07FF
                dc.b    $1A                     ; $0046 LD A,(DE)                   LD A,(DE): MEMPTR = 0800h
                dc.b    $CB,$46                 ; $0047 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0049 CALL save
                dc.b    $01,$FF,$0D             ; $004C LD BC,$0DFF
                dc.b    $3E,$20                 ; $004F LD A,$20
                dc.b    $02                     ; $0051 LD (BC),A                   LD (BC),A: MEMPTR = A, BC+1's low byte = 2000h
                dc.b    $CB,$46                 ; $0052 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0054 CALL save
                dc.b    $ED,$5B,$FF,$27         ; $0057 LD DE,($27FF)               LD DE,(nn): MEMPTR = nn+1 = 2800h
                dc.b    $CB,$46                 ; $005B BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $005D CALL save
                dc.b    $ED,$53,$FF,$07         ; $0060 LD ($07FF),DE               LD (nn),DE: MEMPTR = 0800h
                dc.b    $CB,$46                 ; $0064 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0066 CALL save
                dc.b    $21,$1F,$20             ; $0069 LD HL,$201F
                dc.b    $01,$00,$00             ; $006C LD BC,$0000
                dc.b    $09                     ; $006F ADD HL,BC                   ADD HL,BC: MEMPTR = HL+1 = 2020h
                dc.b    $CB,$46                 ; $0070 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0072 CALL save
                dc.b    $21,$FF,$27             ; $0075 LD HL,$27FF
                dc.b    $B7                     ; $0078 OR A
                dc.b    $ED,$4A                 ; $0079 ADC HL,BC                   ADC HL,BC: MEMPTR = 2800h
                dc.b    $CB,$46                 ; $007B BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $007D CALL save
                dc.b    $21,$FF,$07             ; $0080 LD HL,$07FF
                dc.b    $ED,$42                 ; $0083 SBC HL,BC                   SBC HL,BC: MEMPTR = 0800h
                dc.b    $CB,$46                 ; $0085 BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0087 CALL save
                dc.b    $21,$A7,$01             ; $008A LD HL,zero
                dc.b    $C3,$20,$08             ; $008D JP jp_far                   JP nn: MEMPTR = nn = 0820h
                dc.b    $CD,$30,$28             ; $0090 back: CALL $2830            CALL nn: MEMPTR = 2830h (the RAM's mirror)
                dc.b    $CB,$46                 ; $0093 BIT 0,(HL)                  RET: MEMPTR = the return address
                dc.b    $CD,$91,$01             ; $0095 CALL save
                dc.b    $01,$00,$28             ; $0098 LD BC,$2800
                dc.b    $C5                     ; $009B PUSH BC
                dc.b    $E3                     ; $009C EX (SP),HL                  EX (SP),HL: MEMPTR = the new HL, 2800h
                dc.b    $CB,$46                 ; $009D BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $009F CALL save
                dc.b    $E1                     ; $00A2 POP HL
                dc.b    $21,$FF,$27             ; $00A3 LD HL,$27FF
                dc.b    $3E,$12                 ; $00A6 LD A,$12
                dc.b    $ED,$6F                 ; $00A8 RLD                         RLD: MEMPTR = HL+1 = 2800h
                dc.b    $F5                     ; $00AA PUSH AF                     its flags, kept while BIT shows MEMPTR
                dc.b    $CB,$46                 ; $00AB BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $00AD CALL save
                dc.b    $F1                     ; $00B0 POP AF
                dc.b    $CD,$91,$01             ; $00B1 CALL save
                dc.b    $21,$FF,$07             ; $00B4 LD HL,$07FF
                dc.b    $ED,$67                 ; $00B7 RRD                         RRD: MEMPTR = 0800h
                dc.b    $F5                     ; $00B9 PUSH AF
                dc.b    $CB,$46                 ; $00BA BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $00BC CALL save
                dc.b    $F1                     ; $00BF POP AF
                dc.b    $CD,$91,$01             ; $00C0 CALL save
                dc.b    $DD,$21,$F0,$27         ; $00C3 LD IX,$27F0
                dc.b    $DD,$CB,$10,$46         ; $00C7 BIT 0,(IX+$10)              BIT n,(IX+d): MEMPTR = IX+d = 2800h
                dc.b    $CD,$91,$01             ; $00CB CALL save
                dc.b    $DD,$21,$10,$08         ; $00CE LD IX,$0810
                dc.b    $DD,$CB,$F0,$7E         ; $00D2 BIT 7,(IX-$10)              MEMPTR = 0800h
                dc.b    $CD,$91,$01             ; $00D6 CALL save
                dc.b    $3A,$FE,$27             ; $00D9 LD A,($27FE)                MEMPTR = 27FFh
                dc.b    $21,$A9,$01             ; $00DC LD HL,seven
                dc.b    $01,$02,$00             ; $00DF LD BC,2
                dc.b    $3E,$12                 ; $00E2 LD A,$12
                dc.b    $ED,$A1                 ; $00E4 CPI                         A-(HL) = 0Bh, H set: X and Y from 0Ah
                dc.b    $F5                     ; $00E6 PUSH AF
                dc.b    $CB,$46                 ; $00E7 BIT 0,(HL)                  CPI: MEMPTR+1 = 2800h
                dc.b    $CD,$91,$01             ; $00E9 CALL save
                dc.b    $F1                     ; $00EC POP AF
                dc.b    $CD,$91,$01             ; $00ED CALL save
                dc.b    $3A,$FF,$27             ; $00F0 LD A,($27FF)                MEMPTR = 2800h
                dc.b    $21,$A9,$01             ; $00F3 LD HL,seven
                dc.b    $3E,$07                 ; $00F6 LD A,$07
                dc.b    $ED,$A9                 ; $00F8 CPD                         equal: Z, BC 1 to 0
                dc.b    $F5                     ; $00FA PUSH AF
                dc.b    $CB,$46                 ; $00FB BIT 0,(HL)                  CPD: MEMPTR-1 = 27FFh
                dc.b    $CD,$91,$01             ; $00FD CALL save
                dc.b    $F1                     ; $0100 POP AF
                dc.b    $CD,$91,$01             ; $0101 CALL save
                dc.b    $21,$A9,$01             ; $0104 LD HL,seven
                dc.b    $11,$10,$0D             ; $0107 LD DE,$0D10
                dc.b    $01,$02,$00             ; $010A LD BC,2
                dc.b    $3E,$01                 ; $010D LD A,$01
                dc.b    $ED,$A0                 ; $010F LDI                         A+(HL) = 08h: X from bit 3, Y from bit 1
                dc.b    $CD,$91,$01             ; $0111 CALL save
                dc.b    $3E,$1B                 ; $0114 LD A,$1B
                dc.b    $ED,$A8                 ; $0116 LDD                         A+(HL) = 1Bh + 00h, the byte after seven
                dc.b    $CD,$91,$01             ; $0118 CALL save
                dc.b    $01,$28,$00             ; $011B LD BC,$0028
                dc.b    $C5                     ; $011E PUSH BC
                dc.b    $F1                     ; $011F POP AF                      A = 00h, F = 28h
                dc.b    $37                     ; $0120 SCF                         X and Y from (Q xor F) or A
                dc.b    $CD,$91,$01             ; $0121 CALL save
                dc.b    $C5                     ; $0124 PUSH BC
                dc.b    $F1                     ; $0125 POP AF
                dc.b    $00                     ; $0126 NOP                         Q = 0
                dc.b    $37                     ; $0127 SCF
                dc.b    $CD,$91,$01             ; $0128 CALL save
                dc.b    $AF                     ; $012B XOR A
                dc.b    $FE,$28                 ; $012C CP $28                      F's X and Y from the operand, Q = F
                dc.b    $37                     ; $012E SCF
                dc.b    $CD,$91,$01             ; $012F CALL save
                dc.b    $AF                     ; $0132 XOR A
                dc.b    $FE,$28                 ; $0133 CP $28
                dc.b    $00                     ; $0135 NOP
                dc.b    $37                     ; $0136 SCF
                dc.b    $CD,$91,$01             ; $0137 CALL save
                dc.b    $AF                     ; $013A XOR A
                dc.b    $FE,$28                 ; $013B CP $28
                dc.b    $3F                     ; $013D CCF
                dc.b    $CD,$91,$01             ; $013E CALL save
                dc.b    $AF                     ; $0141 XOR A
                dc.b    $FE,$28                 ; $0142 CP $28
                dc.b    $00                     ; $0144 NOP
                dc.b    $3F                     ; $0145 CCF
                dc.b    $CD,$91,$01             ; $0146 CALL save
                dc.b    $3E,$28                 ; $0149 LD A,$28
                dc.b    $A7                     ; $014B AND A
                dc.b    $3F                     ; $014C CCF
                dc.b    $CD,$91,$01             ; $014D CALL save
                dc.b    $3E,$7F                 ; $0150 LD A,$7F
                dc.b    $3C                     ; $0152 INC A                       overflow
                dc.b    $CD,$91,$01             ; $0153 CALL save
                dc.b    $3E,$80                 ; $0156 LD A,$80
                dc.b    $3D                     ; $0158 DEC A
                dc.b    $CD,$91,$01             ; $0159 CALL save
                dc.b    $3E,$80                 ; $015C LD A,$80
                dc.b    $ED,$44                 ; $015E NEG
                dc.b    $CD,$91,$01             ; $0160 CALL save
                dc.b    $3E,$28                 ; $0163 LD A,$28
                dc.b    $CB,$5F                 ; $0165 BIT 3,A                     BIT n,r: X and Y from r
                dc.b    $CD,$91,$01             ; $0167 CALL save
                dc.b    $ED,$57                 ; $016A LD A,I                      P/V = IFF2 = 0
                dc.b    $CD,$91,$01             ; $016C CALL save
                dc.b    $ED,$5F                 ; $016F LD A,R                      R counts the instructions run from reset
                dc.b    $CD,$91,$01             ; $0171 CALL save
                dc.b    $31,$00,$20             ; $0174 LD SP,$2000
                dc.b    $21,$9F,$01             ; $0177 LD HL,flags
                dc.b    $16,$08                 ; $017A LD D,8
                dc.b    $4E                     ; $017C daa_f: LD C,(HL)
                dc.b    $06,$00                 ; $017D LD B,0
                dc.b    $C5                     ; $017F daa_a: PUSH BC
                dc.b    $F1                     ; $0180 POP AF
                dc.b    $27                     ; $0181 DAA
                dc.b    $F5                     ; $0182 PUSH AF
                dc.b    $04                     ; $0183 INC B
                dc.b    $20,$F9                 ; $0184 JR NZ,daa_a
                dc.b    $23                     ; $0186 INC HL
                dc.b    $15                     ; $0187 DEC D
                dc.b    $20,$F2                 ; $0188 JR NZ,daa_f
                dc.b    $3E,$A5                 ; $018A LD A,$A5
                dc.b    $32,$00,$0F             ; $018C LD ($0F00),A                done
                dc.b    $18,$FE                 ; $018F done: JR done
                dc.b    $F5                     ; $0191 save: PUSH AF
                dc.b    $E3                     ; $0192 EX (SP),HL
                dc.b    $FD,$75,$00             ; $0193 LD (IY+0),L
                dc.b    $FD,$74,$01             ; $0196 LD (IY+1),H
                dc.b    $E1                     ; $0199 POP HL
                dc.b    $FD,$23                 ; $019A INC IY
                dc.b    $FD,$23                 ; $019C INC IY
                dc.b    $C9                     ; $019E RET
                dc.b    $00,$01,$10,$11,$02,$03,$12,$13 ; $019F flags: data                 N, H and C
                dc.b    $00,$00                 ; $01A7 zero: data
                dc.b    $07                     ; $01A9 seven: data
                dcb.b   1654,0                  ; up to $0820
                dc.b    $CB,$46                 ; $0820 jp_far: BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0822 CALL save
                dc.b    $C3,$90,$00             ; $0825 JP back
                dcb.b   8,0                     ; up to $0830
                dc.b    $CB,$46                 ; $0830 call_far: BIT 0,(HL)
                dc.b    $CD,$91,$01             ; $0832 CALL save
                dc.b    $C9                     ; $0835 RET
z80_end:
