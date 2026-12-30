; The Z80's part of z80_banks.s: from $8000 of the M ROM on, each 2 KB is filled with its number.

	.include	"driver.inc"

ym_timer:	ret

tests:	.dw	in_order,moved,ram

; The banks as the driver set them: the first 62 KB in order
in_order:	ld	a,($8000)
	ld	(results),a
	ld	a,($BFFF)
	ld	(results+1),a
	ld	a,($C000)
	ld	(results+2),a
	ld	a,($DFFF)
	ld	(results+3),a
	ld	a,($E000)
	ld	(results+4),a
	ld	a,($EFFF)
	ld	(results+5),a
	ld	a,($F000)
	ld	(results+6),a
	ld	a,($F7FF)
	ld	(results+7),a
	ret

; A bank's number comes from A, or from B with `in r,(c)`, also at a mirror of the port
moved:	ld	a,25
	in	a,(BANK_F000)
	ld	bc,20<<8 | BANK_E000
	in	a,(c)
	ld	bc,9<<8 | BANK_C000 | $F0
	in	d,(c)
	ld	a,7
	in	a,(BANK_8000)
	jr	in_order

; The RAM, the stack's part apart
ram:	ld	hl,$F820
.write:	ld	a,l
	xor	h
	ld	(hl),a
	inc	hl
	ld	a,h
	cp	$FF
	jr	nz,.write
	ld	hl,$F820
.read:	ld	a,l
	xor	h
	cp	(hl)
	jr	nz,.bad
	inc	hl
	ld	a,h
	cp	$FF
	jr	nz,.read
	ld	a,$A5
	jr	.done
.bad:	ld	a,$EE
.done:	ld	(results),a
; and ROM keeps what it has
	ld	hl,$8000
	ld	(hl),$55
	ld	a,(hl)
	ld	(results+1),a
	ret
