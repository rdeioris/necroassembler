; Palette: colour cycling and fades through the VGA DAC, on a picture that is drawn only once.
; Mode 13h pixels are indices into the DAC's 256 colours, so changing the colours (ports 3C8h
; and 3C9h) changes the picture with no pixel written: rotating a 64-colour rainbow makes the
; rings flow outwards, rotating 32 blues makes the waves below roll, and scaling every colour
; by a brightness fades the whole screen in from black and out again. Esc returns to DOS.
;
;   necro -t dos -o palette.com examples/dos/palette.s

        bits 16
        cpu 8086
        org 100h

; The program keeps its own copy of the 256 colours (the "master" palette, 768 bytes of R, G, B
; from 0 to 63) and every frame, in the vertical retrace:
;   1. sends all 256 colours to the DAC: index 0 to port 3C8h, then 768 bytes to 3C9h, each
;      multiplied by the brightness (0-64) / 64;
;   2. rotates two ranges of the master palette by one colour;
;   3. moves the brightness along: up from 0 (fade in), stays, down to 0 (fade out), and again.
; Writing the whole DAC takes 768 OUTs; on a slow PC only part of it fits in the retrace and
; programs send just the colours that changed.

C_RING  equ 64                  ; 64 colours: the rings, a rainbow
C_WAVE  equ 128                 ; 32 colours: the waves, dark to light blue and back
C_SHADE equ 254
C_TEXT  equ 255
RING_H  equ 150                 ; rings above, waves below
CX_     equ 160
CY_     equ 75

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h
        int 10h
        call output_palette     ; brightness 0: all black while the picture is drawn

        mov ax, 0a000h
        mov es, ax
        call draw_rings
        call draw_waves
        mov si, title
        mov di, 6*320 + (320 - 15*8)/2
        call draw_text
        mov si, subtitle
        mov di, 186*320 + (320 - 32*8)/2
        call draw_text
        push ds                 ; from now on ES = DS: only the palette changes
        pop es

main:
        call wait_retrace
        call output_palette
        call rotate
        call fade
        mov ah, 1               ; Esc?
        int 16h
        jz main
        mov ah, 0
        int 16h
        cmp ah, 1
        jne main
        mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; ---------------------------------------------------------------------------------------------
; the palette

; every colour of the master palette times level / 64, to the DAC
output_palette:
        mov dx, 3c8h            ; start at colour 0
        xor al, al
        out dx, al
        inc dx                  ; 3C9h: R, G, B, R, G, B... the index moves on after each B
        mov si, master
        mov bl, [level]
        mov cx, 768
.comp:  lodsb
        mul bl                  ; AX = value * level, then / 64: (AX << 2) >> 8
        shl ax, 1
        shl ax, 1
        mov al, ah
        out dx, al
        loop .comp
        ret

; the rainbow moves one colour towards the start (the rings flow outwards), the blues one
; towards the end
rotate:
        mov si, master + C_RING*3
        mov ax, [si]            ; keep the first colour
        mov bl, [si+2]
        mov di, si
        add si, 3
        mov cx, 63*3
        rep movsb               ; shift the other 63 down
        mov [di], ax            ; the first goes last
        mov [di+2], bl

        mov si, master + (C_WAVE+31)*3 + 2
        mov ax, [si-2]          ; keep the last colour
        mov bl, [si]
        mov di, si
        sub si, 3
        mov cx, 31*3
        std                     ; copy backwards: the ranges overlap
        rep movsb
        cld
        mov [di-2], ax          ; the last goes first
        mov [di], bl
        ret

; the brightness, over a cycle of 504 frames (7.2 s): 0 -> 64, hold, 64 -> 0, black
fade:
        inc word [frame]
        cmp word [frame], 504
        jb .when
        mov word [frame], 0
.when:  mov ax, [frame]
        cmp ax, 64
        jb .store               ; fading in: level = frame
        mov al, 64
        cmp word [frame], 420
        jb .store               ; holding
        mov ax, 484
        sub ax, [frame]         ; fading out: 64 -> 1
        jg .store
        xor ax, ax              ; black for a moment
.store: mov [level], al
        ret

; ---------------------------------------------------------------------------------------------
; the picture: drawn once

; rings around the centre: colour = 64 + (2 * distance) & 63. The distance is the integer
; square root of dx*dx + dy*dy, kept from pixel to pixel: it changes by little.
draw_rings:
        xor di, di
        xor si, si              ; r
        xor bp, bp              ; r * r
        mov word [y], 0
.row:   mov ax, [y]
        sub ax, CY_
        imul ax
        mov [dy2], ax
        mov word [x], 0
.col:   mov ax, [x]
        sub ax, CX_
        imul ax
        add ax, [dy2]           ; d2 = dx*dx + dy*dy (at most 31225)
.up:    mov cx, si              ; while (r + 1)^2 <= d2: r += 1
        add cx, cx
        inc cx
        add cx, bp
        cmp cx, ax
        ja .down
        mov bp, cx
        inc si
        jmp short .up
