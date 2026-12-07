; Interrupts: IRQ 0 sped up to 1000 Hz, drawing a comet while DOS's clock keeps the right time.
; Reprograms counter 0 of the 8253/8254 timer from the BIOS's 18.2 Hz to 1000 Hz and hooks INT 8.
; Every tick the handler moves a point along a Lissajous curve, erasing the end of its trail;
; every 65536 timer clocks it passes the tick on to the old handler, so DOS's clock keeps the
; right time, as the two counters on screen show. Esc restores both and returns to DOS.
;
;   necro -t dos -o interrupts.com examples/dos/interrupts.s

        bits 16
        cpu 8086
        org 100h

; The PIT's counter 0 counts down from a divisor at 1193182 Hz and raises IRQ 0 every time it
; reaches zero; the 8259 PIC turns IRQ 0 into INT 8. The BIOS sets the largest divisor (0 =
; 65536), 18.2 interrupts a second, and its INT 8 handler counts them in the dword at 0040:006C:
; that is DOS's time of day. A program wanting a faster clock writes a smaller divisor (port 43h
; command 36h: counter 0, low byte then high byte, mode 3; then the divisor to port 40h) and must
; still call the old handler at the old rate. Adding the divisor to a 16-bit total at each tick
; does it exactly: the total carries every 65536 clocks.
;
; A hardware interrupt can arrive between any two instructions of the program: the handler saves
; every register it changes, sets DS itself (it could be anything), and tells the PIC it has
; finished (EOI, 20h to port 20h), or the old handler, which does that too, is jumped to instead.

RATE    equ 1000
DIVISOR equ 1193182/RATE        ; 1193
TRAIL   equ 256                 ; points in the comet's tail

C_BG    equ 0
C_TEXT  equ 1
C_DIM   equ 2
C_COMET equ 32                  ; 32 colours of a rainbow

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h
        int 10h
        call set_colors
        mov ax, 0a000h
        mov es, ax
        mov si, title
        mov di, 6*320 + (320 - 29*8)/2
        mov bx, C_BG*256 + C_TEXT
        call draw_string
        mov si, subtitle
        mov di, 18*320 + (320 - 35*8)/2
        mov bx, C_BG*256 + C_DIM
        call draw_string

        push es                 ; the BIOS's tick count now, to count from
        mov ax, 40h
        mov es, ax
        mov ax, [es:6ch]
        mov [bios_start], ax
        mov ax, 3508h           ; INT 21h AH=35h: the old INT 8 handler in ES:BX
        int 21h
        mov [old_int8], bx
        mov [old_int8+2], es
        pop es

        cli                     ; no interrupts while the vector and the rate change
        mov dx, int8            ; INT 21h AH=25h: DS:DX becomes the INT 8 handler
        mov ax, 2508h
        int 21h
        mov al, 36h             ; counter 0: low then high byte, mode 3
        out 43h, al
        mov ax, DIVISOR
        out 40h, al
        mov al, ah
        out 40h, al
        sti

main:
        call wait_retrace       ; the main program only updates the numbers
        call show_times
        mov ah, 1               ; Esc?
        int 16h
        jz main
        mov ah, 0
        int 16h
        cmp ah, 1
        jne main

        cli                     ; the BIOS's rate and handler back
        mov al, 36h
        out 43h, al
        xor al, al              ; divisor 0 = 65536
        out 40h, al
        out 40h, al
        push ds
        lds dx, [old_int8]
        mov ax, 2508h
        int 21h
        pop ds
        sti
        mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; ---------------------------------------------------------------------------------------------
; the interrupt handler, 1000 times a second

int8:
        push ax
        push bx
        push cx
        push dx
        push di
        push ds
        push es
        push cs                 ; our variables
        pop ds
        mov ax, 0a000h          ; the screen
        mov es, ax

        inc word [ms]           ; the handler's own clock
        cmp word [ms], 1000
        jb .comet
        mov word [ms], 0
        inc word [seconds]

