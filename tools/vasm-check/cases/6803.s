        ldx #$0040
loop:   ldd 0,x
        addd #1
        std 2,x
        inx
        bne loop
        pshx
        mul
        pulx
        rts
