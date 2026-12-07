; Scroll: a 512x496 map scrolled smoothly in both directions by the VGA's CRT controller.
; Unchained 256-colour VGA ("mode X") holds a picture far bigger than the screen; the CRTC
; start address picks which part is shown, a byte (4 pixels) at a time, and the attribute
; controller's pixel panning register moves it by single pixels. A split screen (line compare)
; keeps a status bar still below it. The CPU writes three registers a frame and never moves a
; pixel. Esc returns to DOS.
;
;   necro -t dos -o scroll.com examples/dos/scroll.s

        bits 16
        cpu 8086
        org 100h

; In mode 13h the VGA's 256 KiB sit in four planes of 64 KiB, but "chain-4" addressing hides
; them: the CPU sees one linear 64000-byte screen and three quarters of the memory go unused.
; Turning chain-4 off gives the whole 256 KiB to the program: byte n of the A000 window is then
; four pixels, one in each plane, and the sequencer's map mask (index 2 at 3C4h) chooses which
; planes a write goes to. Pixel x of a row is in plane x & 3, at byte x / 4.
;
; The CRT controller (index 3D4h, data 3D5h) reads the screen from that memory:
;   * offset (CRTC 13h): the distance between rows, in units of 2 bytes. 64 makes rows of
;     128 bytes, 512 pixels: the screen is a 320-pixel window on a 512-pixel-wide picture;
;   * start address (CRTC 0Ch high, 0Dh low): the byte shown at the top left. +1 scrolls 4 pixels
;     right, +128 one line down;
;   * horizontal pixel panning (attribute controller 13h): shifts the picture left by 0-3 more
;     pixels (in 256-colour modes the register counts half pixels: 0, 2, 4, 6);
;   * line compare (CRTC 18h, plus bit 8 in CRTC 07h and bit 9 in CRTC 09h): after that scan
;     line the CRTC starts again from address 0, which is how the status bar stays put.
;
; Memory layout (rows of 128 bytes): rows 0-15 the status bar, rows 16-511 the map.
;
; (Text mode can scroll the same way, with the preset row scan register for single lines, but
; DOSBox 0.74 ignores pixel panning in text modes.)

ROW_BYTES equ 128
BAR_H     equ 16
MAP_BASE  equ BAR_H*ROW_BYTES
MAP_W     equ 512
MAP_H     equ 496               ; what is left of 64 KiB per plane
VIEW_H    equ 200-BAR_H         ; the scrolling part of the screen
MAX_X     equ MAP_W-320
MAX_Y     equ MAP_H-VIEW_H
SPLIT     equ VIEW_H*2-1        ; mode 13h shows each line twice: the CRTC counts 400

