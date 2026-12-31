; The sound program of mvs.s: any command but the system's own is a coin's sound, two notes on the SSG.

	.include	"sound.inc"

irq:	reti

main:	ld	de,$07<<8 | $3E			; channel A's tone alone
	call	ym_a
.loop:	ld	hl,command
	ld	a,(hl)
	or	a
	jr	z,.loop
	ld	(hl),0
	cp	$10
	jr	c,.loop
	ld	c,95				; the periods: 125000 / frequency, 1319 Hz
	call	.note
	ld	c,63				; and 1976
	call	.note
	jr	.loop

; A note of period C, its volume falling from 15
.note:	ld	d,0
	ld	e,c
	call	ym_a
	ld	de,$01<<8
	call	ym_a
	ld	e,15
.fade:	ld	d,$08
	call	ym_a
	ld	hl,1500				; some 10 ms: 26 clocks a turn
.pause:	dec	hl
	ld	a,h
	or	l
	jr	nz,.pause
	dec	e
	jp	p,.fade
	ret
