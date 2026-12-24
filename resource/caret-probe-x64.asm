; Recovered from the original rime.toy caret_shellcode.h (MIT), x64.
; build-caret-probes.ps1 verifies the complete image against its original hash.
; Offsets form the ABI used by src/host/caret_hook.rs. No imported functions:
; Windows exports are resolved from module addresses supplied by the host.
option casemap:none
.code
payload_start LABEL BYTE
user32_base dq 0
combase_base dq 0
target_hwnd dq 0
target_tid dd 0
probe_message dd 0
probe_status dd 0
db 4 dup(0)
edit_session dq 0, 0
caret_rect dd 0, 0, 0, 0
edit_vtable dq 0, 0, 0, 0
; CLSID_TF_ThreadMgr, IID_ITfThreadMgr.
dd 0529a9e6bh
dw 06587h, 04f23h
db 0abh, 09eh, 09ch, 07dh, 068h, 03eh, 03ch, 050h
dd 0aa80e801h
dw 02021h, 011d2h
db 093h, 0e0h, 000h, 060h, 0b0h, 067h, 0b8h, 06eh
db "SetWindowsHookExW", 0, 0, 0
db "UnhookWindowsHookEx", 0
call_next_name db "CallNextHookEx", 0, 0, 0, 0, 0, 0
db "SendMessageTimeoutW", 0
db "CoCreateInstance", 0, 0, 0, 0, 0, 0, 0, 0
.ERRNZ ($ - payload_start) - 0f0h

; WH_CALLWNDPROC callback: run the query on the target UI thread.
hook_callback:
    mov qword ptr [rsp+8], rbx
    mov qword ptr [rsp+10h], rsi
    push rdi
    sub rsp, 20h
    mov rbx, r8
    mov rsi, rdx
    mov edi, ecx
    test ecx, ecx
    js L012e
    test rbx, rbx
    je L012e
    mov eax, dword ptr [probe_message]
    cmp dword ptr [r8+10h], eax
    jne L012e
    lea rcx, payload_start
    call query_caret
    mov dword ptr [probe_status], eax
L012e:
    mov rcx, qword ptr [user32_base]
    lea rdx, call_next_name
    call resolve_export
    test rax, rax
    jne L0156
    mov rbx, qword ptr [rsp+30h]
    mov rsi, qword ptr [rsp+38h]
    add rsp, 20h
    pop rdi
    ret
L0156:
    mov r9, rbx
    mov r8, rsi
    mov edx, edi
    xor ecx, ecx
    mov rbx, qword ptr [rsp+30h]
    mov rsi, qword ptr [rsp+38h]
    add rsp, 20h
    pop rdi
    db 048h ; Preserve the original redundant REX.W prefix.
    jmp rax
    db 6 dup(0cch)
.ERRNZ ($ - payload_start) - 178h

edit_add_ref:
    xor eax, eax
    ret
    db 5 dup(0cch)
.ERRNZ ($ - payload_start) - 180h

; ITfEditSession::DoEditSession: get selection and its screen rectangle.
edit_do_session:
    db 040h ; Preserve the original redundant REX prefix.
    push rbx
    push rsi
    sub rsp, 48h
    mov esi, edx
    mov rbx, rcx
    test rcx, rcx
    jne L019d
    mov eax, 80070057h
    add rsp, 48h
    pop rsi
    pop rbx
    ret
L019d:
    mov rcx, qword ptr [rcx+8]
    lea rdx, [rsp+60h]
    mov qword ptr [rsp+28h], rdx
    mov r8d, 0ffffffffh
    lea rdx, [rsp+30h]
    mov qword ptr [rsp+40h], rdi
    xor edi, edi
    mov qword ptr [rsp+20h], rdx
    mov dword ptr [rsp+60h], edi
    mov edx, esi
    mov rax, qword ptr [rcx]
    lea r9d, [rdi+1]
    call qword ptr [rax+28h]
    test eax, eax
    js L0248
    cmp qword ptr [rsp+30h], rdi
    je L0248
    cmp dword ptr [rsp+60h], edi
    je L0248
    mov rcx, qword ptr [rbx+8]
    lea rdx, [rsp+78h]
    mov qword ptr [rsp+78h], rdi
    mov rax, qword ptr [rcx]
    call qword ptr [rax+48h]
    mov edi, eax
    test eax, eax
    js L022f
    mov rcx, qword ptr [rsp+78h]
    test rcx, rcx
    je L022f
    mov rax, qword ptr [rcx]
    lea rdx, [rsp+70h]
    mov r8, qword ptr [rsp+30h]
    lea r9, [rbx+10h]
    mov qword ptr [rsp+20h], rdx
    mov edx, esi
    call qword ptr [rax+20h]
    mov rcx, qword ptr [rsp+78h]
    mov edi, eax
    mov rax, qword ptr [rcx]
    call qword ptr [rax+10h]