.comet: mov bl, [head]          ; erase the oldest point of the trail...
        xor bh, bh
        shl bx, 1
        mov di, [trail+bx]
        mov word [es:di], C_BG*257       ; (each point is 2x2 pixels)
        mov word [es:di+320], C_BG*257
        add word [phase_x], 0180h ; ...and plot a new one: x and y are sines at a ratio of
        add word [phase_y], 0201h ; 3:4, slightly off so that the figure turns slowly
        push bx
        mov bl, [phase_y+1]
        xor bh, bh
        mov al, [sine+bx]
        cbw
        sar ax, 1               ; y = 104 + sine / 2
        add ax, 104
        mov cl, 6               ; DI = y * 320 = y*64 + y*256 (the 8086 shifts by 1 or by CL)
        shl ax, cl
        mov di, ax
        shl ax, 1
        shl ax, 1
        add di, ax
        mov bl, [phase_x+1]
        mov al, [sine+bx]
        cbw
        mov dx, ax              ; x = 160 + sine * 9/8
        sar dx, 1
        sar dx, 1
        sar dx, 1
        add ax, dx
        add ax, 160
        add di, ax
        pop bx
        mov [trail+bx], di
        mov al, [ticks]         ; the colour moves through the rainbow every 512 ticks
        shr al, 1
        shr al, 1
        shr al, 1
        shr al, 1
        and al, 31
        add al, C_COMET
        mov ah, al
        mov [es:di], ax
        mov [es:di+320], ax
        inc byte [head]         ; 256 entries: the byte wraps by itself
        inc word [ticks]

        add word [chain], DIVISOR ; 65536 clocks since the last BIOS tick?
        jc .bios
        mov al, 20h             ; no: end of interrupt, back to the program
        out 20h, al
        pop es
        pop ds
        pop di
        pop dx
        pop cx
        pop bx
        pop ax
        iret
.bios:  pop es                  ; yes: the old handler counts the tick, sends the EOI and
        pop ds                  ; returns with IRET for us
        pop di
        pop dx
        pop cx
        pop bx
        pop ax
        jmp far [cs:old_int8]

; ---------------------------------------------------------------------------------------------
; the numbers

; "HANDLER:  12.345 S" from our 1000 Hz count, "BIOS:  12.3 S" from 0040:006C
show_times:
        cli                     ; read the two words together, without a tick in between
        mov ax, [seconds]
        mov dx, [ms]
        sti
        push dx
        mov di, line1+19
        mov cx, 4
        call decimal
        mov di, line1+19
        call blank_zeros
        pop ax
        mov di, line1+24
        mov cx, 3
        call decimal
        push es
        mov ax, 40h
        mov es, ax
        mov ax, [es:6ch]        ; ticks since we started, in tenths of a second: * 100 / 182
        pop es
        sub ax, [bios_start]
        mov dx, 100
        mul dx
        mov bx, 182
        div bx
        xor dx, dx
        mov bx, 10
        div bx
        push dx
        mov di, line2+19
        mov cx, 4
        call decimal
        mov di, line2+19
        call blank_zeros
        pop ax
        add al, '0'
        mov [line2+24], al
        mov si, line1
        mov di, 172*320 + (320 - 29*8)/2
        mov bx, C_BG*256 + C_TEXT
        call draw_string
        mov si, line2
        mov di, 184*320 + (320 - 29*8)/2
        mov bx, C_BG*256 + C_TEXT
        jmp draw_string

; AX = number, CX = digits, DI = where: with leading zeros
decimal:
        push bx
        mov bx, 10
        add di, cx
.digit: dec di
        xor dx, dx
        div bx
        add dl, '0'
        mov [di], dl
        loop .digit
        pop bx
        ret

; DI = a number's first digit: its leading zeros become spaces, up to the '.' after them
blank_zeros:
        cmp byte [di], '0'
        jne .done
        cmp byte [di+1], '0'    ; the digit before the point stays
        jb .done
        mov byte [di], ' '
        inc di
        jmp short blank_zeros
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

