; DMA: Sound Blaster digital sound fed by the 8237 DMA controller in auto-init mode, endlessly.
; The CPU synthesises 8-bit samples into a two-half buffer; DMA channel 1 streams it to the DSP
; at 11 kHz with no CPU help, looping by itself, and the card raises IRQ 7 each time a half has
; been played so that the CPU can refill it. The screen shows the buffer and where the DMA
; controller is in it, read back from its count register. Esc stops the sound and returns to DOS.
;
;   necro -t dos -o dma.com examples/dos/dma.s

        bits 16
        cpu 8086
        org 100h

; The 8237 DMA controller copies bytes between memory and a card while the CPU does something
; else. Channel 1 (8-bit) is the Sound Blaster's. It is given a 20-bit address, split into a
; 16-bit address (port 02h) and a page (port 83h, the top 4 bits), a count less one (port 03h)
; and a mode (port 0Bh). The address counts up inside its page and does not carry into it, so a
; buffer must not cross a 64 KiB boundary. In auto-init mode the controller reloads the address
; and count when the count runs out and starts over: a ring buffer that plays forever.
;
; The Sound Blaster's DSP (ports 22xh, here at 220h, IRQ 7, DMA 1: the usual settings and
; DOSBox's) is told the sample rate and a block length. Every time it has taken a block from
; the DMA controller it raises its IRQ; with a block of half the buffer, that interrupt means
; "the half just played is free". Commands used here work on every card from the SB 2.0 to the
; SB16 (which also has its own 41h rate / C6h transfer commands).

SB      equ 220h
DSP_RESET  equ SB+6
DSP_READ   equ SB+0ah
DSP_WRITE  equ SB+0ch           ; write: data or command; read: bit 7 = busy
DSP_STATUS equ SB+0eh           ; read: bit 7 = data waiting; also acknowledges the 8-bit IRQ
IRQ     equ 7                   ; -> INT 0Fh
BUF_LEN equ 8192
HALF    equ BUF_LEN/2
TC      equ 165                 ; time constant: 256 - 1000000 / rate -> 10989 Hz
NOTE    equ 1374                ; samples in an eighth of a second

C_BG    equ 0
C_TEXT  equ 1
C_DIM   equ 2
C_WAVE0 equ 3
C_WAVE1 equ 4
C_PANEL equ 5
C_MARK  equ 6

PANEL_X equ 32
PANEL_Y equ 56
MID_Y   equ PANEL_Y+32

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h
        int 10h
        mov al, 0
        mov si, palette
        mov cx, 7
        call set_palette
        mov ax, 0a000h
        mov es, ax
        mov si, title
        mov di, 8*320 + (320 - 34*8)/2
        mov bl, C_TEXT
        call draw_string

        ; reset the DSP: 1 then 0 to the reset port at least 3 us apart, then it answers AAh
        mov dx, DSP_RESET
        mov al, 1
        out dx, al
        mov cx, 16              ; a few slow port reads make the delay
.delay: in al, dx
        loop .delay
        xor al, al
        out dx, al
        mov cx, 1000
.wait:  mov dx, DSP_STATUS
        in al, dx
        test al, 80h
        jz .again
        mov dx, DSP_READ
        in al, dx
        cmp al, 0aah
        je .found
.again: loop .wait
        mov si, no_card
        mov di, 96*320 + (320 - 24*8)/2
        mov bl, C_TEXT
        call draw_string
        jmp wait_esc            ; nothing to play on: just wait for Esc