L022f:
    mov rcx, qword ptr [rsp+30h]
    mov rax, qword ptr [rcx]
    call qword ptr [rax+10h]
    mov eax, edi
    mov rdi, qword ptr [rsp+40h]
    add rsp, 48h
    pop rsi
    pop rbx
    ret
L0248:
    mov rdi, qword ptr [rsp+40h]
    mov eax, 1
    add rsp, 48h
    pop rsi
    pop rbx
    ret
    db 7 dup(0cch)
.ERRNZ ($ - payload_start) - 260h

; IUnknown / ITfEditSession::QueryInterface.
edit_query_interface:
    test rcx, rcx
    je L02b9
    test rdx, rdx
    je L02b9
    test r8, r8
    je L02b9
    mov rax, qword ptr [rdx]
    test rax, rax
    jne L0294
    mov rax, 46000000000000c0h
    cmp qword ptr [rdx+8], rax
    je L02b3
L0287:
    mov qword ptr [r8], 0
    mov eax, 80004002h
    ret
L0294:
    mov r9, 11d22021aa80e803h
    cmp rax, r9
    jne L0287
    mov rax, 6eb867b06000e093h
    cmp qword ptr [rdx+8], rax
    jne L0287
L02b3:
    mov qword ptr [r8], rcx
    xor eax, eax
    ret
L02b9:
    mov eax, 80070057h
    ret
    db 0cch
.ERRNZ ($ - payload_start) - 2c0h

; Create the thread manager, activate it and request a synchronous edit session.
query_caret:
    db 040h
    push rbx
    sub rsp, 40h
    mov rbx, rcx
    lea rdx, [rcx+0d8h]
    mov rcx, qword ptr [rcx+8]
    call resolve_export
    test rax, rax
    jne L02e9
    mov eax, 1
    add rsp, 40h
    pop rbx
    ret
L02e9:
    xor ecx, ecx
    mov dword ptr [rsp+58h], 1
    lea rdx, [rsp+68h]
    mov qword ptr [rsp+68h], rcx
    mov qword ptr [rsp+20h], rdx
    lea r9, [rbx+78h]
    xor edx, edx
    mov qword ptr [rsp+60h], rcx
    mov qword ptr [rsp+30h], rcx
    mov dword ptr [rsp+50h], ecx
    lea rcx, [rbx+68h]
    lea r8d, [rdx+17h]
    call rax
    test eax, eax
    js L0417
    mov rcx, qword ptr [rsp+68h]
    test rcx, rcx
    je L0417
    mov rax, qword ptr [rcx]
    lea rdx, [rsp+50h]
    call qword ptr [rax+18h]
    test eax, eax
    js L03ce
    mov rcx, qword ptr [rsp+68h]
    lea rdx, [rsp+60h]
    mov rax, qword ptr [rcx]
    call qword ptr [rax+38h]
    test eax, eax
    js L03ce
    mov rcx, qword ptr [rsp+60h]
    test rcx, rcx
    je L03d3
    mov rax, qword ptr [rcx]
    lea rdx, [rsp+30h]
    call qword ptr [rax+30h]
    test eax, eax
    js L03ce
    mov rcx, qword ptr [rsp+30h]
    test rcx, rcx
    je L03e6
    lea rax, [rbx+48h]
    mov qword ptr [rbx+30h], rcx
    mov qword ptr [rbx+28h], rax
    lea r8, [rbx+28h]
    lea rdx, edit_query_interface
    mov r9d, 3
    mov qword ptr [rax], rdx
    lea rax, edit_add_ref
    mov qword ptr [rbx+50h], rax
    lea rdx, [rsp+58h]
    mov qword ptr [rbx+58h], rax
    lea rax, edit_do_session
    mov qword ptr [rbx+60h], rax
    mov rax, qword ptr [rcx]
    mov qword ptr [rsp+20h], rdx
    mov edx, dword ptr [rsp+50h]
    call qword ptr [rax+18h]
L03ce:
    mov rcx, qword ptr [rsp+60h]
L03d3:
    mov rdx, qword ptr [rsp+30h]
    test rdx, rdx
    je L03eb
    mov rax, qword ptr [rdx]
    mov rcx, rdx
    call qword ptr [rax+10h]
L03e6:
    mov rcx, qword ptr [rsp+60h]
L03eb:
    test rcx, rcx
    je L03f6
    mov rax, qword ptr [rcx]
    call qword ptr [rax+10h]
