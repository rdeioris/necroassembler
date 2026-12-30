; What a Neo Geo sound program always has: the Z80's vectors and its side of the mailbox with the 68000.
;
; A program that includes this has `main`, where it starts with the YM2610 silent and interrupts off, and
; `irq`, the timer's handler. A byte the 68000 writes to REG_SOUND makes an NMI and is put in `command`, for
; the main loop to take. Two are the system ROM's: 1 asks the program to wait in its RAM while the MVS
; changes the board's ROMs for the cartridge's, and 3 to start over.

COMMAND	equ	$00			; read: the 68000's byte, write: clears it
YM	equ	$04			; $04 and $05: a register's number and its value, $06 and $07: the second half's
NMI_ON	equ	$08
REPLY	equ	$0C			; what the 68000 reads in REG_SOUND

command	equ	$F800			; the last command, 0 once it is taken
ram	equ	$F801			; the program's own variables

	di
	jp	begin

	.org	$38
	jp	irq

	.org	$66
	push	af
	in	a,(COMMAND)
	cp	1
	jr	z,.wait
	cp	3
	jr	z,.over
	ld	(command),a
	pop	af
	retn
.over:	ld	sp,$FFFC
	ld	hl,begin
	push	hl
	retn
; The loop is in RAM, at $FFFD: a JP $FFFD
.wait:	xor	a
	out	(COMMAND),a
	ld	sp,$FFFC
	ld	hl,.in_ram
	push	hl
	retn
.in_ram:	di				; the RETN put the interrupts back as they were
	ld	hl,$FFFD
	ld	(hl),$C3
	ld	($FFFE),hl
	ld	a,1
	out	(REPLY),a
	jp	$FFFD

begin:	di
	ld	sp,$FFFC
	im	1
	ld	hl,$F800			; clear the RAM but its last bytes
	ld	de,$F801
	ld	bc,$7F0
	ld	(hl),0
	ldir
	ld	hl,.silence
	call	ym_list
	ld	de,$00<<8 | $BF			; ADPCM-A's channels
	call	ym_b
	xor	a
	out	(COMMAND),a
	out	(REPLY),a
	out	(NMI_ON),a
	jp	main

.silence:	.db	$28,$01, $28,$02, $28,$05, $28,$06	; the FM's keys off
	.db	$07,$3F, $08,0, $09,0, $0A,0	; the SSG
	.db	$10,$01, $10,$00			; ADPCM-B
	.db	$27,$30				; the timers
	.db	$FF

; Writes E to the YM2610's register D: ym_a its first half (FM 1 and 2, the SSG, ADPCM-B, the timers), ym_b
; its second (FM 3 and 4, ADPCM-A). The chip needs 17 of its clocks, 9 of the Z80's, between the number and
; the value, and 83, 42 of the Z80's, before another number: the return and the next call take longer.
ym_a:	ld	a,d
	out	(YM),a
	ld	a,e
	out	(YM+1),a
	ret
ym_b:	ld	a,d
	out	(YM+2),a
	ld	a,e
	out	(YM+3),a
	ret

; Writes a list at HL to the first half: registers and values, up to an $FF
ym_list:	ld	d,(hl)
	inc	hl
	ld	a,d
	inc	a
	ret	z
	ld	e,(hl)
	inc	hl
	call	ym_a
	jr	ym_list
