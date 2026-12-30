        org $1000
        lsrdi #4
        rorwa 1,x
        asrdi #2
        aslwa [,y++]
        roldi #1
        clrd
        incw $5678
        decd
        negw 1,s
        tstw [d,x]
        bset
        bsetw
        rts
