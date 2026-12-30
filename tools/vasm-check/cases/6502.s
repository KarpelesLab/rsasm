start:
    lda #$55
    sta $20
    lda ($20),y
    sbc $3456,x
    bne start
    jmp ($4567)
