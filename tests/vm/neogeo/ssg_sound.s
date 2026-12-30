; The Z80's part of ssg.s: a step for each thing the SSG does.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	s1,s2,s3,s4,s5,s6,s7,s8,s9,s10

; Channel A alone, period 284: 440 Hz
s1:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$00,$1C, $01,$01, $07,$3E, $08,$0F, $FF

; Half its amplitude: 4 levels of 3 dB less are a quarter of the power twice
s2:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$08,$0B, $FF

; B, an octave higher
s3:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$08,$00, $09,$0F, $07,$3D, $02,$8E, $03,$00, $FF

; C, with the noise alone
s4:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$09,$00, $0A,$0F, $06,$08, $07,$1F, $FF

; The tone and the noise together
s5:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$04,$F4, $05,$01, $07,$1B, $FF

; A sawtooth envelope on a constant output: M / 1024 EP, 78 Hz
s6:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$07,$3F, $0A,$10, $0B,$64, $0C,$00, $0D,$08, $FF

; The triangle, at half the rate
s7:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$0D,$0E, $FF

; A decay once, then silence
s8:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$0B,$00, $0C,$02, $0D,$00, $FF

; Three tones
s9:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$00,$1C, $01,$01, $02,$E1, $03,$00, $04,$BE, $05,$00, $07,$38, $08,$0D
	.db	$09,$0D, $0A,$0D, $FF

; Silence
s10:	ld	hl,.a
	call	ym_a
	ret
.a:	.db	$08,$00, $09,$00, $0A,$00, $07,$3F, $FF
