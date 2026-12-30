; The Z80's part of adpcm_a.s: a step for each thing ADPCM-A does.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	s1,s2,s3,s4,s5,s6,s7,s8,flags

; Channel 1, the tone at full volume
s1:	ld	hl,.a
	call	ym_a
	ld	hl,.b
	call	ym_b
	ret
.a:	.db	$1C,$00, $FF
.b:	.db	$01,$3F, $10,TONE_A & $FF, $18,TONE_A >> 8, $20,TONE_A_END & $FF, $28,TONE_A_END >> 8, $08,$DF, $00,$01, $FF

; Channel 6, 6 dB less, on the right
s2:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	$15,TONE_A & $FF, $1D,TONE_A >> 8, $25,TONE_A_END & $FF, $2D,TONE_A_END >> 8, $0D,$57, $00,$20, $FF

; Channel 2, the master 12 dB down
s3:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	$01,$2F, $11,TONE_A & $FF, $19,TONE_A >> 8, $21,TONE_A_END & $FF, $29,TONE_A_END >> 8, $09,$DF, $00,$02, $FF

; Three at once
s4:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	$01,$3F, $12,TONE_A & $FF, $1A,TONE_A >> 8, $22,TONE_A_END & $FF, $2A,TONE_A_END >> 8, $0A,$D7, $13,TONE_A & $FF, $1B,TONE_A >> 8
	.db	$23,TONE_A_END & $FF, $2B,TONE_A_END >> 8, $0B,$D7, $14,TONE_A & $FF, $1C,TONE_A >> 8, $24,TONE_A_END & $FF, $2C,TONE_A_END >> 8, $0C,$D7
	.db	$00,$1C, $FF

; One of them stopped
s5:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	$00,$84, $FF

; A sample that climbs until the 12 bits run out
s6:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	1,63,$10,CLIMB & $FF, $18,CLIMB >> 8, $20,CLIMB & $FF, $28,CLIMB >> 8, $08,$DF, $00,$01, $FF

; Silence
s7:	ld	hl,.b
	call	ym_b
	ret
.b:	.db	$00,$BF, $FF

; The master at its lowest, 47.25 dB down, then channel 2 a step lower than that
s8:	ld	hl,.b
	jp	ym_b
.b:	.db	1,0,$10,TONE_A & $FF,$18,TONE_A >> 8,$20,TONE_A_END & $FF,$28,TONE_A_END >> 8,8,$9F
	.db	$11,TONE_A & $FF,$19,TONE_A >> 8,$21,TONE_A_END & $FF,$29,TONE_A_END >> 8,9,$5E,0,3,$FF

; The end flags: a sample that ends raises its bit unless it is masked, and a 1 clears it
flags:	ld	hl,.a
	call	ym_a
	ld	hl,.b
	call	ym_b
	ld	bc,6000				; 256 bytes last 27.6 ms: 110592 T-states
.wait:	dec	bc
	ld	a,b
	or	c
	jr	nz,.wait
	in	a,(YM_B)
	ld	(results),a
	ld	hl,.clear
	call	ym_a
	in	a,(YM_B)
	ld	(results+1),a
	ret
.a:	.db	$1C,$BF,$1C,$02,$FF
.b:	.db	1,63,$10,CLIMB & $FF,$18,CLIMB >> 8,$20,CLIMB & $FF,$28,CLIMB >> 8,$11,CLIMB & $FF,$19,CLIMB >> 8
	.db	$21,CLIMB & $FF,$29,CLIMB >> 8,$08,0,$09,0,$00,3,$FF
; all of them: unmasked, MAME shows a flag that would have risen, where the manual says it never does
.clear:	.db	$1C,$BF,$1C,0,$FF
