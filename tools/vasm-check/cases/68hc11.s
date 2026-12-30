        ldy #$1000
again:  ldaa 1,y
        bset 2,y,#$80
        bclr 3,x,#$01
        brset 4,#$20,again
        brclr 1,y,#1,again
        ldx 4,y
        ldy 8,x
        sty 5,y
        cpd 7,y
        cpy 1,x
        xgdy
        fdiv
        rts
