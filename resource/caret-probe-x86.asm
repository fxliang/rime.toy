; Recovered from the original rime.toy caret_shellcode.h (MIT), x86.
; build-caret-probes.ps1 verifies the complete image against its original hash.
; All code/data offsets are relative to payload_start. probe_entry patches the
; immediate in get_payload_base before installing the target UI thread hook.
.686
.model flat
option casemap:none
.code
payload_start LABEL BYTE
user32_base dd 0
combase_base dd 0
target_hwnd dd 0
target_tid dd 0
probe_message dd 0
probe_status dd 0
edit_session dd 0, 0
caret_rect dd 0, 0, 0, 0
edit_vtable dd 0, 0, 0, 0
; CLSID_TF_ThreadMgr, IID_ITfThreadMgr.
dd 0529a9e6bh
dw 06587h, 04f23h
db 0abh, 09eh, 09ch, 07dh, 068h, 03eh, 03ch, 050h
dd 0aa80e801h
dw 02021h, 011d2h
db 093h, 0e0h, 000h, 060h, 0b0h, 067h, 0b8h, 06eh
db "SetWindowsHookExW", 0, 0, 0
db "UnhookWindowsHookEx", 0
db "CallNextHookEx", 0, 0, 0, 0, 0, 0
db "SendMessageTimeoutW", 0
db "CoCreateInstance", 0, 0, 0, 0
.ERRNZ ($ - payload_start) - 0c4h

; WH_CALLWNDPROC callback: run the query on the target UI thread.
hook_callback:
    push esi
    push edi
    call get_payload_base
    cmp dword ptr [esp+0ch], 0
    mov esi, eax
    mov edi, dword ptr [esp+14h]
    jl L00f0
    test edi, edi
    je L00f0
    mov ecx, dword ptr [edi+8]
    cmp ecx, dword ptr [esi+10h]
    jne L00f0
    push esi
    call query_caret
    add esp, 4
    mov dword ptr [esi+14h], eax
L00f0:
    lea eax, [esi+88h]
    push eax
    push dword ptr [esi]
    call resolve_export
    add esp, 8
    test eax, eax
    jne L010a
    pop edi
    pop esi
    ret 0ch
L010a:
    push edi
    push dword ptr [esp+14h]
    push dword ptr [esp+14h]
    push 0
    call eax
    pop edi
    pop esi
    ret 0ch
.ERRNZ ($ - payload_start) - 11ch

edit_add_ref:
    xor eax, eax
    ret 4
    db 3 dup(0cch)
.ERRNZ ($ - payload_start) - 124h

; ITfEditSession::DoEditSession: get selection and its screen rectangle.
edit_do_session:
    sub esp, 14h
    push esi
    mov esi, dword ptr [esp+1ch]
    test esi, esi
    jne L013c
    mov eax, 80070057h
    pop esi
    add esp, 14h
    ret 8
L013c:
    mov ecx, dword ptr [esi+4]
    lea edx, [esp+4]
    push edx
    lea edx, [esp+10h]
    mov dword ptr [esp+8], 0
    push edx
    mov eax, dword ptr [ecx]
    push 1
    push -1
    push dword ptr [esp+30h]
    push ecx
    call dword ptr [eax+14h]
    test eax, eax
    js L01cf
    cmp dword ptr [esp+0ch], 0
    je L01cf
    cmp dword ptr [esp+4], 0
    je L01cf
    mov ecx, dword ptr [esi+4]
    lea edx, [esp+1ch]
    push edi
    mov dword ptr [esp+20h], 0
    push edx
    mov eax, dword ptr [ecx]
    push ecx
    call dword ptr [eax+24h]
    mov edi, eax
    test edi, edi
    js L01bb
    mov edx, dword ptr [esp+20h]
    test edx, edx
    je L01bb
    mov eax, dword ptr [edx]
    mov ecx, dword ptr [eax+10h]
    lea eax, [esp+0ch]
    push eax
    lea eax, [esi+8]
    push eax
    push dword ptr [esp+18h]
    push dword ptr [esp+30h]
    push edx
    call ecx
    mov edi, eax
    mov eax, dword ptr [esp+20h]
    push eax
    mov ecx, dword ptr [eax]
    call dword ptr [ecx+8]
L01bb:
    mov eax, dword ptr [esp+10h]
    push eax
    mov ecx, dword ptr [eax]
    call dword ptr [ecx+8]
    mov eax, edi
    pop edi
    pop esi
    add esp, 14h
    ret 8
L01cf:
    mov eax, 1
    pop esi
    add esp, 14h
    ret 8
    db 0cch
