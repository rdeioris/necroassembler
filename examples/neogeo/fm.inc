; Notes and instruments of the YM2610's four FM channels, for the sound programs that include it after
; sound.inc. B is a channel, 0-3; IX and IY are left alone.

; Plays note C, $10 * octave + 0 (C) to 11 (B), on channel B
note:	ld	hl,keys
	call	of_b
	ld	d,$28
	ld	e,a				; key off, with no operator's bit
	call	ym_a
	ld	a,c
	and	15
	add	a,a
	ld	e,a
	ld	d,0
	ld	hl,pitches
	add	hl,de
	ld	e,(hl)
	inc	hl
	ld	d,(hl)				; DE: its F-number
	push	de
	ld	a,c				; the octave goes in bits 3-5 over its high bits
	and	$70
	rrca
	or	d
	ld	e,a
	ld	d,$A4				; which waits for the low byte
	call	channel
	pop	de
	ld	d,$A0
	call	channel
	ld	hl,keys
	call	of_b
	or	$F0				; the four operators
	ld	e,a
	ld	d,$28
	jp	ym_a

; Writes E to register D of channel B: two channels are in each half, at + 1 and + 2
channel:	bit	1,b
	jr	nz,.second
	ld	a,b
	inc	a
	add	a,d
	ld	d,a
	jp	ym_a
.second:	ld	a,b
	dec	a
	add	a,d
	ld	d,a
	jp	ym_b

; Gives channel B the instrument at HL: registers $30-$9C, four operators each, then $B0 and $B4
instrument:
	ld	c,$30
.reg:	ld	d,c
	ld	e,(hl)
	inc	hl
	call	channel
	ld	a,c
	add	a,4
	ld	c,a
	cp	$A0
	jr	nz,.reg
	ld	d,$B0
	ld	e,(hl)
	inc	hl
	call	channel
	ld	d,$B4
	ld	e,(hl)
	jp	channel

; A = the byte B of the table at HL
of_b:	push	de
	ld	e,b
	ld	d,0
	add	hl,de
	ld	a,(hl)
	pop	de
	ret

keys:	.db	1,2,5,6				; the channels' numbers in register $28

; The F-numbers of an octave: frequency * 2^17 / 55556 for octave 4 (A is 440 Hz)
pitches:	.dw	617,654,693,734,778,824,873,925,980,1038,1100,1165
