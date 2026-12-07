; Video: a synthwave sunset drawn pixel by pixel in VGA mode 13h, with a palm tree bitmap.
; Sets the 320x200 256-colour mode, loads gradients into the VGA DAC through ports 3C8h/3C9h, then
; writes the sky, a striped sun, two mountain ridges, a perspective grid, an inline bitmap and the
; title straight into the framebuffer at A000:0000. Esc returns to DOS.
;
;   necro -t dos -o video.com examples/dos/video.s

        bits 16
        cpu 8086
        org 100h

; Mode 13h is the simplest VGA mode: 320x200 pixels, one byte a pixel, 64000 bytes from
; A000:0000, row after row (pixel x,y is at y*320 + x). The byte is not a colour but an index into
; the DAC's 256-entry palette, which holds an 18-bit colour (6 bits each of red, green and blue)
; for every index. So drawing is two jobs: choose the 256 colours, then write indices.

HORIZON equ 140

; palette layout
C_TRUNK  equ 1                  ; 1-5: the bitmap's colours
C_SKY    equ 16                 ; 32 colours, top to horizon
C_SUN    equ 48                 ; 16 colours, top to bottom of the sun
C_FAR    equ 64                 ; far ridge
C_NEAR   equ 65                 ; near ridge
C_GROUND equ 66
C_GRID   equ 67
C_TEXT   equ 68
C_SHADOW equ 69

start:
        cld
        call make_sine

        ; the BIOS's 8x8 font: INT 10h AX=1130h, BH=3 returns its address in ES:BP. The video mode
        ; is set through the BIOS too (INT 10h AH=0): it programs the ~60 CRTC, sequencer,
        ; graphics and attribute registers that make up a mode, which is the norm on the PC.
        mov ax, 1130h
        mov bh, 3
        int 10h
        mov [font], bp
        mov [font+2], es
        mov ax, 13h
        int 10h

        ; the palette: write the first index to 3C8h, then red, green, blue for each colour to
        ; 3C9h; the index moves on by itself after every blue
        mov al, 0
        mov si, fixed_rgb
        mov cx, 6
        call set_palette
        mov al, C_SKY
        mov cl, 32
        mov si, sky_ramp
        call gradient
        mov al, C_SUN
        mov cl, 16
        mov si, sun_ramp
        call gradient
        mov al, C_FAR
        mov si, scene_rgb
        mov cx, 6
        call set_palette

        mov ax, 0a000h          ; ES = the framebuffer from now on
        mov es, ax
        call draw_sky
        call draw_sun
        call draw_ridges
        call draw_ground

        mov si, palm            ; 16x16 bitmap, 4 times larger, standing on the near ridge
        mov di, (HORIZON-64+8)*320 + 30
        call draw_bitmap

        mov si, title
        mov di, 12*320 + (320 - 12*8)/2
        call draw_text
        mov si, subtitle
        mov di, 26*320 + (320 - 20*8)/2
        call draw_text

wait_esc:
        mov ah, 0               ; wait for a key (INT 16h): Esc (scan code 1) quits
        int 16h
        cmp ah, 1
        jne wait_esc
        mov ax, 3               ; back to 80x25 text
        int 10h
        mov ax, 4c00h
        int 21h

; ---------------------------------------------------------------------------------------------
; palette helpers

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

; AL = first colour, CL = count, SI = start R,G,B then end R,G,B: a smooth ramp between them
gradient:
        mov dx, 3c8h
        out dx, al
        xor ch, ch
        mov bp, cx              ; n
        xor bx, bx              ; i
.color: mov cx, 3
        push si
.comp:  mov al, [si+3]          ; start + (end - start) * i / n
        sub al, [si]
        cbw
        imul bx
        idiv bp
        add al, [si]
        mov dx, 3c9h
        out dx, al
        inc si
        loop .comp
        pop si
        inc bx
        cmp bx, bp
        jb .color
        ret

; ---------------------------------------------------------------------------------------------
; the picture

; 140 rows, each one colour of the 32-step ramp
draw_sky:
        xor di, di
        xor bx, bx              ; y
.row:   mov ax, bx
        mov cl, 5
        shl ax, cl              ; y * 32 / HORIZON
        mov cl, HORIZON
        div cl
        add al, C_SKY
        mov cx, 320
        rep stosb
        inc bx
        cmp bx, HORIZON
        jb .row
        ret

SUN_X equ 216
SUN_Y equ 84
SUN_R equ 34

; a disc: the points with dx*dx + dy*dy < r*r. Below its middle, horizontal gaps that widen
; towards the bottom let the sky through.
draw_sun:
        mov bp, -SUN_R          ; dy
.row:   mov ax, bp
        test ax, ax
        jle .solid
        mov bl, al              ; gap rows: (dy & 7) < dy / 6
        and bl, 7
        mov cl, 6
        div cl
        cmp bl, al
        jb .next
.solid: mov ax, bp
        imul ax
        mov [dy2], ax
        mov ax, bp              ; colour: 16 steps from the top to the bottom
        add ax, SUN_R
        mov cl, 4
        shl ax, cl
        mov cl, 2*SUN_R+1
        div cl
        add al, C_SUN
        mov [color], al
        mov ax, SUN_Y           ; DI = the start of the row, at x = SUN_X - r
        add ax, bp
        call row_offset
        add di, SUN_X - SUN_R
        mov cx, -SUN_R          ; dx
.col:   mov ax, cx
        imul ax
        add ax, [dy2]
        cmp ax, SUN_R*SUN_R
        jae .out
        mov al, [color]
        mov [es:di], al
.out:   inc di
        inc cx
        cmp cx, SUN_R
        jle .col
.next:  inc bp
        cmp bp, SUN_R
        jle .row
        ret

