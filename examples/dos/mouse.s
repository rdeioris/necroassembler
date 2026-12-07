; Mouse: a paint program on the INT 33h mouse driver, drawing where the mouse moves and clicks.
; Resets the driver, shows its cursor in mode 13h and reads the position and buttons every
; frame: dragging with the left button draws lines in the chosen colour, clicking a swatch at
; the bottom chooses another, the right button clears the canvas. The position and the buttons
; are shown at the top. Esc returns to DOS.
;
;   necro -t dos -o mouse.com examples/dos/mouse.s

        bits 16
        cpu 8086
        org 100h

; A PC mouse sends movement counts through a serial port or the PS/2 port; the mouse driver
; (MOUSE.COM, or built into DOSBox) handles those interrupts and keeps a position, which programs
; read through INT 33h:
;   AX=0  reset: AX = FFFFh if a mouse is there, BX = the number of buttons
;   AX=1  show the cursor, AX=2 hide it (calls nest: each 2 needs its 1)
;   AX=3  BX = buttons (bit 0 left, 1 right, 2 middle), CX = x, DX = y
;   AX=5  BX = button (0 left, 1 right): BX = presses since the last call, CX, DX = where
; In mode 13h the driver works on a 640x200 grid, so x is halved here. The driver draws the
; cursor itself, saving the pixels under it: hide it before drawing on the screen and show it
; again after, or the old pixels it puts back will spoil the drawing.

CANVAS_Y equ 12
CANVAS_H equ 170
SWATCH_Y equ 184

C_CANVAS equ 16
C_BAR    equ 17
C_TEXT   equ 18
C_DIM    equ 19
C_FRAME  equ 20

start:
        cld
        mov ax, 1130h           ; ES:BP = the BIOS 8x8 font
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h             ; colours 0-15 are the BIOS's 16 EGA colours: the swatches
        int 10h
        mov al, 16
        mov si, palette
        mov cx, 5
        call set_palette
        mov ax, 0a000h
        mov es, ax

        xor ax, ax              ; reset the driver
        int 33h
        cmp ax, 0ffffh
        je .mouse
        mov si, no_mouse
        mov di, 96*320 + (320 - 15*8)/2
        mov bx, C_TEXT
        call draw_string
.key:   mov ah, 0
        int 16h
        cmp ah, 1
        jne .key
        jmp quit

.mouse: call draw_screen
        mov ax, 1               ; show the cursor
        int 33h

main:
        call wait_retrace
        mov ax, 3               ; position and buttons
        int 33h
        shr cx, 1               ; 0-639 -> 0-319
        mov [mx], cx
        mov [my], dx
        mov [buttons], bl
        mov ax, 2               ; hide the cursor while we draw
        int 33h
        call show_status
        mov ax, 5               ; right button presses since the last look: clear
        mov bx, 1
        int 33h
        test bx, bx
        jz .swatch
        call clear_canvas
.swatch:
        mov ax, 5               ; left button presses, and where the last one was: a click
        xor bx, bx              ; on a swatch chooses it (AX=5 counts presses, so even a
        int 33h                 ; click shorter than a frame is seen)
        test bx, bx
        jz .left
        cmp dx, SWATCH_Y
        jb .left
        shr cx, 1
        mov ax, cx              ; 20 pixels a swatch
        mov bl, 20
        div bl
        mov [color], al
        call draw_swatches
.left:  mov al, 0               ; AL = 1 if this frame draws on the canvas
        test byte [buttons], 1
        jz .done
.canvas:
        call in_canvas
        mov al, 0
        jnc .done
        cmp byte [drawing], 0   ; still dragging: a line from the last position, so that a
        je .dot                 ; fast movement leaves no gaps
        call line
        jmp short .drew
.dot:   mov cx, [mx]
        mov dx, [my]
        call brush
.drew:  mov al, 1
.done:  mov [drawing], al
        mov ax, [mx]
        mov [last_x], ax
        mov ax, [my]
        mov [last_y], ax
        mov ax, 1               ; the cursor back
        int 33h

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
        je quit
.no:    ret

quit:   mov ax, 3
        int 10h
        mov ax, 4c00h
        int 21h

; carry set if (mx, my) is on the canvas
in_canvas:
        mov ax, [my]
        cmp ax, CANVAS_Y
        jb .no
        cmp ax, CANVAS_Y+CANVAS_H
        jae .no
        stc
        ret
.no:    clc
        ret

; ---------------------------------------------------------------------------------------------
; drawing

; Bresenham's line from (last_x, last_y) to (mx, my): step along x or y or both, keeping the
; error between the ideal line and the pixels in err
line:
        mov cx, [last_x]
        mov dx, [last_y]
        mov ax, [mx]            ; dx = |x1 - x0|, sx = +-1
        sub ax, cx
        mov word [sx], 1
        jge .xpos
        neg ax
        neg word [sx]