; SI = zero-terminated string, DI = top left, BL = colour, BH = background: the BIOS's font
draw_string:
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
.put:   stosb
        loop .bit
        add di, 320-8
        dec dx
        jnz .row
        sub di, 8*320-8
        pop ds
        pop si
        jmp short .char
.done:  ret

; colours 0-2 from a table, 32-63 a rainbow: red, yellow, green, cyan, blue, magenta
set_colors:
        mov dx, 3c8h
        xor al, al
        out dx, al
        inc dx
        mov si, palette
        mov cx, 9
.fixed: lodsb
        out dx, al
        loop .fixed
        dec dx
        mov al, C_COMET
        out dx, al
        inc dx
        xor bx, bx
.color: mov al, [rainbow+bx]    ; R, G, B: the same curve a third of the way apart
        out dx, al
        mov al, [rainbow+bx+11]
        out dx, al
        mov al, [rainbow+bx+21]
        out dx, al
        inc bx
        cmp bx, 32
        jb .color
        ret

; ---------------------------------------------------------------------------------------------
; data

palette:
        db 0, 0, 4              ; background
        db 63, 63, 63           ; text
        db 36, 40, 52           ; dim text
; a hump, repeated: each colour channel reads it at a different offset
rainbow:
        db 63, 63, 63, 63, 63, 63, 51, 40, 28, 16, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4
        db 16, 28, 40, 51, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 51, 40, 28, 16, 4, 4
        db 4, 4, 4, 4, 4, 4, 4, 4, 16, 28, 40, 51, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63

; sine, -127..127 over 256 steps
sine:
        db 0, 3, 6, 9, 12, 16, 19, 22, 25, 28, 31, 34, 37, 40, 43, 46
        db 49, 51, 54, 57, 60, 63, 65, 68, 71, 73, 76, 78, 81, 83, 85, 88
        db 90, 92, 94, 96, 98, 100, 102, 104, 106, 107, 109, 111, 112, 113, 115, 116
        db 117, 118, 120, 121, 122, 122, 123, 124, 125, 125, 126, 126, 126, 127, 127, 127
        db 127, 127, 127, 127, 126, 126, 126, 125, 125, 124, 123, 122, 122, 121, 120, 118
        db 117, 116, 115, 113, 112, 111, 109, 107, 106, 104, 102, 100, 98, 96, 94, 92
        db 90, 88, 85, 83, 81, 78, 76, 73, 71, 68, 65, 63, 60, 57, 54, 51
        db 49, 46, 43, 40, 37, 34, 31, 28, 25, 22, 19, 16, 12, 9, 6, 3
        db 0, -3, -6, -9, -12, -16, -19, -22, -25, -28, -31, -34, -37, -40, -43, -46
        db -49, -51, -54, -57, -60, -63, -65, -68, -71, -73, -76, -78, -81, -83, -85, -88
        db -90, -92, -94, -96, -98, -100, -102, -104, -106, -107, -109, -111, -112, -113, -115, -116
        db -117, -118, -120, -121, -122, -122, -123, -124, -125, -125, -126, -126, -126, -127, -127, -127
        db -127, -127, -127, -127, -126, -126, -126, -125, -125, -124, -123, -122, -122, -121, -120, -118
        db -117, -116, -115, -113, -112, -111, -109, -107, -106, -104, -102, -100, -98, -96, -94, -92
        db -90, -88, -85, -83, -81, -78, -76, -73, -71, -68, -65, -63, -60, -57, -54, -51
        db -49, -46, -43, -40, -37, -34, -31, -28, -25, -22, -19, -16, -12, -9, -6, -3

title    db "IRQ 0 REPROGRAMMED TO 1000 HZ", 0
subtitle db "EVERY POINT IS DRAWN BY THE HANDLER", 0
line1    db "OUR 1000 HZ CLOCK  0000.000 S", 0
line2    db "BIOS 18.2 HZ CLOCK 0000.0 S  ", 0

font       dd 0
old_int8   dd 0
bios_start dw 0
ms         dw 0
seconds    dw 0
ticks      dw 0
chain      dw 0
phase_x    dw 0
phase_y    dw 0
head       db 0
trail      times TRAIL dw 0