C_BLACK   equ 0
C_GAP     equ 1
C_BAR     equ 2
C_BARLINE equ 3
C_TEXT    equ 4
C_TILES   equ 16                ; 8 groups of 4 shades

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h             ; mode 13h first: the BIOS sets the timings and the palette
        int 10h

        ; unchain it
        mov dx, 3c4h
        mov ax, 0604h           ; sequencer 4, memory mode: chain-4 off, odd/even off
        out dx, ax              ; (OUT DX, AX: AL to the index port, AH to the next one)
        mov dx, 3d4h
        mov ax, 0014h           ; CRTC 14h, underline location: doubleword addressing off
        out dx, ax
        mov ax, 0e317h          ; CRTC 17h, mode control: byte addressing
        out dx, ax
        mov ax, (ROW_BYTES/2)*256 + 13h ; CRTC 13h, offset: 128-byte rows
        out dx, ax

        ; the split: line compare, 10 bits over three registers
        mov ax, (SPLIT & 0ffh)*256 + 18h
        out dx, ax
        mov al, 07h             ; bit 8: bit 4 of the overflow register
        out dx, al
        inc dx
        in al, dx
        and al, 0efh
        or al, (SPLIT >> 8 & 1) << 4
        out dx, al
        dec dx
        mov al, 09h             ; bit 9: bit 6 of the maximum scan line register
        out dx, al
        inc dx
        in al, dx
        and al, 0bfh
        or al, (SPLIT >> 9 & 1) << 6
        out dx, al
        ; attribute controller 10h, mode control: bit 5 leaves the part below the split
        ; unpanned (41h is mode 13h's value). Reading 3DAh makes 3C0h expect an index; bit 5
        ; of the index must stay set or the screen goes blank.
        mov dx, 3dah
        in al, dx
        mov dx, 3c0h
        mov al, 10h | 20h
        out dx, al
        mov al, 61h
        out dx, al

        mov al, 0
        mov si, palette
        mov cx, 16+32
        call set_palette

        mov ax, 0a000h
        mov es, ax
        mov dx, 3c4h            ; all four planes: clear the 256 KiB
        mov ax, 0f02h
        out dx, ax
        xor di, di
        xor ax, ax
        mov cx, 8000h
        rep stosw
        call draw_map
        call draw_labels
        call draw_bar

main:
        ; where the window goes: a Lissajous figure, two sines at different speeds
        add word [phase_x], 140
        add word [phase_y], 200
        mov bl, [phase_x+1]
        xor bh, bh
        mov al, [sine+bx]
        cbw
        mov cx, 3               ; x = 96 + sine * 3/4: 1..191
        imul cx
        sar ax, 1
        sar ax, 1
        add ax, MAX_X/2
        mov [scroll_x], ax
        mov bl, [phase_y+1]
        mov al, [sine+bx]
        cbw
        mov cx, 19              ; y = 156 + sine * 19/16: 6..306
        imul cx
        mov cl, 4
        sar ax, cl
        add ax, MAX_Y/2
        mov [scroll_y], ax

        mov cl, 7               ; the start address: MAP_BASE + y * 128 + x / 4
        shl ax, cl
        mov bx, [scroll_x]
        shr bx, 1
        shr bx, 1
        add ax, bx
        add ax, MAP_BASE
        mov [address], ax

        ; The CRTC takes the start address once a frame, as the retrace begins, so it is
        ; written while the picture is being drawn; the panning goes in during the retrace, so
        ; that both change on the same frame.
        mov dx, 3dah
.in:    in al, dx               ; wait for the picture (bit 3 = 0: not in retrace)
        test al, 8
        jnz .in
        mov dx, 3d4h
        mov al, 0ch             ; start address, high byte
        mov ah, [address+1]
        out dx, ax
        inc al                  ; 0Dh: low byte
        mov ah, [address]
        out dx, ax
        mov dx, 3dah
.out:   in al, dx               ; wait for the retrace
        test al, 8
        jz .out
        in al, dx               ; (this read also readies 3C0h for an index)
        mov dx, 3c0h
        mov al, 13h | 20h       ; horizontal pixel panning: 2 * (x & 3)
        out dx, al
        mov al, [scroll_x]
        and al, 3
        add al, al
        out dx, al

        call show_position
        call check_esc
        jmp main

; Esc (scan code 1) quits
check_esc:
        mov ah, 1               ; INT 16h AH=1: is a key waiting?
        int 16h
        jz .no
        mov ah, 0               ; take it
        int 16h
        cmp ah, 1
        jne .no
        mov ax, 3               ; setting a mode restores every register
        int 10h
        mov ax, 4c00h
        int 21h
.no:    ret

; ---------------------------------------------------------------------------------------------
; the map

; The map is drawn a plane at a time: select plane p, then the bytes of a row are pixels p,
; p+4, p+8... so the map mask changes 4 times instead of once a pixel.
draw_map:
        mov byte [plane], 0
.plane: mov cl, [plane]
        mov ax, 0102h           ; map mask = 1 << plane
        shl ah, cl
        mov dx, 3c4h
        out dx, ax
        mov di, MAP_BASE
        xor dx, dx              ; y
.row:   mov cl, [plane]         ; x
        xor ch, ch
.pixel: call map_color
        stosb
        add cx, 4
        cmp cx, MAP_W
        jb .pixel
        inc dx
        cmp dx, MAP_H
        jb .row
        inc byte [plane]
        cmp byte [plane], 4
        jb .plane
        ret

; CX = x, DX = y -> AL = the map's colour there: 64x64 tiles with bevelled edges and diagonal
; stripes, each tile in one of 8 colour groups
map_color:
        mov bx, cx
        and bx, 63              ; x in the tile
        mov si, dx
        and si, 63              ; y in the tile
        mov al, C_GAP
        cmp bx, 2
        jb .done
        cmp si, 2
        jb .done
        mov ax, cx              ; (x << 2) >> 8 = x / 64
        shl ax, 1
        shl ax, 1
        mov bh, ah
        mov ax, dx
        shl ax, 1
        shl ax, 1
        add ah, bh              ; tile column + row
        and ah, 7
        shl ah, 1
        shl ah, 1
        add ah, C_TILES         ; AH = the group's darkest shade
        xor bh, bh
        mov al, ah
        add al, 3               ; light edges, top and left
        cmp bx, 5
        jb .done
        cmp si, 5
        jb .done
        mov al, ah              ; dark edges, bottom and right
        cmp bx, 59
        jae .done
        cmp si, 59
        jae .done
        add bx, si              ; inside: shades 1 and 2 in diagonal stripes
        mov al, bl
        shr al, 1
        shr al, 1
        shr al, 1
        and al, 1
        add al, ah
        inc al
.done:  ret

; every tile's column and row in its middle, twice the size of the font
draw_labels:
        mov bp, 2               ; scale
        xor bx, bx              ; tile number: row * 8 + column
.tile:  mov ax, bx
        and al, 7
        add al, '0'
        mov [label], al
        mov ax, bx
        mov cl, 3
        shr ax, cl
        add al, '0'
        mov [label+2], al
        mov ax, bx              ; x = column * 64 + 8
        and ax, 7
        mov cl, 6
        shl ax, cl
        add ax, 8
        push ax
        mov ax, bx              ; y (in memory rows) = BAR_H + row * 64 + 24
        and ax, 0f8h
        mov cl, 3
        shl ax, cl
        add ax, BAR_H + 24
        mov dx, ax
        pop cx
        push bx
        mov si, label
        call draw_shadowed
        pop bx
        inc bx
        cmp bx, 64
        jb .tile
        ret

; ---------------------------------------------------------------------------------------------
; the status bar, at address 0: the CRTC shows it below the split

draw_bar:
        mov dx, 3c4h            ; all planes: each byte written is 4 pixels
        mov ax, 0f02h
        out dx, ax
        xor di, di
        mov al, C_BARLINE
        mov cx, ROW_BYTES
        rep stosb
        mov al, C_BAR
        mov cx, (BAR_H-1)*ROW_BYTES
        rep stosb
        mov bp, 1
        mov si, bar_title
        mov cx, 8
        mov dx, 5
        jmp short draw_shadowed

; the window's position, every frame
show_position:
        mov ax, [scroll_x]
        mov di, position+2
        call three_digits
        mov ax, [scroll_y]
        mov di, position+8
        call three_digits
        mov dx, 3c4h            ; clear the old digits: all planes, rows 5-13, x 224-319
        mov ax, 0f02h
        out dx, ax
        mov di, 5*ROW_BYTES + 224/4
        mov dx, 9
.clear: mov al, C_BAR
        mov cx, (320-224)/4
        rep stosb
        add di, ROW_BYTES - (320-224)/4
        dec dx
        jnz .clear
        mov bp, 1
        mov si, position
        mov cx, 224
        mov dx, 5
        ; fall through

; ---------------------------------------------------------------------------------------------
; text in unchained memory

; SI = zero-terminated string, CX = x, DX = memory row, BP = scale (1 or 2): with a shadow
draw_shadowed:
        push si
        push cx
        push dx
        add cx, bp
        add dx, bp
        mov bl, C_BLACK
        call draw_text
        pop dx
        pop cx
        pop si
        mov bl, C_TEXT
        ; fall through

; SI = string, CX = x, DX = memory row, BL = colour, BP = scale
draw_text:
.char:  lodsb
        test al, al
        jz .done
        call get_glyph
        call draw_glyph
        jmp short .char
.done:  ret

; AL = character -> its 8 rows in glyph (from the BIOS font; bit 7 = the left pixel)
get_glyph:
        push si
        push bx
        push ds
        xor ah, ah
        shl ax, 1
        shl ax, 1
        shl ax, 1
        lds si, [font]
        add si, ax
        xor bx, bx
.copy:  lodsb
        mov [cs:glyph+bx], al
        inc bx
        cmp bx, 8
        jb .copy
        pop ds
        pop bx
        pop si
        ret

; glyph at CX, DX in colour BL, BP times larger; moves CX to the next character
draw_glyph:
        push si
        push dx
        xor si, si
.row:   mov bh, [glyph+si]
        push cx
.bit:   test bh, bh             ; no pixels left in this row
        jz .end
        shl bh, 1
        jnc .next
        mov al, bl              ; a BP x BP block
        call plot
        cmp bp, 1
        je .next
        push cx
        push dx
        inc cx
        call plot
        inc dx
        call plot
        dec cx
        call plot
        pop dx
        pop cx
.next:  add cx, bp
        jmp short .bit
.end:   pop cx
        add dx, bp
        inc si
        cmp si, 8
        jb .row
        pop dx
        pop si
        mov ax, bp
        shl ax, 1
        shl ax, 1
        shl ax, 1
        add cx, ax
        ret

; one pixel: CX = x, DX = memory row, AL = colour. Plane x & 3, byte row * 128 + x / 4.
plot:
        push ax
        push cx
        push dx
        mov di, dx
        mov dx, cx
        mov cl, 7
        shl di, cl
        mov cx, dx
        shr dx, 1
        shr dx, 1
        add di, dx
        and cl, 3
        mov dl, al              ; the colour
        mov ax, 0102h           ; map mask = 1 << plane
        shl ah, cl
        push dx
        mov dx, 3c4h
        out dx, ax
        pop dx
        mov [es:di], dl
        pop dx
        pop cx
        pop ax
        ret

; AX = 0..999, DI = where to write its three digits
three_digits:
        mov bl, 100
        div bl
        add al, '0'
        mov [di], al
        mov al, ah
        xor ah, ah
        mov bl, 10
        div bl
        add ax, 3030h           ; tens in AL, units in AH
        mov [di+1], ax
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

; DAC colours 0-15, then the tiles' 8 groups of 4 shades: dark, middle, middle, light
palette:
        db 0, 0, 0              ; 0 black
        db 4, 4, 8              ; 1 the gaps between tiles
        db 6, 6, 18             ; 2 status bar
        db 30, 30, 56           ; 3 its top line
        db 63, 63, 63           ; 4 text
        times 11 db 0, 0, 0
        db 6, 11, 22,  10, 19, 38,  11, 22, 44,  37, 46, 63
        db 22, 8, 14,  38, 14, 24,  44, 17, 28,  63, 42, 50
        db 7, 20, 10,  12, 34, 18,  14, 39, 21,  39, 59, 45
        db 22, 15, 4,  38, 26, 6,  44, 31, 7,  63, 53, 34
        db 15, 8, 22,  26, 14, 38,  31, 17, 44,  53, 42, 63
        db 4, 18, 20,  6, 30, 34,  7, 35, 39,  34, 56, 59
        db 22, 20, 7,  38, 34, 12,  44, 39, 14,  63, 59, 39
        db 20, 10, 7,  34, 18, 12,  39, 21, 14,  59, 45, 39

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

bar_title db "HARDWARE SCROLL", 0
position  db "X:000 Y:000", 0
label     db "0,0", 0

font     dd 0
glyph    times 8 db 0
phase_x  dw 0
phase_y  dw 0
scroll_x dw 0
scroll_y dw 0
address  dw 0
plane    db 0
