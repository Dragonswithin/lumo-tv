/* SPDX-License-Identifier: GPL-2.0-or-later
 * Lumo virtual MIPS display core. Sleep between tagged requests from
 * the ARM worker. Only the shared HDMI receiver and mailbox are used.
 * No panel timing, backlight, power, decoder or audio output controls.
 */
.set mips32r2
.set noreorder
.text
    lui     $8, 0x8bc0             /* general exception vector at EBase + 0x180 */
    mtc0    $8, $15, 1
    mtc0    $zero, $13
    ehb
    lui     $16, 0xb9e8            /* interrupt controller */
    lui     $17, 0xb502            /* request at +0x4058 */
    lui     $18, 0xb94c            /* reply at +0x30 */
    lui     $19, 0xb9c0            /* receiver */
    lui     $20, 0xabc0            /* our uncached RAM */
    ori     $20, $20, 0x1000       /* shared measurement page */

    ori     $8, $zero, 0xff
    sb      $8, 0x376($19)         /* start disconnected */
    ori     $8, $zero, 0x20
    sb      $8, 0x1d($19)
    ori     $8, $zero, 0xc0
    sb      $8, 0x93($19)
    addiu   $8, $zero, -1
    sw      $8, 0x100($16)
    addiu   $8, $zero, -17
    sw      $8, 0x104($16)         /* only inbox 0 on input 4 */
    addiu   $8, $zero, 1
    sw      $8, 16($16)
    sync
    mtc0    $8, $12                /* leave reset, enable interrupts */
    ehb
sleep:
    wait
    b       sleep
    nop

/* Copy a byte stream in ascending register order. The emulated PHY
 * records consumption only on a complete, ordered packet read. */
.macro window reg, offset, size
    addiu   $10, $19, \reg
    addiu   $11, $20, \offset
    addiu   $12, $10, \size
1:  lbu     $13, 0($10)
    addiu   $10, $10, 1
    sb      $13, 0($11)
    bne     $10, $12, 1b
    addiu   $11, $11, 1
.endm

.org 0x180
    lw      $8, 0x4058($17)
    bgez    $8, resume
    andi    $9, $8, 0xff
    sw      $zero, 0x4058($17)     /* retire request before posting a reply */
    sltiu   $10, $9, 4
    bnez    $10, select
    nop
    ori     $9, $zero, 0xff
select:
    sw      $zero, 0($20)
    sb      $9, 0($20)
    lbu     $10, 0x376($19)
    beq     $9, $10, check
    nop
    sb      $9, 0x376($19)
    b       reply                  /* never use a reading from the old socket */
    nop
check:
    sltiu   $10, $9, 4
    beqz    $10, reply
    nop
    lbu     $10, 0x93($19)
    sb      $10, 3($20)
    lbu     $10, 0x360($19)
    sb      $10, 1($20)
    lbu     $10, 1($19)
    sb      $10, 2($20)
    andi    $10, $10, 0x70
    addiu   $11, $zero, 0x70
    bne     $10, $11, reply
    nop

    lbu     $10, 7($19)
    andi    $10, $10, 8
    sb      $10, 4($20)
    sb      $10, 7($19)            /* acknowledge fresh HDMI detection */
    lbu     $10, 15($19)
    andi    $10, $10, 10
    sb      $10, 5($20)
    sb      $10, 15($19)           /* only AVI and audio packet events */
    window  0xca, 8, 4             /* reciprocal clock */
    window  0xe0, 12, 17           /* timing */
    ori     $10, $zero, 0x82
    sb      $10, 0x112($19)
    window  0x113, 29, 17          /* AVI InfoFrame */
    lbu     $10, 0x56($19)
    sb      $10, 6($20)
    lbu     $10, 0x15f($19)
    sb      $10, 7($20)
    window  0x45, 46, 6            /* audio clock N and CTS */
    ori     $10, $zero, 0x84
    sb      $10, 0x112($19)
    window  0x113, 52, 14          /* audio InfoFrame */
    lbu     $10, 1($19)
    sb      $10, 66($20)
    lbu     $10, 0x376($19)
    sb      $10, 67($20)
reply:
    sync
    sw      $8, 0x30($18)          /* echo tag and requested channel */
    sync
resume:
    eret
    nop
