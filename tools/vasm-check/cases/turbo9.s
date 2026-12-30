        ldd #$0102
        ldy #$1234
        emul
        emuls
        idiv
        idivs
        ediv
        edivs
        sta ,x+
        leau 16,u
        rts