L03f6:
    mov rcx, qword ptr [rsp+68h]
    test rcx, rcx
    je L0406
    mov rax, qword ptr [rcx]
    call qword ptr [rax+10h]
L0406:
    mov eax, dword ptr [rsp+58h]
    neg eax
    sbb eax, eax
    and eax, 4
    add rsp, 40h
    pop rbx
    ret
L0417:
    mov eax, 4
    add rsp, 40h
    pop rbx
    ret
    db 6 dup(0cch)
.ERRNZ ($ - payload_start) - 428h

; Resolve a named PE32+ export without an import table.
resolve_export:
    mov qword ptr [rsp+8], rbx
    mov qword ptr [rsp+10h], rbp
    mov qword ptr [rsp+18h], rsi
    mov qword ptr [rsp+20h], rdi
    mov r11, rdx
    mov r10, rcx
    test rcx, rcx
    je L04b7
    test rdx, rdx
    je L04b7
    movsxd rax, dword ptr [rcx+3ch]
    cmp dword ptr [rax+rcx+8ch], 0
    je L04b7
    mov ecx, dword ptr [rax+rcx+88h]
    test ecx, ecx
    je L04b7
    mov r9d, dword ptr [r10+rcx+20h]
    lea rax, [r10+rcx]
    mov esi, dword ptr [rax+24h]
    add r9, r10
    mov ebp, dword ptr [rax+1ch]
    add rsi, r10
    mov edi, dword ptr [rax+18h]
    add rbp, r10
    movzx ebx, byte ptr [rdx]
    xor r8d, r8d
    dec edi
L0488:
    mov edx, dword ptr [r9]
    add rdx, r10
    cmp bl, byte ptr [rdx]
    jne L04ab
    movzx ecx, bl
    mov rax, r11
    sub rdx, r11
L049b:
    test cl, cl
    je L04ce
    movzx ecx, byte ptr [rax+1]
    inc rax
    cmp cl, byte ptr [rdx+rax]
    je L049b
L04ab:
    inc r8d
    add r9, 4
    cmp r8d, edi
    jbe L0488
L04b7:
    xor eax, eax
L04b9:
    mov rbx, qword ptr [rsp+8]
    mov rbp, qword ptr [rsp+10h]
    mov rsi, qword ptr [rsp+18h]
    mov rdi, qword ptr [rsp+20h]
    ret
L04ce:
    movsxd rax, r8d
    movzx ecx, word ptr [rsi+rax*2]
    mov eax, dword ptr [rbp+rcx*4]
    add rax, r10
    jmp L04b9
    db 2 dup(0cch)
.ERRNZ ($ - payload_start) - 4e0h

; CreateRemoteThread entry; argument points to payload_start.
probe_entry:
    mov qword ptr [rsp+8], rbx
    mov qword ptr [rsp+10h], rbp
    mov qword ptr [rsp+18h], rsi
    mov qword ptr [rsp+20h], rdi
    push r14
    sub rsp, 40h
    mov rbx, qword ptr [rcx]
    lea rdx, [rcx+88h]
    mov rdi, rcx
    mov rcx, rbx
    call resolve_export
    lea rdx, [rdi+0c4h]
    mov rcx, rbx
    mov rsi, rax
    call resolve_export
    lea rdx, [rdi+9ch]
    mov rcx, rbx
    mov rbp, rax
    call resolve_export
    mov r14, rax
    test rsi, rsi
    je L05a0
    test rbp, rbp
    je L05a0
    test rax, rax
    je L05a0
    mov r9d, dword ptr [rdi+18h]
    lea rdx, hook_callback
    xor r8d, r8d
    lea ecx, [r8+4]
    call rsi
    mov rsi, rax
    test rax, rax
    jne L0566
    lea eax, [rsi+2]
    jmp L05a5
L0566:
    mov edx, dword ptr [rdi+1ch]
    xor eax, eax
    mov rcx, qword ptr [rdi+10h]
    xor r9d, r9d
    mov qword ptr [rsp+30h], rax
    xor r8d, r8d
    mov dword ptr [rsp+28h], 0c8h
    mov dword ptr [rsp+20h], eax
    call rbp
    mov rcx, rsi
    mov rbx, rax
    call r14
    test rbx, rbx
    jne L059b
    lea eax, [rbx+3]
    jmp L05a5
L059b:
    mov eax, dword ptr [rdi+20h]
    jmp L05a5
L05a0:
    mov eax, 1
L05a5:
    mov rbx, qword ptr [rsp+50h]
    mov rbp, qword ptr [rsp+58h]
    mov rsi, qword ptr [rsp+60h]
    mov rdi, qword ptr [rsp+68h]
    add rsp, 40h
    pop r14
    ret
.ERRNZ ($ - payload_start) - 5c0h
END
