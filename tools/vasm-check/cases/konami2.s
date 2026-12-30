        org $2000
start:  ldx #$3000
        ldy #$4000
        ldu #8
        pshs d,x,y,u
        lda ,x+
        sta [2,y]
        ldb [d,u]
        setln #3
        addd $12
        subd $1234
        tfr d,x
        exg a,b
        mulxy
        divxb
        absd
        bmove
        dbjnz start
        lbne start
        puls d,x,y,u,pc
