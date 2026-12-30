; The Z80's part of edges.s.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	busy,again_b,again_a

; The status right after an address, and after a data write
busy:	call	settle
	ld	a,$28
	out	(YM_A),a
	in	a,(YM_A)
	ld	(results),a
	call	settle
	xor	a
	out	(YM_A + 1),a
	in	a,(YM_A)
	ld	(results+1),a
	ld	hl,.parts
	ld	de,results + 6
; a register of the FM's, the SSG's, ADPCM-B's and ADPCM-A's: how many of 7 reads after its write are busy
.part:	ld	c,(hl)
	inc	hl
	ld	a,(hl)
	inc	hl
	or	a
	ret	z
	call	settle
	out	(c),a
	call	settle
	inc	c
	xor	a
	out	(c),a
	ld	bc,$0700
.read:	in	a,(YM_A)
	rlca
	jr	nc,.free
	inc	c
.free:	djnz	.read
	ld	a,c
	ld	(de),a
	inc	de
	jr	.part
.parts:	.db	YM_A,$28, YM_A,$06, YM_A,$1B, YM_B,$08, 0,0

; ADPCM-B, 2048 samples of 72 T-states
again_b:	ld	hl,.a
	call	ym_a
	ld	bc,2835
	call	wait
	ld	hl,.start
	call	ym_a
	ld	bc,4253
	call	wait
	in	a,(YM_B)
	ld	(results+2),a
	ld	bc,2835
	call	wait
	in	a,(YM_B)
	ld	(results+3),a
	ld	hl,.clear
	jp	ym_a
.a:	.db	$1C,$00, $10,$01, $10,$00, $11,$C0, $12,TONE_B & $FF, $13,TONE_B >> 8, $14,TONE_B_END & $FF, $15,TONE_B_END >> 8
	.db	$19,$FF, $1A,$FF, $1B,$FF
.start:	.db	$10,$80, $FF
.clear:	.db	$1C,$BF, $1C,$00, $FF

; ADPCM-A, 2048 samples of 216
again_a:	ld	hl,.b
	call	ym_b
	ld	bc,8507
	call	wait
	ld	hl,.start
	call	ym_b
	ld	bc,12760
	call	wait
	in	a,(YM_B)
	ld	(results+4),a
	ld	bc,8507
	call	wait
	in	a,(YM_B)
	ld	(results+5),a
	ret
.b:	.db	$01,$3F, $10,TONE_A & $FF, $18,TONE_A >> 8, $20,TONE_A_END & $FF, $28,TONE_A_END >> 8, $08,$DF
.start:	.db	$00,$01, $FF

; bc turns of 26 T-states
wait:	dec	bc
	ld	a,b
	or	c
	jr	nz,wait
	ret
