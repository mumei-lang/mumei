    .text
    .globl sret_invoke6
    .type sret_invoke6, @function
sret_invoke6:
    push %rbx
    mov %rdi, %rbx
    mov 24(%rsp), %r11
    mov 16(%rsp), %r10
    mov %rsi, %rdi
    mov %rdx, %rsi
    mov %rcx, %rdx
    mov %r8, %rcx
    mov %r9, %r8
    mov %r10, %r9
    sub $16, %rsp
    mov %r11, (%rsp)
    call *%rbx
    add $16, %rsp
    pop %rbx
    ret
    .size sret_invoke6, .-sret_invoke6
    .section .note.GNU-stack,"",@progbits
