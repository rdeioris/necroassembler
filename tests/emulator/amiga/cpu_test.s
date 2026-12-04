; PLATFORM amiga
; DRIVER a500 -bios kick13
; BOOT 68000 amiga_boot.s a500/315093-02.u2
; FRAMES 30
; EXPECT $10000 9A BC 41 4D 49 47 41 00 12 34 42 01 00 2D 00 06
;
* An AmigaOS executable in Motorola (Devpac) format: labels in column 1 without colons,
* directives without dots, comments after the operands.
*
* Every absolute reference to a label goes through the RELOC32 table, so wrong relocations
* show up as wrong results. tests/emulator/support/amiga_boot.s loads the program at $20000
* and calls it; results go to chip RAM at $10000.

RESULT	equ	$10000

	rsreset
res_word	rs.w	1
res_text	rs.b	6
res_ptr		rs.w	1
res_sub		rs.b	1
res_flag	rs.b	1
res_sum		rs.w	1
res_size	rs.w	1

STORE	macro
	move.\0	\1,\2(a5)
	endm

start	lea	RESULT,a5		a constant: not relocated

	move.l	#table,d0		relocated immediate
	move.l	d0,a0
	STORE.w	4(a0),res_word		9A BC

	lea	message,a1		relocated absolute address
	lea	res_text(a5),a2
.copy	move.b	(a1)+,(a2)+
	bne.s	.copy			41 4D 49 47 41 00

	move.l	pointer,a3		relocated pointer in data
	STORE.w	(a3),res_ptr		12 34

	jsr	sub			relocated absolute call
	STORE.b	d0,res_sub		42

	ifeq	res_size-14
	STORE.b	#1,res_flag		01: the rs offsets add up
	endc

	moveq	#0,d0
	moveq	#9,d1
.sum	add.w	d1,d0
	dbra	d1,.sum
	STORE.w	d0,res_sum		00 2D (0 + 1 + ... + 9)
	STORE.w	#res_size/2-1,res_size	00 06

	lea	CUSTOM,a6
	move.w	#$00F0,COLOR00(a6)	green
	rts

sub	moveq	#$42,d0
	rts

table	dc.w	$1234,$5678,$9ABC
pointer	dc.l	table
message	dc.b	'AMIGA',0
	even
	end
