start:
    lda ($23)
    stz $21,x
    bit #$11
    tsb $3456
    inc a
    phx
    ply
    bra start
    jmp ($1234,x)
