; fib(n) by hand, in the forms that the decision records compare. System V calls: argument in rdi, result in rax, status in rdx.
; r15 points to the context: [r15] steps left, [r15+8] or r14 depth left, [r15+16] error flag.
default rel
section .text

; Nothing is checked
global fib_bare
fib_bare:
    cmp rdi, 2
    jl .small
    push rbx
    push r12
    sub rsp, 8
    mov rbx, rdi
    lea rdi, [rbx-1]
    call fib_bare
    mov r12, rax
    lea rdi, [rbx-2]
    call fib_bare
    add rax, r12
    add rsp, 8
    pop r12
    pop rbx
    ret
.small:
    mov rax, rdi
    ret

; name, status after the call, count steps, count depth
%macro FIB 4
global %1
%1:
    push rbx
    push r12
    sub rsp, 8
    cmp rdi, 2
    jl .small
    mov rbx, rdi
    sub rdi, 1
    jo .overflow
%if %3
    sub qword [r15], 1
    js .look
%endif
%if %4 == 1
    sub qword [r15+8], 1
    js .deep
%elif %4 == 2
    sub r14, 1
    js .deep
%endif
    call %1
%if %4 == 1
    add qword [r15+8], 1
%elif %4 == 2
    add r14, 1
%endif
%if %2 == 1
    test edx, edx
    jnz .failed
%elif %2 == 2
    cmp qword [r15+16], 0
    jne .failed
%elif %2 == 3
    jc .failed
%endif
    mov r12, rax
    mov rdi, rbx
    sub rdi, 2
    jo .overflow
%if %3
    sub qword [r15], 1
    js .look
%endif
%if %4 == 1
    sub qword [r15+8], 1
    js .deep
%elif %4 == 2
    sub r14, 1
    js .deep
%endif
    call %1
%if %4 == 1
    add qword [r15+8], 1
%elif %4 == 2
    add r14, 1
%endif
%if %2 == 1
    test edx, edx
    jnz .failed
%elif %2 == 2
    cmp qword [r15+16], 0
    jne .failed
%elif %2 == 3
    jc .failed
%endif
    add rax, r12
    jo .overflow
%if %2 == 1
    xor edx, edx
%elif %2 == 3
    clc
%endif
    add rsp, 8
    pop r12
    pop rbx
    ret
.small:
    mov rax, rdi
%if %2 == 1
    xor edx, edx
%elif %2 == 3
    clc
%endif
    add rsp, 8
    pop r12
    pop rbx
    ret
.overflow:
.look:
.deep:
.failed:
    mov edx, 1
    mov qword [r15+16], 1
    stc
    add rsp, 8
    pop r12
    pop rbx
    ret
%endmacro

FIB fib_overflow, 0, 0, 0
FIB fib_register, 1, 0, 0
FIB fib_memory,   2, 0, 0
FIB fib_carry,    3, 0, 0
FIB fib_steps,    1, 1, 0
FIB fib_depth_memory,   1, 1, 1
FIB fib_depth_register, 1, 1, 2

; A loop of whole numbers: x = (x * 31 + i) % 1000003, rdi times.  name, where steps are counted: 0 nowhere, 1 memory, 2 a register, 3 memory each 64 turns
%macro LOOP 2
global %1
%1:
    push rbx
    mov rbx, rdi
    xor ecx, ecx
    mov rax, 1
    mov r8, 1000003
%if %2 == 2
    mov r9, [r15]
%endif
.next:
    cmp rcx, rbx
    jge .end
%if %2 == 1
    sub qword [r15], 1
    js .end
%elif %2 == 2
    sub r9, 1
    js .end
%elif %2 == 3
    test cl, 63
    jnz .free
    sub qword [r15], 64
    js .end
.free:
%endif
    imul rax, rax, 31
    jo .end
    add rax, rcx
    jo .end
    cqo
    idiv r8
    mov rax, rdx
    inc rcx
    jmp .next
.end:
%if %2 == 2
    mov [r15], r9
%endif
    pop rbx
    ret

; The same with a cheap body: x += i ^ x
global %1_tight
%1_tight:
    push rbx
    mov rbx, rdi
    xor ecx, ecx
    xor eax, eax
%if %2 == 2
    mov r9, [r15]
%endif
.next:
    cmp rcx, rbx
    jge .end
%if %2 == 1
    sub qword [r15], 1
    js .end
%elif %2 == 2
    sub r9, 1
    js .end
%elif %2 == 3
    test cl, 63
    jnz .free
    sub qword [r15], 64
    js .end
.free:
%endif
    mov rdx, rax
    xor rdx, rcx
    and edx, 1023
    add rax, rdx
    jo .end
    inc rcx
    jmp .next
.end:
%if %2 == 2
    mov [r15], r9
%endif
    pop rbx
    ret
%endmacro

LOOP loop_none, 0
LOOP loop_memory, 1
LOOP loop_register, 2
LOOP loop_batches, 3

; long enter(long (*f)(long), long argument, long *context)
global enter
enter:
    push r14
    push r15
    sub rsp, 8
    mov r15, rdx
    mov r14, [r15+8]
    mov rax, rdi
    mov rdi, rsi
    call rax
    add rsp, 8
    pop r15
    pop r14
    ret
section .note.GNU-stack noalloc noexec nowrite progbits
