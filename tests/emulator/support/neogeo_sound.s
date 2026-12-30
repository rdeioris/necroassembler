; The MVS board's sound program as necroassembler's debugger has it, written for this project: it plays
; nothing and answers the system ROM's commands. Command 1 makes the Z80 wait in its RAM, with the reply 1,
; while the system changes the sound ROM for the cartridge's; command 3 starts it over; 2, the boot
; animation's music, does nothing.
;
; The commands and the way they are answered are from the NeoGeo Development Wiki (68k/Z80 communication).
; Built and checked like neogeo_system.s.

COMMAND	equ	$00			; read: the 68000's byte; write: clears it
NMI_ON	equ	$08
REPLY	equ	$0C

	di
	jp	start

	.org	$38
	reti

	.org	$66
	push	af
	in	a,(COMMAND)
	cp	1
	jr	z,wait_in_ram
	cp	3
	jr	z,restart
	out	(REPLY),a
	pop	af
	retn

start:	ld	sp,$FFFC
	im	1
	xor	a
	out	(COMMAND),a
	out	(REPLY),a
	out	(NMI_ON),a
idle:	jr	idle

restart:	ld	sp,$FFFC
	ld	hl,0
	push	hl
	retn

; The loop is JP $FFFD at $FFFD.
wait_in_ram:
	xor	a
	out	(REPLY),a
	out	(COMMAND),a
	ld	sp,$FFFC
	ld	hl,.loop
	push	hl
	retn
.loop:	ld	hl,$FFFD
	ld	(hl),$C3
	ld	($FFFE),hl
	ld	a,1
	out	(REPLY),a
	jp	$FFFD
sound_end:
