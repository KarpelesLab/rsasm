start:
    ld a,(ix+5)
    ld (iy-2),a
    bit 3,(ix-4)
    jr nz,start
    ldir
    ex af,af'
    reti