.xpos:  mov [ddx], ax
        mov ax, [my]            ; dy = -|y1 - y0|, sy = +-1
        sub ax, dx
        mov word [sy], 1
        jge .ypos
        neg ax
        neg word [sy]
.ypos:  neg ax
        mov [ddy], ax
        add ax, [ddx]
        mov [err], ax           ; err = dx + dy
.pixel: call brush
        cmp cx, [mx]
        jne .step
        cmp dx, [my]
        je .done
.step:  mov ax, [err]           ; e2 = 2 * err
        add ax, ax
        cmp ax, [ddy]           ; e2 >= dy: step in x
        jl .y
        mov bx, [ddy]
        add [err], bx
        add cx, [sx]
.y:     cmp ax, [ddx]           ; e2 <= dx: step in y
        jg .pixel
        mov bx, [ddx]
        add [err], bx
        add dx, [sy]
        jmp short .pixel
.done:  ret

; a 2x2 dot at CX, DX in [color], kept on the canvas
brush:
        push cx
        push dx
        cmp cx, 318
        jbe .x
        mov cx, 318
.x:     cmp dx, CANVAS_Y+CANVAS_H-2
        jbe .y
        mov dx, CANVAS_Y+CANVAS_H-2
.y:     mov ax, dx
        call row_offset
        add di, cx
        mov al, [color]
        mov ah, al
        mov [es:di], ax
        mov [es:di+320], ax
        pop dx
        pop cx
        ret

clear_canvas:
        mov di, CANVAS_Y*320
        mov cx, CANVAS_H*320/2
        mov ax, C_CANVAS*257
        rep stosw
        ret

draw_screen:
        xor di, di              ; the status bar
        mov cx, CANVAS_Y*320/2
        mov ax, C_BAR*257
        rep stosw
        call clear_canvas
        mov cx, (SWATCH_Y-CANVAS_Y-CANVAS_H)*320/2
        mov ax, C_BAR*257
        rep stosw
        mov si, title
        mov di, 2*320 + 4
        mov bx, C_BAR*256 + C_TEXT
        call draw_string
        ; fall through

; 16 swatches of 20x16, the chosen one framed
draw_swatches:
        xor bx, bx
.swatch:
        mov ax, 20
        mul bl
        mov di, SWATCH_Y*320
        add di, ax
        mov al, C_BAR           ; a frame: white around the chosen colour
        cmp bl, [color]
        jne .frame
        mov al, C_FRAME
.frame: mov cx, 20
        mov dx, 16
        push di
        call fill_rect
        pop di
        add di, 2*320 + 2
        mov al, bl
        mov cx, 16
        mov dx, 12
        call fill_rect
        inc bx
        cmp bx, 16
        jb .swatch
        ret

; "X 123  Y 045  LEFT RIGHT" at the top right; the button names lit while held
show_status:
        mov ax, [mx]
        mov di, coords+2
        call three_digits
        mov ax, [my]
        mov di, coords+8
        call three_digits
        mov si, coords
        mov di, 2*320 + 320-4-23*8
        mov bx, C_BAR*256 + C_TEXT
        call draw_string
        mov si, left_name
        mov bx, C_BAR*256 + C_DIM
        test byte [buttons], 1
        jz .l
        mov bl, 14              ; yellow
.l:     call draw_string
        mov si, right_name
        mov bx, C_BAR*256 + C_DIM
        test byte [buttons], 2
        jz .r
        mov bl, 14
.r:     jmp draw_string

; AX = 0..999 -> three digits at DI
three_digits:
        mov bl, 100
        div bl
        add al, '0'
        mov [di], al
        mov al, ah
        xor ah, ah
        mov bl, 10
        div bl
        add ax, 3030h
        mov [di+1], ax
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

; SI = zero-terminated string, DI = top left, BL = colour, BH = background: the BIOS's font.
; DI is left after the last character.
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

; AX = y -> DI = y * 320
row_offset:
        push cx
        mov cl, 6
        shl ax, cl
        mov di, ax
        shl ax, 1
        shl ax, 1
        add di, ax
        pop cx
        ret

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
        db 58, 56, 50           ; 16 canvas: paper
        db 8, 10, 20            ; 17 bars
        db 63, 63, 63           ; 18 text
        db 26, 30, 42           ; 19 dim text
        db 63, 63, 63           ; 20 the chosen swatch's frame

title      db "INT 33H", 0
coords     db "X 000 Y 000  ", 0
left_name  db "LEFT ", 0
right_name db "RIGHT", 0
no_mouse   db "NO MOUSE DRIVER", 0

font    dd 0
mx      dw 0
my      dw 0
last_x  dw 0
last_y  dw 0
sx      dw 0
sy      dw 0
ddx     dw 0
ddy     dw 0
err     dw 0
buttons db 0
color   db 1
drawing db 0