.found: mov al, 0e1h            ; DSP version: two bytes
        call dsp_write
        call dsp_read
        add al, '0'
        mov [info+4], al
        call dsp_read
        aam                     ; AH = tens, AL = units
        add ax, 3030h
        mov [info+6], ah
        mov [info+7], al
        mov si, info
        mov di, 20*320 + (320 - 36*8)/2
        mov bl, C_DIM
        call draw_string

        call find_buffer
        call draw_panel
        mov byte [free], 0      ; fill both halves before anything plays
        call fill_half
        mov byte [free], 1
        call fill_half

        ; the interrupt: our handler on INT 0Fh, IRQ 7 unmasked in the PIC (bit 7 of port 21h)
        push es
        mov ax, 3500h + 8 + IRQ
        int 21h
        mov [old_irq], bx
        mov [old_irq+2], es
        pop es
        mov dx, sb_irq
        mov ax, 2500h + 8 + IRQ
        int 21h
        in al, 21h
        mov [old_mask], al
        and al, 0ffh - (1 << IRQ)
        out 21h, al

        ; the DMA controller, channel 1
        mov al, 05h             ; mask channel 1 (bit 2 = mask, bits 0-1 = channel) while
        out 0ah, al             ; it is set up
        out 0ch, al             ; clear the byte flip-flop: next byte is a low byte
        mov al, 59h             ; mode: single transfers (01), address up (0), auto-init (1),
        out 0bh, al             ; read from memory (10), channel 1 (01)
        mov ax, [buf_phys]
        out 02h, al             ; address, low then high
        mov al, ah
        out 02h, al
        mov al, [buf_page]
        out 83h, al             ; page (channel 1's page register is at 83h)
        mov ax, BUF_LEN-1
        out 03h, al             ; count - 1, low then high
        mov al, ah
        out 03h, al
        mov al, 01h             ; unmask channel 1
        out 0ah, al

        ; the DSP
        mov al, 0d1h            ; speaker (the output amplifier) on
        call dsp_write
        mov al, 40h             ; time constant
        call dsp_write
        mov al, TC
        call dsp_write
        mov al, 48h             ; block size - 1: an interrupt every half buffer
        call dsp_write
        mov al, (HALF-1) & 0ffh
        call dsp_write
        mov al, (HALF-1) >> 8
        call dsp_write
        mov al, 1ch             ; 8-bit auto-init output: from now on it plays by itself
        call dsp_write

main:
        call wait_retrace
        cmp byte [pending], 0   ; a half to refill?
        je .show
        mov byte [pending], 0
        call fill_half
.show:  call show_position
        mov ah, 1               ; Esc?
        int 16h
        jz main
        mov ah, 0
        int 16h
        cmp ah, 1
        jne main

        mov al, 0dah            ; leave auto-init mode, then speaker off
        call dsp_write
        mov al, 0d3h
        call dsp_write
        mov al, 05h             ; mask DMA channel 1
        out 0ah, al
        mov al, [old_mask]      ; IRQ 7 back as it was, and its vector
        out 21h, al
        push ds
        lds dx, [old_irq]
        mov ax, 2500h + 8 + IRQ
        int 21h
        pop ds
        jmp short quit

wait_esc:
        mov ah, 0
        int 16h
        cmp ah, 1
        jne wait_esc
quit:   mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; ---------------------------------------------------------------------------------------------
; the Sound Blaster's interrupt: a half has been played

sb_irq:
        push ax
        push dx
        push ds
        push cs
        pop ds
        mov dx, DSP_STATUS      ; reading the status port acknowledges the DSP's interrupt
        in al, dx
        inc word [irqs]
        mov al, [next_free]     ; the halves finish in turn: 0, 1, 0, 1...
        mov [free], al
        xor byte [next_free], 1
        mov byte [pending], 1
        mov al, 20h             ; end of interrupt to the PIC
        out 20h, al
        pop ds
        pop dx
        pop ax
        iret

; AL = byte for the DSP: wait until its write port is not busy (bit 7 clear)
dsp_write:
        push dx
        push ax
        mov dx, DSP_WRITE
.busy:  in al, dx
        test al, 80h
        jnz .busy
        pop ax
        out dx, al
        pop dx
        ret

; -> AL = byte from the DSP, once one is there (status bit 7)
dsp_read:
        push dx
        mov dx, DSP_STATUS
.wait:  in al, dx
        test al, 80h
        jz .wait
        mov dx, DSP_READ
        in al, dx
        pop dx
        ret

; The buffer goes after the program, in our own segment. Its 20-bit address is segment * 16 +
; offset; if its 8 KiB would cross a 64 KiB page, it moves up to the start of the next page
; (16 KiB are kept free for that).
find_buffer:
        mov ax, cs
        mov dx, ax
        mov cl, 4
        shl ax, cl              ; low 16 bits of segment * 16
        mov cl, 12
        shr dx, cl              ; top 4 bits: the page
        mov bx, area
        add ax, bx
        adc dx, 0
        mov cx, ax
        add cx, BUF_LEN
        jnc .fits               ; no carry: does not cross
        neg ax                  ; bytes to the next page
        add bx, ax
        xor ax, ax
        inc dx
.fits:  mov [buffer], bx
        mov [buf_phys], ax
        mov [buf_page], dl
        ret

; ---------------------------------------------------------------------------------------------
; the music: an arpeggio over a bass line, synthesised a half buffer at a time

; [free] = the half to fill (0 or 1); then draws it
fill_half:
        mov di, [buffer]
        cmp byte [free], 0
        je .first
        add di, HALF
.first: push es
        push ds
        pop es
        mov cx, HALF
.sample:
        dec word [left]         ; a new note?
        jnz .synth
        call next_note
.synth: dec byte [decay]        ; every 128 samples the lead loses 1/8 of its volume
        jnz .lead
        mov byte [decay], 128
        mov al, [volume]
        shr al, 1
        shr al, 1
        shr al, 1
        sub [volume], al
.lead:  mov ax, [lead_step]     ; lead: a square wave, + or - the volume
        add [lead_phase], ax
        mov bl, [volume]
        test byte [lead_phase+1], 80h
        jz .bass
        neg bl
.bass:  mov ax, [bass_step]     ; bass: a triangle wave, -32..31
        add [bass_phase], ax
        mov al, [bass_phase+1]
        test al, 80h
        jz .up
        not al
.up:    sub al, 64
        sar al, 1
        add al, bl              ; mix, and make it unsigned: 8-bit DSP samples are 0-255,
        add al, 128             ; with silence at 128
        stosb
        loop .sample
        pop es
        jmp draw_half

next_note:
        mov word [left], NOTE
        mov byte [volume], 56
        mov bx, [song_at]
        mov ax, [song+bx]
        mov [lead_step], ax
        test bx, 15             ; the bass changes with each chord (8 notes)
        jnz .same
        push bx
        mov cl, 4
        shr bx, cl
        shl bx, 1
        mov ax, [bass+bx]
        mov [bass_step], ax
        pop bx
.same:  add bx, 2
        and bx, 63              ; 4 chords of 8 notes
        mov [song_at], bx
        ret

; ---------------------------------------------------------------------------------------------
; the screen

; the panel: one column per 32 bytes of the buffer, half 0 on the left, half 1 on the right
draw_panel:
        mov di, (PANEL_Y-2)*320 + PANEL_X-2
        mov cx, 256+4
        mov dx, 64+4
        mov al, C_PANEL
        call fill_rect
        mov si, labels
        mov di, (PANEL_Y+72)*320 + PANEL_X
        mov bl, C_DIM
        call draw_string
        mov si, legend
        mov di, 160*320 + (320 - 36*8)/2
        mov bl, C_DIM
        jmp draw_string

; [free] = the half just filled: draw its 128 columns as lines from the middle
draw_half:
        mov di, PANEL_Y*320 + PANEL_X
        mov si, [buffer]
        mov bl, C_WAVE0
        cmp byte [free], 0
        je .first
        add di, 128
        add si, HALF
        mov bl, C_WAVE1
.first: push di
        mov cx, 128
        mov dx, 64
        mov al, C_BG
        call fill_rect
        pop di
        mov cx, 128
.col:   mov al, [si]            ; y = 255 - sample, / 4: 0..63
        not al
        shr al, 1
        shr al, 1
        xor ah, ah
        push di
        push cx
        mov cx, ax
        sub cx, 32              ; from the middle (row 32) up or down
        jz .next
        mov dx, 320
        jns .line
        neg cx
        neg dx
.line:  add di, 32*320
.pixel: add di, dx
        mov [es:di], bl
        loop .pixel
.next:  pop cx
        pop di
        inc di
        add si, 32
        loop .col
        ret

; the DMA controller's count register: how many bytes are left before it starts over
show_position:
        out 0ch, al             ; clear the flip-flop, then low and high byte
        in al, 03h
        mov ah, al
        in al, 03h
        xchg al, ah
        push ax
        mov bx, BUF_LEN-1       ; position = length - 1 - count
        sub bx, ax
        mov cl, 5
        shr bx, cl              ; the column
        mov di, [marker]        ; move the marker under the panel
        mov cx, 3
        mov dx, 6
        mov al, C_BG
        call fill_rect
        lea di, [(PANEL_Y+65)*320 + PANEL_X - 1 + bx]
        mov [marker], di
        mov cx, 3
        mov dx, 6
        mov al, C_MARK
        call fill_rect
        pop ax
        mov di, numbers+10
        call four_digits
        mov ax, [irqs]
        mov di, numbers+29
        call four_digits
        mov si, numbers
        mov di, 176*320 + (320 - 33*8)/2
        mov bx, C_TEXT
        jmp draw_string_bg

; AX -> four digits at DI
four_digits:
        mov bx, 10
        mov cx, 4
        add di, 3
.digit: xor dx, dx
        div bx
        add dl, '0'
        mov [di], dl
        dec di
        loop .digit
        ret

; DI = top left, CX = width, DX = height, AL = colour
fill_rect:
.row:   push cx
        push di
        rep stosb
        pop di
        pop cx
        add di, 320
        dec dx
        jnz .row
        ret

; SI = zero-terminated string, DI = top left, BL = colour: the BIOS's 8x8 font
draw_string:
        mov bh, 0ffh            ; no background
; the same with BH = background colour
draw_string_bg:
.char:  lodsb
        test al, al
        jz .done
        push si
        push ds
        xor ah, ah              ; the glyph: 8 bytes, one a row, bit 7 = the left pixel
        mov cl, 3
        shl ax, cl
        lds si, [font]
        add si, ax
        mov dx, 8
.row:   lodsb
        mov ah, al
        mov cx, 8
.bit:   mov al, bh
        shl ah, 1
        jnc .put
        mov al, bl
.put:   cmp al, 0ffh
        je .skip
        mov [es:di], al
.skip:  inc di
        loop .bit
        add di, 320-8
        dec dx
        jnz .row
        sub di, 8*320-8
        pop ds
        pop si
        jmp short .char
.done:  ret

wait_retrace:
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret

; AL = first colour, SI = RGB triples (0..63), CX = colours
set_palette:
        mov dx, 3c8h
        out dx, al
        inc dx
        mov ax, cx
        add cx, cx
        add cx, ax
.next:  lodsb
        out dx, al
        loop .next
        ret

; ---------------------------------------------------------------------------------------------
; data

palette:
        db 0, 2, 8              ; 0 background
        db 63, 63, 63           ; 1 text
        db 34, 38, 50           ; 2 dim text
        db 20, 56, 63           ; 3 half 0
        db 63, 40, 16           ; 4 half 1
        db 12, 14, 30           ; 5 panel frame
        db 63, 63, 20           ; 6 DMA marker

; phase steps (frequency * 65536 / 10989) of the lead, 4 chords of 8 eighths
song:
        dw 2624, 3121, 3932, 5248, 3932, 3121, 2624, 3121       ; A minor
        dw 2083, 2624, 3121, 4165, 3121, 2624, 2083, 2624       ; F
        dw 3121, 3932, 4676, 6241, 4676, 3932, 3121, 3932       ; C
        dw 2338, 2945, 3503, 4676, 3503, 2945, 2338, 2945       ; G
bass:
        dw 656, 521, 780, 584   ; A2, F2, C3, G2

title   db "SOUND BLASTER: 8237 DMA, AUTO-INIT", 0
info    db "DSP 0.00  220H  IRQ 7  DMA 1  11 KHZ", 0
no_card db "NO SOUND BLASTER AT 220H", 0
labels  db "    HALF 0          HALF 1", 0
legend  db "CPU REFILLS ONE HALF WHILE DMA PLAYS", 0
numbers db "DMA COUNT 0000    INTERRUPTS 0000", 0

font       dd 0
old_irq    dd 0
old_mask   db 0
buffer     dw 0
buf_phys   dw 0
buf_page   db 0
marker     dw 0
irqs       dw 0
free       db 0
next_free  db 0
pending    db 0
song_at    dw 0
left       dw 1
decay      db 128
volume     db 0
lead_step  dw 0
lead_phase dw 0
bass_step  dw 0
bass_phase dw 0

area:                           ; the sound buffer goes here (16 KiB kept free)