.ERRNZ ($ - payload_start) - 1dch

edit_query_interface:
    mov ecx, dword ptr [esp+8]
    push esi
    mov esi, dword ptr [esp+8]
    test esi, esi
    je L0248
    test ecx, ecx
    je L0248
    mov edx, dword ptr [esp+10h]
    test edx, edx
    je L0248
    mov eax, dword ptr [ecx]
    or eax, dword ptr [ecx+4]
    jne L021d
    cmp dword ptr [ecx+8], 0c0h
    jne L020e
    cmp dword ptr [ecx+0ch], 46000000h
    je L0240
L020e:
    mov dword ptr [edx], 0
    mov eax, 80004002h
    pop esi
    ret 0ch
L021d:
    cmp dword ptr [ecx], 0aa80e803h
    jne L020e
    cmp dword ptr [ecx+4], 11d22021h
    jne L020e
    cmp dword ptr [ecx+8], 6000e093h
    jne L020e
    cmp dword ptr [ecx+0ch], 6eb867b0h
    jne L020e
L0240:
    mov dword ptr [edx], esi
    xor eax, eax
    pop esi
    ret 0ch
L0248:
    mov eax, 80070057h
    pop esi
    ret 0ch
    db 3 dup(0cch)
.ERRNZ ($ - payload_start) - 254h

; Create the thread manager, activate it and request a synchronous edit session.
query_caret:
    sub esp, 10h
    push esi
    mov esi, dword ptr [esp+18h]
    lea eax, [esi+0b0h]
    push eax
    push dword ptr [esi+4]
    call resolve_export
    mov ecx, eax
    add esp, 8
    test ecx, ecx
    jne L027c
    lea eax, [ecx+1]
    pop esi
    add esp, 10h
    ret
L027c:
    lea eax, [esp+4]
    mov dword ptr [esp+4], 0
    push eax
    lea eax, [esi+50h]
    mov dword ptr [esp+1ch], 0
    push eax
    push 17h
    push 0
    lea eax, [esi+40h]
    mov dword ptr [esp+18h], 0
    push eax
    mov dword ptr [esp+20h], 0
    mov dword ptr [esp+24h], 1
    call ecx
    test eax, eax
    js L038a
    mov ecx, dword ptr [esp+4]
    test ecx, ecx
    je L038a
    mov eax, dword ptr [ecx]
    lea edx, [esp+0ch]
    push edi
    push edx
    push ecx
    call dword ptr [eax+0ch]
    test eax, eax
    js L034b
    mov ecx, dword ptr [esp+8]
    lea edx, [esp+1ch]
    push edx
    push ecx
    mov eax, dword ptr [ecx]
    call dword ptr [eax+1ch]
    test eax, eax
    js L034b
    mov ecx, dword ptr [esp+1ch]
    test ecx, ecx
    je L034f
    mov eax, dword ptr [ecx]
    lea edx, [esp+0ch]
    push edx
    push ecx
    call dword ptr [eax+18h]
    test eax, eax
    js L034b
    mov edi, dword ptr [esp+0ch]
    test edi, edi
    je L035d
    lea ecx, [esi+30h]
    mov dword ptr [esi+1ch], edi
    mov eax, edit_query_interface - payload_start
    mov dword ptr [esi+18h], ecx
    add eax, esi
    lea edx, [esi+18h]
    mov dword ptr [ecx], eax
    mov eax, esi
    add eax, edit_add_ref - payload_start
    lea ecx, [esp+14h]
    push ecx
    mov dword ptr [esi+34h], eax
    mov dword ptr [esi+38h], eax
    mov eax, edit_do_session - payload_start
    push 3
    add eax, esi
    push edx
    push dword ptr [esp+1ch]
    mov dword ptr [esi+3ch], eax
    mov eax, dword ptr [edi]
    push edi
    call dword ptr [eax+0ch]
L034b:
    mov ecx, dword ptr [esp+1ch]
L034f:
    mov edx, dword ptr [esp+0ch]
    test edx, edx
    je L0361
    mov eax, dword ptr [edx]
    push edx
    call dword ptr [eax+8]
L035d:
    mov ecx, dword ptr [esp+1ch]
L0361:
    pop edi
    test ecx, ecx
    je L036c
    mov eax, dword ptr [ecx]
    push ecx
    call dword ptr [eax+8]
L036c:
    mov ecx, dword ptr [esp+4]
    test ecx, ecx
    je L037a
    mov eax, dword ptr [ecx]
    push ecx
    call dword ptr [eax+8]
