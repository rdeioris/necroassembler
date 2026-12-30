; The Z80's side of sound.inc: the vectors, the two commands the system ROM needs, and the results. A file
; that includes this has `tests`, a table of the addresses of its tests from 1 on, TESTS how many it has,
; and `ym_timer`, the interrupt's handler (all registers saved but no RETI).

COMMAND	equ	$00
YM_STATUS	equ	$04
YM_A	equ	$04			; address, then data at + 1
YM_B	equ	$06
BANK_F000	equ	$08
BANK_E000	equ	$09
BANK_C000	equ	$0A
BANK_8000	equ	$0B
NMI_ON	equ	$08
NMI_OFF	equ	$18
REPLY	equ	$0C

received	equ	$F800			; the command to run, 0 none
nmis	equ	$F801			; how many NMIs came
results	equ	$F810			; 16 bytes

	di
	jp	start

	.org	$38
	push	af
	push	bc
	push	hl
	call	ym_timer
	pop	hl
	pop	bc
	pop	af
	ei
	reti

	.org	$66
	push	af
	ld	a,(nmis)
	inc	a
	ld	(nmis),a
	in	a,(COMMAND)
	cp	1
	jr	z,wait_in_ram
	cp	3
	jr	z,restart
	ld	(received),a
	pop	af
	retn

restart:	ld	sp,$FFFC
	ld	hl,0
	push	hl
	retn
wait_in_ram:
	xor	a
	out	(REPLY),a
	out	(COMMAND),a
	ld	sp,$FFFC
	ld	hl,.loop
	push	hl
	retn
.loop:	di
	ld	hl,$FFFD
	ld	(hl),$C3
	ld	($FFFE),hl
	ld	a,1
	out	(REPLY),a
	jp	$FFFD

start:	ld	sp,$FFFC
	im	1
	ld	hl,$F800
	ld	de,$F801
	ld	bc,$7F0
	ld	(hl),0
	ldir
	ld	a,30
	in	a,(BANK_F000)
	ld	a,14
	in	a,(BANK_E000)
	ld	a,6
	in	a,(BANK_C000)
	ld	a,2
	in	a,(BANK_8000)
	xor	a
	out	(COMMAND),a
	out	(NMI_ON),a
	ld	a,$5A
	out	(REPLY),a
; Waits for a command: 1 + TESTS and less are tests, $3F nothing, $40-$4F and $50-$5F a result's halves
main:	ld	a,(received)
	or	a
	jr	z,main
	ld	c,a
	xor	a
	ld	(received),a
	ld	a,c
	cp	$40
	jr	nc,.half
	push	af
	cp	$3F
	jr	z,.answer
	sub	$10
	add	a,a
	ld	e,a
	ld	d,0
	ld	hl,tests
	add	hl,de
	ld	e,(hl)
	inc	hl
	ld	d,(hl)
	ld	hl,.answer
	push	hl
	push	de
	ret
.answer:	pop	af
	add	a,$80
	out	(REPLY),a
	jr	main
.half:	and	15
	ld	e,a
	ld	d,0
	ld	hl,results
	add	hl,de
	ld	a,(hl)
	bit	4,c
	jr	z,.low
	rrca
	rrca
	rrca
	rrca
.low:	and	15
	out	(REPLY),a
	jr	main

; Writes a list of registers and values to the YM2610's first half (ym_a) or second (ym_b), up to a $FF
ym_a:	ld	a,(hl)
	inc	hl
	cp	$FF
	ret	z
	out	(YM_A),a
	call	settle
	ld	a,(hl)
	inc	hl
	out	(YM_A+1),a
	call	settle
	jr	ym_a
ym_b:	ld	a,(hl)
	inc	hl
	cp	$FF
	ret	z
	out	(YM_B),a
	call	settle
	ld	a,(hl)
	inc	hl
	out	(YM_B+1),a
	call	settle
	jr	ym_b
; More than the 83 clocks of the YM2610 (42 of the Z80's) it asks for
settle:	push	hl
	pop	hl
	push	hl
	pop	hl
	ret
