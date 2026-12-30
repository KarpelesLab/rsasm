    swap a
    swap (hl)
    ldi (hl),a
    ldd a,(hl)
    ldh ($40),a
    ldh a,($41)
    ld ($1234),sp
    add sp,-3
    ldhl sp,5
    reti
