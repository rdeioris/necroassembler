; The sound program of adpcm.s. A command $10-$15 plays a drum on an ADPCM-A channel, $20-$2C plays the pluck
; on ADPCM-B, a semitone up each.

	.include	"sound.inc"

; The samples' places, which the 68000's source gives: ADPCM addresses are in units of 256 bytes
irq:	reti

main:	ld	de,$01<<8 | $3F			; ADPCM-A's master volume
	call	ym_b
.loop:	ld	hl,command
	ld	a,(hl)
	or	a
	jr	z,.loop
	ld	(hl),0
	ld	c,a
	and	$F0
	cp	$10
	jr	z,drum
	cp	$20
	jr	z,pluck
	jr	.loop

; Drum C - $10, on the channel of the same number: its start, its end, its volume and sides, and its key
drum:	ld	a,c
	and	15
	cp	3
	jr	nc,main.loop
	ld	b,a
	add	a,a
	add	a,a
	add	a,a
	ld	e,a
	ld	d,0
	ld	ix,drums
	add	ix,de
	ld	a,b
	add	a,$10
	ld	d,a				; $10-$15: the start's low byte
	ld	e,(ix+0)
	call	ym_b
	ld	a,b
	add	a,$18
	ld	d,a
	ld	e,(ix+1)
	call	ym_b
	ld	a,b
	add	a,$20				; the end, its last 256 bytes
	ld	d,a
	ld	e,(ix+2)
	call	ym_b
	ld	a,b
	add	a,$28
	ld	d,a
	ld	e,(ix+3)
	call	ym_b
	ld	a,b
	add	a,$08
	ld	d,a
	ld	e,(ix+4)			; left, right, and a volume to 31
	call	ym_b
	ld	d,0
	ld	e,(ix+5)			; the channel's bit starts it
	call	ym_b
	jr	main.loop

pluck:	ld	a,c
	and	15
	add	a,a
	ld	e,a
	ld	d,0
	ld	hl,rates
	add	hl,de
	ld	c,(hl)
	inc	hl
	ld	b,(hl)
	ld	hl,.stop
	call	ym_list
	ld	d,$19				; the rate: 65536 is 55556 Hz
	ld	e,c
	call	ym_a
	ld	d,$1A
	ld	e,b
	call	ym_a
	ld	de,$10<<8 | $80			; start
	call	ym_a
	jp	main.loop

.stop:	.db	$10,$01, $10,$00, $11,$C0	; both sides
	.db	$12,PLUCK & $FF, $13,PLUCK >> 8, $14,PLUCK_END & $FF, $15,PLUCK_END >> 8
	.db	$1B,$C0, $FF			; the volume

drums:	.dw	KICK,KICK_END
	.db	$DF,$01,0,0
	.dw	SNARE,SNARE_END
	.db	$DC,$02,0,0
	.dw	HAT,HAT_END
	.db	$D4,$04,0,0

; 22050 Hz is the A the sample was made at: the semitones from it, 65536 * 22050 / 55556 * 2^(n / 12)
rates:	.dw	26011,27558,29196,30932,32772,34720,36785,38972,41290,43745,46346,49102,52022,55115,58392,61865
