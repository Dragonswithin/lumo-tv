; SPDX-License-Identifier: GPL-2.0-or-later
; M60-D1 virtual C52. Read demodulated NEC on P3.2 and two ADC ladders.
; No output to power, reset, panel or backlight controls.
; Timing and ADC thresholds are properties of the lab models only.
.module lumo
.area CODE (ABS,CODE)
.org 0
    ljmp start
.org 0x30
start:
    mov 0x81,#0x5f              ; stack
    mov 0xf4,#0                 ; mailbox strobes inactive
    ; Populate all four virtual DDC slaves before raising hot plug.
    ; edid.py appends the profiles at 0200 in receiver bank order.
    clr 0x93                    ; P1.3
    clr 0x80                    ; P0.0
    clr 0x81                    ; P0.1
    clr 0x82                    ; P0.2
    mov dptr,#0xfb04
    clr a
    movx @dptr,a
    mov dptr,#0x0200
    mov r0,#4
    mov r1,#0xfc
    mov r2,#2
edid_byte:
    clr a
    movc a,@a+dptr
    mov 0x83,r1                 ; XRAM bank, same low address
    movx @dptr,a
    mov 0x83,r2                 ; ROM bank
    inc dptr
    mov a,0x82
    jnz edid_byte
    inc r1
    inc r2
    djnz r0,edid_byte
    mov dptr,#0xfb04
    mov a,#0x0f
    movx @dptr,a
    setb 0x93
    setb 0x80
    setb 0x81
    setb 0x82

    mov 0x89,#0x11              ; timers 0 and 1 in 16-bit mode
    mov 0x88,#0x40              ; timer 1 free runs for keypad sampling
    mov r3,#0                   ; Input hold counter
    mov r4,#0                   ; candidate contact
    mov r5,#0                   ; consecutive samples
    mov r6,#0                   ; debounced contact
    mov r7,#0                   ; event sequence
    mov dptr,#0xf80f
    mov a,#0x4c                 ; ready
    movx @dptr,a

idle:
    jnb 0xb2,leader
    jnb 0x8f,idle
    clr 0x8f
    lcall keypad
    sjmp idle

; One NEC unit = 6912 timer ticks = 27 high-byte steps in this model.
; The 16-unit low leader wraps once. Reject short, stuck and repeat
; leaders. Always return to idle on a bad width or timeout.
leader:
    lcall restart
leader_low:
    jb 0xb2,idle
    jnb 0x8d,leader_low
    clr 0x8d
leader_second:
    jb 0x8d,stuck
    jnb 0xb2,leader_second
    mov a,0x8c
    clr c
    subb a,#110
    jnc gap
    sjmp idle
stuck:
    jb 0xb2,idle
    jnb 0x8f,stuck
    clr 0x8f
    lcall keypad
    sjmp stuck
gap:
    lcall restart
gap_high:
    jb 0x8d,idle
    jb 0xb2,gap_high
    mov a,0x8c
    clr c
    subb a,#170
    jc idle

    mov r0,#0x30
byte_loop:
    mov r1,#8
bit_loop:
    lcall mark
    jc invalid
    lcall restart
bit_high:
    jb 0x8d,invalid
    jb 0xb2,bit_high
    mov a,0x8c
    clr c
    subb a,#17
    jc invalid
    subb a,#22                  ; 17..38 encodes zero
    jc zero
    subb a,#23
    jc invalid
    subb a,#40                  ; 62..101 encodes one
    jnc invalid
    sjmp shift
zero:
    clr c
shift:
    mov a,@r0
    rrc a                       ; LSB first, overwrite all eight bits
    mov @r0,a
    djnz r1,bit_loop
    inc r0
    cjne r0,#0x34,byte_loop
    lcall mark                  ; final stop mark
    jc invalid
    mov a,0x30
    cjne a,#4,invalid
    mov a,0x31
    cjne a,#0xfb,invalid
    mov a,0x32
    xrl a,0x33
    cjne a,#0xff,invalid
    mov a,0x32
    mov r2,#1
    lcall send
invalid:
    ljmp idle

restart:
    clr 0x8c
    clr 0x8d
    mov 0x8c,#0
    mov 0x8a,#0
    setb 0x8c
    ret

mark:
    lcall restart
mark_low:
    jb 0x8d,bad
    jnb 0xb2,mark_low
    mov a,0x8c
    clr c
    subb a,#17
    jc bad
    subb a,#22
    cpl c
    ret
bad:
    setb c
    ret

; Read the high eight ADC bits. Require four consistent samples
; before a transition and generate only one event per press.
keypad:
    mov 0xf1,#0                ; retrigger even if channel 2 stays pressed
    mov 0xf1,#0x0a
    mov a,0xb1
    clr c
    subb a,#44
    jc power
    subb a,#6
    jc release
    subb a,#57
    jc input
    mov 0xf1,#0x0b
    mov a,0xb1
    clr c
    subb a,#50
    jc release
    subb a,#88
    jc louder
    subb a,#5
    jc release
    subb a,#20
    jc quieter
release:
    clr a
    sjmp debounce
power:
    mov a,#0x08
    sjmp debounce
input:
    mov a,#0x2f
    sjmp debounce
louder:
    mov a,#0x02
    sjmp debounce
quieter:
    mov a,#0x03
debounce:
    cjne a,4,changed
    cjne a,6,count
    cjne a,#0x2f,done
    mov a,r3
    jz done
    djnz 0x34,done
    mov 0x34,#180
    djnz r3,done
    mov a,#0xf7                ; held Input, panel only
    sjmp post
changed:
    mov r4,a
    mov r5,#1
    ret
count:
    inc r5
    cjne r5,#4,done
    xch a,0x06                 ; r6 gets the new debounced contact
    cjne a,#0x2f,new_contact
    mov a,r3
    jz done                    ; hold already sent
    mov a,#0x2f                ; short Input on release
    sjmp post
new_contact:
    mov a,r6
    jz done
    cjne a,#0x2f,post
    mov r3,#2                  ; 360 samples on the model clock
    mov 0x34,#180
    ret
post:
    mov r2,#2
    sjmp send
done:
    ret

; A = wire command. Publish command, complement, origin, then sequence.
send:
    mov dptr,#0xf801
    movx @dptr,a
    inc dptr
    cpl a
    movx @dptr,a
    inc dptr
    mov a,r2
    movx @dptr,a
    inc r7
    mov dptr,#0xf800
    mov a,r7
    movx @dptr,a
    mov 0xf4,#0x80              ; rising edge on MCU INTR
    mov 0xf4,#0
    ret
