// Vizio M60-D1 11.0.120.1-1, exact storaged image only.
// Origin 0x10190, unoccupied alignment space before .text.
.syntax unified
.thumb
.arch armv7-a
.text
.balign 4
.thumb_func
idle:
    // Reproduce the original comparison. r3 = wait result + 1.
    cmp     r3, #1
    bhi.w   got_pid
    beq.w   retry
    // On -1 read the same thread-local errno as the stock wrapper at
    // 0x1ae54. The static image holds its errno offset at 0x1f13bc.
    mrc     p15, 0, r1, c13, c0, 3
    ldr     r1, [r1, #0x4c]
    cmp     r1, #10             // ECHILD
    bne.w   retry
    push    {r0,r7}
    adr     r0, interval
    movs    r1, #0
    movs    r7, #162            // ARM EABI nanosleep
    svc     #0
    pop     {r0,r7}
    b.w     retry
.balign 4
interval:
    .word   0, 100000000        // 100 milliseconds
end_idle:
.org 0x2c4b4 - 0x10190
retry:
.org 0x2c4c6 - 0x10190
    b.w     idle
got_pid:
