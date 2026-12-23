/* SPDX-License-Identifier: GPL-2.0-or-later
 * The first instructions of lumo-bridge, lumo-color and lumo-window.
 *
 * They start the TV's C library, which runs main() and then ends the program
 * with its result. A usual build takes this file from the C library, but that
 * library is not available here. The kernel leaves the number of arguments on
 * the stack, followed by the arguments. The loader leaves in r0 what has to
 * run at the end.
 */
    .syntax unified
    .arm
    .text
    .globl _start
    .type _start, %function
_start:
    mov r11, #0
    mov lr, #0
    ldr r1, [sp], #4
    mov r2, sp
    @ __libc_start_main(main, count, arguments, NULL, NULL, at_end, stack)
    push {r2}
    push {r0}
    mov r3, #0
    push {r3}
    ldr r0, distance
here:
    add r0, pc, r0
    bl __libc_start_main
    udf #0
distance:
    .word main - (here + 8)
    .size _start, . - _start
    .section .note.GNU-stack, "", %progbits
