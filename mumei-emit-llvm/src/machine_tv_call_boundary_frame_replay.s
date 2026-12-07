.text
.globl call_boundary
call_boundary:
    subq $8, %rsp
    xchgq %rdi, %rsi
    callq .Lread_at
    addq $8, %rsp
    retq
.Lread_at:
    movq %rdx, -8(%rsp)
    movq -8(%rsp), %rdx
    xorl %eax, %eax
    testq %rdx, %rdx
    jl .Lexit
    cmpq %rdi, %rdx
    jge .Lexit
    movq (%rsi,%rdx,8), %rax
.Lexit:
    retq
