; PLATFORM amiga
; DRIVER a500 -bios kick13
; BOOT 68000 amiga_boot.s a500/315093-02.u2
; FRAMES 30
; EXPECT $10100 00 06 00 00 00 00 12 34 56 78 FF FF 5A
;
* Separate code, data and bss hunks (each with its own relocations), register aliases,
* include directories and `*` comments. Results go to chip RAM at OUT.

	incdir	"include"
	include	"values.i"		defines OUT and MAGIC

ptr	equr	a4
count	equr	d3
saved	reg	d2-d3/a4

	section	main,code
start	lea	OUT,a5
	lea	table,ptr		* into the data hunk
	moveq	#2,count
	moveq	#0,d0
.sum	add.w	(ptr)+,d0
	dbra	count,.sum
	move.w	d0,(a5)			00 06
	lea	buffer,a0		* the bss hunk, cleared by the loader
	move.l	(a0),2(a5)		00 00 00 00
	move.l	#MAGIC,(a0)
	move.l	pointer,a1		* a pointer from the data hunk to the bss hunk
	move.l	(a1),6(a5)		12 34 56 78
	movem.l	saved,-(sp)
	moveq	#0,d2
	moveq	#0,count
	movem.l	(sp)+,saved
	move.w	count,10(a5)		FF FF, left by dbra and restored by movem
	jsr	helper			* in the second part of the code hunk
	move.b	d0,12(a5)		5A
	lea	CUSTOM,a6
	move.w	#$00F0,COLOR00(a6)	green
	rts

	section	tables,data
table	dc.w	1,2,3
pointer	dc.l	buffer

	section	vars,bss
	ds.l	1
buffer	ds.l	2

	section	main,code
helper	moveq	#$5A,d0
	rts
