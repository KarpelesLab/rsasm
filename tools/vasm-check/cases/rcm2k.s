    altd ioi ld a,(hl)
    ioe ld (ix+4),a
    ipset 2
    bool ix
    rr iy
    rl de
    ld hl,(sp+4)
    ld hl,(hl-2)
    ldp (hl),hl
    ldp ix,($1234)
    ld de',bc
    ex de',hl
    ljp $123456
    lcall $789abc
    mul
    lret