L037a:
    mov eax, dword ptr [esp+10h]
    neg eax
    pop esi
    sbb eax, eax
    and eax, 4
    add esp, 10h
    ret
L038a:
    mov eax, 4
    pop esi
    add esp, 10h
    ret
.ERRNZ ($ - payload_start) - 394h

get_payload_base:
    mov eax, 0
    ret
    db 2 dup(0cch)
.ERRNZ ($ - payload_start) - 39ch

; Resolve a named PE32 export without an import table.
resolve_export:
    sub esp, 8
    push ebx
    push ebp
    push esi
    push edi
    mov edi, dword ptr [esp+1ch]
    test edi, edi
    je L0430
    mov ebx, dword ptr [esp+20h]
    test ebx, ebx
    je L0430
    mov eax, dword ptr [edi+3ch]
    cmp dword ptr [eax+edi+7ch], 0
    je L0430
    mov eax, dword ptr [eax+edi+78h]
    test eax, eax
    je L0430
    mov ecx, dword ptr [eax+edi+24h]
    xor esi, esi
    mov edx, dword ptr [eax+edi+20h]
    add ecx, edi
    mov ebp, dword ptr [eax+edi+18h]
    add edx, edi
    mov dword ptr [esp+10h], ecx
    mov ecx, dword ptr [eax+edi+1ch]
    add ecx, edi
    mov dword ptr [esp+1ch], edx
    mov dword ptr [esp+14h], ecx
    dec ebp
    mov ch, byte ptr [ebx]
L03f0:
    mov edx, dword ptr [edx+esi*4]
    add edx, edi
    cmp ch, byte ptr [edx]
    jne L040c
    mov cl, ch
    mov eax, ebx
    sub edx, ebx
L03ff:
    test cl, cl
    je L0417
    mov cl, byte ptr [eax+1]
    inc eax
    cmp cl, byte ptr [edx+eax]
    je L03ff
L040c:
    inc esi
    cmp esi, ebp
    ja L0430
    mov edx, dword ptr [esp+1ch]
    jmp L03f0
L0417:
    mov eax, dword ptr [esp+10h]
    mov ecx, dword ptr [esp+14h]
    movzx eax, word ptr [eax+esi*2]
    mov eax, dword ptr [ecx+eax*4]
    add eax, edi
    pop edi
    pop esi
    pop ebp
    pop ebx
    add esp, 8
    ret
L0430:
    pop edi
    pop esi
    pop ebp
    xor eax, eax
    pop ebx
    add esp, 8
    ret
    db 2 dup(0cch)
.ERRNZ ($ - payload_start) - 43ch

; CreateRemoteThread entry, including the original base-address patch.
probe_entry:
    push ebx
    push ebp
    push esi
    push edi
    mov edi, dword ptr [esp+14h]
    mov esi, dword ptr [edi]
    lea eax, [edi+60h]
    push eax
    push esi
    call resolve_export
    mov dword ptr [esp+1ch], eax
    lea eax, [edi+9ch]
    push eax
    push esi
    call resolve_export
    mov ebx, eax
    lea eax, [edi+74h]
    push eax
    push esi
    call resolve_export
    mov ecx, dword ptr [esp+2ch]
    add esp, 18h
    mov ebp, eax
    test ecx, ecx
    je L04e6
    test ebx, ebx
    je L04e6
    test ebp, ebp
    je L04e6
    mov eax, edi
    add eax, get_payload_base - payload_start
    mov dword ptr [eax+1], edi
    mov eax, hook_callback - payload_start
    push dword ptr [edi+0ch]
    add eax, edi
    push 0
    push eax
    push 4
    call ecx
    mov dword ptr [esp+14h], eax
    test eax, eax
    jne L04b1
    pop edi
    pop esi
    pop ebp
    mov eax, 2
    pop ebx
    ret 4
L04b1:
    push 0
    push 0c8h
    push 0
    push 0
    push 0
    push dword ptr [edi+10h]
    push dword ptr [edi+8]
    call ebx
    push dword ptr [esp+14h]
    mov esi, eax
    call ebp
    test esi, esi
    jne L04dc
    pop edi
    lea eax, [esi+3]
    pop esi
    pop ebp
    pop ebx
    ret 4
L04dc:
    mov eax, dword ptr [edi+14h]
    pop edi
    pop esi
    pop ebp
    pop ebx
    ret 4
L04e6:
    pop edi
    pop esi
    pop ebp
    mov eax, 1
    pop ebx
    ret 4
.ERRNZ ($ - payload_start) - 4f2h
END