.down:  cmp bp, ax              ; while r^2 > d2: r -= 1
        jbe .put
        mov cx, si
        add cx, cx
        dec cx
        sub bp, cx
        dec si
        jmp short .down
.put:   mov ax, si
        add al, al
        and al, 63
        add al, C_RING
        stosb
        inc word [x]
        cmp word [x], 320
        jb .col
        inc word [y]
        cmp word [y], RING_H
        jb .row
        ret

; wavy stripes: colour = 128 + (y + sine(2x) / 16) & 31
draw_waves:
        mov di, RING_H*320
        mov dx, RING_H
.row:   xor cx, cx
.col:   mov bx, cx
        add bx, bx
        and bx, 255
        mov al, [sine+bx]
        mov ah, al
        sar ah, 1               ; sine / 16 (signed)
        sar ah, 1
        sar ah, 1
        sar ah, 1
        mov al, dl
        add al, ah
        and al, 31
        add al, C_WAVE
        stosb
        inc cx
        cmp cx, 320
        jb .col
        inc dx
        cmp dx, 200
        jb .row
        ret

; SI = zero-terminated string, DI = top left: 8x8 characters from the BIOS font, with a shadow
draw_text:
        push di
        add di, 321
        mov byte [color], C_SHADE
        push si
        call .string
        pop si
        pop di
        mov byte [color], C_TEXT
.string:
        lodsb
        test al, al
        jz .done
        push si
        push ds
        xor ah, ah              ; the glyph: 8 bytes, one a row, bit 7 = the left pixel
        mov cl, 3
        shl ax, cl
        mov bl, [color]
        lds si, [font]
        add si, ax
        mov dx, 8
.row:   lodsb
        mov ah, al
        mov cx, 8
.bit:   shl ah, 1
        jnc .skip
        mov [es:di], bl
.skip:  inc di
        loop .bit
        add di, 320-8
        dec dx
        jnz .row
        sub di, 8*320-8
        pop ds
        pop si
        jmp short .string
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

; ---------------------------------------------------------------------------------------------
; data

; the master palette: 256 colours of R, G, B (0-63)
master:
        times 64*3 db 0         ; 0-63 unused (black)
        ; 64-127: a rainbow
        db 63, 16, 16,  63, 20, 16,  63, 25, 16,  63, 29, 16,  63, 33, 16,  63, 38, 16,  63, 42, 16,  63, 47, 16
        db 63, 51, 16,  63, 56, 16,  63, 60, 16,  62, 63, 16,  57, 63, 16,  53, 63, 16,  48, 63, 16,  44, 63, 16
        db 39, 63, 16,  35, 63, 16,  31, 63, 16,  26, 63, 16,  22, 63, 16,  17, 63, 16,  16, 63, 19,  16, 63, 23
        db 16, 63, 28,  16, 63, 32,  16, 63, 36,  16, 63, 41,  16, 63, 45,  16, 63, 50,  16, 63, 54,  16, 63, 59
        db 16, 63, 63,  16, 59, 63,  16, 54, 63,  16, 50, 63,  16, 45, 63,  16, 41, 63,  16, 36, 63,  16, 32, 63
        db 16, 28, 63,  16, 23, 63,  16, 19, 63,  17, 16, 63,  22, 16, 63,  26, 16, 63,  31, 16, 63,  35, 16, 63
        db 39, 16, 63,  44, 16, 63,  48, 16, 63,  53, 16, 63,  57, 16, 63,  62, 16, 63,  63, 16, 60,  63, 16, 56
        db 63, 16, 51,  63, 16, 47,  63, 16, 42,  63, 16, 38,  63, 16, 33,  63, 16, 29,  63, 16, 25,  63, 16, 20
        ; 128-159: blues, dark to light and back
        db 4, 8, 20,  4, 8, 20,  5, 10, 22,  6, 11, 24,  7, 14, 26,  8, 17, 30,  10, 20, 33,  12, 24, 37
        db 14, 28, 42,  16, 32, 46,  18, 36, 50,  20, 39, 53,  21, 42, 57,  22, 45, 59,  23, 46, 61,  24, 48, 63
        db 24, 48, 63,  24, 48, 63,  23, 46, 61,  22, 45, 59,  21, 42, 57,  20, 39, 53,  18, 36, 50,  16, 32, 46
        db 14, 28, 42,  12, 24, 37,  10, 20, 33,  8, 17, 30,  7, 14, 26,  6, 11, 24,  5, 10, 22,  4, 8, 20
        times (254-160)*3 db 0  ; 160-253 unused
        db 0, 0, 0              ; 254 text shadow
        db 63, 63, 63           ; 255 text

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

title    db "VGA DAC PALETTE", 0
subtitle db "NO PIXEL CHANGES AFTER THE START", 0

font    dd 0
x       dw 0
y       dw 0
dy2     dw 0
frame   dw 0
level   db 0
color   db 0
