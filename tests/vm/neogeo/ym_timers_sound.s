; The Z80's part of ym_timers.s. A loop that watches a flag takes 33 T-states a turn, 66 of the YM2610's clocks.

	.include	"driver.inc"

ticks	equ	$F802

ym_timer:	ld	a,(ticks)
	inc	a
	ld	(ticks),a
	ld	a,$27
	out	(YM_A),a
	call	settle
	ld	a,$15				; the flag down, A goes on
	out	(YM_A+1),a
	ret

tests:	.dw	timer_a,timer_b,silent,interrupts

; Counts the turns from a flag (C) to the next: HL
between:	call	.flag
	ld	hl,0
.wait:	inc	hl
	in	a,(YM_STATUS)
	and	c
	jr	z,.wait
	ret
.flag:	in	a,(YM_STATUS)
	and	c
	jr	z,.flag
; its reset, the timers left running: B is $27's value
	ld	a,$27
	out	(YM_A),a
	call	settle
	ld	a,b
	out	(YM_A+1),a
	ret

timer_a:	ld	hl,.set
	call	ym_a
	ld	bc,$15<<8 | 1
	call	between
	ld	(results),hl
	ld	hl,off
	jp	ym_a
.set:	.db	$24,512>>2,$25,0,$27,$15,$FF		; 512 samples

timer_b:	ld	hl,.set
	call	ym_a
	ld	bc,$2A<<8 | 2
	call	between
	ld	(results+2),hl
	ld	hl,off
	jp	ym_a
.set:	.db	$26,240,$27,$2A,$FF			; 16 counts of 16 samples
off:	.db	$27,$30,$FF

; Without its enable bit a timer raises no flag
silent:	ld	hl,.set
	call	ym_a
	ld	bc,3000
	ld	d,0
.wait:	in	a,(YM_STATUS)
	or	d
	and	3
	ld	d,a
	dec	bc
	ld	a,b
	or	c
	jr	nz,.wait
	ld	a,d
	ld	(results+4),a
	ld	hl,off
	jp	ym_a
.set:	.db	$24,512>>2,$25,0,$26,240,$27,$03,$FF

; The interrupts of A, 256 samples apart (18432 T-states), in some 40000 T-states: 2
interrupts:
	xor	a
	ld	(ticks),a
	ld	hl,.set
	call	ym_a
	ei
	ld	bc,1540				; 26 T-states a turn
.wait:	dec	bc
	ld	a,b
	or	c
	jr	nz,.wait
	di
	ld	hl,off
	call	ym_a
	ld	a,(ticks)
	ld	(results+5),a
	ret
.set:	.db	$24,768>>2,$25,0,$27,$15,$FF
