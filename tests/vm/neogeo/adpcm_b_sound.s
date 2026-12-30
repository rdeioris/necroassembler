; The Z80's part of adpcm_b.s: a step for each thing ADPCM-B does.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	s1,s2,s3,s4,s5,flags

; The tone at 22222 Hz, over and over
s1:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$1C,$00, $10,$01, $10,$00, $11,$C0, $12,TONE_B & $FF, $13,TONE_B >> 8, $14,TONE_B_END & $FF, $15,TONE_B_END >> 8
	.db	$19,$66, $1A,$66, $1B,$FF, $10,$90, $FF

; An octave higher
s2:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$19,$CC, $1A,$CC, $FF

; Half the volume, on the left
s3:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$1B,$80, $11,$80, $FF

; A third of the rate: the lines between the levels
s4:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$1B,$FF, $11,$C0, $19,$22, $1A,$22, $FF

; Stopped
s5:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$10,$01, $10,$00, $FF

; Played once, 1024 bytes at the full rate: 2048 samples, 147456 T-states. Its flag comes, and is cleared
flags:	ld	hl,.a
	call	ym_a
	in	a,(YM_B)
	ld	(results),a
	ld	bc,7000
.wait:	dec	bc
	ld	a,b
	or	c
	jr	nz,.wait
	in	a,(YM_B)
	ld	(results+1),a
	ld	hl,.clear
	call	ym_a
	in	a,(YM_B)
	ld	(results+2),a
	ret
.a:	.db	$1C,$80,$1C,0,$19,$FF,$1A,$FF,$10,$80,$FF
.clear:	.db	$1C,$80,$1C,0,$FF
