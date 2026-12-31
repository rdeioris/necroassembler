; The Z80's part of sound_cmd.s.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	count,polled,late,cleared

; How many NMIs came by now
count:	ld	a,(nmis)
	ld	(results),a
	ret

; With the NMI off a command only waits in its latch: read there, it never interrupts
polled:	out	(NMI_OFF),a
	xor	a
	out	(COMMAND),a
	ld	a,$90
	out	(REPLY),a
.wait:	in	a,(COMMAND)
	or	a
	jr	z,.wait
	ld	(results+1),a
	ld	a,(nmis)
	ld	(results+2),a
	out	(NMI_ON),a
	nop
	nop
	ld	a,(nmis)
	ld	(results+3),a
	ret

; A command nobody read interrupts when the NMI comes on
late:	out	(NMI_OFF),a
	ld	a,$91
	out	(REPLY),a
	ld	bc,2000
.wait:	dec	bc
	ld	a,b
	or	c
	jr	nz,.wait
	ld	a,(nmis)
	ld	(results+4),a
	out	(NMI_ON),a
	nop
	nop
	ld	a,(nmis)
	ld	(results+5),a
	ld	a,(received)
	ld	(results+6),a
	xor	a
	ld	(received),a
	ret

; A write to the command's port makes it 0
cleared:	in	a,(COMMAND)
	ld	(results+7),a
	out	(COMMAND),a
	in	a,(COMMAND)
	ld	(results+8),a
	ret
