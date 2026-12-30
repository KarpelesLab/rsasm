start:
    lxi h,$1234
    mvi a,$42
    mov m,a
    inx h
    dcr b
    jnz start
    ret
