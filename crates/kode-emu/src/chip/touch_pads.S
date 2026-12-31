# The P4's touch controller, as an app meets it: what esp-emu 1.7.0 has at
# LP_TOUCH is plain memory. src/touch_pads.rs puts this into the chip, sets each
# core's mtvec to it and closes the controller's registers with the PMP, so
# that each access to one comes here as a fault, is done, and goes on.
#
# Made into words with (they go into src/touch_pads.rs, HANDLER):
#   riscv32-esp-elf-as -march=rv32imac_zicsr touch_pads.S -o touch.o
#   riscv32-esp-elf-objcopy -O binary touch.o touch.bin
#
# All it keeps is in the controller's own page, where the chip has nothing:
#   +0x400  what a channel reads: a word for each (data_sel, freq_sel, channel)
#   +0x800  the registers themselves
#   +0x880  the register that raises the interrupt (written 2, or 0); 0, none
#   +0x884  each core's own mtvec
        .option norelax
        .equ    PAGE, 0x50128000
        .equ    MUX0, 0x5011313C
        .equ    INT_RAW, 0x00           # from s0, PAGE + 0x800
        .equ    INT_ENA, 0x08
        .equ    LINE, 0x80
        .equ    VECTOR, 0x84
        .equ    READS, -0x400
        .text
        addi    sp, sp, -128
        sw      zero, 0(sp)
        .irp    r, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        sw      x\r, 4*\r(sp)
        .endr
        li      s0, PAGE + 0x800
        csrr    t0, mcause
        slli    t0, t0, 20
        srli    t0, t0, 20
        addi    t0, t0, -5              # a load that may not be done, or a store (7)
        andi    t0, t0, -3
        bnez    t0, other
        csrr    s1, mtval
        sub     s1, s1, s0
        addi    s1, s1, 0x7FF
        addi    s1, s1, 1               # the register's place
        li      t0, 0x80
        bgeu    s1, t0, other

        # The instruction: a4 its size, s2 the register it names, s3 a store,
        # a5 its funct3.
        csrr    s4, mepc
        lhu     a0, 0(s4)
        andi    t0, a0, 3
        li      t1, 3
        beq     t0, t1, long
        li      a4, 2                   # c.lw, c.sw
        srli    s2, a0, 2
        andi    s2, s2, 7
        addi    s2, s2, 8
        srli    s3, a0, 15
        li      a5, 2
        j       decoded
long:   lhu     t0, 2(s4)
        slli    t0, t0, 16
        or      a0, a0, t0
        li      a4, 4
        srli    s3, a0, 5
        andi    s3, s3, 1
        srli    s2, a0, 7
        beqz    s3, 1f
        srli    s2, a0, 20
1:      andi    s2, s2, 31
        srli    a5, a0, 12
        andi    a5, a5, 7
decoded:
        slli    s2, s2, 2
        add     s2, s2, sp              # and where it is kept
        add     s4, s4, a4
        csrw    mepc, s4
        andi    a4, s1, 3               # a byte or a half of the word
        slli    a4, a4, 3
        andi    s1, s1, -4
        bnez    s3, store

        li      t0, 0x04                # INT_ST
        beq     s1, t0, status
        addi    t0, s1, -0x14           # CHN_DATA, of the 15 channels
        li      t1, 60
        bltu    t0, t1, channel
        add     t0, s1, s0
        lw      a0, 0(t0)
        j       loaded
status: lw      a0, INT_RAW(s0)
        lw      t0, INT_ENA(s0)
        and     a0, a0, t0
        j       loaded
channel:
        li      t1, MUX0
        lw      t1, 0(t1)
        srli    t1, t1, 8
        andi    t1, t1, 15
        slli    t1, t1, 6
        add     t0, t0, t1
        add     t0, t0, s0
        lw      a0, READS(t0)
loaded: li      t0, 2
        beq     a5, t0, 2f
        srl     a0, a0, a4
        andi    t1, a5, 1               # a half, or a byte
        slli    t1, t1, 3
        li      t0, 24
        sub     t0, t0, t1
        sll     a0, a0, t0
        andi    t1, a5, 4
        bnez    t1, 1f
        sra     a0, a0, t0
        j       2f
1:      srl     a0, a0, t0
2:      sw      a0, 0(s2)
        j       back

store:  lw      a0, 0(s2)
        sll     a0, a0, a4
        lw      t2, INT_RAW(s0)
        lw      a1, INT_ENA(s0)
        li      t0, 0x08
        beq     s1, t0, enable
        li      t0, 0x0C                # INT_CLR; the others only say
        bne     s1, t0, back
        not     a0, a0
        and     t2, t2, a0
        sw      t2, INT_RAW(s0)
        j       line
enable: mv      a1, a0
        sw      a1, INT_ENA(s0)
line:   lw      t0, LINE(s0)
        beqz    t0, back
        and     t2, t2, a1
        snez    t2, t2
        slli    t2, t2, 1
        sw      t2, 0(t0)
back:
        .irp    r, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        lw      x\r, 4*\r(sp)
        .endr
        addi    sp, sp, 128
        mret

        # Not one of its: the chip has it again with its own mtvec.
other:  csrr    t0, mhartid
        slli    t0, t0, 2
        add     t0, t0, s0
        lw      t0, VECTOR(t0)
        csrw    mtvec, t0
        j       back