; two ridges, each a sum of two sine waves: every column is filled from the ridge's height down
; to the horizon, far ridge first so the near one covers it
draw_ridges:
        mov byte [color], C_FAR
        mov word [wave], 0102h  ; two waves: 2 and 1 periods every 256 pixels
        mov word [base], 104
        call ridge
        mov byte [color], C_NEAR
        mov word [wave], 0503h
        mov word [base], 122
        ; fall through

ridge:
        xor cx, cx              ; x
.col:   mov al, [wave]          ; sine[f1 * x] + sine[f2 * x + 90], angles mod 256
        xor ah, ah
        mul cx
        mov bl, al
        xor bh, bh
        mov al, [sine+bx]
        cbw
        mov si, ax
        mov al, [wave+1]
        xor ah, ah
        mul cx
        add al, 90
        mov bl, al
        mov al, [sine+bx]
        cbw
        add ax, si              ; -254..254
        sar ax, 1
        sar ax, 1
        sar ax, 1
        sar ax, 1
        add ax, [base]          ; top of the column
        push cx
        mov bx, ax
        call row_offset
        add di, cx
        mov al, [color]
.fill:  mov [es:di], al
        add di, 320
        inc bx
        cmp bx, HORIZON
        jb .fill
        pop cx
        inc cx
        cmp cx, 320
        jb .col
        ret

; the ground with a perspective grid: lines converging on the middle of the horizon, and
; horizontal lines closer together towards it
draw_ground:
        mov di, HORIZON*320
        mov al, C_GRID          ; the horizon line
        mov cx, 320
        rep stosb
        mov bx, 1               ; d = rows below the horizon
.row:   mov al, C_GROUND
        mov si, grid_rows
.find:  cmp byte [si], 0
        je .fill
        cmp [si], bl
        je .line
        inc si
        jmp short .find
.line:  mov al, C_GRID
.fill:  mov cx, 320
        rep stosb
        ; verticals: x = 160 + i * d * 2/3, i = -12..12
        mov cx, -12
.vert:  mov ax, cx
        imul bx
        add ax, ax
        push bx
        mov bx, 3
        cwd
        idiv bx
        pop bx
        add ax, 160
        cmp ax, 320             ; unsigned: also skips negative x
        jae .skip
        push di
        sub di, 320
        add di, ax
        mov byte [es:di], C_GRID
        pop di
.skip:  inc cx
        cmp cx, 12
        jle .vert
        inc bx
        cmp bx, 200-HORIZON
        jb .row
        ret

grid_rows db 2, 4, 7, 11, 16, 22, 30, 40, 52, 0

; ---------------------------------------------------------------------------------------------
; bitmap and text

; SI = 16 rows of 16 characters ('.' = transparent, '1'..'9' = colour), DI = top left:
; every pixel becomes a 4x4 block
draw_bitmap:
        mov dx, 16
.row:   mov bx, 4               ; each source row makes 4 screen rows
.line:  push si
        push di
        mov cx, 16
.pixel: lodsb
        cmp al, '.'
        je .clear
        sub al, '0'
        mov ah, al
        mov [es:di], ax
        mov [es:di+2], ax
.clear: add di, 4
        loop .pixel
        pop di
        pop si
        add di, 320
        dec bx
        jnz .line
        add si, 16
        dec dx
        jnz .row
        ret

; SI = zero-terminated string, DI = top left: 8x8 characters from the BIOS font, with a shadow
draw_text:
        push di
        add di, 321
        mov byte [color], C_SHADOW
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
        sub di, 8*320-8         ; the next character's top left
        pop ds
        pop si
        jmp short .string
.done:  ret

; AX = y -> DI = y * 320 (= y*256 + y*64)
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

; a 256-entry sine table (-127..127) from two parabolas: x*(128-x)/32 is close enough to a sine
make_sine:
        xor bx, bx
.next:  mov ax, bx
        and ax, 127
        mov cx, 128
        sub cx, ax
        mul cx
        mov cl, 5
        shr ax, cl
        cmp ax, 127
        jbe .ok
        mov ax, 127
.ok:    test bl, 128
        jz .pos
        neg ax
.pos:   mov [sine+bx], al
        inc bx
        cmp bx, 256
        jb .next
        ret

; ---------------------------------------------------------------------------------------------
; data

fixed_rgb:
        db 0, 0, 0              ; 0 black
        db 22, 12, 6            ; 1 trunk, dark
        db 38, 24, 12           ; 2 trunk, light
        db 2, 18, 12            ; 3 leaves, dark
        db 6, 34, 18            ; 4 leaves
        db 20, 50, 26           ; 5 leaves, light
sky_ramp:
        db 4, 2, 16,  63, 26, 30         ; deep blue to pink
sun_ramp:
        db 63, 60, 20,  63, 14, 36       ; yellow to magenta
scene_rgb:
        db 26, 8, 30            ; far ridge
        db 12, 2, 18            ; near ridge
        db 6, 0, 12             ; ground
        db 63, 12, 50           ; grid
        db 63, 63, 63           ; text
        db 16, 0, 20            ; shadow

palm:
        db "....4444..44...."
        db "..44555444554..."
        db ".4533.4454.3354."
        db "433...5444...334"
        db "3....34.44.....3"
        db "....3..2.43....."
        db "...3...2..3....."
        db ".......12......."
        db ".......12......."
        db "......12........"
        db "......12........"
        db "......12........"
        db ".....12........."
        db ".....12........."
        db ".....12........."
        db "....1122........"

title    db "VGA MODE 13H", 0
subtitle db "320x200, 256 COLOURS", 0

font    dd 0
color   db 0
wave    dw 0
base    dw 0
dy2     dw 0
sine    times 256 db 0
