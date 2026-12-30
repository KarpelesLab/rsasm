start:
    rep #$30
    .a16
    lda #$1234
    .x16
    ldx #$4321
    lda $123456,x
    sta (4,s),y
    ora [$20]
    lda [$34],y
    pea $9876
    pei ($30)
    mvp #1,#2
    mvn $123456,$789abc
    jsl $123456
    jml [$3456]
    per start
    brl start
    rtl
