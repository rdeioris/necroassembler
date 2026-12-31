; REG_SOUND: the 68000's command, the Z80's NMI and its switch, and the reply.

                .include "test.inc"
                .include "sound.inc"

test            bsr.w   z80_ready
                ask     $10
                answer  0,d3                    ; this is before the two commands of `answer` themselves
; the reply can be read again and again, and at any even address of the area
                ask     $10
                expect_b #$90,REG_SOUND
                expect_b #$90,$33FFFE

; a command read by polling
                move.b  #$11,REG_SOUND
.ready          cmp.b   #$90,REG_SOUND
                beq.s   .again                  ; the reply of $10 is $90 too: see that the Z80 took $11
                bra.s   .ready
.again          move.w  #2000,d0
.delay          dbra    d0,.delay
                move.b  #$77,REG_SOUND
.polled         cmp.b   #$91,REG_SOUND
                bne.s   .polled
                answer  1,d4
                expect_b #$77,d4
                answer  2,d4
                answer  3,d5
                expect_b d4,d5                  ; no NMI for it, before or after

; a command that waits for the NMI's switch
                move.b  #$12,REG_SOUND
                move.w  #400,d0
.first          dbra    d0,.first
                expect_b #$91,REG_SOUND
                move.b  #$66,REG_SOUND
.late           cmp.b   #$92,REG_SOUND
                bne.s   .late
                answer  4,d4
                answer  5,d5
                addq.b  #1,d4
                expect_b d4,d5                  ; one NMI, once it is on
                answer  6,d4
                expect_b #$66,d4

; the latch, cleared
                ask     $13
                answer  7,d4
                expect_b #$13,d4
                answer  8,d4
                expect_b #0,d4
                bra.w   pass

                .mrom
                .z80    "sound_cmd_sound.s"
