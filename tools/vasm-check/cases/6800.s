start:  ldaa #$81
        ldab $12
        ldx #$abcd
        staa 8,x
        adca 0,x
        asla
        rorb
        eorb $1234
        cpx #$fffe
        bhs next
        bsr subr
next:   jmp $1234
subr:   psha
        pula
        rts
